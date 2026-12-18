//! PIMC teacher over determinized worlds, built on turn-macro planning.
//!
//! Per decision, for each of `worlds` determinizations (in parallel):
//! 1. exact lethal search (`find_lethal`);
//! 2. beam plan of the rest of the decider's turn -> leaves per first action;
//! 3. opponent reply: for the best leaf of each promising first action, the
//!    opponent plans their whole next turn in the same world (with their
//!    sampled hand and deck) and the result is scored for the decider.
//! The first action with the best mean value across worlds is played; the
//! teacher re-plans at every decision, so information revealed mid-turn is
//! used immediately.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use rayon::prelude::*;
use std::time::Instant;

use crate::env::*;
use crate::state::Phase;

use super::determinize::{determinize, Belief};
use super::eval::{terminal_value, Evaluator};
use super::plan::{find_lethal, legal, plan_many, PlanCfg, Stats};
use super::rng::Rng;

#[derive(Clone, Debug)]
pub struct TeacherCfg {
    pub worlds: usize,
    pub plan: PlanCfg,
    pub reply: bool,
    pub reply_plan: PlanCfg,
    /// First actions (ranked by own-turn value) that get an opponent reply.
    pub reply_firsts: usize,
    /// Leaves per first action that get a reply (best own-turn values first).
    pub reply_per_first: usize,
    /// Upper bound on opponent-reply searches per world.
    pub reply_cap: usize,
    pub lethal_budget: usize,
    pub threads: usize,
    pub mulligan_keep_cost: i64,
    /// Cards whose rules could add face damage (lethal-search pruning);
    /// `None` disables pruning.
    pub burst: Option<Arc<HashSet<i64>>>,
    /// Resident worker pool (`threads` > 1); `None` runs on the caller.
    pub pool: Option<Arc<rayon::ThreadPool>>,
    /// Replay the chosen line while the game stays deterministic.
    pub reuse_lines: bool,
    /// Root policy prior: expand only the `prior_k` most likely first actions
    /// under `Evaluator::policy` (plus END_TURN); 0 expands everything.
    pub prior_k: usize,
    /// Weight of the root policy log-probability bonus added to mean `q`
    /// when selecting the final first action (`0.0` disables the bonus and
    /// skips calling `Evaluator::policy`).
    pub policy_weight: f32,
    /// Weight of the opponent-reply value against the own-turn leaf value
    /// (1.0 = trust the opponent's best reply fully, the original).
    pub reply_weight: f32,
}

