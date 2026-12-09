//! Persistent worker pool stepping N games in place.
//!
//! Each worker owns a contiguous chunk of games for the pool's lifetime, so a
//! step is one message per worker plus one completion each: no thread
//! creation and no allocation. Outputs are written straight into
//! caller-provided buffers (numpy arrays, later pinned host memory).

use std::collections::HashMap;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

use crate::bundle::Card;
use crate::engine::EngineError;
use crate::env::{Env, ACTION_SIZE};
use crate::obs::{self, OBS_SIZE, OBS_V3_SIZE, ORACLE_OBS_SIZE};
use crate::state::Phase;

pub struct Slot {
    pub env: Env,
    pub seed: u64,
    pub episodes: u64,
    pub error: u8,
    pub turn_key: (i64, i64, i64),
    pub visited: HashMap<u64, [u64; 2]>,
    pub last_hash: u64,
}

impl Slot {
    pub fn new(env: Env, seed: u64) -> Self {
        Slot {
            env,
            seed,
            episodes: 0,
            error: 0,
            turn_key: (-1, -1, -1),
            visited: HashMap::new(),
            last_hash: 0,
        }
    }

    fn clear_turn_mem(&mut self) {
        self.turn_key = (-1, -1, -1);
        self.visited.clear();
        self.last_hash = 0;
    }
}

/// Raw output/input pointers for one call. The caller keeps the buffers alive
/// and blocks until every worker reports completion; chunks are disjoint.
#[derive(Clone, Copy)]
pub struct Bufs {
    pub obs: usize,
    pub oracle: usize,
    pub mask: usize,
    pub rew: usize,
    pub done: usize,
    pub dp: usize,
    pub acts: usize,
    pub obs_stride: usize,
    pub start: usize,
    pub end: usize,
    pub anti_loop: bool,
}

const FNV_PRIME: u64 = 0x100000001b3;
const FNV_POW_WORDS: usize = 129;

const fn fnv_word_powers() -> [u64; FNV_POW_WORDS] {
    let p8 = FNV_PRIME.wrapping_pow(8);
    let mut t = [1u64; FNV_POW_WORDS];
    let mut i = 1;
    while i < FNV_POW_WORDS {
        t[i] = t[i - 1].wrapping_mul(p8);
        i += 1;
    }
    t
}
/// `FNV_POW8[k] == FNV_PRIME^(8k) (mod 2^64)`.
static FNV_POW8: [u64; FNV_POW_WORDS] = fnv_word_powers();

/// FNV-1a. An all-zero 8-byte word only multiplies the state by `FNV_PRIME^8`,
/// so runs of zero words (most of an observation) collapse into one multiply;
/// the result is bit-identical to the byte-at-a-time loop.
#[inline]
fn fnv1a_64(bytes: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    let mut gap: usize = 0;
    let words = bytes.chunks_exact(8);
    let tail = words.remainder();
    for w in words {
        if u64::from_ne_bytes(w.try_into().unwrap()) == 0 {
            gap += 1;
            continue;
        }
        while gap > 0 {
            let s = gap.min(FNV_POW_WORDS - 1);
            h = h.wrapping_mul(FNV_POW8[s]);
            gap -= s;
        }
        for &b in w {
            h = (h ^ b as u64).wrapping_mul(FNV_PRIME);
        }
    }
    while gap > 0 {
        let s = gap.min(FNV_POW_WORDS - 1);
        h = h.wrapping_mul(FNV_POW8[s]);
        gap -= s;
    }
    for &b in tail {
        h = (h ^ b as u64).wrapping_mul(FNV_PRIME);
    }
    h
}

#[cfg(test)]
mod fnv_tests {
    #[test]
    fn zero_runs_match_bytewise() {
        fn slow(b: &[u8]) -> u64 {
            let mut h: u64 = 0xcbf29ce484222325;
            for &x in b {
                h = (h ^ x as u64).wrapping_mul(0x100000001b3);
            }
            h
        }
        let mut v = vec![0u8; 3000];
        let mut x: u64 = 7;
        for n in [0usize, 1, 7, 8, 9, 15, 16, 896, 1024, 1025, 1100, 3000] {
            for trial in 0..64u64 {
                // mostly-zero buffers with a trial-dependent density of non-zero bytes
                for b in v[..n].iter_mut() {
                    x = x.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
                    *b = if (x >> 60) < trial % 16 { (x >> 33) as u8 } else { 0 };
                }
                assert_eq!(super::fnv1a_64(&v[..n]), slow(&v[..n]), "n={n} trial={trial}");
            }
        }
    }
}

#[inline]
fn bit_get(bits: &[u64; 2], idx: usize) -> bool {
    if idx < 64 {
        (bits[0] >> idx) & 1 != 0
    } else if idx < 128 {
        (bits[1] >> (idx - 64)) & 1 != 0
    } else {
        false
    }
}

#[inline]
fn bit_set(bits: &mut [u64; 2], idx: usize) {
    if idx < 64 {
        bits[0] |= 1u64 << idx;
    } else if idx < 128 {
        bits[1] |= 1u64 << (idx - 64);
    }
}

