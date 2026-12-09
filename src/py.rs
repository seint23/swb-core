use pyo3::exceptions::{PyNotImplementedError, PyRuntimeError, PyValueError};
use pyo3::prelude::*;
use pyo3::types::PyBytes;
use numpy::{PyArray1, PyArrayMethods, PyReadonlyArray1, PyReadwriteArray1};

use crate::batch::{Bufs, Pool, Slot};

use crate::obs::{self, OBS_SIZE, OBS_V3_SIZE, ORACLE_OBS_SIZE};

use crate::bundle;
use crate::engine::EngineError;
use crate::env::{self, Env, ACTION_SIZE};
use crate::fingerprint::Fp;

fn to_py(e: EngineError) -> PyErr {
    match e {
        EngineError::Illegal(s) => PyValueError::new_err(format!("IllegalCommand: {s}")),
        EngineError::Unsupported(s) => PyNotImplementedError::new_err(format!("Unsupported: {s}")),
        EngineError::Loop(s) => PyRuntimeError::new_err(format!("ResolutionLoopError: {s}")),
        EngineError::Internal(s) => PyRuntimeError::new_err(format!("Internal: {s}")),
    }
}

#[pyfunction]
fn version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

/// Observation layout version (see `src/obs.rs`).
#[pyfunction]
fn obs_version() -> u8 {
    obs::OBS_VERSION
}

#[pyfunction]
fn load_bundle(path: &str) -> PyResult<(usize, usize, String)> {
    env::install_quiet_panic_hook();
    let b = bundle::load_bundle(path).map_err(PyValueError::new_err)?;
    Ok((b.cards.len(), b.rules.len(), b.rules_sha256.clone()))
}

#[pyfunction]
fn action_size() -> usize {
    ACTION_SIZE
}

#[pyclass(module = "swb_core")]
#[derive(Clone)]
pub struct Game {
    pub(crate) env: Env,
}

#[pymethods]
impl Game {
    #[new]
    fn new(deck_a: Vec<i64>, class_a: i64, deck_b: Vec<i64>, class_b: i64, seed: u64) -> PyResult<Self> {
        if !bundle::is_loaded() {
            return Err(PyRuntimeError::new_err("call swb_core.load_bundle(path) first"));
        }
        let a = env::deck_from_ids(&deck_a).map_err(PyValueError::new_err)?;
        let b = env::deck_from_ids(&deck_b).map_err(PyValueError::new_err)?;
        Ok(Game { env: Env::new(a, class_a, b, class_b, seed) })
    }

    fn reset(&mut self, seed: u64) -> PyResult<()> {
        self.env.reset(seed).map_err(to_py)
    }

    /// Returns (reward, terminated, truncated).
    fn step(&mut self, action: usize) -> PyResult<(f32, bool, bool)> {
        let r = self.env.step(action).map_err(to_py)?;
        Ok((r.reward, r.terminated, r.truncated))
    }

