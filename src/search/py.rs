//! Python bindings for the search teacher.
//!
//! ```python
//! t = swb_core.Teacher(worlds=6, beam=24, reply=True, threads=1, seed=0)
//! t.set_belief("pool", {class_id: [card ids with copies]})
//! t.set_belief("arch", {class_id: {"alpha": 0.05, "entries": [(ids, log_prior, filler_ids, filler_w), ...]}})
//! a = t.act(game)                     # GIL released while searching
//! info = t.analyze(game)              # action, per-action values, stats
//! # GPU leaf evaluation: Rust writes up to B observations into obs_buf
//! # (uint8 [B*OBS_SIZE]), calls fn(n), then reads val_buf[:n] (float32).
//! t.set_evaluator(fn, obs_buf, val_buf, win_value=1.0)
//! # Cross-game batching (value + policy heads in one forward, see serve.rs):
//! srv = swb_core.NetServer(fn, obs_buf, val_buf, logits_buf, min_rows=256, max_wait_us=3000)
//! t.set_net(srv, alpha=1.0, prior_k=0)    # play_match / generate batch across games
//! ```

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use numpy::{PyArray1, PyArrayMethods};
use pyo3::exceptions::{PyRuntimeError, PyValueError};
use pyo3::prelude::*;
use pyo3::types::PyDict;

use crate::bundle::{bundle, Card};
use crate::engine::Engine;
use crate::env::Env;
use crate::obs::{self, OBS_SIZE};
use crate::py::Game;

use super::arena::{new_env, play_many, GameSpec, Side, TurnMemory};
use super::determinize::{ArchEntry, ArchPosterior, Belief};
use super::eval::{Evaluator, Heuristic, Weights};
use super::plan::PlanCfg;
use super::scenario::{build, ScenarioSpec};
use super::serve::{NetEval, Server};
use super::teacher::{analyze_with, make_pool, Analysis, LineCache, TeacherCfg};

/// Network leaf evaluator. Inside a turn the beam is ranked by the Rust
/// heuristic (no GPU call); completed leaves are scored on the GPU and mixed
/// as `alpha * net + (1 - alpha) * heuristic` (both on the [-0.5, 0.5] scale).
struct PyEval {
    heur: Heuristic,
    alpha: f32,
    func: Py<PyAny>,
    obs: Py<PyArray1<u8>>,
    val: Py<PyArray1<f32>>,
    cap: usize,
    win: f32,
    lock: Mutex<()>,
}

impl Evaluator for PyEval {
    fn eval_batch(&self, items: &[(&Engine, i64)], out: &mut [f32]) {
        self.heur.eval_batch(items, out);
    }
    fn eval_leaves(&self, items: &[(&Engine, i64)], out: &mut [f32]) {
        let mut heur = vec![0f32; items.len()];
        if self.alpha < 1.0 {
            self.heur.eval_batch(items, &mut heur);
        }
        self.net_batch(items, out);
        if self.alpha < 1.0 {
            for (o, h) in out.iter_mut().zip(heur) {
                *o = self.alpha * *o + (1.0 - self.alpha) * h;
            }
        }
    }
    fn win_value(&self) -> f32 {
        self.win
    }
}

impl PyEval {
    fn net_batch(&self, items: &[(&Engine, i64)], out: &mut [f32]) {
        let _guard = self.lock.lock().unwrap_or_else(|e| e.into_inner());
        Python::with_gil(|py| {
            let mut start = 0;
            while start < items.len() {
                let n = (items.len() - start).min(self.cap);
                {
                    let arr = self.obs.bind(py);
                    let mut rw = arr.readwrite();
                    let buf = rw.as_slice_mut().expect("obs buffer must be contiguous");
                    for j in 0..n {
                        let (e, p) = items[start + j];
                        // Encode from the side to act (training data is always
                        // the decider's view with "my turn" set); flip below.
                        let view = if !e.terminated() && e.state.active_player != p { e.state.active_player } else { p };
                        obs::encode(e, view, &mut buf[j * OBS_SIZE..(j + 1) * OBS_SIZE]);
                    }
                }
                if let Err(err) = self.func.call1(py, (n,)) {
                    err.print(py);
                    out[start..start + n].fill(0.0);
                } else {
                    let arr = self.val.bind(py);
                    let ro = arr.readonly();
                    let vals = ro.as_slice().expect("value buffer must be contiguous");
                    for j in 0..n {
                        let (e, p) = items[start + j];
                        let flip = !e.terminated() && e.state.active_player != p;
                        out[start + j] = if flip { -vals[j] } else { vals[j] };
                    }
                }
                start += n;
            }
        });
    }
}