enum Job {
    Reset(Bufs),
    Step(Bufs),
    Stop,
}

pub fn err_code(e: &EngineError) -> u8 {
    match e {
        EngineError::Illegal(_) => 1,
        EngineError::Unsupported(_) => 2,
        _ => 3,
    }
}

fn write_obs_mask(s: &mut Slot, obs_out: &mut [u8], oracle_out: Option<&mut [u8]>, mask_out: &mut [u8], anti_loop: bool) -> u8 {
    match s.env.action_mask() {
        Ok(m) => {
            let mut legal_cnt = 0usize;
            for (o, b) in mask_out.iter_mut().zip(m.iter()) {
                let v = *b as u8;
                *o = v;
                legal_cnt += v as usize;
            }
            let dp = s.env.decision_player();
            if obs_out.len() >= OBS_V3_SIZE {
                obs::encode_v3(&s.env.core, dp, obs_out);
            } else {
                obs::encode(&s.env.core, dp, obs_out);
            }
            if let Some(or_buf) = oracle_out {
                obs::encode_oracle(&s.env.core, dp, or_buf);
            }
            if anti_loop && s.env.core.state.phase != Phase::Mulligan {
                let tk = (s.env.core.turn(), s.env.core.state.active_player, dp);
                if s.turn_key != tk {
                    s.turn_key = tk;
                    s.visited.clear();
                }
                let h = fnv1a_64(&obs_out[..OBS_SIZE]);
                s.last_hash = h;
                if let Some(tried) = s.visited.get(&h) {
                    let mut remaining = 0usize;
                    for a in 0..ACTION_SIZE {
                        if mask_out[a] != 0 && !bit_get(tried, a) {
                            remaining += 1;
                        }
                    }
                    if remaining > 0 && remaining < legal_cnt {
                        for a in 0..ACTION_SIZE {
                            if bit_get(tried, a) {
                                mask_out[a] = 0;
                            }
                        }
                    }
                }
            } else {
                s.last_hash = 0;
            }
            0
        }
        Err(_) => {
            mask_out.fill(0);
            obs_out.fill(0);
            if let Some(or_buf) = oracle_out {
                or_buf.fill(0);
            }
            3
        }
    }
}

/// # Safety
/// `b` must point to buffers sized for `[b.start..b.end)` and `gi` must lie in
/// `[b.start..b.end)` inside this worker's disjoint chunk.
unsafe fn slices(b: &Bufs, gi: usize) -> (&'static mut [u8], Option<&'static mut [u8]>, &'static mut [u8]) {
    let li = gi - b.start;
    let o = std::slice::from_raw_parts_mut((b.obs as *mut u8).add(li * b.obs_stride), b.obs_stride);
    let or = if b.oracle != 0 {
        Some(std::slice::from_raw_parts_mut((b.oracle as *mut u8).add(li * ORACLE_OBS_SIZE), ORACLE_OBS_SIZE))
    } else {
        None
    };
    let m = std::slice::from_raw_parts_mut((b.mask as *mut u8).add(li * ACTION_SIZE), ACTION_SIZE);
    (o, or, m)
}

fn run_worker(chunk: Arc<Mutex<Vec<Slot>>>, offset: usize, stride: u64, rx: Receiver<Job>, done: Sender<()>) {
    while let Ok(job) = rx.recv() {
        match job {
            Job::Stop => break,
            Job::Reset(b) => {
                let mut g = chunk.lock().unwrap();
                let lo = b.start.saturating_sub(offset).min(g.len());
                let hi = b.end.saturating_sub(offset).min(g.len());
                for k in lo..hi {
                    let s = &mut g[k];
                    let seed = s.seed;
                    s.clear_turn_mem();
                    let (o, or, m) = unsafe { slices(&b, offset + k) };
                    s.error = match s.env.reset(seed) {
                        Ok(()) => write_obs_mask(s, o, or, m, b.anti_loop),
                        Err(e) => err_code(&e),
                    };
                    if b.dp != 0 {
                        let li = (offset + k) - b.start;
                        unsafe {
                            *(b.dp as *mut u8).add(li) = s.env.decision_player() as u8;
                        }
                    }
                }
            }
            Job::Step(b) => {
                let mut g = chunk.lock().unwrap();
                let lo = b.start.saturating_sub(offset).min(g.len());
                let hi = b.end.saturating_sub(offset).min(g.len());
                for k in lo..hi {
                    let s = &mut g[k];
                    let gi = offset + k;
                    let li = gi - b.start;
                    let act = unsafe { *(b.acts as *const i64).add(li) };
                    let rew = unsafe { &mut *(b.rew as *mut f32).add(li) };
                    let dn = unsafe { &mut *(b.done as *mut u8).add(li) };
                    let dp = unsafe { &mut *(b.dp as *mut u8).add(li) };
                    *rew = 0.0;
                    *dn = 0;
                    if b.anti_loop && s.last_hash != 0 && act >= 0 {
                        let entry = s.visited.entry(s.last_hash).or_insert([0u64; 2]);
                        bit_set(entry, act as usize);
                    }
                    let finished = match s.env.step(act.max(0) as usize) {
                        Ok(out) => {
                            *rew = out.reward;
                            s.error = 0;
                            out.terminated || out.truncated
                        }
                        Err(e) => {
                            s.error = err_code(&e);
                            true
                        }
                    };
                    if finished {
                        *dn = 1;
                        s.episodes += 1;
                        s.seed = s.seed.wrapping_add(stride);
                        s.clear_turn_mem();
                        let seed = s.seed;
                        if let Err(e) = s.env.reset(seed) {
                            s.error = err_code(&e);
                        }
                    }
                    let (o, or, m) = unsafe { slices(&b, gi) };
                    let w = write_obs_mask(s, o, or, m, b.anti_loop);
                    if w != 0 {
                        s.error = w;
                    }
                    *dp = s.env.decision_player() as u8;
                }
            }
        }
        if done.send(()).is_err() {
            break;
        }
    }
}

