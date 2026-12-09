//! What the opponent learns from a fusion.
//! Artifact fusion shows the materials and the resulting artifact; any other
//! fusion only names the card that fused, never the sacrificed cards.
//! The fusing card is public from then on; hidden materials are redrawn by
//! determinization and do not count as revealed.

use std::collections::HashMap;

use swb_core::bundle::{bundle, load_bundle, Card};
use swb_core::engine::{Engine, GameConfig};
use swb_core::env::Env;
use swb_core::search::determinize::{determinize, revealed, Belief};
use swb_core::search::rng::Rng;
use swb_core::state::CardOrigin;

const FUSER: i64 = 10933110; // 陶醉的才女: fuses any card
const MAT_A: i64 = 10032120; // 魔焰毁灭者
const MAT_B: i64 = 10032310; // 魔爆
const KEEP: i64 = 10031110; // 闪光魔法剑士 (deck filler)
const FUTURE_CORE: i64 = 90071210; // 未来核心: fuses artifact amulets, becomes 攻击创造物
const PAST_CORE: i64 = 90071220; // 过往核心
const ATTACK_ARTIFACT: i64 = 90072110; // 攻击创造物
const MAMMOTH: i64 = 10002120;

fn card(id: i64) -> Card {
    bundle().card(id).unwrap()
}

fn env() -> Env {
    load_bundle(concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")).unwrap();
    let mut deck_a = vec![card(FUSER), card(MAT_A), card(MAT_B)];
    deck_a.resize(40, card(KEEP));
    let deck_b = vec![card(MAMMOTH); 40];
    let cfg = GameConfig { starting_player: Some(0), enable_mulligan: false, ..GameConfig::official() };
    let mut core = Engine::new(deck_a.clone(), deck_b.clone(), 3, 0, 11, cfg);
    core.reset(Some(11));
    let mut env = Env::new(deck_a, 3, deck_b, 0, 11);
    env.core = core;
    env
}

/// Entity id of `card_id` in player 0's hand, drawing it from the deck if needed.
fn to_hand(env: &mut Env, card_id: i64, origin: CardOrigin) -> i64 {
    if origin == CardOrigin::Deck {
        if let Some(h) = env.core.p(0).hand.iter().find(|h| h.definition.card_id == card_id) {
            return h.entity_id;
        }
        let p = env.core.pm(0);
        let di = p.deck.iter().position(|d| d.card.card_id == card_id).expect("card in deck");
        p.deck.remove(di);
    }
    let eid = env.core.state.allocate_entity_id();
    let h = Engine::make_hand_card(card(card_id), eid, origin, None, &[]);
    let p = env.core.pm(0);
    p.hand.push(h);
    p.hand_entity_ids.push(eid);
    eid
}

fn fuse(env: &mut Env, fuser: i64, mats: &[i64]) {
    env.core.begin_fusion(fuser);
    let opts = mats.iter().map(|m| format!("hand:{m}")).chain(["fusion:confirm".to_string()]);
    for opt in opts {
        let req = env.core.state.pending_choice.clone().expect("fusion choice pending");
        env.core.resolve_fusion_choice(&opt, req);
    }
}

fn pool_belief() -> Belief {
    let pool: Vec<Card> =
        bundle().cards.iter().filter(|c| c.class_id == 3 && c.is_collectible).flat_map(|c| [c, c, c]).collect();
    Belief::Pool(HashMap::from([(3, pool)]))
}

#[test]
fn fusion_names_the_fuser_but_hides_sacrifices() {
    let mut env = env();
    let f = to_hand(&mut env, FUSER, CardOrigin::Deck);
    let a = to_hand(&mut env, MAT_A, CardOrigin::Deck);
    let b = to_hand(&mut env, MAT_B, CardOrigin::Deck);
    fuse(&mut env, f, &[a, b]);

    let p = env.core.p(0);
    let fc = p.hand.iter().find(|h| h.entity_id == f).unwrap();
    assert!(fc.public_known, "the fusing card is shown to the opponent");
    assert_eq!(p.fusion_materials.len(), 2);

    let rev = revealed(&env, 0);
    assert_eq!(rev.get(&FUSER), Some(&1), "the fusing card counts as revealed");
    assert_eq!(rev.get(&MAT_A), None, "sacrificed cards are not revealed");
    assert_eq!(rev.get(&MAT_B), None, "sacrificed cards are not revealed");

    let belief = pool_belief();
    let mut rng = Rng::new(5);
    let mut leaked = 0;
    for _ in 0..30 {
        let w = determinize(&env, 1, &belief, &mut rng);
        let wp = w.core.p(0);
        let wf = wp.hand.iter().find(|h| h.entity_id == f).unwrap();
        assert_eq!(wf.definition.card_id, FUSER, "public fusing card keeps its identity");
        let mats: Vec<i64> = wp.fusion_materials.iter().map(|m| m.definition.card_id).collect();
        assert_eq!(mats.len(), 2);
        if mats == [MAT_A, MAT_B] {
            leaked += 1;
        }
    }
    assert!(leaked < 3, "hidden materials must be redrawn, kept true identity {leaked}/30 times");
}

#[test]
fn artifact_fusion_shows_result_and_materials() {
    let mut env = env();
    let f = to_hand(&mut env, FUTURE_CORE, CardOrigin::Token);
    let m = to_hand(&mut env, PAST_CORE, CardOrigin::Token);
    fuse(&mut env, f, &[m]);

    let fc = env.core.p(0).hand.iter().find(|h| h.entity_id == f).unwrap();
    assert_eq!(fc.definition.card_id, ATTACK_ARTIFACT);
    assert!(fc.public_known, "the resulting artifact is shown to the opponent");

    let belief = pool_belief();
    let mut rng = Rng::new(9);
    for _ in 0..10 {
        let w = determinize(&env, 1, &belief, &mut rng);
        let wp = w.core.p(0);
        assert_eq!(wp.hand.iter().find(|h| h.entity_id == f).unwrap().definition.card_id, ATTACK_ARTIFACT);
        assert_eq!(wp.fusion_materials[0].definition.card_id, PAST_CORE, "artifact materials stay public");
    }
}