#[pyclass(module = "swb_core")]
pub struct Teacher {
    cfg: TeacherCfg,
    belief: Arc<Belief>,
    ev: Arc<dyn Evaluator + Send + Sync>,
    seed: u64,
    calls: u64,
    memory: TurnMemory,
    lines: LineCache,
    reuse: bool,
    server: Option<Arc<Server>>,
    /// Heuristic weights (beam ranking, and the heuristic half of a blend).
    w: Weights,
    policy_changed: u64,
    policy_decisions: u64,
}

/// Shared GPU batching server (see `search::serve`).
#[pyclass(module = "swb_core")]
pub struct NetServer {
    inner: Arc<Server>,
}

#[pymethods]
impl NetServer {
    #[new]
    #[pyo3(signature = (func, obs_buf, val_buf, logits_buf, min_rows=256, max_wait_us=3000, obs_size=896))]
    #[allow(clippy::too_many_arguments)]
    fn new(py: Python<'_>, func: Py<PyAny>, obs_buf: Py<PyArray1<u8>>, val_buf: Py<PyArray1<f32>>, logits_buf: Py<PyArray1<f32>>,
           min_rows: usize, max_wait_us: u64, obs_size: usize) -> PyResult<Self> {
        Ok(NetServer { inner: Arc::new(Server::new(py, func, obs_buf, val_buf, logits_buf, min_rows, max_wait_us, obs_size)?) })
    }

    /// Serve batched requests on this thread until `stop_serving()` is called
    /// (from another thread). Use it when several Python threads run searches
    /// (`Teacher.act` / `analyze`) at once, so their network calls share GPU
    /// batches instead of being evaluated one by one.
    fn serve_forever(&self, py: Python<'_>) {
        self.inner.serve_until_stopped(py)
    }

    fn stop_serving(&self) {
        self.inner.stop_serving()
    }

    #[getter]
    fn serving(&self) -> bool {
        self.inner.is_serving()
    }

    /// GPU calls, rows, requests and the largest batch so far.
    fn stats<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyDict>> {
        let s = self.inner.stats();
        let d = PyDict::new(py);
        d.set_item("calls", s.calls)?;
        d.set_item("rows", s.rows)?;
        d.set_item("requests", s.requests)?;
        d.set_item("max_rows", s.max_rows)?;
        Ok(d)
    }
}

fn card(id: i64) -> PyResult<Card> {
    bundle().card(id).ok_or_else(|| PyValueError::new_err(format!("unknown card id {id}")))
}

fn analysis_dict<'py>(py: Python<'py>, a: &Analysis) -> PyResult<Bound<'py, PyDict>> {
    let d = PyDict::new(py);
    d.set_item("action", a.action)?;
    d.set_item("q", a.q.clone())?;
    d.set_item("lethal_worlds", a.lethal_worlds)?;
    d.set_item("worlds", a.worlds)?;
    d.set_item("micros", a.micros)?;
    d.set_item("trivial", a.trivial)?;
    d.set_item("line", a.line.clone())?;
    d.set_item("all_lethal", a.all_lethal)?;
    d.set_item("policy_changed", a.policy_changed)?;
    let s = PyDict::new(py);
    s.set_item("expanded", a.stats.expanded)?;
    s.set_item("evaluated", a.stats.evaluated)?;
    s.set_item("eval_calls", a.stats.eval_calls)?;
    s.set_item("leaves", a.stats.leaves)?;
    s.set_item("errors", a.stats.errors)?;
    s.set_item("lethal_nodes", a.stats.lethal_nodes)?;
    s.set_item("lethal_skipped", a.stats.lethal_skipped)?;
    d.set_item("stats", s)?;
    Ok(d)
}