pub struct Pool {
    pub n: usize,
    chunks: Vec<Arc<Mutex<Vec<Slot>>>>,
    offsets: Vec<usize>,
    txs: Vec<Sender<Job>>,
    /// Also serializes calls: one batch operation at a time.
    done_rx: Mutex<Receiver<()>>,
    handles: Vec<JoinHandle<()>>,
}

impl Pool {
    pub fn new(slots: Vec<Slot>, threads: usize) -> Pool {
        let n = slots.len();
        let threads = threads.max(1).min(n.max(1));
        let per = n.div_ceil(threads).max(1);
        let (done_tx, done_rx) = channel();
        let mut chunks = vec![];
        let mut offsets = vec![];
        let mut txs = vec![];
        let mut handles = vec![];
        let mut it = slots.into_iter();
        let mut offset = 0;
        while offset < n {
            let chunk: Vec<Slot> = it.by_ref().take(per).collect();
            let len = chunk.len();
            let arc = Arc::new(Mutex::new(chunk));
            let (tx, rx) = channel();
            let (a2, dtx) = (arc.clone(), done_tx.clone());
            let off = offset;
            handles.push(
                std::thread::Builder::new()
                    .name(format!("swb-core-{}", handles.len()))
                    .spawn(move || run_worker(a2, off, n as u64, rx, dtx))
                    .expect("spawn worker"),
            );
            chunks.push(arc);
            offsets.push(offset);
            txs.push(tx);
            offset += len;
        }
        Pool { n, chunks, offsets, txs, done_rx: Mutex::new(done_rx), handles }
    }

    fn run(&self, make: impl Fn() -> Job) {
        let done = self.done_rx.lock().unwrap();
        for tx in &self.txs {
            tx.send(make()).expect("worker alive");
        }
        for _ in 0..self.txs.len() {
            done.recv().expect("worker alive");
        }
    }

    /// # Safety
    /// Buffers must hold `n * OBS_SIZE` / `n * ACTION_SIZE` bytes and stay
    /// alive until this returns.
    pub unsafe fn reset(&self, b: Bufs) {
        self.run(|| Job::Reset(b));
    }

    /// # Safety
    /// As [`Pool::reset`], plus `acts`, `rew`, `done`, `dp` of length `n`.
    pub unsafe fn step(&self, b: Bufs) {
        self.run(|| Job::Step(b));
    }

    pub fn with_slot<T>(&self, i: usize, f: impl FnOnce(&Slot) -> T) -> Option<T> {
        let c = self.offsets.iter().rposition(|&o| o <= i)?;
        let g = self.chunks[c].lock().unwrap();
        g.get(i - self.offsets[c]).map(f)
    }

    /// Replace decks, classes, and seed of a single slot in place without
    /// rebuilding the worker thread pool.
    pub fn reconfigure_slot(&self, i: usize, deck_a: Vec<Card>, class_a: i64, deck_b: Vec<Card>, class_b: i64, seed: u64) -> bool {
        let Some(c) = self.offsets.iter().rposition(|&o| o <= i) else {
            return false;
        };
        let mut g = self.chunks[c].lock().unwrap();
        let Some(s) = g.get_mut(i - self.offsets[c]) else {
            return false;
        };
        s.env = Env::new(deck_a, class_a, deck_b, class_b, seed);
        s.seed = seed;
        s.error = 0;
        s.clear_turn_mem();
        true
    }

    pub fn each_slot(&self, mut f: impl FnMut(&Slot)) {
        for c in &self.chunks {
            for s in c.lock().unwrap().iter() {
                f(s);
            }
        }
    }

    pub fn threads(&self) -> usize {
        self.txs.len()
    }
}

impl Drop for Pool {
    fn drop(&mut self) {
        for tx in &self.txs {
            let _ = tx.send(Job::Stop);
        }
        for h in self.handles.drain(..) {
            let _ = h.join();
        }
    }
}
