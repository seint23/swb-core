//! Rust-only paired matches between two teacher configurations.

use std::sync::Arc;
use std::time::Instant;

use crate::env::{deck_from_ids, Env};

use super::determinize::Belief;
use super::eval::Evaluator;
use super::hash::public_key;
use super::teacher::{analyze_with, LineCache, TeacherCfg};

pub struct Side {
    pub cfg: TeacherCfg,
    pub belief: Arc<Belief>,
    pub ev: Arc<dyn Evaluator + Send + Sync>,
}

#[derive(Clone, Debug)]
pub struct GameSpec {
    pub deck_a: Vec<i64>,
    pub class_a: i64,
    pub deck_b: Vec<i64>,
    pub class_b: i64,
    pub seed: u64,
    pub first: i64,
}

#[derive(Clone, Debug, Default)]
pub struct GameResult {
    pub winner: Option<i64>,
    pub truncated: bool,
    pub turns: i64,
    pub decisions: [u64; 2],
    pub think_us: [u64; 2],
    pub lethal_worlds: [u64; 2],
    pub reused: [u64; 2],
    pub policy_changed: [u64; 2],
    pub policy_decisions: [u64; 2],
    pub error: Option<String>,
}

/// Public positions a player has passed through during the current turn.
#[derive(Default, Clone)]
pub struct TurnMemory {
    turn: (i64, i64),
    keys: std::collections::HashSet<u64>,
}

impl TurnMemory {
    /// Records the current position; returns the earlier ones of this turn.
    pub fn visit(&mut self, env: &Env) -> std::collections::HashSet<u64> {
        let me = env.decision_player();
        let turn = (env.core.turn(), env.core.state.active_player);
        if turn != self.turn {
            self.turn = turn;
            self.keys.clear();
        }
        let earlier = self.keys.clone();
        self.keys.insert(public_key(env, me));
        earlier
    }
}

pub fn new_env(spec: &GameSpec) -> Result<Env, String> {
    let a = deck_from_ids(&spec.deck_a)?;
    let b = deck_from_ids(&spec.deck_b)?;
    let mut env = Env::new(a, spec.class_a, b, spec.class_b, spec.seed);
    env.core.cfg.starting_player = Some(spec.first);
    env.reset(spec.seed).map_err(|e| format!("{e:?}"))?;
    Ok(env)
}

pub fn play(spec: &GameSpec, sides: [&Side; 2]) -> GameResult {
    let mut r = GameResult::default();
    let mut env = match new_env(spec) {
        Ok(e) => e,
        Err(e) => {
            r.error = Some(e);
            return r;
        }
    };
    let mut k: u64 = spec.seed.wrapping_mul(0x2545_F491_4F6C_DD1D);
    let mut memory = [TurnMemory::default(), TurnMemory::default()];
    let mut lines = [LineCache::default(), LineCache::default()];
    while !(env.core.terminated() || env.truncated) {
        let seat = env.decision_player() as usize;
        let side = sides[seat];
        let visited = memory[seat].visit(&env);
        k = k.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let t = Instant::now();
        let cached = if side.cfg.reuse_lines { lines[seat].take(&mut env) } else { None };
        let action = match cached {
            Some(a) => {
                r.reused[seat] += 1;
                a
            }
            None => {
                let an = analyze_with(&mut env, &side.cfg, &side.belief, side.ev.as_ref(), k ^ seat as u64, &visited);
                r.lethal_worlds[seat] += an.lethal_worlds as u64;
                if !an.trivial {
                    r.policy_decisions[seat] += 1;
                    if an.policy_changed {
                        r.policy_changed[seat] += 1;
                    }
                }
                if an.all_lethal {
                    lines[seat].store(&env, &an.line, an.action);
                } else {
                    lines[seat].store(&env, &[], an.action);
                }
                an.action
            }
        };
        r.think_us[seat] += t.elapsed().as_micros() as u64;
        r.decisions[seat] += 1;
        if let Err(e) = env.step(action as usize) {
            r.error = Some(format!("seat {seat} action {action}: {e:?}"));
            break;
        }
    }
    r.winner = env.core.state.winner;
    r.truncated = env.truncated;
    r.turns = env.core.turn();
    r
}

pub fn play_many(specs: &[GameSpec], sides: [&Side; 2], threads: usize) -> Vec<GameResult> {
    let threads = threads.max(1).min(specs.len().max(1));
    let next = std::sync::atomic::AtomicUsize::new(0);
    let mut out: Vec<Option<GameResult>> = vec![None; specs.len()];
    let slots: Vec<std::sync::Mutex<&mut Option<GameResult>>> = out.iter_mut().map(std::sync::Mutex::new).collect();
    std::thread::scope(|sc| {
        for _ in 0..threads {
            sc.spawn(|| loop {
                let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                if i >= specs.len() {
                    break;
                }
                let res = crate::env::guard(|| play(&specs[i], sides)).unwrap_or_else(|e| GameResult {
                    error: Some(format!("panic: {e:?}")),
                    ..Default::default()
                });
                **slots[i].lock().unwrap() = Some(res);
            });
        }
    });
    drop(slots);
    out.into_iter().map(|r| r.unwrap_or_default()).collect()
}
