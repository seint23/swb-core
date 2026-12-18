use std::collections::HashSet;
use std::sync::atomic::{AtomicUsize, Ordering};

use swb_core::bundle::load_bundle;
use swb_core::engine::Engine;
use swb_core::env::ACTION_SIZE;
use swb_core::search::determinize::Belief;
use swb_core::search::eval::{Evaluator, Heuristic, Weights};
use swb_core::search::scenario::{build, ScenarioSpec};
use swb_core::search::teacher::{analyze_with, TeacherCfg};

struct CountingPolicyEval {
    heur: Heuristic,
    logits: Option<Vec<f32>>,
    policy_calls: AtomicUsize,
}

impl CountingPolicyEval {
    fn new(logits: Option<Vec<f32>>) -> Self {
        Self {
            heur: Heuristic { w: Weights::default() },
            logits,
            policy_calls: AtomicUsize::new(0),
        }
    }

    fn calls(&self) -> usize {
        self.policy_calls.load(Ordering::Relaxed)
    }
}

impl Evaluator for CountingPolicyEval {
    fn eval_batch(&self, items: &[(&Engine, i64)], out: &mut [f32]) {
        self.heur.eval_batch(items, out);
    }

    fn eval_leaves(&self, items: &[(&Engine, i64)], out: &mut [f32]) {
        self.heur.eval_leaves(items, out);
    }

    fn win_value(&self) -> f32 {
        self.heur.win_value()
    }

    fn policy(&self, _e: &Engine, _view: i64) -> Option<Vec<f32>> {
        self.policy_calls.fetch_add(1, Ordering::Relaxed);
        self.logits.clone()
    }
}

fn ensure_bundle() {
    let _ = load_bundle(concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")).unwrap();
}

fn non_lethal_env() -> swb_core::env::Env {
    ensure_bundle();
    let spec: ScenarioSpec = serde_json::from_str(
        r#"{
            "seed": 42,
            "turn": 8,
            "me": {
                "class_id": 3,
                "hp": 20,
                "pp": 5,
                "board": [
                    {"atk": 2, "hp": 2, "can_attack": true},
                    {"atk": 3, "hp": 3, "can_attack": true}
                ]
            },
            "opp": {
                "class_id": 2,
                "hp": 20,
                "pp": 5,
                "board": [
                    {"atk": 2, "hp": 2, "can_attack": false}
                ]
            }
        }"#,
    )
    .unwrap();
    build(&spec).unwrap()
}

fn lethal_env() -> swb_core::env::Env {
    ensure_bundle();
    let spec: ScenarioSpec = serde_json::from_str(
        r#"{
            "seed": 77,
            "turn": 8,
            "me": {
                "class_id": 3,
                "hp": 20,
                "pp": 3,
                "board": [
                    {"atk": 5, "hp": 5, "can_attack": true}
                ]
            },
            "opp": {
                "class_id": 2,
                "hp": 3,
                "pp": 5,
                "board": []
            }
        }"#,
    )
    .unwrap();
    build(&spec).unwrap()
}

fn test_cfg(policy_weight: f32) -> TeacherCfg {
    TeacherCfg {
        worlds: 2,
        reply: true,
        threads: 1,
        policy_weight,
        ..TeacherCfg::default()
    }
}

#[test]
fn policy_weight_zero_matches_default_and_never_calls_policy() {
    let mut env_a = non_lethal_env();
    let mut env_b = env_a.clone();
    let mut logits = vec![0.0f32; ACTION_SIZE];
    logits[0] = 50.0; // END_TURN を極端に推しても weight=0 なら無視されること

    let ev_none = CountingPolicyEval::new(None);
    let ev_pol = CountingPolicyEval::new(Some(logits));
    let visited = HashSet::new();

    let base = analyze_with(&mut env_a, &test_cfg(0.0), &Belief::Oracle, &ev_none, 1234, &visited);
    let zero = analyze_with(&mut env_b, &test_cfg(0.0), &Belief::Oracle, &ev_pol, 1234, &visited);

    assert_eq!(ev_pol.calls(), 0, "policy_weight=0 では policy を呼ばないこと");
    assert!(!zero.policy_changed);
    assert_eq!(zero.action, base.action);
    assert_eq!(zero.q, base.q);
    assert_eq!(zero.line, base.line);
}

