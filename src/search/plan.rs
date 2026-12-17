//! Turn-macro planning inside one determinized world.
//!
//! `plan` runs a level-synchronous beam search over the decider's actions
//! until the decision passes to the other player (normally: END_TURN has
//! been resolved, including end-of-turn effects and the opponent's draw).
//! Every beam level is scored in one `Evaluator::eval_batch` call, so a GPU
//! evaluator sees whole levels. Each root action keeps at least `per_root`
//! descendants, so every first action gets a value.
//!
//! `find_lethal` is an exact depth-first lethal search with transpositions:
//! it returns an action sequence that wins this turn, if one exists within
//! the node budget.

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::OnceLock;

use rayon::prelude::*;

use crate::engine::EngineError;
use crate::kw::Rt;
use crate::state::BoardCard;

use crate::env::*;

use super::eval::{terminal_value, Evaluator};
use super::hash::{public_key, state_key};

fn dump_internal_dir() -> Option<&'static PathBuf> {
    static DIR: OnceLock<Option<PathBuf>> = OnceLock::new();
    DIR.get_or_init(|| {
        std::env::var_os("SWB_DUMP_INTERNAL")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
    })
    .as_ref()
}

fn dump_internal_error(
    where_at: &str,
    root: Option<&Env>,
    before: &Env,
    me: i64,
    seq: &[u16],
    action: usize,
    err: &EngineError,
) {
    let EngineError::Internal(msg) = err else { return };
    let Some(dir) = dump_internal_dir() else { return };
    static COUNTER: AtomicU64 = AtomicU64::new(1);
    let idx = COUNTER.fetch_add(1, Ordering::Relaxed);
    let _ = std::fs::create_dir_all(dir);
    let mut env_copy = before.clone();
    let action_desc = super::live::describe(&mut env_copy, action);
    let pos = super::live::view(before, me, 0);
    let root_pos = root.map(|r| super::live::view(r, me, 0));
    let c = &before.core;
    let board_info = |pi: i64| -> Vec<serde_json::Value> {
        c.p(pi).board.iter().map(|b| serde_json::json!({
            "oid": b.oid(), "eid": b.entity_id(), "card_id": b.definition().card_id,
        })).collect()
    };
    let departed_info: Vec<serde_json::Value> = c.departed.iter().map(|b| serde_json::json!({
        "oid": b.oid(), "eid": b.entity_id(), "card_id": b.definition().card_id,
    })).collect();
    let payload = serde_json::json!({
        "where": where_at,
        "error": msg,
        "me": me,
        "decision_player": before.decision_player(),
        "action": action,
        "action_desc": action_desc,
        "seq": seq,
        "position": pos,
        "root_position": root_pos,
        "debug": {
            "turn": c.state.turn,
            "active_player": c.state.active_player,
            "pending_choice": c.state.pending_choice.as_ref().map(|r| serde_json::json!({
                "player": r.player_index,
                "kind": format!("{:?}", r.choice_kind),
                "cont": r.continuation_id.as_ref(),
                "n_opts": r.options.len(),
            })),
            "suspended_action": c.suspended_action,
            "has_suspended_batch": c.suspended_batch.is_some(),
            "has_suspended_record": c.suspended_record.is_some(),
            "suspended_lw_records": c.suspended_lw_records.len(),
            "deferred_death_batches": c.deferred_death_batches.iter().map(|(b, rs)| serde_json::json!({
                "batch_id": b.batch_id,
                "records": b.records.iter().map(|r| serde_json::json!({"owner": r.owner, "eid": r.entity_id, "card_id": r.card_id, "cause": r.cause.as_str(), "source_player": r.source_player, "source_eid": r.source_entity_id})).collect::<Vec<_>>(),
                "lw": rs.len(),
            })).collect::<Vec<_>>(),
            "effect_stack": c.state.effect_stack.iter().map(|f| serde_json::json!({
                "source_card_id": f.source_card_id,
                "source_eid": f.source_entity_id,
                "label": f.label.as_ref(),
                "next_index": f.next_index,
                "deferred_events": f.deferred_events.iter().map(|ev| serde_json::json!({
                    "etype": format!("{:?}", ev.etype),
                    "source_id": ev.source_id,
                    "source_meta": format!("{:?}", ev.metadata.get("source")),
                })).collect::<Vec<_>>(),
            })).collect::<Vec<_>>(),
            "root_hand_mods": root.map(|r| (0..2).map(|pi| r.core.p(pi).hand.iter().map(|h| serde_json::json!({
                "card_id": h.definition.card_id,
                "atk": h.attack(),
                "life": h.life(),
                "n_stat_mods": h.stat_modifiers.len(),
            })).collect::<Vec<_>>()).collect::<Vec<_>>()),
            "root_emblems": root.map(|r| (0..2).map(|pi| r.core.p(pi).emblems.iter().map(|e| e.emblem_id.as_ref()).collect::<Vec<_>>()).collect::<Vec<_>>()),
            "event_queue_len": c.state.event_queue.len(),
            "effect_stack_len": c.state.effect_stack.len(),
            "listener_batches": c.listener_batches.len(),
            "emblem_batches": c.emblem_batches.len(),
            "boards": [board_info(0), board_info(1)],
            "departed": departed_info,
            "hands": [
                c.p(0).hand.iter().map(|h| h.definition.card_id).collect::<Vec<_>>(),
                c.p(1).hand.iter().map(|h| h.definition.card_id).collect::<Vec<_>>(),
            ],
            "decks": [
                c.p(0).deck.iter().map(|d| d.card.card_id).collect::<Vec<_>>(),
                c.p(1).deck.iter().map(|d| d.card.card_id).collect::<Vec<_>>(),
            ],
        },
    });
    let path = dir.join(format!("internal_{}_{:04}.json", std::process::id(), idx));
    if let Ok(s) = serde_json::to_string_pretty(&payload) {
        let _ = std::fs::write(path, s);
    }
}

