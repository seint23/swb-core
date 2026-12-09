//! Drain (吸血/虹吸) rulings:
//! - heals by the combat damage the drain follower deals while attacking on its owner's turn;
//! - overkill counts in full (a 5-attack drain follower killing a 1/1 heals 5);
//! - a consumed barrier means 0 damage dealt, so no heal;
//! - the defender's counter-damage never drains (enemy turn);
//! - effect/ability damage never drains, on the follower path or the leader path.
use swb_core::bundle::{load_bundle, Card};
use swb_core::engine::{DamageType, Engine, GameConfig};
use swb_core::state::{BoardCard, CardOrigin, Command, Unit};

const BAT: i64 = 90051120; // 蝙蝠 1/1 【虹吸】
const KNIGHT: i64 = 90021110; // 骑士 1/1 vanilla
const GOBLIN: i64 = 90001110; // 哥布林 1/2 vanilla
const FIZE: i64 = 10422120; // 如火斗志·菲泽 5/4 vanilla

fn card(id: i64) -> Card {
    let b = load_bundle(concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")).unwrap();
    b.card(id).unwrap()
}

fn engine() -> Engine {
    let goblin = card(GOBLIN);
    let cfg = GameConfig { starting_player: Some(0), enable_mulligan: false, ..GameConfig::official() };
    let mut e = Engine::new(vec![goblin; 40], vec![goblin; 40], 0, 0, 11, cfg);
    e.reset(Some(11));
    assert_eq!(e.current_player(), 0);
    e.pm(0).health = 10;
    e.pm(1).health = 10;
    e
}

fn put(e: &mut Engine, pi: i64, id: i64, stats: Option<(i64, i64)>) -> i64 {
    let eid = e.state.allocate_entity_id();
    let mut u = Unit::summon(card(id), eid, CardOrigin::Deck, None).with_oid(eid as u64);
    if let Some((a, h)) = stats {
        u.attack = a;
        u.health = h;
        u.max_health = h;
    }
    u.can_attack = true;
    u.rush_only = false;
    u.summoned_this_turn = false;
    u.attacks_remaining = 1;
    e.pm(pi).board.push(BoardCard::Unit(u));
    eid
}

#[test]
fn drain_overkill_heals_full_combat_damage() {
    let mut e = engine();
    let bat = put(&mut e, 0, BAT, Some((5, 6)));
    let knight = put(&mut e, 1, KNIGHT, None);
    e.apply(&Command::Attack { player_index: 0, attacker_id: bat, target_id: Some(knight) });
    assert!(!e.p(1).board.iter().any(|c| c.entity_id() == knight), "1/1 must die");
    assert_eq!(e.p(0).health, 15, "5 combat damage into a 1/1 drains 5, not 1");
}

#[test]
fn drain_into_barrier_heals_nothing() {
    let mut e = engine();
    let bat = put(&mut e, 0, BAT, Some((5, 6)));
    let goblin = put(&mut e, 1, GOBLIN, None);
    if let Some(BoardCard::Unit(u)) = e.pm(1).board.iter_mut().find(|c| c.entity_id() == goblin) {
        u.barrier_charges = 1;
    }
    e.apply(&Command::Attack { player_index: 0, attacker_id: bat, target_id: Some(goblin) });
    assert_eq!(e.p(0).health, 10);
}

#[test]
fn defender_counter_damage_does_not_drain() {
    let mut e = engine();
    let fize = put(&mut e, 0, FIZE, None);
    let bat = put(&mut e, 1, BAT, Some((1, 6)));
    e.apply(&Command::Attack { player_index: 0, attacker_id: fize, target_id: Some(bat) });
    let f = e.p(0).board.iter().find(|c| c.entity_id() == fize).unwrap().as_unit().unwrap().health;
    assert_eq!(f, 3, "counter-damage itself is still dealt");
    assert_eq!(e.p(1).health, 10, "drain never triggers on the enemy's turn");
}

#[test]
fn drain_leader_attack_heals_damage_dealt() {
    let mut e = engine();
    let bat = put(&mut e, 0, BAT, Some((3, 1)));
    e.apply(&Command::Attack { player_index: 0, attacker_id: bat, target_id: None });
    assert_eq!(e.p(1).health, 7);
    assert_eq!(e.p(0).health, 13);
}

#[test]
fn effect_damage_from_drain_follower_does_not_drain() {
    let mut e = engine();
    let bat = put(&mut e, 0, BAT, Some((3, 1)));
    let goblin = put(&mut e, 1, GOBLIN, Some((1, 9)));
    e.apply_damage_full(Some(bat), None, 3, DamageType::Effect, 0, None, Some(1));
    assert_eq!(e.p(1).health, 7);
    assert_eq!(e.p(0).health, 10, "leader path: ability damage must not drain");
    e.apply_damage_full(Some(bat), Some(goblin), 3, DamageType::Effect, 0, Some(bat), None);
    assert_eq!(e.p(0).health, 10, "follower path: ability damage must not drain");
}