#[pymethods]
impl Teacher {
    #[new]
    #[pyo3(signature = (worlds=6, beam=24, per_root=2, max_depth=40, node_cap=20000, reply=true,
                        reply_beam=6, reply_depth=30, reply_node_cap=4000, reply_firsts=6,
                        reply_per_first=3, reply_cap=14, lethal_budget=3000, threads=1, seed=0))]
    #[allow(clippy::too_many_arguments)]
    fn new(worlds: usize, beam: usize, per_root: usize, max_depth: usize, node_cap: usize, reply: bool,
           reply_beam: usize, reply_depth: usize, reply_node_cap: usize, reply_firsts: usize,
           reply_per_first: usize, reply_cap: usize, lethal_budget: usize, threads: usize, seed: u64) -> PyResult<Self> {
        if !crate::bundle::is_loaded() {
            return Err(PyRuntimeError::new_err("call swb_core.load_bundle(path) first"));
        }
        let cfg = TeacherCfg {
            worlds,
            plan: PlanCfg { beam, per_root, max_depth, node_cap, root_only: None, leaf_top: 0, leaf_by_first: true, step_prior_k: 0 },
            reply,
            reply_plan: PlanCfg { beam: reply_beam, per_root: 1, max_depth: reply_depth, node_cap: reply_node_cap, root_only: None, leaf_top: 0, leaf_by_first: false, step_prior_k: 0 },
            reply_firsts,
            reply_per_first,
            reply_cap,
            lethal_budget,
            threads,
            mulligan_keep_cost: 3,
            burst: None,
            pool: make_pool(threads),
            reuse_lines: true,
            prior_k: 0,
            policy_weight: 0.0,
            reply_weight: 1.0,
        };
        Ok(Teacher { cfg, belief: Arc::new(Belief::Oracle), ev: Arc::new(Heuristic { w: Weights::default() }), seed, calls: 0, memory: TurnMemory::default(), lines: LineCache::default(), reuse: true, server: None, w: Weights::default(), policy_changed: 0, policy_decisions: 0 })
    }

    /// kind: "cheat" | "oracle" | "pool" | "arch" (see module docs for data).
    #[pyo3(signature = (kind, data=None))]
    fn set_belief(&mut self, kind: &str, data: Option<&Bound<'_, PyDict>>) -> PyResult<()> {
        self.belief = Arc::new(match kind {
            "cheat" => Belief::Cheat,
            "oracle" => Belief::Oracle,
            "pool" => {
                let d = data.ok_or_else(|| PyValueError::new_err("pool needs {class_id: [card ids]}"))?;
                let mut m = HashMap::new();
                for (k, v) in d.iter() {
                    let ids: Vec<i64> = v.extract()?;
                    m.insert(k.extract::<i64>()?, ids.into_iter().map(card).collect::<PyResult<Vec<_>>>()?);
                }
                Belief::Pool(m)
            }
            "arch" => {
                let d = data.ok_or_else(|| PyValueError::new_err("arch needs per-class entries"))?;
                let mut m = HashMap::new();
                for (k, v) in d.iter() {
                    let spec = v.downcast::<PyDict>()?;
                    let alpha: f64 = spec.get_item("alpha")?.map_or(Ok(0.05), |x| x.extract())?;
                    let raw: Vec<(Vec<i64>, f64, Vec<i64>, Vec<f64>)> =
                        spec.get_item("entries")?.ok_or_else(|| PyValueError::new_err("missing entries"))?.extract()?;
                    let mut entries = vec![];
                    for (ids, lp, fids, fw) in raw {
                        let mut counts: HashMap<i64, u32> = HashMap::new();
                        for i in &ids {
                            *counts.entry(*i).or_default() += 1;
                        }
                        let mut cards: Vec<(Card, u32)> = counts.iter().map(|(&i, &n)| Ok((card(i)?, n))).collect::<PyResult<_>>()?;
                        cards.sort_by_key(|(c, _)| c.card_id);
                        let filler = fids.iter().zip(fw.iter()).map(|(&i, &w)| Ok((card(i)?, w))).collect::<PyResult<_>>()?;
                        entries.push(ArchEntry { counts, cards, log_prior: lp, filler });
                    }
                    m.insert(k.extract::<i64>()?, ArchPosterior::new(entries, alpha));
                }
                Belief::Arch(m)
            }
            other => return Err(PyValueError::new_err(format!("unknown belief {other}"))),
        });
        Ok(())
    }

    /// `alpha`: weight of the network on completed leaves (1 - alpha goes to
    /// the heuristic); beam levels inside a turn always use the heuristic.
    #[pyo3(signature = (func, obs_buf, val_buf, win_value=1.0, alpha=1.0))]
    fn set_evaluator(&mut self, func: Py<PyAny>, obs_buf: Py<PyArray1<u8>>, val_buf: Py<PyArray1<f32>>, win_value: f32, alpha: f32, py: Python<'_>) -> PyResult<()> {
        let olen = obs_buf.bind(py).len()?;
        let vlen = val_buf.bind(py).len()?;
        let cap = (olen / OBS_SIZE).min(vlen);
        if cap == 0 {
            return Err(PyValueError::new_err(format!("buffers too small (obs {olen}, val {vlen}, OBS_SIZE {OBS_SIZE})")));
        }
        self.server = None;
        self.ev = Arc::new(PyEval { heur: Heuristic { w: self.w.clone() }, alpha: alpha.clamp(0.0, 1.0), func, obs: obs_buf, val: val_buf, cap, win: win_value, lock: Mutex::new(()) });
        Ok(())
    }

    /// Audit for lethal pruning: (lethal found without pruning, bound, enemy hp).
    #[pyo3(signature = (game, budget=20000))]
    fn lethal_check(&self, game: &Game, budget: usize) -> (bool, i64, i64) {
        let env = &game.env;
        let me = env.decision_player();
        let mut st = super::plan::Stats::default();
        let found = super::plan::find_lethal(env, me, budget, None, &mut st).is_some();
        let bound = self.cfg.burst.as_deref().map_or(i64::MAX, |b| super::plan::lethal_bound(env, me, b));
        (found, bound, env.core.p(1 - me).health)
    }

    /// Network through a shared `NetServer`: completed leaves scored
    /// `alpha * net + (1 - alpha) * heuristic`; with `prior_k > 0` the root
    /// expands only the `prior_k` most likely first actions under the policy
    /// head (END_TURN always kept; exact lethal search is unaffected).
    /// `leaf_top` / `reply_leaf_top`: only the heuristic-best leaves per
    /// (world, first action) / per opponent-reply search go to the network
    /// (0 = all leaves).
    #[pyo3(signature = (server, alpha=1.0, prior_k=0, leaf_top=0, reply_leaf_top=0, win_value=1.0, step_prior_k=0, reply_prior_k=0, neural_beam=false, policy_weight=0.0))]
    #[allow(clippy::too_many_arguments)]
    fn set_net(&mut self, server: &NetServer, alpha: f32, prior_k: usize, leaf_top: usize, reply_leaf_top: usize,
               win_value: f32, step_prior_k: usize, reply_prior_k: usize, neural_beam: bool, policy_weight: f32) -> PyResult<()> {
        if !policy_weight.is_finite() || policy_weight < 0.0 {
            return Err(PyValueError::new_err(format!("policy_weight must be finite and >= 0: {policy_weight}")));
        }
        self.server = Some(server.inner.clone());
        self.ev = Arc::new(NetEval::new(server.inner.clone(), alpha, win_value, self.w.clone()).with_neural_beam(neural_beam));
        self.cfg.prior_k = prior_k;
        self.cfg.policy_weight = policy_weight;
        self.cfg.plan.leaf_top = leaf_top;
        self.cfg.reply_plan.leaf_top = reply_leaf_top;
        self.cfg.plan.step_prior_k = step_prior_k;
        self.cfg.reply_plan.step_prior_k = reply_prior_k;
        Ok(())
    }

    /// Weight of the root policy log-probability bonus added to mean `q` (0.0 = off).
    #[getter]
    fn policy_weight(&self) -> f32 {
        self.cfg.policy_weight
    }
    #[setter]
    fn set_policy_weight(&mut self, w: f32) -> PyResult<()> {
        if !w.is_finite() || w < 0.0 {
            return Err(PyValueError::new_err(format!("policy_weight must be finite and >= 0: {w}")));
        }
        self.cfg.policy_weight = w;
        Ok(())
    }

    /// Weight of the opponent-reply value vs the own-turn leaf value (1.0 = original).
    #[getter]
    fn reply_weight(&self) -> f32 {
        self.cfg.reply_weight
    }
    #[setter]
    fn set_reply_weight(&mut self, w: f32) {
        self.cfg.reply_weight = w.clamp(0.0, 1.0);
    }

    #[getter]
    fn prior_k(&self) -> usize {
        self.cfg.prior_k
    }
    #[setter]
    fn set_prior_k(&mut self, k: usize) {
        self.cfg.prior_k = k;
    }

    fn use_heuristic(&mut self) {
        self.server = None;
        self.cfg.prior_k = 0;
        self.cfg.policy_weight = 0.0;
        self.cfg.plan.leaf_top = 0;
        self.cfg.reply_plan.leaf_top = 0;
        self.ev = Arc::new(Heuristic { w: self.w.clone() });
    }

    /// Heuristic tweaks (call before `set_net` / `set_evaluator`; resets the
    /// evaluator to the plain heuristic). `ephemeral`: body multiplier for
    /// units that destroy themselves at a turn end (1.0 = off); `hand_card` /
    /// `hand_power`: per-card hand value `hand_card + hand_power * power`
    /// (`hand_power` 0.0 = flat, the original).
    #[pyo3(signature = (ephemeral=None, hand_card=None, hand_power=None, hand_power_cap=None, evo_point=None, super_evo_point=None))]
    #[allow(clippy::too_many_arguments)]
    fn set_heuristic(&mut self, ephemeral: Option<f32>, hand_card: Option<f32>, hand_power: Option<f32>, hand_power_cap: Option<f32>,
                     evo_point: Option<f32>, super_evo_point: Option<f32>) {
        if let Some(x) = evo_point {
            self.w.evo_point = x;
        }
        if let Some(x) = super_evo_point {
            self.w.super_evo_point = x;
        }
        if let Some(x) = ephemeral {
            self.w.ephemeral = x;
        }
        if let Some(x) = hand_card {
            self.w.hand_card = x;
        }
        if let Some(x) = hand_power {
            self.w.hand_power = x;
        }
        if let Some(x) = hand_power_cap {
            self.w.hand_power_cap = x;
        }
        self.use_heuristic();
    }

    fn act(&mut self, game: &mut Game, py: Python<'_>) -> PyResult<u16> {
        if self.reuse {
            self.memory.visit(&game.env);
            if let Some(a) = self.lines.take(&mut game.env) {
                return Ok(a);
            }
        }
        let a = self.run(game, py);
        if !a.trivial {
            self.policy_decisions += 1;
            if a.policy_changed {
                self.policy_changed += 1;
            }
        }
        if self.reuse {
            // Only a line proven lethal in every world is replayed.
            let line: &[u16] = if a.all_lethal { &a.line } else { &[] };
            self.lines.store(&game.env, line, a.action);
        }
        Ok(a.action)
    }

    fn analyze<'py>(&mut self, game: &mut Game, py: Python<'py>) -> PyResult<Bound<'py, PyDict>> {
        let a = self.run(game, py);
        analysis_dict(py, &a)
    }

    #[getter]
    fn threads(&self) -> usize {
        self.cfg.threads
    }
    #[setter]
    fn set_threads(&mut self, n: usize) {
        self.cfg.threads = n;
        self.cfg.pool = make_pool(n);
    }

    /// Card ids whose rules could add face damage; enables lethal pruning.
    fn set_burst_cards(&mut self, ids: Vec<i64>) {
        self.cfg.burst = Some(Arc::new(ids.into_iter().collect()));
    }

    /// Replay the chosen line while the game stays deterministic (default on).
    #[setter]
    fn set_reuse_lines(&mut self, on: bool) {
        self.reuse = on;
        self.cfg.reuse_lines = on;
    }
    #[getter]
    fn reused(&self) -> u64 {
        self.lines.reused
    }
    #[getter]
    fn policy_changed(&self) -> u64 {
        self.policy_changed
    }
    #[getter]
    fn policy_decisions(&self) -> u64 {
        self.policy_decisions
    }
}