pub const NO_ACTION: u16 = u16::MAX;

#[derive(Clone, Debug)]
pub struct PlanCfg {
    pub beam: usize,
    pub per_root: usize,
    pub max_depth: usize,
    pub node_cap: usize,
    /// Only these first actions are expanded at the root (policy prior
    /// Top-K); `None` expands every legal action.
    pub root_only: Option<std::sync::Arc<HashSet<u16>>>,
    /// Completed leaves are first ranked by the beam evaluator; only the best
    /// `leaf_top` of each group (per search, and per first action when
    /// `leaf_by_first`) get `eval_leaves`, the rest are dropped. Terminal
    /// leaves are always kept. 0 sends every leaf to `eval_leaves`.
    pub leaf_top: usize,
    pub leaf_by_first: bool,
    /// Per-layer policy prior Top-K inside a turn (0 = disabled, expand all legal actions).
    /// When > 0 and the evaluator supports `policy_batch`, each frontier node expands only
    /// its top `step_prior_k` legal actions (plus END_TURN when legal).
    pub step_prior_k: usize,
}

impl Default for PlanCfg {
    fn default() -> Self {
        PlanCfg { beam: 24, per_root: 2, max_depth: 40, node_cap: 20_000, root_only: None, leaf_top: 0, leaf_by_first: true, step_prior_k: 0 }
    }
}

#[derive(Default, Clone, Debug)]
pub struct Stats {
    pub expanded: u64,
    pub evaluated: u64,
    pub eval_calls: u64,
    pub leaves: u64,
    pub errors: u64,
    pub lethal_nodes: u64,
    pub lethal_skipped: u64,
}

impl Stats {
    pub fn add(&mut self, o: &Stats) {
        self.expanded += o.expanded;
        self.evaluated += o.evaluated;
        self.eval_calls += o.eval_calls;
        self.leaves += o.leaves;
        self.errors += o.errors;
        self.lethal_nodes += o.lethal_nodes;
        self.lethal_skipped += o.lethal_skipped;
    }
}

pub struct Leaf {
    pub env: Env,
    pub first: u16,
    pub seq: Vec<u16>,
    pub value: f32,
}

struct Node {
    env: Env,
    first: u16,
    seq: Vec<u16>,
}

pub fn legal(env: &mut Env) -> Vec<u16> {
    match env.action_mask() {
        Ok(m) => m.iter().enumerate().filter(|(_, &b)| b).map(|(i, _)| i as u16).collect(),
        Err(_) => vec![],
    }
}

#[inline]
pub fn done(env: &Env, me: i64) -> bool {
    env.core.terminated() || env.truncated || env.decision_player() != me
}