    fn mask<'py>(&mut self, py: Python<'py>) -> PyResult<Bound<'py, PyBytes>> {
        let m = self.env.action_mask().map_err(to_py)?;
        let bytes: Vec<u8> = m.iter().map(|&b| b as u8).collect();
        Ok(PyBytes::new(py, &bytes))
    }

    fn legal_actions(&mut self) -> PyResult<Vec<usize>> {
        let m = self.env.action_mask().map_err(to_py)?;
        Ok((0..ACTION_SIZE).filter(|&i| m[i]).collect())
    }

    fn fingerprint(&self) -> String {
        Fp { e: &self.env.core }.fingerprint().to_string()
    }

    fn clone_game(&self) -> Game {
        self.clone()
    }

    #[getter]
    fn turn(&self) -> i64 {
        self.env.core.turn()
    }
    #[getter]
    fn terminated(&self) -> bool {
        self.env.core.terminated()
    }
    #[getter]
    fn truncated(&self) -> bool {
        self.env.truncated
    }
    #[getter]
    fn winner(&self) -> Option<i64> {
        self.env.core.state.winner
    }
    #[getter]
    fn decision_player(&self) -> i64 {
        self.env.decision_player()
    }
    #[getter]
    fn agent_steps(&self) -> i64 {
        self.env.agent_steps
    }
    #[getter]
    fn ensure_fixes(&self) -> u64 {
        self.env.core.ensure_fixes
    }

    /// Enable or disable structured event recording on this Game (off by default).
    fn set_record_events(&mut self, enabled: bool) {
        self.env.core.record_events = enabled;
        if !enabled {
            self.env.core.recorded_events.clear();
        }
    }

    /// Drain recorded events since the last drain as a JSON array string.
    fn drain_events(&mut self) -> String {
        let drained = std::mem::take(&mut self.env.core.recorded_events);
        serde_json::to_string(&drained).unwrap_or_else(|_| "[]".to_string())
    }

    /// uint8 observation from `perspective` (default: decision player).
    #[pyo3(signature = (perspective=None))]
    fn observation<'py>(&self, py: Python<'py>, perspective: Option<i64>) -> Bound<'py, PyBytes> {
        let mut buf = vec![0u8; OBS_SIZE];
        obs::encode(&self.env.core, perspective.unwrap_or(self.env.decision_player()), &mut buf);
        PyBytes::new(py, &buf)
    }

    /// uint8 obs_v3 (1024 B) from `perspective` (default: decision player).
    #[pyo3(signature = (perspective=None))]
    fn observation_v3<'py>(&self, py: Python<'py>, perspective: Option<i64>) -> Bound<'py, PyBytes> {
        let mut buf = vec![0u8; OBS_V3_SIZE];
        obs::encode_v3(&self.env.core, perspective.unwrap_or(self.env.decision_player()), &mut buf);
        PyBytes::new(py, &buf)
    }

    /// uint8 privileged training-only oracle observation (256 B).
    #[pyo3(signature = (perspective=None))]
    fn observation_oracle<'py>(&self, py: Python<'py>, perspective: Option<i64>) -> Bound<'py, PyBytes> {
        let mut buf = vec![0u8; ORACLE_OBS_SIZE];
        obs::encode_oracle(&self.env.core, perspective.unwrap_or(self.env.decision_player()), &mut buf);
        PyBytes::new(py, &buf)
    }
}

/// N independent games on a persistent worker pool (GIL released while
/// stepping). Finished games auto-reset with `seed += N`.
#[pyclass(module = "swb_core")]
pub struct BatchEnv {
    pool: Pool,
}

fn check_len<T>(name: &str, got: usize, want: usize) -> PyResult<()> {
    let _ = std::marker::PhantomData::<T>;
    if got != want {
        return Err(PyValueError::new_err(format!("{name} has length {got}, expected {want}")));
    }
    Ok(())
}

#[pymethods]
impl BatchEnv {
    #[new]
    #[pyo3(signature = (pairs, seeds, threads=8))]
    fn new(pairs: Vec<(Vec<i64>, i64, Vec<i64>, i64)>, seeds: Vec<u64>, threads: usize) -> PyResult<Self> {
        if !bundle::is_loaded() {
            return Err(PyRuntimeError::new_err("call swb_core.load_bundle(path) first"));
        }
        if pairs.len() != seeds.len() {
            return Err(PyValueError::new_err("pairs and seeds must have equal length"));
        }
        let mut slots = Vec::with_capacity(pairs.len());
        for ((a, ca, b, cb), seed) in pairs.into_iter().zip(seeds) {
            let da = env::deck_from_ids(&a).map_err(PyValueError::new_err)?;
            let db = env::deck_from_ids(&b).map_err(PyValueError::new_err)?;
            slots.push(Slot::new(Env::new(da, ca, db, cb, seed), seed));
        }
        Ok(BatchEnv { pool: Pool::new(slots, threads) })
    }

    fn __len__(&self) -> usize {
        self.pool.n
    }

    #[getter]
    fn threads(&self) -> usize {
        self.pool.threads()
    }

    #[getter]
    fn obs_size(&self) -> usize {
        OBS_SIZE
    }

