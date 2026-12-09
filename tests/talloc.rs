//! Stress tests for the thread-caching global allocator (`swb_core::talloc`).
//! With the default `talloc` feature the crate installs it as `#[global_allocator]`,
//! so everything here runs on it.

use std::alloc::{alloc, alloc_zeroed, dealloc, realloc, Layout};
use std::sync::mpsc;
use std::thread;

fn lcg(x: &mut u64) -> u64 {
    *x = x.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
    *x >> 33
}

fn fill(p: *mut u8, n: usize, tag: u8) {
    for i in 0..n {
        unsafe { *p.add(i) = tag.wrapping_add(i as u8) };
    }
}

fn check(p: *const u8, n: usize, tag: u8) {
    for i in 0..n {
        assert_eq!(unsafe { *p.add(i) }, tag.wrapping_add(i as u8), "byte {i} of {n}");
    }
}

#[test]
fn sizes_alignment_zeroed_and_realloc() {
    let mut x = 1u64;
    for _ in 0..20_000 {
        let size = 1 + (lcg(&mut x) as usize % 9000);
        let align = 1usize << (lcg(&mut x) % 7); // 1..=64
        let layout = Layout::from_size_align(size, align).unwrap();
        unsafe {
            let p = if lcg(&mut x) % 2 == 0 { alloc(layout) } else { alloc_zeroed(layout) };
            assert!(!p.is_null());
            assert_eq!(p as usize % align, 0);
            fill(p, size, 7);
            let new_size = 1 + (lcg(&mut x) as usize % 9000);
            let q = realloc(p, layout, new_size);
            assert!(!q.is_null());
            assert_eq!(q as usize % align, 0);
            check(q, size.min(new_size), 7);
            dealloc(q, Layout::from_size_align(new_size, align).unwrap());
        }
    }
    unsafe {
        for size in [1usize, 15, 16, 17, 511, 512, 513, 1024, 1025, 4096, 4097, 100_000] {
            let l = Layout::from_size_align(size, 8).unwrap();
            let p = alloc(l);
            fill(p, size, 1);
            dealloc(p, l);
            let z = alloc_zeroed(l);
            assert!((0..size).all(|i| *z.add(i) == 0), "zeroed {size}");
            dealloc(z, l);
        }
    }
}

#[test]
fn blocks_cross_threads_and_survive_thread_exit() {
    struct Block(usize, usize, u8);
    unsafe impl Send for Block {}
    let (tx, rx) = mpsc::channel::<Vec<Block>>();
    let producers: Vec<_> = (0..8)
        .map(|t| {
            let tx = tx.clone();
            thread::spawn(move || {
                let mut x = 99 + t as u64;
                for round in 0..50 {
                    let mut batch = Vec::new();
                    for _ in 0..400 {
                        let size = 1 + (lcg(&mut x) as usize % 5000);
                        let l = Layout::from_size_align(size, 16).unwrap();
                        let p = unsafe { alloc(l) };
                        let tag = (t * 31 + round) as u8;
                        fill(p, size, tag);
                        batch.push(Block(p as usize, size, tag));
                    }
                    // Keep and free some locally too, so every thread has a populated cache when it exits.
                    let keep: Vec<_> = (0..64).map(|i| vec![i as u8; 1 + i * 7]).collect();
                    drop(keep);
                    tx.send(batch).unwrap();
                }
            })
        })
        .collect();
    drop(tx);
    let consumer = thread::spawn(move || {
        let mut n = 0;
        for batch in rx {
            for Block(p, size, tag) in batch {
                check(p as *const u8, size, tag);
                unsafe { dealloc(p as *mut u8, Layout::from_size_align(size, 16).unwrap()) };
                n += 1;
            }
        }
        n
    });
    for p in producers {
        p.join().unwrap();
    }
    assert_eq!(consumer.join().unwrap(), 8 * 50 * 400);
    // Many short-lived threads: each exits with a filled cache that must be returned.
    for _ in 0..200 {
        thread::spawn(|| {
            let v: Vec<Vec<u64>> = (0..300u64).map(|i| vec![i; 1 + (i % 60) as usize]).collect();
            drop(v);
        })
        .join()
        .unwrap();
    }
}