/// Beam search over `me`'s actions from `root`; returns completed leaves
/// (decision passed to the other player, or game over) with values for `me`.
pub fn plan(root: &Env, me: i64, ev: &dyn Evaluator, cfg: &PlanCfg, stats: &mut Stats) -> Vec<Leaf> {
    plan_many(&[(root, me)], ev, cfg, None, &HashSet::new(), stats).pop().unwrap_or_default()
}

struct Search {
    me: i64,
    frontier: Vec<Node>,
    leaves: Vec<Node>,
    seen: HashSet<u64>,
    expanded: usize,
    errors: u64,
    open: bool,
}

fn expand(s: &mut Search, root: &Env, cap: usize, forbidden: &HashSet<u64>, root_only: Option<&HashSet<u16>>,
          step_prior_k: usize, node_logits: Option<&[Option<Vec<f32>>]>) -> Vec<Node> {
    let mut children = vec![];
    for (ni, mut node) in std::mem::take(&mut s.frontier).into_iter().enumerate() {
        let mut acts = legal(&mut node.env);
        if acts.is_empty() {
            s.errors += 1;
            continue;
        }
        if step_prior_k > 0 && acts.len() > step_prior_k {
            if let Some(lg) = node_logits.and_then(|v| v.get(ni)).and_then(|o| o.as_deref()) {
                if lg.len() >= ACTION_SIZE {
                    let has_end = acts.contains(&(END_TURN as u16));
                    acts.sort_by(|&a, &b| lg[b as usize].partial_cmp(&lg[a as usize]).unwrap_or(std::cmp::Ordering::Equal));
                    acts.truncate(step_prior_k);
                    if has_end && !acts.contains(&(END_TURN as u16)) {
                        acts.push(END_TURN as u16);
                    }
                }
            }
        }
        for &a in &acts {
            if node.first == NO_ACTION {
                if let Some(keep) = root_only {
                    if !keep.contains(&a) {
                        continue;
                    }
                }
            }
            let mut child = node.env.clone();
            s.expanded += 1;
            if let Err(e) = child.step(a as usize) {
                dump_internal_error("expand", Some(root), &node.env, s.me, &node.seq, a as usize, &e);
                s.errors += 1;
                continue;
            }
            let first = if node.first == NO_ACTION { a } else { node.first };
            // No returning to a position already visited this turn (stops
            // open/cancel cycles across re-planned decisions).
            if !forbidden.is_empty() && forbidden.contains(&public_key(&child, s.me)) {
                continue;
            }
            let mut seq = node.seq.clone();
            seq.push(a);
            if done(&child, s.me) {
                s.leaves.push(Node { env: child, first, seq });
                continue;
            }
            if !s.seen.insert(state_key(&child) ^ (first as u64).wrapping_mul(0x9E37_79B9)) {
                continue;
            }
            children.push(Node { env: child, first, seq });
        }
    }
    if children.is_empty() || s.expanded >= cap {
        s.open = false;
    }
    children
}

fn close(s: &mut Search, root: &Env) {
    for mut node in std::mem::take(&mut s.frontier) {
        let acts = legal(&mut node.env);
        if acts.contains(&(END_TURN as u16)) {
            let mut child = node.env.clone();
            match child.step(END_TURN) {
                Ok(_) => {
                    let first = if node.first == NO_ACTION { END_TURN as u16 } else { node.first };
                    let mut seq = node.seq.clone();
                    seq.push(END_TURN as u16);
                    s.leaves.push(Node { env: child, first, seq });
                    continue;
                }
                Err(e) => {
                    dump_internal_error("close", Some(root), &node.env, s.me, &node.seq, END_TURN, &e);
                }
            }
        }
        if node.first != NO_ACTION {
            s.leaves.push(node);
        }
    }
}

