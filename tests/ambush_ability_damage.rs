//! Ambush (潜行): lost when the follower attacks or deals damage with its own ability.
//! Taking damage, or damage dealt by another card's ability (including an emblem whose
//! trigger event was caused by the ambush follower), does not remove it.
use swb_core::bundle::load_bundle;
use swb_core::engine::{Engine, GameConfig};
use swb_core::kw::Rt;
use swb_core::state::{BoardCard, CardOrigin, Command, Unit};

const GOLIATH: i64 = 10001130; // 激震的歌利亚 4/5 守护, vanilla filler
const NINJA_MASTER: i64 = 10221120; // 暗斗的忍者大师 4/5 printed 潜行, no abilities
const BETA: i64 = 90073120; // 毁灭创造物β: own turn end, 3 damage to enemy leader
const APOLLO: i64 = 10102110; // 迸发的光明·阿波罗: evolve, 1 damage to all enemy followers
const WALTZ: i64 = 10123120; // 沉默的狙击手·瓦路兹: fanfare 5 damage; enhance_6 +2/+2 and 潜行
const GILDARIA_EMBLEM: &str = "gildaria_anathema_attunement"; // own follower summoned -> 1 to enemy leader

fn bundle_path() -> &'static str {
    concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")
}

fn engine(seed: u64) -> Engine {
    let b = load_bundle(bundle_path()).unwrap();
    let filler = b.card(GOLIATH).unwrap();
    let cfg = GameConfig { starting_player: Some(0), enable_mulligan: false, ..GameConfig::official() };
    let mut e = Engine::new(vec![filler; 40], vec![filler; 40], 0, 0, seed, cfg);
    e.reset(Some(seed));
    e
}

fn put(e: &mut Engine, pi: i64, card_id: i64, grant_ambush: bool) -> i64 {
    let b = load_bundle(bundle_path()).unwrap();
    let id = e.state.allocate_entity_id();
    let mut u = Unit::summon(b.card(card_id).unwrap(), id, CardOrigin::Deck, None).with_oid(id as u64);
    if grant_ambush {
        u.add_keyword(Rt::Ambush, "permanent", None);
    }
    e.pm(pi).board.push(BoardCard::Unit(u));
    id
}

fn to_hand(e: &mut Engine, pi: i64, card_id: i64) -> i64 {
    let b = load_bundle(bundle_path()).unwrap();
    let hid = e.state.allocate_entity_id();
    e.pm(pi).hand.push(Engine::make_hand_card(b.card(card_id).unwrap(), hid, CardOrigin::Deck, None, &[]));
    e.pm(pi).hand_entity_ids.push(hid);
    (e.p(pi).hand.len() - 1) as i64
}

fn unit(e: &Engine, pi: i64, id: i64) -> &Unit {
    e.p(pi)
        .board
        .iter()
        .find_map(|b| match b {
            BoardCard::Unit(u) if u.entity_id == id => Some(u),
            _ => None,
        })
        .expect("unit still on board")
}

fn unit_by_card(e: &Engine, pi: i64, card_id: i64) -> &Unit {
    e.p(pi)
        .board
        .iter()
        .find_map(|x| match x {
            BoardCard::Unit(u) if u.definition.card_id == card_id => Some(u),
            _ => None,
        })
        .expect("card on board")
}

fn settle(e: &mut Engine, prefer: Option<i64>) {
    let mut n = 0;
    while let Some(req) = e.state.pending_choice.as_ref() {
        assert!(n < 8, "choices failed to settle");
        let opt = req
            .options
            .iter()
            .find(|o| prefer.is_some() && o.entity_id == prefer)
            .unwrap_or(&req.options[0]);
        let c = Command::Choose { player_index: req.player_index, option_id: opt.option_id.clone() };
        e.apply(&c);
        n += 1;
    }
}

#[test]
fn turn_end_ability_damage_removes_ambush_of_its_source_only() {
    let mut e = engine(31);
    let beta = put(&mut e, 0, BETA, true);
    let ninja = put(&mut e, 0, NINJA_MASTER, false);
    e.stabilize();
    assert!(unit(&e, 0, beta).ambush_active);
    assert!(unit(&e, 0, ninja).ambush_active);
    let before = e.p(1).health;
    e.apply(&Command::EndTurn { player_index: 0 });
    settle(&mut e, None);
    assert_eq!(e.p(1).health, before - 3, "β turn-end damage resolved");
    assert!(!unit(&e, 0, beta).ambush_active, "dealing ability damage removes 潜行");
    assert!(unit(&e, 0, ninja).ambush_active, "an ally without a damage ability keeps 潜行");
}

#[test]
fn evolve_ability_damage_removes_ambush_but_taking_damage_does_not() {
    let mut e = engine(37);
    let apollo = put(&mut e, 0, APOLLO, true);
    let own_ninja = put(&mut e, 0, NINJA_MASTER, false);
    let enemy_ninja = put(&mut e, 1, NINJA_MASTER, false);
    e.pm(0).turns_started = 10;
    e.pm(0).evolution_points = 2;
    e.stabilize();
    assert!(unit(&e, 0, apollo).ambush_active);
    e.apply(&Command::Evolve { player_index: 0, unit_id: apollo });
    settle(&mut e, None);
    assert!(unit(&e, 0, apollo).evolved);
    assert_eq!(unit(&e, 1, enemy_ninja).health, 4, "evolve AoE hit the enemy ambush follower");
    assert!(!unit(&e, 0, apollo).ambush_active, "evolve damage by the ambush follower removes 潜行");
    assert!(unit(&e, 1, enemy_ninja).ambush_active, "taking damage keeps 潜行");
    assert!(unit(&e, 0, own_ninja).ambush_active, "another follower's ability damage does not touch 潜行");
}

#[test]
fn enhanced_waltz_keeps_ambush_gained_after_its_fanfare_damage() {
    let mut e = engine(41);
    let enemy = put(&mut e, 1, GOLIATH, false);
    let hand_index = to_hand(&mut e, 0, WALTZ);
    e.pm(0).max_mana = 6;
    e.pm(0).mana = 6;
    e.stabilize();
    e.apply(&Command::PlayCard { player_index: 0, hand_index, mode_id: "enhance_6".into() });
    settle(&mut e, Some(enemy));
    assert!(!e.p(1).board.iter().any(|x| x.entity_id() == enemy), "5 fanfare damage destroyed the 4/5");
    let waltz = unit_by_card(&e, 0, WALTZ);
    assert_eq!(waltz.attack, 4);
    assert!(waltz.ambush_active, "潜行 granted after the damage step is kept");
}

#[test]
fn emblem_damage_triggered_by_summoning_an_ambush_follower_keeps_ambush() {
    // The emblem frame's source_entity_id is the event source (the summoned follower);
    // the damage is the emblem's, not the follower's own ability.
    let b = load_bundle(bundle_path()).unwrap();
    let mut e = engine(43);
    let def = *b.emblem_def(GILDARIA_EMBLEM).unwrap();
    let src = b.card(def.source_card_id).unwrap();
    e.add_emblem_to_player(0, def, src);
    let hand_index = to_hand(&mut e, 0, NINJA_MASTER);
    e.pm(0).max_mana = 5;
    e.pm(0).mana = 5;
    e.stabilize();
    let before = e.p(1).health;
    e.apply(&Command::PlayCard { player_index: 0, hand_index, mode_id: "normal".into() });
    settle(&mut e, None);
    assert_eq!(e.p(1).health, before - 1, "emblem dealt 1 damage on summon");
    assert!(unit_by_card(&e, 0, NINJA_MASTER).ambush_active, "emblem damage does not remove 潜行");
}