    #[getter]
    fn obs_v3_size(&self) -> usize {
        OBS_V3_SIZE
    }

    #[getter]
    fn oracle_obs_size(&self) -> usize {
        ORACLE_OBS_SIZE
    }

    /// Reset every game into caller buffers (obs uint8 [N*OBS], mask uint8 [N*112]).
    fn reset_into(&self, py: Python<'_>, mut obs: PyReadwriteArray1<'_, u8>, mut mask: PyReadwriteArray1<'_, u8>) -> PyResult<()> {
        let n = self.pool.n;
        let o = obs.as_slice_mut()?;
        let m = mask.as_slice_mut()?;
        check_len::<u8>("obs", o.len(), n * OBS_SIZE)?;
        check_len::<u8>("mask", m.len(), n * ACTION_SIZE)?;
        let b = Bufs {
            obs: o.as_mut_ptr() as usize,
            oracle: 0,
            mask: m.as_mut_ptr() as usize,
            rew: 0,
            done: 0,
            dp: 0,
            acts: 0,
            obs_stride: OBS_SIZE,
            start: 0,
            end: n,
            anti_loop: false,
        };
        py.allow_threads(|| unsafe { self.pool.reset(b) });
        Ok(())
    }

    /// Reset slice `[start..end)` into caller buffers with obs_v3 (1024 B),
    /// oracle_obs (256 B), mask (112 B), and decision_player (1 B).
    #[allow(clippy::too_many_arguments)]
    #[pyo3(signature = (obs_v3, oracle, mask, decision_player, start=0, end=None, anti_loop=true))]
    fn reset_rl_into(
        &self,
        py: Python<'_>,
        mut obs_v3: PyReadwriteArray1<'_, u8>,
        mut oracle: PyReadwriteArray1<'_, u8>,
        mut mask: PyReadwriteArray1<'_, u8>,
        mut decision_player: PyReadwriteArray1<'_, u8>,
        start: usize,
        end: Option<usize>,
        anti_loop: bool,
    ) -> PyResult<()> {
        let end = end.unwrap_or(self.pool.n);
        if start > end || end > self.pool.n {
            return Err(PyValueError::new_err("invalid slice [start..end)"));
        }
        let n = end - start;
        let o = obs_v3.as_slice_mut()?;
        let or = oracle.as_slice_mut()?;
        let m = mask.as_slice_mut()?;
        let p = decision_player.as_slice_mut()?;
        check_len::<u8>("obs_v3", o.len(), n * OBS_V3_SIZE)?;
        check_len::<u8>("oracle", or.len(), n * ORACLE_OBS_SIZE)?;
        check_len::<u8>("mask", m.len(), n * ACTION_SIZE)?;
        check_len::<u8>("decision_player", p.len(), n)?;
        let b = Bufs {
            obs: o.as_mut_ptr() as usize,
            oracle: or.as_mut_ptr() as usize,
            mask: m.as_mut_ptr() as usize,
            rew: 0,
            done: 0,
            dp: p.as_mut_ptr() as usize,
            acts: 0,
            obs_stride: OBS_V3_SIZE,
            start,
            end,
            anti_loop,
        };
        py.allow_threads(|| unsafe { self.pool.reset(b) });
        Ok(())
    }