/// Runs one beam search per root in lockstep: every level of every search is
/// expanded (on up to `threads` threads) and then scored in a single
/// `eval_batch` call, so a GPU evaluator sees large fixed-size batches.
pub fn plan_many(roots: &[(&Env, i64)], ev: &dyn Evaluator, cfg: &PlanCfg, pool: Option<&rayon::ThreadPool>, forbidden: &HashSet<u64>, stats: &mut Stats) -> Vec<Vec<Leaf>> {
    let mut searches: Vec<Search> = roots
        .iter()
        .map(|&(root, me)| Search {
            me,
            frontier: vec![Node { env: root.clone(), first: NO_ACTION, seq: vec![] }],
            leaves: vec![],
            seen: HashSet::new(),
            expanded: 0,
            errors: 0,
            open: true,
        })
        .collect();
    let mut scores = vec![];
    for _depth in 0..cfg.max_depth {
        let active: Vec<usize> = (0..searches.len()).filter(|&i| searches[i].open && !searches[i].frontier.is_empty()).collect();
        if active.is_empty() {
            break;
        }
        let cap = cfg.node_cap;
        let root_only = cfg.root_only.as_deref();
        let step_k = cfg.step_prior_k;
        // Optional per-layer batched policy prior — ONLY evaluate nodes whose legal
        // branching factor actually exceeds `step_k` (eliminates ~85% of GPU calls!).
        let mut per_search_logits: Vec<Vec<Option<Vec<f32>>>> = searches.iter().map(|s| vec![None; s.frontier.len()]).collect();
        if step_k > 0 {
            let mut slots: Vec<(usize, usize)> = vec![];
            for &i in &active {
                for (ni, n) in searches[i].frontier.iter_mut().enumerate() {
                    if legal(&mut n.env).len() > step_k {
                        slots.push((i, ni));
                    }
                }
            }
            if !slots.is_empty() {
                let items: Vec<(&crate::engine::Engine, i64)> = slots
                    .iter()
                    .map(|&(i, ni)| (&searches[i].frontier[ni].env.core, searches[i].me))
                    .collect();
                if let Some(flat) = ev.policy_batch(&items) {
                    for (k, &(i, ni)) in slots.iter().enumerate() {
                        let off = k * ACTION_SIZE;
                        per_search_logits[i][ni] = Some(flat[off..off + ACTION_SIZE].to_vec());
                    }
                }
            }
        }
        let mut children: Vec<(usize, Vec<Node>)> = match pool {
            Some(pool) if active.len() > 1 => pool.install(|| {
                searches
                    .par_iter_mut()
                    .enumerate()
                    .filter(|(i, _)| active.binary_search(i).is_ok())
                    .map(|(i, s)| (i, expand(s, roots[i].0, cap, forbidden, root_only, step_k, Some(&per_search_logits[i]))))
                    .collect()
            }),
            _ => active
                .iter()
                .map(|&i| (i, expand(&mut searches[i], roots[i].0, cap, forbidden, root_only, step_k, Some(&per_search_logits[i]))))
                .collect(),
        };
        children.sort_by_key(|(i, _)| *i);
        // One evaluation call for all children of all searches at this level.
        let envs: Vec<(&Env, i64)> = children.iter().flat_map(|(i, ch)| ch.iter().map(move |n| (&n.env, searches_me(roots, *i)))).collect();
        score_pairs(&envs, ev, &mut scores, stats);
        let mut off = 0;
        for (i, ch) in children {
            let k = ch.len();
            let sc = &scores[off..off + k];
            off += k;
            searches[i].frontier = if searches[i].open { select(ch, sc, cfg.beam, cfg.per_root) } else { ch };
        }
    }
    let mut out = vec![];
    let mut all_leaves: Vec<(usize, Node)> = vec![];
    for (i, s) in searches.iter_mut().enumerate() {
        close(s, roots[i].0);
        stats.expanded += s.expanded as u64;
        stats.errors += s.errors;
        stats.leaves += s.leaves.len() as u64;
        for n in std::mem::take(&mut s.leaves) {
            all_leaves.push((i, n));
        }
        out.push(vec![]);
    }
    if cfg.leaf_top > 0 && !all_leaves.is_empty() {
        all_leaves = top_leaves(all_leaves, roots, ev, cfg, stats);
    }
    let envs: Vec<(&Env, i64)> = all_leaves.iter().map(|(i, n)| (&n.env, roots[*i].1)).collect();
    score_pairs_with(&envs, ev, &mut scores, stats, true);
    let vals = scores.clone();
    for ((i, n), v) in all_leaves.into_iter().zip(vals) {
        out[i].push(Leaf { env: n.env, first: n.first, seq: n.seq, value: v });
    }
    out
}

