//! Thread-caching global allocator.
//!
//! The engine allocates and frees many small, short-lived blocks (event
//! metadata dicts, listener records, temporary vectors). The Windows process
//! heap serializes those calls and is slow at `realloc`, so small blocks are
//! kept in per-thread free lists by size class and reused without touching
//! the system allocator. Blocks above `MAX_SMALL` or with alignment above 16
//! go straight to `System`. A thread's cached blocks go back to `System` when
//! the thread exits. Allocation addresses never influence engine results.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::UnsafeCell;
use std::ptr;

const ALIGN: usize = 16;
/// 16-byte classes up to 512 bytes, then 1 KiB, 2 KiB and 4 KiB.
const FINE: usize = 32;
const NC: usize = FINE + 3;
const MAX_SMALL: usize = 4096;
/// Bytes a thread may keep cached per class.
const CLASS_BYTES: usize = 256 * 1024;

#[inline(always)]
fn class_of(size: usize) -> usize {
    if size <= FINE * ALIGN {
        (size.max(1) + ALIGN - 1) / ALIGN - 1
    } else if size <= 1024 {
        FINE
    } else if size <= 2048 {
        FINE + 1
    } else {
        FINE + 2
    }
}

#[inline(always)]
const fn class_size(c: usize) -> usize {
    if c < FINE {
        (c + 1) * ALIGN
    } else {
        1024 << (c - FINE)
    }
}

const fn class_caps() -> [u32; NC] {
    let mut caps = [0u32; NC];
    let mut c = 0;
    while c < NC {
        let n = CLASS_BYTES / class_size(c);
        caps[c] = if n < 16 { 16 } else { n as u32 };
        c += 1;
    }
    caps
}
const CAPS: [u32; NC] = class_caps();

struct Cache {
    heads: [*mut u8; NC],
    counts: [u32; NC],
    /// 0 = dtor not registered yet, 1 = live, 2 = thread is exiting.
    state: u8,
}

thread_local! {
    static CACHE: UnsafeCell<Cache> = const {
        UnsafeCell::new(Cache { heads: [ptr::null_mut(); NC], counts: [0; NC], state: 0 })
    };
    static FLUSH: Flush = const { Flush };
}

struct Flush;

impl Drop for Flush {
    fn drop(&mut self) {
        let _ = CACHE.try_with(|c| unsafe {
            let c = &mut *c.get();
            c.state = 2;
            for k in 0..NC {
                let mut p = c.heads[k];
                while !p.is_null() {
                    let next = *(p as *mut *mut u8);
                    System.dealloc(p, Layout::from_size_align_unchecked(class_size(k), ALIGN));
                    p = next;
                }
                c.heads[k] = ptr::null_mut();
                c.counts[k] = 0;
            }
        });
    }
}

#[inline(always)]
fn small(layout: &Layout) -> bool {
    layout.size() <= MAX_SMALL && layout.align() <= ALIGN
}

pub struct ThreadCache;

impl ThreadCache {
    #[inline(always)]
    unsafe fn alloc_small(&self, size: usize) -> *mut u8 {
        let k = class_of(size);
        let hit = CACHE.try_with(|c| {
            let c = &mut *c.get();
            let p = c.heads[k];
            if !p.is_null() {
                c.heads[k] = *(p as *mut *mut u8);
                c.counts[k] -= 1;
            }
            p
        });
        match hit {
            Ok(p) if !p.is_null() => p,
            _ => System.alloc(Layout::from_size_align_unchecked(class_size(k), ALIGN)),
        }
    }

    #[inline(always)]
    unsafe fn dealloc_small(&self, p: *mut u8, size: usize) {
        let k = class_of(size);
        let kept = CACHE.try_with(|c| {
            let cache = c.get();
            if (*cache).state == 0 {
                // Registering the exit hook may itself allocate; the cache is
                // untouched here, so nested calls are safe.
                (*cache).state = 1;
                let _ = FLUSH.try_with(|_| ());
            }
            let c = &mut *cache;
            if c.state != 1 || c.counts[k] >= CAPS[k] {
                return false;
            }
            *(p as *mut *mut u8) = c.heads[k];
            c.heads[k] = p;
            c.counts[k] += 1;
            true
        });
        if kept != Ok(true) {
            System.dealloc(p, Layout::from_size_align_unchecked(class_size(k), ALIGN));
        }
    }
}

unsafe impl GlobalAlloc for ThreadCache {
    #[inline]
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        if small(&layout) {
            self.alloc_small(layout.size())
        } else {
            System.alloc(layout)
        }
    }

    #[inline]
    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        if small(&layout) {
            let p = self.alloc_small(layout.size());
            if !p.is_null() {
                ptr::write_bytes(p, 0, layout.size());
            }
            p
        } else {
            System.alloc_zeroed(layout)
        }
    }

    #[inline]
    unsafe fn dealloc(&self, p: *mut u8, layout: Layout) {
        if small(&layout) {
            self.dealloc_small(p, layout.size())
        } else {
            System.dealloc(p, layout)
        }
    }

    #[inline]
    unsafe fn realloc(&self, p: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        let old_small = small(&layout);
        let new_layout = Layout::from_size_align_unchecked(new_size, layout.align());
        let new_small = small(&new_layout);
        if old_small && new_small && class_of(layout.size()) == class_of(new_size) {
            return p;
        }
        if !old_small && !new_small {
            return System.realloc(p, layout, new_size);
        }
        let q = self.alloc(new_layout);
        if !q.is_null() {
            ptr::copy_nonoverlapping(p, q, layout.size().min(new_size));
            self.dealloc(p, layout);
        }
        q
    }
}
