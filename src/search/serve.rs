//! Cross-game GPU batching for network leaf values and root policy priors.
//!
//! Search threads never call Python. A `NetEval` encodes its observations,
//! submits them to the shared `Server` queue and blocks; the Python thread
//! that started the work (`Server::serve`) drains every pending request into
//! one forward pass of up to `cap` rows (value and policy heads together),
//! scatters the results and wakes the submitters. Many games searching at
//! once therefore share large GPU batches with no lock contention.
//!
//! Outside `serve` (e.g. `Teacher.act` from Python) a request is evaluated
//! directly under the GIL, one request at a time. When several Python threads
//! drive searches at once, a Python thread can instead call
//! `NetServer.serve_forever()` (stopped by `stop_serving()`) so their requests
//! are batched the same way.
//!
//! Python contract: `func(n)` reads `obs_buf[:n*OBS_SIZE]` (uint8) and writes
//! `val_buf[:n]` (float32, decider-relative, non-terminal in [-0.5, 0.5]) and
//! `logits_buf[:n*ACTION_SIZE]` (float32).

use std::panic::{catch_unwind, resume_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use numpy::{PyArray1, PyArrayMethods};
use pyo3::prelude::*;

use crate::engine::Engine;
use crate::env::ACTION_SIZE;
use crate::obs::{self, OBS_SIZE, OBS_V3_SIZE};

use super::eval::{Evaluator, Heuristic, Weights};

struct Request {
    obs: Vec<u8>,
    n: usize,
    out: Mutex<Option<(Vec<f32>, Vec<f32>)>>,
    cv: Condvar,
}

#[derive(Default)]
struct Queue {
    reqs: Vec<Arc<Request>>,
    rows: usize,
    first_at: Option<Instant>,
    done: bool,
}

#[derive(Default, Clone, Copy)]
pub struct ServeStats {
    pub calls: u64,
    pub rows: u64,
    pub requests: u64,
    pub max_rows: u64,
}

pub struct Server {
    func: Py<PyAny>,
    obs: Py<PyArray1<u8>>,
    val: Py<PyArray1<f32>>,
    logits: Py<PyArray1<f32>>,
    obs_size: usize,
    cap: usize,
    min_rows: usize,
    max_wait: Duration,
    q: Mutex<Queue>,
    cv: Condvar,
    serving: AtomicBool,
    direct: Mutex<()>,
    stats: Mutex<ServeStats>,
}

impl Server {
    #[allow(clippy::too_many_arguments)]
    pub fn new(py: Python<'_>, func: Py<PyAny>, obs: Py<PyArray1<u8>>, val: Py<PyArray1<f32>>, logits: Py<PyArray1<f32>>,
               min_rows: usize, max_wait_us: u64, obs_size: usize) -> PyResult<Server> {
        let obs_size = if obs_size >= OBS_V3_SIZE { OBS_V3_SIZE } else { OBS_SIZE };
        let cap = (obs.bind(py).len()? / obs_size).min(val.bind(py).len()?).min(logits.bind(py).len()? / ACTION_SIZE);
        if cap == 0 {
            return Err(pyo3::exceptions::PyValueError::new_err("buffers too small"));
        }
        Ok(Server {
            func,
            obs,
            val,
            logits,
            obs_size,
            cap,
            min_rows: min_rows.clamp(1, cap),
            max_wait: Duration::from_micros(max_wait_us),
            q: Mutex::new(Queue::default()),
            cv: Condvar::new(),
            serving: AtomicBool::new(false),
            direct: Mutex::new(()),
            stats: Mutex::new(ServeStats::default()),
        })
    }

    pub fn obs_size(&self) -> usize {
        self.obs_size
    }

    pub fn stats(&self) -> ServeStats {
        *self.stats.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Values and logits (`n * ACTION_SIZE`) for `n` encoded observations.
    fn submit(&self, obs: Vec<u8>, n: usize) -> (Vec<f32>, Vec<f32>) {
        let req = Arc::new(Request { obs, n, out: Mutex::new(None), cv: Condvar::new() });
        // Decide under the queue lock, so a request is never queued after the
        // serving thread has drained the queue and left.
        let queued = {
            let mut q = self.q.lock().unwrap_or_else(|e| e.into_inner());
            if self.serving.load(Ordering::Acquire) && !q.done {
                q.rows += n;
                q.first_at.get_or_insert_with(Instant::now);
                q.reqs.push(req.clone());
                true
            } else {
                false
            }
        };
        if queued {
            self.cv.notify_one();
        } else {
            let _g = self.direct.lock().unwrap_or_else(|e| e.into_inner());
            Python::with_gil(|py| self.run(py, std::slice::from_ref(&req)));
        }
        let mut out = req.out.lock().unwrap_or_else(|e| e.into_inner());
        while out.is_none() {
            out = req.cv.wait(out).unwrap_or_else(|e| e.into_inner());
        }
        out.take().unwrap()
    }

    /// Next batch of requests; `None` once the work is done and drained.
    fn next_batch(&self) -> Option<Vec<Arc<Request>>> {
        let mut q = self.q.lock().unwrap_or_else(|e| e.into_inner());
        loop {
            if !q.reqs.is_empty() {
                let waited = q.first_at.map_or(self.max_wait, |t| t.elapsed());
                if q.rows >= self.min_rows || waited >= self.max_wait || q.done {
                    q.rows = 0;
                    q.first_at = None;
                    return Some(std::mem::take(&mut q.reqs));
                }
                q = self.cv.wait_timeout(q, self.max_wait - waited).unwrap_or_else(|e| e.into_inner()).0;
                continue;
            }
            if q.done {
                self.serving.store(false, Ordering::Release);
                return None;
            }
            q = self.cv.wait(q).unwrap_or_else(|e| e.into_inner());
        }
    }

    /// Evaluates `reqs` in forward passes of at most `cap` rows (GIL held).
    fn run(&self, py: Python<'_>, reqs: &[Arc<Request>]) {
        let mut res: Vec<(Vec<f32>, Vec<f32>)> = reqs.iter().map(|r| (vec![0f32; r.n], vec![0f32; r.n * ACTION_SIZE])).collect();
        // Flat (request, row) cursor across all requests.
        let rows: Vec<(usize, usize)> = reqs.iter().enumerate().flat_map(|(i, r)| (0..r.n).map(move |j| (i, j))).collect();
        let mut calls = 0u64;
        let mut max_rows = 0u64;
        for chunk in rows.chunks(self.cap) {
            let n = chunk.len();
            {
                let arr = self.obs.bind(py);
                let mut rw = arr.readwrite();
                let buf = rw.as_slice_mut().expect("obs buffer must be contiguous");
                for (k, &(i, j)) in chunk.iter().enumerate() {
                    buf[k * self.obs_size..(k + 1) * self.obs_size].copy_from_slice(&reqs[i].obs[j * self.obs_size..(j + 1) * self.obs_size]);
                }
            }
            calls += 1;
            max_rows = max_rows.max(n as u64);
            if let Err(err) = self.func.call1(py, (n,)) {
                err.print(py);
                continue; // zeros
            }
            let v = self.val.bind(py);
            let vro = v.readonly();
            let vals = vro.as_slice().expect("value buffer must be contiguous");
            let l = self.logits.bind(py);
            let lro = l.readonly();
            let lg = lro.as_slice().expect("logits buffer must be contiguous");
            for (k, &(i, j)) in chunk.iter().enumerate() {
                res[i].0[j] = vals[k];
                res[i].1[j * ACTION_SIZE..(j + 1) * ACTION_SIZE].copy_from_slice(&lg[k * ACTION_SIZE..(k + 1) * ACTION_SIZE]);
            }
        }
        {
            let mut s = self.stats.lock().unwrap_or_else(|e| e.into_inner());
            s.calls += calls;
            s.rows += rows.len() as u64;
            s.requests += reqs.len() as u64;
            s.max_rows = s.max_rows.max(max_rows);
        }
        for (r, out) in reqs.iter().zip(res) {
            *r.out.lock().unwrap_or_else(|e| e.into_inner()) = Some(out);
            r.cv.notify_one();
        }
    }

    /// Serves queued requests on this (Python) thread until `stop_serving`.
    /// The GIL is released while waiting, so other Python threads keep running.
    pub fn serve_until_stopped(&self, py: Python<'_>) {
        {
            let mut q = self.q.lock().unwrap_or_else(|e| e.into_inner());
            q.done = false;
            self.serving.store(true, Ordering::Release);
        }
        while let Some(batch) = py.allow_threads(|| self.next_batch()) {
            self.run(py, &batch);
        }
        self.serving.store(false, Ordering::Release);
    }

    /// Ends `serve_until_stopped` once the pending requests are answered.
    pub fn stop_serving(&self) {
        self.q.lock().unwrap_or_else(|e| e.into_inner()).done = true;
        self.cv.notify_all();
    }

    pub fn is_serving(&self) -> bool {
        self.serving.load(Ordering::Acquire)
    }

    /// Runs `work` on a scoped thread while this (Python) thread serves its
    /// network requests in batches. The GIL is released while waiting.
    pub fn serve<R: Send>(&self, py: Python<'_>, work: impl FnOnce() -> R + Send) -> R {
        {
            let mut q = self.q.lock().unwrap_or_else(|e| e.into_inner());
            q.done = false;
        }
        self.serving.store(true, Ordering::Release);
        let result = std::thread::scope(|s| {
            let h = s.spawn(|| {
                let r = catch_unwind(AssertUnwindSafe(work));
                self.q.lock().unwrap_or_else(|e| e.into_inner()).done = true;
                self.cv.notify_all();
                r
            });
            while let Some(batch) = py.allow_threads(|| self.next_batch()) {
                self.run(py, &batch);
            }
            h.join().unwrap_or_else(|e| resume_unwind(e))
        });
        self.serving.store(false, Ordering::Release);
        result.unwrap_or_else(|e| resume_unwind(e))
    }
}

/// Network evaluator: completed leaves are `alpha * net + (1 - alpha) * heuristic`;
/// when `neural_beam` is true, intermediate beam levels also use the network value head
/// instead of the heuristic.
pub struct NetEval {
    pub server: Arc<Server>,
    pub heur: Heuristic,
    pub alpha: f32,
    pub win: f32,
    pub neural_beam: bool,
}

impl NetEval {
    pub fn new(server: Arc<Server>, alpha: f32, win: f32, w: Weights) -> NetEval {
        NetEval { server, heur: Heuristic { w }, alpha: alpha.clamp(0.0, 1.0), win, neural_beam: false }
    }
    pub fn with_neural_beam(mut self, enabled: bool) -> NetEval {
        self.neural_beam = enabled;
        self
    }
}

/// Training data is always the decider's view with "my turn" set, so a
/// position where the other side is to act is encoded from that side and
/// its value negated.
fn view_of(e: &Engine, p: i64) -> (i64, bool) {
    if !e.terminated() && e.state.active_player != p {
        (e.state.active_player, true)
    } else {
        (p, false)
    }
}

impl Evaluator for NetEval {
    fn eval_batch(&self, items: &[(&Engine, i64)], out: &mut [f32]) {
        if self.neural_beam {
            self.eval_leaves(items, out);
        } else {
            self.heur.eval_batch(items, out);
        }
    }
    fn eval_leaves(&self, items: &[(&Engine, i64)], out: &mut [f32]) {
        let n = items.len();
        if n == 0 {
            return;
        }
        let osz = self.server.obs_size();
        let mut buf = vec![0u8; n * osz];
        let mut flips = Vec::with_capacity(n);
        for (j, &(e, p)) in items.iter().enumerate() {
            let (view, flip) = view_of(e, p);
            let dst = &mut buf[j * osz..(j + 1) * osz];
            if osz >= OBS_V3_SIZE {
                obs::encode_v3(e, view, dst);
            } else {
                obs::encode(e, view, dst);
            }
            flips.push(flip);
        }
        let mut heur = vec![0f32; n];
        if self.alpha < 1.0 {
            self.heur.eval_batch(items, &mut heur);
        }
        let (vals, _) = self.server.submit(buf, n);
        for j in 0..n {
            let v = if flips[j] { -vals[j] } else { vals[j] };
            out[j] = self.alpha * v + (1.0 - self.alpha) * heur[j];
        }
    }
    fn win_value(&self) -> f32 {
        self.win
    }
    fn policy(&self, e: &Engine, view: i64) -> Option<Vec<f32>> {
        let osz = self.server.obs_size();
        let mut buf = vec![0u8; osz];
        if osz >= OBS_V3_SIZE {
            obs::encode_v3(e, view, &mut buf);
        } else {
            obs::encode(e, view, &mut buf);
        }
        let (_, lg) = self.server.submit(buf, 1);
        Some(lg)
    }
    fn policy_batch(&self, items: &[(&Engine, i64)]) -> Option<Vec<f32>> {
        let n = items.len();
        if n == 0 {
            return Some(vec![]);
        }
        let osz = self.server.obs_size();
        let mut buf = vec![0u8; n * osz];
        for (j, &(e, view)) in items.iter().enumerate() {
            let dst = &mut buf[j * osz..(j + 1) * osz];
            if osz >= OBS_V3_SIZE {
                obs::encode_v3(e, view, dst);
            } else {
                obs::encode(e, view, dst);
            }
        }
        let (_, lg) = self.server.submit(buf, n);
        Some(lg)
    }
}