/// Best `cfg.leaf_top` leaves of each group by the beam evaluator, plus
/// every terminal leaf (order preserved).
fn top_leaves(leaves: Vec<(usize, Node)>, roots: &[(&Env, i64)], ev: &dyn Evaluator, cfg: &PlanCfg, stats: &mut Stats) -> Vec<(usize, Node)> {
    let mut pre = vec![];
    {
        let envs: Vec<(&Env, i64)> = leaves.iter().map(|(i, n)| (&n.env, roots[*i].1)).collect();
        score_pairs(&envs, ev, &mut pre, stats);
    }
    let win = ev.win_value();
    let mut keep = vec![false; leaves.len()];
    let mut groups: std::collections::HashMap<(usize, u16), Vec<usize>> = std::collections::HashMap::new();
    for (j, (i, n)) in leaves.iter().enumerate() {
        if terminal_value(&n.env.core, roots[*i].1, win).is_some() {
            keep[j] = true;
            continue;
        }
        let key = (*i, if cfg.leaf_by_first { n.first } else { 0 });
        groups.entry(key).or_default().push(j);
    }
    for g in groups.values_mut() {
        g.sort_by(|&a, &b| pre[b].partial_cmp(&pre[a]).unwrap_or(std::cmp::Ordering::Equal).then(a.cmp(&b)));
        for &j in g.iter().take(cfg.leaf_top) {
            keep[j] = true;
        }
    }
    leaves.into_iter().zip(keep).filter(|(_, k)| *k).map(|(l, _)| l).collect()
}

#[inline]
fn searches_me(roots: &[(&Env, i64)], i: usize) -> i64 {
    roots[i].1
}

fn score_pairs(nodes: &[(&Env, i64)], ev: &dyn Evaluator, out: &mut Vec<f32>, stats: &mut Stats) {
    score_pairs_with(nodes, ev, out, stats, false)
}

fn score_pairs_with(nodes: &[(&Env, i64)], ev: &dyn Evaluator, out: &mut Vec<f32>, stats: &mut Stats, leaves: bool) {
    out.clear();
    out.resize(nodes.len(), 0.0);
    let win = ev.win_value();
    let mut items = Vec::with_capacity(nodes.len());
    let mut slots = Vec::with_capacity(nodes.len());
    for (i, (e, me)) in nodes.iter().enumerate() {
        match terminal_value(&e.core, *me, win) {
            Some(v) => out[i] = v,
            None => {
                items.push((&e.core, *me));
                slots.push(i);
            }
        }
    }
    if !items.is_empty() {
        let mut vals = vec![0.0f32; items.len()];
        if leaves {
            ev.eval_leaves(&items, &mut vals);
        } else {
            ev.eval_batch(&items, &mut vals);
        }
        stats.evaluated += items.len() as u64;
        stats.eval_calls += 1;
        for (k, &i) in slots.iter().enumerate() {
            out[i] = vals[k];
        }
    }
}

fn select(children: Vec<Node>, scores: &[f32], beam: usize, per_root: usize) -> Vec<Node> {
    let mut order: Vec<usize> = (0..children.len()).collect();
    order.sort_by(|&a, &b| scores[b].partial_cmp(&scores[a]).unwrap_or(std::cmp::Ordering::Equal));
    let mut keep = vec![false; children.len()];
    let mut per: std::collections::HashMap<u16, usize> = std::collections::HashMap::new();
    let mut kept = 0usize;
    for &i in &order {
        let c = per.entry(children[i].first).or_default();
        if *c < per_root {
            *c += 1;
            keep[i] = true;
            kept += 1;
        }
    }
    for &i in &order {
        if kept >= beam.max(per.len() * per_root) {
            break;
        }
        if !keep[i] {
            keep[i] = true;
            kept += 1;
        }
    }
    children.into_iter().zip(keep).filter(|(_, k)| *k).map(|(n, _)| n).collect()
}

/// Move ordering for the lethal search: face attacks, evolutions, plays,
/// then follower attacks (ward clearing) and everything else; never END_TURN.
fn lethal_priority(a: u16) -> u8 {
    let a = a as usize;
    if a == END_TURN {
        return 255;
    }
    if (ATTACK_OFFSET..EVOLVE_OFFSET).contains(&a) {
        return if (a - ATTACK_OFFSET) % TARGETS_PER_ATTACKER == 0 { 0 } else { 3 };
    }
    if (SUPER_EVOLVE_OFFSET..USE_EXTRA_PP).contains(&a) || (EVOLVE_OFFSET..CHOICE_OFFSET).contains(&a) {
        return 1;
    }
    if (PLAY_OFFSET..ATTACK_OFFSET).contains(&a) || (MODE_PLAY_OFFSET..SUPER_EVOLVE_OFFSET).contains(&a) {
        return 2;
    }
    4
}