    /// Allocating convenience wrapper: returns (obs, mask).
    fn reset<'py>(&self, py: Python<'py>) -> PyResult<(Bound<'py, PyArray1<u8>>, Bound<'py, PyArray1<u8>>)> {
        let n = self.pool.n;
        let obs = PyArray1::<u8>::zeros(py, n * OBS_SIZE, false);
        let mask = PyArray1::<u8>::zeros(py, n * ACTION_SIZE, false);
        self.reset_into(py, obs.readwrite(), mask.readwrite())?;
        Ok((obs, mask))
    }

    /// Zero-allocation step: reads `actions` (int64 [N]) and writes obs
    /// (uint8 [N*OBS]), mask (uint8 [N*112]), reward (f32 [N]), done (u8 [N])
    /// and decision player (u8 [N]) in place.
    #[allow(clippy::too_many_arguments)]
    fn step_into(
        &self,
        py: Python<'_>,
        actions: PyReadonlyArray1<'_, i64>,
        mut obs: PyReadwriteArray1<'_, u8>,
        mut mask: PyReadwriteArray1<'_, u8>,
        mut reward: PyReadwriteArray1<'_, f32>,
        mut done: PyReadwriteArray1<'_, u8>,
        mut decision_player: PyReadwriteArray1<'_, u8>,
    ) -> PyResult<()> {
        let n = self.pool.n;
        let a = actions.as_slice()?;
        let o = obs.as_slice_mut()?;
        let m = mask.as_slice_mut()?;
        let r = reward.as_slice_mut()?;
        let d = done.as_slice_mut()?;
        let p = decision_player.as_slice_mut()?;
        check_len::<i64>("actions", a.len(), n)?;
        check_len::<u8>("obs", o.len(), n * OBS_SIZE)?;
        check_len::<u8>("mask", m.len(), n * ACTION_SIZE)?;
        check_len::<f32>("reward", r.len(), n)?;
        check_len::<u8>("done", d.len(), n)?;
        check_len::<u8>("decision_player", p.len(), n)?;
        let b = Bufs {
            obs: o.as_mut_ptr() as usize,
            oracle: 0,
            mask: m.as_mut_ptr() as usize,
            rew: r.as_mut_ptr() as usize,
            done: d.as_mut_ptr() as usize,
            dp: p.as_mut_ptr() as usize,
            acts: a.as_ptr() as usize,
            obs_stride: OBS_SIZE,
            start: 0,
            end: n,
            anti_loop: false,
        };
        py.allow_threads(|| unsafe { self.pool.step(b) });
        Ok(())
    }

    /// High-throughput RL step over slice `[start..end)`: writes obs_v3 (1024 B),
    /// oracle_obs (256 B), anti-loop mask (112 B), reward, done, and decision_player.
    #[allow(clippy::too_many_arguments)]
    #[pyo3(signature = (actions, obs_v3, oracle, mask, reward, done, decision_player, start=0, end=None, anti_loop=true))]
    fn step_rl_into(
        &self,
        py: Python<'_>,
        actions: PyReadonlyArray1<'_, i64>,
        mut obs_v3: PyReadwriteArray1<'_, u8>,
        mut oracle: PyReadwriteArray1<'_, u8>,
        mut mask: PyReadwriteArray1<'_, u8>,
        mut reward: PyReadwriteArray1<'_, f32>,
        mut done: PyReadwriteArray1<'_, u8>,
        mut decision_player: PyReadwriteArray1<'_, u8>,
        start: usize,
        end: Option<usize>,
        anti_loop: bool,
    ) -> PyResult<()> {
        let end = end.unwrap_or(self.pool.n);
        if start > end || end > self.pool.n {
            return Err(PyValueError::new_err("invalid slice [start..end)"));
        }
        let n = end - start;
        let a = actions.as_slice()?;
        let o = obs_v3.as_slice_mut()?;
        let or = oracle.as_slice_mut()?;
        let m = mask.as_slice_mut()?;
        let r = reward.as_slice_mut()?;
        let d = done.as_slice_mut()?;
        let p = decision_player.as_slice_mut()?;
        check_len::<i64>("actions", a.len(), n)?;
        check_len::<u8>("obs_v3", o.len(), n * OBS_V3_SIZE)?;
        check_len::<u8>("oracle", or.len(), n * ORACLE_OBS_SIZE)?;
        check_len::<u8>("mask", m.len(), n * ACTION_SIZE)?;
        check_len::<f32>("reward", r.len(), n)?;
        check_len::<u8>("done", d.len(), n)?;
        check_len::<u8>("decision_player", p.len(), n)?;
        let b = Bufs {
            obs: o.as_mut_ptr() as usize,
            oracle: or.as_mut_ptr() as usize,
            mask: m.as_mut_ptr() as usize,
            rew: r.as_mut_ptr() as usize,
            done: d.as_mut_ptr() as usize,
            dp: p.as_mut_ptr() as usize,
            acts: a.as_ptr() as usize,
            obs_stride: OBS_V3_SIZE,
            start,
            end,
            anti_loop,
        };
        py.allow_threads(|| unsafe { self.pool.step(b) });
        Ok(())
    }

    /// Hot-swap decks and seeds for selected slots without recreating the worker pool.
    #[allow(clippy::type_complexity)]
    fn reconfigure_slots(&self, indices: Vec<usize>, pairs: Vec<(Vec<i64>, i64, Vec<i64>, i64)>, seeds: Vec<u64>) -> PyResult<()> {
        if indices.len() != pairs.len() || indices.len() != seeds.len() {
            return Err(PyValueError::new_err("indices, pairs, and seeds must have equal length"));
        }
        for ((idx, (a, ca, b, cb)), seed) in indices.into_iter().zip(pairs).zip(seeds) {
            let da = env::deck_from_ids(&a).map_err(PyValueError::new_err)?;
            let db = env::deck_from_ids(&b).map_err(PyValueError::new_err)?;
            if !self.pool.reconfigure_slot(idx, da, ca, db, cb, seed) {
                return Err(PyValueError::new_err(format!("slot index {idx} out of range")));
            }
        }
        Ok(())
    }

    /// Allocating convenience wrapper over `step_into`.
    #[allow(clippy::type_complexity)]
    fn step<'py>(
        &self,
        py: Python<'py>,
        actions: PyReadonlyArray1<'py, i64>,
    ) -> PyResult<(
        Bound<'py, PyArray1<u8>>,
        Bound<'py, PyArray1<u8>>,
        Bound<'py, PyArray1<f32>>,
        Bound<'py, PyArray1<u8>>,
        Bound<'py, PyArray1<u8>>,
    )> {
        let n = self.pool.n;
        let obs = PyArray1::<u8>::zeros(py, n * OBS_SIZE, false);
        let mask = PyArray1::<u8>::zeros(py, n * ACTION_SIZE, false);
        let rew = PyArray1::<f32>::zeros(py, n, false);
        let done = PyArray1::<u8>::zeros(py, n, false);
        let dp = PyArray1::<u8>::zeros(py, n, false);
        self.step_into(py, actions, obs.readwrite(), mask.readwrite(), rew.readwrite(), done.readwrite(), dp.readwrite())?;
        Ok((obs, mask, rew, done, dp))
    }

    /// Per-game error code of the last call (0 ok, 1 illegal, 2 unsupported, 3 other).
    fn errors(&self) -> Vec<u8> {
        let mut v = Vec::with_capacity(self.pool.n);
        self.pool.each_slot(|s| v.push(s.error));
        v
    }

    fn episodes(&self) -> Vec<u64> {
        let mut v = Vec::with_capacity(self.pool.n);
        self.pool.each_slot(|s| v.push(s.episodes));
        v
    }

    /// Copy of game `i` (memcpy-level clone) for search or inspection.
    fn game(&self, i: usize) -> PyResult<Game> {
        self.pool.with_slot(i, |s| Game { env: s.env.clone() }).ok_or_else(|| PyValueError::new_err("index out of range"))
    }
}

#[pymodule]
fn swb_core(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_function(wrap_pyfunction!(version, m)?)?;
    m.add_function(wrap_pyfunction!(obs_version, m)?)?;
    m.add_function(wrap_pyfunction!(load_bundle, m)?)?;
    m.add_function(wrap_pyfunction!(action_size, m)?)?;
    m.add_class::<Game>()?;
    m.add_class::<BatchEnv>()?;
    m.add("OBS_SIZE", OBS_SIZE)?;
    m.add("OBS_V3_SIZE", OBS_V3_SIZE)?;
    m.add("ORACLE_OBS_SIZE", ORACLE_OBS_SIZE)?;
    m.add("OBS_VERSION", obs::OBS_VERSION)?;
    m.add("OBS_V3_VERSION", obs::OBS_V3_VERSION)?;
    m.add("ACTION_SIZE", ACTION_SIZE)?;
    crate::search::py::register(m)?;
    Ok(())
}