impl Teacher {
    fn run(&mut self, game: &mut Game, py: Python<'_>) -> Analysis {
        self.calls += 1;
        let seed = self.seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ self.calls;
        let cfg = &self.cfg;
        let belief = self.belief.clone();
        let ev = self.ev.clone();
        let env: &mut Env = &mut game.env;
        let visited = self.memory.visit(env);
        py.allow_threads(|| analyze_with(env, cfg, &belief, ev.as_ref(), seed, &visited))
    }
    fn side(&self) -> Side {
        Side { cfg: TeacherCfg { threads: 1, pool: None, ..self.cfg.clone() }, belief: self.belief.clone(), ev: self.ev.clone() }
    }
}

/// The one `NetServer` the teachers share (all network teachers in a call
/// must use the same server, so a single thread can serve them).
fn shared_server(servers: &[Option<Arc<Server>>]) -> PyResult<Option<Arc<Server>>> {
    let mut found: Option<Arc<Server>> = None;
    for s in servers.iter().flatten() {
        match &found {
            Some(f) if !Arc::ptr_eq(f, s) => return Err(PyValueError::new_err("network teachers must share one NetServer")),
            Some(_) => {}
            None => found = Some(s.clone()),
        }
    }
    Ok(found)
}

/// New game with an explicit first player (`ShadowverseEnv(starting_player=...)`).
#[pyfunction]
fn new_game(deck_a: Vec<i64>, class_a: i64, deck_b: Vec<i64>, class_b: i64, seed: u64, first: i64) -> PyResult<Game> {
    let spec = GameSpec { deck_a, class_a, deck_b, class_b, seed, first };
    Ok(Game { env: new_env(&spec).map_err(PyValueError::new_err)? })
}