impl Default for TeacherCfg {
    fn default() -> Self {
        TeacherCfg {
            worlds: 6,
            plan: PlanCfg::default(),
            reply: true,
            reply_plan: PlanCfg { beam: 6, per_root: 1, max_depth: 30, node_cap: 4_000, root_only: None, leaf_top: 0, leaf_by_first: false, step_prior_k: 0 },
            reply_firsts: 6,
            reply_per_first: 3,
            reply_cap: 14,
            lethal_budget: 3_000,
            threads: 1,
            mulligan_keep_cost: 3,
            burst: None,
            pool: None,
            reuse_lines: true,
            prior_k: 0,
            policy_weight: 0.0,
            reply_weight: 1.0,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Analysis {
    pub action: u16,
    /// Mean value per legal first action (decider's perspective).
    pub q: Vec<(u16, f32)>,
    pub lethal_worlds: usize,
    pub worlds: usize,
    pub stats: Stats,
    pub micros: u64,
    pub trivial: bool,
    /// Own-turn action sequence for the chosen action (first element), from
    /// the world that valued it most; callers may replay its tail while the
    /// game stays deterministic.
    pub line: Vec<u16>,
    /// Every world has a proven lethal for the chosen line.
    pub all_lethal: bool,
    /// True when `policy_weight > 0` changed the chosen action away from the
    /// plain `q`-maximizing action.
    pub policy_changed: bool,
}

/// Replays the tail of the last chosen line while the game stays
/// deterministic: the engine RNG was not consumed, no card was drawn by the
/// decider and the opponent's hand size is unchanged since the line was
/// chosen. Anything else (or an illegal next step) drops the line.
#[derive(Default, Clone)]
pub struct LineCache {
    key: Option<(i64, i64, i64)>,
    snap: (u64, usize, usize),
    line: std::collections::VecDeque<u16>,
    pub reused: u64,
}

impl LineCache {
    fn snap(env: &Env, me: i64) -> (u64, usize, usize) {
        (env.core.rng.digest(), env.core.p(me).deck.len(), env.core.p(1 - me).hand.len())
    }
    fn key(env: &Env) -> (i64, i64, i64) {
        (env.core.turn(), env.core.state.active_player, env.decision_player())
    }
    pub fn take(&mut self, env: &mut Env) -> Option<u16> {
        let me = env.decision_player();
        if self.key != Some(Self::key(env)) || self.snap != Self::snap(env, me) || self.line.is_empty() {
            self.line.clear();
            return None;
        }
        let next = *self.line.front()?;
        if !legal(env).contains(&next) {
            self.line.clear();
            return None;
        }
        self.line.pop_front();
        self.reused += 1;
        self.snap = Self::snap(env, me);
        Some(next)
    }
    /// Remember `line[1..]` after choosing `line[0]` in `env` (before stepping).
    pub fn store(&mut self, env: &Env, line: &[u16], action: u16) {
        self.line.clear();
        if line.first() == Some(&action) {
            self.line.extend(line[1..].iter().copied());
        }
        self.key = Some(Self::key(env));
        self.snap = Self::snap(env, env.decision_player());
    }
}

/// The longest prefix of the chosen action's per-world lines on which at
/// least two thirds of the worlds agree. Following a single world's line
/// tailors later moves to that world's (sampled) opponent hand; the
/// consensus prefix only contains moves that are good across worlds.
fn consensus_line(results: &[WorldResult], action: u16) -> Vec<u16> {
    let lines: Vec<&Vec<u16>> = results.iter().filter_map(|r| r.lines.get(&action)).collect();
    let mut prefix = vec![action];
    if lines.is_empty() {
        return prefix;
    }
    let need = (2 * results.len() + 2) / 3;
    loop {
        let k = prefix.len();
        let mut counts: HashMap<u16, usize> = HashMap::new();
        for l in &lines {
            if l.len() > k && l[..k] == prefix[..] {
                *counts.entry(l[k]).or_default() += 1;
            }
        }
        match counts.into_iter().max_by_key(|&(a, n)| (n, std::cmp::Reverse(a))) {
            Some((a, n)) if n >= need => prefix.push(a),
            _ => break,
        }
    }
    prefix
}

/// The search thread pool for `threads` workers, shared by every teacher asking for the same
/// count. Building a pool per teacher (one per game in data generation) started and stopped
/// thousands of threads; with mimalloc each finished thread left its heap behind (~12 MB), so
/// memory grew by ~0.2 GB per game. Searches are deterministic, so sharing does not change results.
pub fn make_pool(threads: usize) -> Option<Arc<rayon::ThreadPool>> {
    use std::sync::{Mutex, OnceLock};
    static POOLS: OnceLock<Mutex<HashMap<usize, Arc<rayon::ThreadPool>>>> = OnceLock::new();
    if threads <= 1 {
        return None;
    }
    let mut pools = POOLS.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner());
    if let Some(p) = pools.get(&threads) {
        return Some(p.clone());
    }
    let p = Arc::new(rayon::ThreadPoolBuilder::new().num_threads(threads).build().ok()?);
    pools.insert(threads, p.clone());
    Some(p)
}

fn mulligan_action(env: &mut Env, keep_cost: i64, acts: &[u16]) -> u16 {
    let dp = env.decision_player();
    let hand = &env.core.p(dp).hand;
    let n = env.core.cfg.starting_hand.min(hand.len());
    let mut mask = 0usize;
    for (i, c) in hand.iter().take(n).enumerate() {
        if c.definition.cost > keep_cost {
            mask |= 1 << i;
        }
    }
    let a = (CHOICE_OFFSET + mask) as u16;
    if acts.contains(&a) { a } else { acts[0] }
}

struct WorldResult {
    q: HashMap<u16, f32>,
    lethal: bool,
    /// Best own-turn line per first action.
    lines: HashMap<u16, Vec<u16>>,
}

fn par_map<T: Sync, R: Send>(items: &[T], pool: Option<&rayon::ThreadPool>, f: impl Fn(&T) -> R + Sync + Send) -> Vec<R> {
    match pool {
        Some(pool) if items.len() > 1 => pool.install(|| items.par_iter().map(&f).collect()),
        _ => items.iter().map(&f).collect(),
    }
}

/// All worlds advance together: one lockstep beam search over every world,
/// then one lockstep batch of opponent-reply searches over every candidate
/// leaf of every world. Each beam level is a single evaluator call.
fn worlds_values(root: &Env, me: i64, cfg: &TeacherCfg, belief: &Belief, ev: &dyn Evaluator, seeds: &[u64], forbidden: &HashSet<u64>, stats: &mut Stats) -> Vec<WorldResult> {
    let win = ev.win_value();
    let worlds: Vec<Env> = seeds.iter().map(|&s| determinize(root, me, belief, &mut Rng::new(s))).collect();
    let pool = cfg.pool.as_deref();
    let burst = cfg.burst.as_deref();
    let lethal: Vec<(Option<Vec<u16>>, Stats)> = par_map(&worlds, pool, |w| {
        let mut st = Stats::default();
        (find_lethal(w, me, cfg.lethal_budget, burst, &mut st), st)
    });
    for (_, st) in &lethal {
        stats.add(st);
    }
    // Skip the turn search only if every world has a proven lethal; otherwise
    // every world is searched so all actions share one denominator.
    let all_lethal = lethal.iter().all(|(l, _)| l.is_some());
    let open: Vec<usize> = (0..worlds.len()).filter(|&w| !all_lethal || lethal[w].0.is_none()).collect();
    let roots: Vec<(&Env, i64)> = open.iter().map(|&w| (&worlds[w], me)).collect();
    let mut planned = if roots.is_empty() { vec![] } else { plan_many(&roots, ev, &cfg.plan, pool, forbidden, stats) };
    if !forbidden.is_empty() && !planned.is_empty() && planned.iter().all(|l| l.is_empty()) {
        planned = plan_many(&roots, ev, &cfg.plan, pool, &HashSet::new(), stats);
    }
    let mut leaves: Vec<Vec<super::plan::Leaf>> = (0..worlds.len()).map(|_| vec![]).collect();
    for (k, ls) in open.iter().zip(planned) {
        leaves[*k] = ls;
    }
    struct Ranked {
        by_first: HashMap<u16, Vec<usize>>,
        ranked: Vec<(u16, f32)>,
    }
    let mut ranks = vec![];
    // Reply candidates: (world, first action, leaf index).
    let mut cands: Vec<(usize, u16, usize)> = vec![];
    for (w, ls) in leaves.iter().enumerate() {
        let mut by_first: HashMap<u16, Vec<usize>> = HashMap::new();
        for (i, l) in ls.iter().enumerate() {
            by_first.entry(l.first).or_default().push(i);
        }
        for v in by_first.values_mut() {
            v.sort_by(|&a, &b| ls[b].value.partial_cmp(&ls[a].value).unwrap_or(std::cmp::Ordering::Equal));
        }
        let mut ranked: Vec<(u16, f32)> = by_first.iter().map(|(&a, v)| (a, ls[v[0]].value)).collect();
        ranked.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal).then(a.0.cmp(&b.0)));
        if cfg.reply {
            let mut budget = cfg.reply_cap;
            // Round-robin over first actions so every promising one gets replies.
            'outer: for round in 0..cfg.reply_per_first {
                for &(a, _) in ranked.iter().take(cfg.reply_firsts) {
                    if budget == 0 {
                        break 'outer;
                    }
                    if let Some(&i) = by_first[&a].get(round) {
                        budget -= 1;
                        cands.push((w, a, i));
                    }
                }
            }
        }
        ranks.push(Ranked { by_first, ranked });
    }
    let opp = 1 - me;
    // Leaves that need an opponent search (non-terminal, opponent to act).
    let needs: Vec<usize> = (0..cands.len())
        .filter(|&k| {
            let (w, _, i) = cands[k];
            let e = &leaves[w][i].env;
            !e.core.terminated() && !e.truncated && e.decision_player() == opp
        })
        .collect();
    let reply_roots: Vec<(&Env, i64)> = needs.iter().map(|&k| (&leaves[cands[k].0][cands[k].2].env, opp)).collect();
    let replies = if reply_roots.is_empty() { vec![] } else { plan_many(&reply_roots, ev, &cfg.reply_plan, pool, &HashSet::new(), stats) };
    let mut reply_of: HashMap<usize, f32> = HashMap::new();
    for (j, &k) in needs.iter().enumerate() {
        // The opponent maximizes its own value; zero-sum for the decider.
        if let Some(best) = replies[j].iter().map(|r| r.value).fold(None, |m: Option<f32>, x| Some(m.map_or(x, |m| m.max(x)))) {
            reply_of.insert(k, -best);
        }
    }
    let mut out = vec![];
    for (w, r) in ranks.iter().enumerate() {
        let ls = &leaves[w];
        if all_lethal {
            let seq = lethal[w].0.as_ref().expect("all worlds lethal");
            let q: HashMap<u16, f32> = [(seq[0], win)].into_iter().collect();
            let lines: HashMap<u16, Vec<u16>> = [(seq[0], seq.clone())].into_iter().collect();
            out.push(WorldResult { q, lethal: true, lines });
            continue;
        }
        let mut lines: HashMap<u16, Vec<u16>> = r.by_first.iter().map(|(&a, v)| (a, ls[v[0]].seq.clone())).collect();
        let mut q: HashMap<u16, f32> = r.ranked.iter().cloned().collect();
        if cfg.reply {
            let mut drops = vec![];
            let mut replied: HashMap<u16, f32> = HashMap::new();
            for (k, &(cw, a, i)) in cands.iter().enumerate() {
                if cw != w {
                    continue;
                }
                let leaf = &ls[i];
                let rv = terminal_value(&leaf.env.core, me, win).unwrap_or_else(|| {
                    let r = *reply_of.get(&k).unwrap_or(&leaf.value);
                    cfg.reply_weight * r + (1.0 - cfg.reply_weight) * leaf.value
                });
                drops.push(leaf.value - rv);
                let e = replied.entry(a).or_insert(f32::NEG_INFINITY);
                if rv > *e {
                    *e = rv;
                    // Keep the line whose opponent-reply value is best.
                    lines.insert(a, leaf.seq.clone());
                }
            }
            let mean_drop = if drops.is_empty() { 0.0 } else { (drops.iter().sum::<f32>() / drops.len() as f32).max(0.0) };
            for &(a, v) in &r.ranked {
                q.insert(a, *replied.get(&a).unwrap_or(&(v - mean_drop)));
            }
        }
        if let Some(seq) = &lethal[w].0 {
            q.insert(seq[0], win);
            lines.insert(seq[0], seq.clone());
        }
        out.push(WorldResult { q, lethal: lethal[w].0.is_some(), lines });
    }
    out
}