#[test]
fn policy_weight_reranks_action_keeps_q_and_updates_consensus_line() {
    let mut env_base = non_lethal_env();
    let visited = HashSet::new();
    let ev_none = CountingPolicyEval::new(None);
    let base = analyze_with(&mut env_base, &test_cfg(0.0), &Belief::Oracle, &ev_none, 2026, &visited);
    assert_eq!(base.lethal_worlds, 0);
    assert!(base.q.len() >= 2, "複数の候補手がある局面が必要");

    // q の最善手とは別の候補手を選ぶ
    let alt = base
        .q
        .iter()
        .map(|&(a, _)| a)
        .find(|&a| a != base.action)
        .expect("別候補手が見つかるはず");

    // alt に強いロジットを置き、policy_weight で確実に逆転させる
    let mut logits = vec![0.0f32; ACTION_SIZE];
    logits[alt as usize] = 40.0;

    let mut env_pol = non_lethal_env();
    let ev_pol = CountingPolicyEval::new(Some(logits.clone()));
    let weighted = analyze_with(&mut env_pol, &test_cfg(0.2), &Belief::Oracle, &ev_pol, 2026, &visited);

    assert_eq!(ev_pol.calls(), 1, "自分の最初の手で 1 回だけ policy を呼ぶこと");
    assert_eq!(weighted.action, alt, "q + policy_weight * log_softmax の最善手に切り替わること");
    assert!(weighted.policy_changed, "q 最善手から変わったことを記録すること");
    assert_eq!(weighted.q, base.q, "返す q は元の値のまま変えないこと");
    assert_eq!(weighted.line.first(), Some(&alt), "consensus_line に選び直した手が渡ること");

    // 同じ最善手 (base.action) を推したときは手が変わらず policy_changed == false
    let mut same_logits = vec![0.0f32; ACTION_SIZE];
    same_logits[base.action as usize] = 40.0;
    let mut env_same = non_lethal_env();
    let ev_same = CountingPolicyEval::new(Some(same_logits));
    let same = analyze_with(&mut env_same, &test_cfg(0.2), &Belief::Oracle, &ev_same, 2026, &visited);
    assert_eq!(ev_same.calls(), 1);
    assert_eq!(same.action, base.action);
    assert!(!same.policy_changed);
    assert_eq!(same.q, base.q);
}

#[test]
fn policy_weight_skipped_when_lethal_worlds_positive() {
    let mut env_base = lethal_env();
    let visited = HashSet::new();
    let ev_none = CountingPolicyEval::new(None);
    let base = analyze_with(&mut env_base, &test_cfg(0.0), &Belief::Oracle, &ev_none, 999, &visited);
    assert!(base.lethal_worlds > 0, "リーサルが証明される盤面であること");
    assert_ne!(base.action, 0, "リーサル手は END_TURN ではないはず");

    // END_TURN に極端に強いロジット＋巨大な policy_weight を与えてもリーサル時は足さない
    let mut logits = vec![-20.0f32; ACTION_SIZE];
    logits[0] = 100.0;
    let mut env_pol = lethal_env();
    let ev_pol = CountingPolicyEval::new(Some(logits));
    let out = analyze_with(&mut env_pol, &test_cfg(10.0), &Belief::Oracle, &ev_pol, 999, &visited);

    assert_eq!(out.lethal_worlds, base.lethal_worlds);
    assert_eq!(ev_pol.calls(), 0, "lethal_worlds > 0 のときは policy を呼ばないこと");
    assert_eq!(out.action, base.action, "リーサル手を維持すること");
    assert!(!out.policy_changed);
    assert_eq!(out.q, base.q);
    assert_eq!(out.line, base.line);
}