/// Generous upper bound on the damage `me` can still deal to the enemy
/// leader this turn: ready attackers, one evolution bonus, playable storm
/// followers, and a flat allowance for every playable or board card whose
/// rules could add damage (`burst`).
/// `burst` holds card ids whose rules could add face damage; negative ids
/// mark cards that restore PP or reduce costs (then hand costs are ignored).
pub fn lethal_bound(env: &Env, me: i64, burst: &HashSet<i64>) -> i64 {
    const ALLOWANCE: i64 = 12;
    let e = &env.core;
    let p = e.p(me);
    let mana_card = p.hand.iter().any(|c| burst.contains(&-c.definition.card_id))
        || p.board.iter().any(|b| burst.contains(&-b.definition().card_id));
    let mana = if mana_card { i64::MAX / 4 } else { p.mana + p.extra_pp_available as i64 };
    let mut dmg = 0;
    for b in &p.board {
        match b {
            BoardCard::Unit(u) => {
                if u.can_attack && u.attacks_remaining > 0 && !u.rush_only {
                    dmg += u.attack.max(0) * u.attacks_remaining.max(1);
                }
                if burst.contains(&u.definition.card_id) {
                    dmg += ALLOWANCE;
                }
            }
            BoardCard::Amulet(a) => {
                if burst.contains(&a.definition.card_id) {
                    dmg += ALLOWANCE;
                }
            }
        }
    }
    let evo = p.evolution_points > 0 && p.turns_started >= e.evolution_unlock_turn(me);
    let sevo = p.super_evolution_points > 0 && p.turns_started >= e.super_evolution_unlock_turn(me);
    if (evo || sevo) && !p.evolved_this_turn && !p.super_evolved_this_turn {
        // +3 stats, plus the super-evolved follower's 1 leader damage when it
        // destroys an enemy follower.
        dmg += if sevo { 4 } else { 3 };
    }
    for c in &p.hand {
        if c.current_cost() > mana {
            continue;
        }
        if c.definition.is_follower && c.definition.orig_rt & Rt::Storm.bit() != 0 {
            dmg += c.definition.attack.unwrap_or(0).max(0);
        }
        if burst.contains(&c.definition.card_id) {
            dmg += ALLOWANCE;
        }
    }
    dmg
}

pub fn find_lethal(root: &Env, me: i64, budget: usize, burst: Option<&HashSet<i64>>, stats: &mut Stats) -> Option<Vec<u16>> {
    if done(root, me) || budget == 0 {
        return None;
    }
    if let Some(b) = burst {
        if lethal_bound(root, me, b) < root.core.p(1 - me).health {
            stats.lethal_skipped += 1;
            return None;
        }
    }
    let mut seen: HashSet<u64> = HashSet::new();
    let mut left = budget;
    let mut path = vec![];
    let mut env = root.clone();
    let found = dfs(root, &mut env, me, &mut seen, &mut left, &mut path);
    stats.lethal_nodes += (budget - left) as u64;
    found.then_some(path)
}

fn dfs(root: &Env, env: &mut Env, me: i64, seen: &mut HashSet<u64>, left: &mut usize, path: &mut Vec<u16>) -> bool {
    let mut acts = legal(env);
    acts.retain(|&a| a as usize != END_TURN);
    acts.sort_by_key(|&a| lethal_priority(a));
    for a in acts {
        if *left == 0 {
            return false;
        }
        *left -= 1;
        let mut child = env.clone();
        if let Err(e) = child.step(a as usize) {
            dump_internal_error("dfs", Some(root), env, me, path, a as usize, &e);
            continue;
        }
        if child.core.terminated() {
            if child.core.state.winner == Some(me) {
                path.push(a);
                return true;
            }
            continue;
        }
        if done(&child, me) || !seen.insert(state_key(&child)) {
            continue;
        }
        path.push(a);
        if dfs(root, &mut child, me, seen, left, path) {
            return true;
        }
        path.pop();
    }
    false
}