pub fn analyze(env: &mut Env, cfg: &TeacherCfg, belief: &Belief, ev: &dyn Evaluator, seed: u64) -> Analysis {
    analyze_with(env, cfg, belief, ev, seed, &HashSet::new())
}

/// `visited`: public keys of positions already passed through this turn.
/// Top-`k` legal first actions under the evaluator's policy head, END_TURN
/// always kept. `None` when there is no prior or nothing to narrow.
fn prior_keep(env: &Env, k: usize, ev: &dyn Evaluator, acts: &[u16]) -> Option<HashSet<u16>> {
    if k == 0 || acts.len() <= k {
        return None;
    }
    let lg = ev.policy(&env.core, env.decision_player())?;
    let mut ranked = acts.to_vec();
    ranked.sort_by(|&a, &b| lg[b as usize].partial_cmp(&lg[a as usize]).unwrap_or(std::cmp::Ordering::Equal));
    let mut keep: HashSet<u16> = ranked.into_iter().take(k).collect();
    if acts.contains(&(END_TURN as u16)) {
        keep.insert(END_TURN as u16);
    }
    Some(keep)
}

/// 合法手集合 `acts` 上で数値安定な log_softmax を計算し、行動ごとの対数確率を返す。
fn log_softmax_legal(logits: &[f32], acts: &[u16]) -> Option<HashMap<u16, f32>> {
    let mut max_lg = f32::NEG_INFINITY;
    for &a in acts {
        let v = *logits.get(a as usize)?;
        if !v.is_finite() {
            return None;
        }
        if v > max_lg {
            max_lg = v;
        }
    }
    if !max_lg.is_finite() {
        return None;
    }
    let mut sum_exp = 0.0f64;
    for &a in acts {
        sum_exp += ((logits[a as usize] - max_lg) as f64).exp();
    }
    if !(sum_exp > 0.0 && sum_exp.is_finite()) {
        return None;
    }
    let lse = max_lg as f64 + sum_exp.ln();
    let mut out = HashMap::with_capacity(acts.len());
    for &a in acts {
        out.insert(a, (logits[a as usize] as f64 - lse) as f32);
    }
    Some(out)
}