/// Probe position from a JSON spec (see `search::scenario`).
#[pyfunction]
fn scenario(spec_json: &str) -> PyResult<Game> {
    let spec: ScenarioSpec = serde_json::from_str(spec_json).map_err(|e| PyValueError::new_err(e.to_string()))?;
    Ok(Game { env: build(&spec).map_err(PyValueError::new_err)? })
}

/// Live position from a JSON `LiveSpec` (see `search::live`).
#[pyfunction]
fn live_position(spec_json: &str) -> PyResult<Game> {
    let spec: super::live::LiveSpec = serde_json::from_str(spec_json).map_err(|e| PyValueError::new_err(e.to_string()))?;
    Ok(Game { env: super::live::build(&spec).map_err(PyValueError::new_err)? })
}

/// What `viewer` sees of `game`, as `LiveSpec` JSON (simulation checks).
#[pyfunction]
#[pyo3(signature = (game, viewer, seed=0))]
fn live_view(game: &Game, viewer: i64, seed: u64) -> String {
    serde_json::to_string(&super::live::view(&game.env, viewer, seed)).unwrap()
}

/// JSON description of `action` for the acting player of `game`.
#[pyfunction]
fn describe_action(game: &mut Game, action: usize) -> String {
    super::live::describe(&mut game.env, action).to_string()
}

