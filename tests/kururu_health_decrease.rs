//! Regression tests for:
//! - V25: 10314110 不弑的继承者·库露露 (`follower_stats_decreased` + `health_decreased: true`)
//!   verified live in `cpu-v25` seq=784->796: normal damage does not heal,
//!   attack-only debuff must not heal, defense reduction (+2/-2 or -0/-2) heals
//!   +1 once per turn.
//! - Bonus: 10763210 海蚀三叉戟 can be played and activated on an empty enemy board.
use swb_core::bundle::load_bundle;
use swb_core::engine::{Engine, GameConfig};
use swb_core::state::{BoardCard, CardOrigin, Command, Unit};
use swb_core::types::{EffectKind, Op, OpRef, Ops, TargetKind};

const FILLER: i64 = 10001110; // 不屈的剑斗士
const KURURU: i64 = 10314110; // 不弑的继承者·库露露
const GILNELISE: i64 = 10304120; // 涸绝的显现·吉尔内莉莎 (+2/-2)
const FAIRY: i64 = 90011110; // 1/1 妖精
const MAMMOTH: i64 = 10002120; // 10/10 猛犸象
const TRIDENT: i64 = 10763210; // 海蚀三叉戟

fn base_engine() -> Engine {
    let b = load_bundle(concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")).unwrap();
    let filler = b.card(FILLER).unwrap();
    let cfg = GameConfig { starting_player: Some(0), enable_mulligan: false, ..GameConfig::official() };
    let mut e = Engine::new(vec![filler; 40], vec![filler; 40], 1, 7, 17, cfg);
    e.reset(Some(17));
    {
        let p = e.pm(0);
        p.hand.clear();
        p.hand_entity_ids.clear();
        p.max_mana = 10;
        p.mana = 10;
        p.health = 18;
    }
    e
}

fn summon(e: &mut Engine, pi: i64, card_id: i64) -> i64 {
    let b = load_bundle(concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")).unwrap();
    let card = b.card(card_id).unwrap();
    let id = e.state.allocate_entity_id();
    let mut u = Unit::summon(card, id, CardOrigin::Deck, None).with_oid(id as u64);
    u.summoned_this_turn = false;
    u.can_attack = true;
    u.attacks_remaining = 1;
    e.pm(pi).board.push(BoardCard::Unit(u));
    id
}

#[test]
fn kururu_ignores_combat_damage_and_attack_only_debuff_and_heals_once_on_health_debuff() {
    let mut e = base_engine();
    let b = load_bundle(concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")).unwrap();
    let kururu_id = summon(&mut e, 0, KURURU);
    let fairy_id = summon(&mut e, 0, FAIRY);
    let opp_id = summon(&mut e, 1, MAMMOTH);

    // 1. Normal combat damage does not trigger Kururu heal (V25-A).
    e.apply(&Command::Attack { player_index: 0, attacker_id: fairy_id, target_id: Some(opp_id) });
    assert_eq!(e.p(0).health, 18, "normal combat damage must not trigger Kururu");
    assert_eq!(e.find_board_entity(Some(opp_id)).as_unit().unwrap().health, 9);

    // 2. Pure attack debuff (-2/-0) emits FollowerStatsDecreased with health_delta=0
    //    and MUST NOT trigger Kururu (`health_decreased: true` filter).
    let mut atk_debuff = Op::new(EffectKind::BuffUnit, TargetKind::AllEnemyUnits);
    atk_debuff.amount = -2;
    atk_debuff.secondary_amount = 0;
    e.start_effects(
        b.card(KURURU).unwrap(),
        Some(kururu_id),
        Ops::from(vec![OpRef::new(atk_debuff)]),
        0,
        "test-atk-debuff",
        Default::default(),
    );
    assert_eq!(e.p(0).health, 18, "attack-only debuff (-2/-0) must not trigger Kururu");
    assert_eq!(e.find_board_entity(Some(opp_id)).as_unit().unwrap().attack, 8);

    // 3. +2/-2 via Gilnelise decreases enemy health and triggers +1 heal (V25-C).
    let gil_id = e.state.allocate_entity_id();
    e.pm(0).hand.push(Engine::make_hand_card(b.card(GILNELISE).unwrap(), gil_id, CardOrigin::Deck, None, &[]));
    e.pm(0).hand_entity_ids.push(gil_id);
    let hi = e.p(0).hand.len() as i64 - 1;
    e.apply(&Command::PlayCard { player_index: 0, hand_index: hi, mode_id: "normal".into() });
    if let Some(req) = e.state.pending_choice.clone() {
        let opt = req.options.iter().find(|o| o.entity_id == Some(opp_id)).unwrap().option_id.clone();
        e.apply(&Command::Choose { player_index: 0, option_id: opt });
    }
    assert_eq!(e.p(0).health, 19, "+2/-2 health decrease triggers Kururu +1 heal");

    // 4. Second health debuff in the same turn does not heal again (V25-D once per turn).
    let mut hp_debuff = Op::new(EffectKind::BuffUnit, TargetKind::AllEnemyUnits);
    hp_debuff.amount = 0;
    hp_debuff.secondary_amount = -2;
    e.start_effects(
        b.card(KURURU).unwrap(),
        Some(kururu_id),
        Ops::from(vec![OpRef::new(hp_debuff)]),
        0,
        "test-hp-debuff-2",
        Default::default(),
    );
    assert_eq!(e.p(0).health, 19, "Kururu heals at most once per turn");
}

#[test]
fn trident_can_be_played_and_activated_on_empty_enemy_board() {
    let mut e = base_engine();
    let b = load_bundle(concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")).unwrap();
    let tid = e.state.allocate_entity_id();
    e.pm(0).hand.push(Engine::make_hand_card(b.card(TRIDENT).unwrap(), tid, CardOrigin::Deck, None, &[]));
    e.pm(0).hand_entity_ids.push(tid);
    assert!(e.p(1).board.is_empty());

    // Play Trident on empty enemy board.
    e.apply(&Command::PlayCard { player_index: 0, hand_index: 0, mode_id: "normal".into() });
    assert!(e.state.pending_choice.is_none());
    assert_eq!(e.p(0).board.len(), 1);
    let amulet_id = e.p(0).board[0].entity_id();

    // Activate Trident on empty enemy board: allowed and destroys itself.
    assert!(e.can_activate_amulet(amulet_id, 0));
    e.apply(&Command::ActivateAmulet { player_index: 0, amulet_id });
    assert!(e.state.pending_choice.is_none());
    assert!(e.p(0).board.is_empty(), "Trident activation destroys itself even with no enemy follower");
}