pub fn analyze_with(env: &mut Env, cfg: &TeacherCfg, belief: &Belief, ev: &dyn Evaluator, seed: u64, visited: &HashSet<u64>) -> Analysis {
    let started = Instant::now();
    let acts = legal(env);
    let mut out = Analysis::default();
    if acts.is_empty() {
        return out;
    }
    if acts.len() == 1 {
        out.action = acts[0];
        out.trivial = true;
        return out;
    }
    if env.core.state.phase == Phase::Mulligan {
        out.action = mulligan_action(env, cfg.mulligan_keep_cost, &acts);
        out.trivial = true;
        return out;
    }
    let me = env.decision_player();
    let narrowed;
    let cfg = match prior_keep(env, cfg.prior_k, ev, &acts) {
        Some(keep) => {
            let mut c = cfg.clone();
            c.plan.root_only = Some(Arc::new(keep));
            narrowed = c;
            &narrowed
        }
        None => cfg,
    };
    let worlds = if matches!(belief, Belief::Cheat) { 1 } else { cfg.worlds.max(1) };
    let mut seeder = Rng::new(seed);
    let seeds: Vec<u64> = (0..worlds).map(|_| seeder.next_u64()).collect();
    let root: &Env = env;
    let mut stats = Stats::default();
    let results = worlds_values(root, me, cfg, belief, ev, &seeds, visited, &mut stats);
    out.stats = stats;
    // Mean over all worlds. An action a world did not value counts as that
    // world's worst value; when every world is a proven lethal, as a loss, so
    // the most widely proven lethal first action wins.
    let all_lethal = results.iter().all(|r| r.lethal);
    let win = ev.win_value();
    let mut sum: HashMap<u16, (f32, usize)> = HashMap::new();
    for r in &results {
        let floor = if all_lethal { -win } else { r.q.values().cloned().fold(f32::INFINITY, f32::min) };
        for &a in &acts {
            let v = *r.q.get(&a).unwrap_or(&floor);
            let e = sum.entry(a).or_insert((0.0, 0));
            e.0 += v;
            e.1 += 1;
        }
        out.lethal_worlds += r.lethal as usize;
    }
    out.all_lethal = all_lethal && !results.is_empty();
    // Actions every world pruned (they return to a visited position) only
    // count if nothing else is left.
    let seen_any: HashSet<u16> = results.iter().flat_map(|r| r.q.keys().cloned()).collect();
    let mut q: Vec<(u16, f32)> = acts
        .iter()
        .filter(|a| seen_any.is_empty() || seen_any.contains(a))
        .map(|a| (*a, sum.get(a).map_or(f32::NEG_INFINITY, |(s, n)| s / *n as f32)))
        .collect();
    q.sort_by_key(|(a, _)| *a);
    let best = q.iter().cloned().fold(None, |m: Option<(u16, f32)>, x| match m {
        Some(b) if b.1 >= x.1 => Some(b),
        _ => Some(x),
    });
    let q_action = best.map_or(acts[0], |b| b.0);
    let mut chosen = q_action;
    if cfg.policy_weight > 0.0 && cfg.policy_weight.is_finite() && out.lethal_worlds == 0 && q.len() > 1 {
        if let Some(lg) = ev.policy(&env.core, me) {
            if let Some(logp) = log_softmax_legal(&lg, &acts) {
                let best_pol = q.iter().cloned().fold(None, |m: Option<(u16, f32)>, (a, qv)| {
                    let score = match logp.get(&a) {
                        Some(&lp) => qv + cfg.policy_weight * lp,
                        None => f32::NEG_INFINITY,
                    };
                    match m {
                        Some(b) if b.1 >= score => Some(b),
                        _ => Some((a, score)),
                    }
                });
                if let Some((a, _)) = best_pol {
                    chosen = a;
                }
            }
        }
    }
    out.action = chosen;
    out.policy_changed = chosen != q_action;
    out.q = q;
    out.worlds = worlds;
    out.line = consensus_line(&results, out.action);
    out.micros = started.elapsed().as_micros() as u64;
    out
}