/// Paired games between two teachers, seat 0 = `a`. Each spec is
/// (deck_a, class_a, deck_b, class_b, seed, first). Runs on `threads` OS
/// threads, one game per thread, GIL released.
#[pyfunction]
fn play_match<'py>(py: Python<'py>, specs: Vec<(Vec<i64>, i64, Vec<i64>, i64, u64, i64)>, a: &Teacher, b: &Teacher, threads: usize) -> PyResult<Vec<Bound<'py, PyDict>>> {
    let specs: Vec<GameSpec> = specs
        .into_iter()
        .map(|(deck_a, class_a, deck_b, class_b, seed, first)| GameSpec { deck_a, class_a, deck_b, class_b, seed, first })
        .collect();
    let (sa, sb) = (a.side(), b.side());
    let server = shared_server(&[a.server.clone(), b.server.clone()])?;
    let results = match server {
        Some(s) => s.serve(py, || play_many(&specs, [&sa, &sb], threads)),
        None => py.allow_threads(|| play_many(&specs, [&sa, &sb], threads)),
    };
    results
        .iter()
        .map(|r| {
            let d = PyDict::new(py);
            d.set_item("winner", r.winner)?;
            d.set_item("truncated", r.truncated)?;
            d.set_item("turns", r.turns)?;
            d.set_item("decisions", r.decisions.to_vec())?;
            d.set_item("think_us", r.think_us.to_vec())?;
            d.set_item("lethal_worlds", r.lethal_worlds.to_vec())?;
            d.set_item("reused", r.reused.to_vec())?;
            d.set_item("policy_changed", r.policy_changed.to_vec())?;
            d.set_item("policy_decisions", r.policy_decisions.to_vec())?;
            d.set_item("error", r.error.clone())?;
            Ok(d)
        })
        .collect()
}

/// Readable position summary (for probes and debugging, not for training).
#[pyfunction]
fn summary<'py>(py: Python<'py>, game: &Game) -> PyResult<Bound<'py, PyDict>> {
    use crate::state::BoardCard;
    let e = &game.env.core;
    let st = &e.state;
    let d = PyDict::new(py);
    d.set_item("turn", st.turn)?;
    d.set_item("active", st.active_player)?;
    d.set_item("decision_player", game.env.decision_player())?;
    d.set_item("winner", st.winner)?;
    d.set_item("terminated", e.terminated())?;
    let mut players = vec![];
    for p in &st.players {
        let pd = PyDict::new(py);
        pd.set_item("hp", p.health)?;
        pd.set_item("pp", p.mana)?;
        pd.set_item("max_pp", p.max_mana)?;
        pd.set_item("evo", p.evolution_points)?;
        pd.set_item("super_evo", p.super_evolution_points)?;
        pd.set_item("deck", p.deck.len())?;
        pd.set_item("hand", p.hand.iter().map(|c| c.definition.card_id).collect::<Vec<_>>())?;
        let mut board = vec![];
        for b in &p.board {
            let bd = PyDict::new(py);
            match b {
                BoardCard::Unit(u) => {
                    bd.set_item("kind", "unit")?;
                    bd.set_item("card", u.definition.card_id)?;
                    bd.set_item("atk", u.attack)?;
                    bd.set_item("hp", u.health)?;
                    bd.set_item("kw", u.effective_keywords())?;
                    bd.set_item("evolved", u.evolved)?;
                    bd.set_item("super_evolved", u.super_evolved)?;
                    bd.set_item("barrier", u.barrier_charges)?;
                }
                BoardCard::Amulet(a) => {
                    bd.set_item("kind", "amulet")?;
                    bd.set_item("card", a.definition.card_id)?;
                }
            }
            board.push(bd);
        }
        pd.set_item("board", board)?;
        players.push(pd);
    }
    d.set_item("players", players)?;
    Ok(d)
}

/// Teacher trajectories (see `search::datagen`). Each seat of each game uses
/// one of `teachers`, chosen uniformly per game. Returns flat numpy arrays.
#[pyfunction]
fn generate<'py>(py: Python<'py>, specs: Vec<(Vec<i64>, i64, Vec<i64>, i64, u64, i64)>, teachers: Vec<PyRef<'py, Teacher>>,
                 threads: usize, seed: u64) -> PyResult<Bound<'py, PyDict>> {
    let specs: Vec<GameSpec> = specs
        .into_iter()
        .map(|(deck_a, class_a, deck_b, class_b, seed, first)| GameSpec { deck_a, class_a, deck_b, class_b, seed, first })
        .collect();
    let sides: Vec<Side> = teachers.iter().map(|t| t.side()).collect();
    let refs: Vec<&Side> = sides.iter().collect();
    let server = shared_server(&teachers.iter().map(|t| t.server.clone()).collect::<Vec<_>>())?;
    let b = match server {
        Some(s) => s.serve(py, || super::datagen::generate(&specs, &refs, threads, seed)),
        None => py.allow_threads(|| super::datagen::generate(&specs, &refs, threads, seed)),
    };
    let d = PyDict::new(py);
    let n = b.len();
    d.set_item("n", n)?;
    d.set_item("obs", PyArray1::from_vec(py, b.obs))?;
    d.set_item("mask", PyArray1::from_vec(py, b.mask))?;
    d.set_item("q", PyArray1::from_vec(py, b.q))?;
    d.set_item("action", PyArray1::from_vec(py, b.action))?;
    d.set_item("outcome", PyArray1::from_vec(py, b.outcome))?;
    d.set_item("value", PyArray1::from_vec(py, b.value))?;
    d.set_item("turn", PyArray1::from_vec(py, b.turn))?;
    d.set_item("seat", PyArray1::from_vec(py, b.seat))?;
    d.set_item("game", PyArray1::from_vec(py, b.game))?;
    d.set_item("teacher", PyArray1::from_vec(py, b.teacher))?;
    let res: Vec<(i8, bool, i64, Option<String>)> = b.results;
    d.set_item("results", res)?;
    Ok(d)
}

pub fn register(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_function(wrap_pyfunction!(generate, m)?)?;
    m.add_class::<Teacher>()?;
    m.add_class::<NetServer>()?;
    m.add_function(wrap_pyfunction!(new_game, m)?)?;
    m.add_function(wrap_pyfunction!(scenario, m)?)?;
    m.add_function(wrap_pyfunction!(live_position, m)?)?;
    m.add_function(wrap_pyfunction!(live_view, m)?)?;
    m.add_function(wrap_pyfunction!(describe_action, m)?)?;
    m.add_function(wrap_pyfunction!(play_match, m)?)?;
    m.add_function(wrap_pyfunction!(summary, m)?)?;
    Ok(())
}
