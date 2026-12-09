//! Rally (协作) on a played follower's own fanfare evaluates against the
//! pre-play Rally count: neither the follower itself nor copies summoned
//! earlier in the same fanfare count (verified live in V07a/V07b).
use swb_core::bundle::load_bundle;
use swb_core::engine::{Engine, GameConfig};
use swb_core::state::{BoardCard, CardOrigin, Command, Unit};

const SILENT_GILDARIA: i64 = 10224110; // 入场曲 协作_20: 本随从超进化
const ATTUNE_GILDARIA: i64 = 10724110; // 入场曲 协作_20: 获得纹章, 本随从进化
const BUNNY_BARON: i64 = 10824110; // 入场曲 召唤1个自身; 协作_20: 对对手主战者造成4点伤害

/// Plays `card_id` from player 0's hand with the given starting Rally count.
/// Returns (engine, played unit's entity id).
fn play_with_rally(card_id: i64, rally: i64) -> (Engine, i64) {
    let b = load_bundle(concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")).unwrap();
    let card = b.card(card_id).unwrap();
    let filler = b.card(90021120).unwrap(); // 铁甲骑士
    let cfg = GameConfig { starting_player: Some(0), enable_mulligan: false, ..GameConfig::official() };
    let mut e = Engine::new(vec![filler; 40], vec![filler; 40], 2, 2, 11, cfg);
    e.reset(Some(11));
    {
        let p = e.pm(0);
        p.mana = 10;
        p.max_mana = 10;
        p.turns_started = 10;
        p.cooperation = rally;
    }
    let id = e.state.allocate_entity_id();
    e.pm(0).hand.push(Engine::make_hand_card(card, id, CardOrigin::Deck, None, &[]));
    e.pm(0).hand_entity_ids.push(id);
    let hand_index = e.p(0).hand.len() as i64 - 1;
    e.apply(&Command::PlayCard { player_index: 0, hand_index, mode_id: "normal".into() });
    assert!(e.state.pending_choice.is_none());
    // Board starts empty, so the played follower is at index 0.
    let uid = e.p(0).board[0].entity_id();
    (e, uid)
}

fn unit_flags(e: &Engine, uid: i64) -> (bool, bool) {
    let u = e.find_board_entity(Some(uid)).as_unit().unwrap();
    (u.evolved, u.super_evolved)
}

#[test]
fn silent_gildaria_rally19_does_not_count_itself() {
    let (e, uid) = play_with_rally(SILENT_GILDARIA, 19);
    assert_eq!(unit_flags(&e, uid), (false, false), "协作19 + 自身 must not reach 协作20");
    assert_eq!(e.p(0).cooperation, 20, "the follower still enters the Rally count");
}

#[test]
fn silent_gildaria_rally20_super_evolves() {
    let (e, uid) = play_with_rally(SILENT_GILDARIA, 20);
    assert_eq!(unit_flags(&e, uid), (true, true));
}

#[test]
fn attunement_gildaria_rally19_does_not_count_itself() {
    let (e, uid) = play_with_rally(ATTUNE_GILDARIA, 19);
    assert_eq!(unit_flags(&e, uid).0, false);
    assert!(e.p(0).emblems.is_empty(), "no emblem below 协作20");
}

#[test]
fn attunement_gildaria_rally20_evolves_and_gains_emblem() {
    let (e, uid) = play_with_rally(ATTUNE_GILDARIA, 20);
    assert_eq!(unit_flags(&e, uid).0, true);
    assert!(!e.p(0).emblems.is_empty());
}

#[test]
fn bunny_rally18_no_face_damage() {
    let (e, _) = play_with_rally(BUNNY_BARON, 18);
    assert_eq!(e.p(1).health, 20, "18 + summoned copy = 19 < 20; self excluded");
    assert_eq!(e.p(0).cooperation, 20, "self + copy both enter the count");
    assert_eq!(e.p(0).board.len(), 2);
}

#[test]
fn bunny_rally19_copy_summoned_by_fanfare_does_not_count() {
    // Verified live (private-sword2 seq=303->304): Rally=19 -> both Bunny&Baron
    // and its fanfare copy enter (Rally 19->21), yet Rally_20 does NOT trigger.
    let (e, _) = play_with_rally(BUNNY_BARON, 19);
    assert_eq!(e.p(1).health, 20, "pre-play Rally 19 < 20 even after summoning copy");
    assert_eq!(e.p(0).cooperation, 21);
    assert_eq!(e.p(0).board.len(), 2);
}

#[test]
fn bunny_rally20_deals_four_damage() {
    let (e, _) = play_with_rally(BUNNY_BARON, 20);
    assert_eq!(e.p(1).health, 16, "pre-play Rally 20 triggers 4 face damage");
    assert_eq!(e.p(0).cooperation, 22);
    assert_eq!(e.p(0).board.len(), 2);
}

#[test]
fn rally_spell_at_exact_threshold_still_counts_everything() {
    // Spells never enter the field, so no self-exclusion: 带来静寂的拔刀 at
    // exactly 协作10 takes the Rally branch (X = own followers on board).
    let b = load_bundle(concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")).unwrap();
    let spell = b.card(10723310).unwrap();
    let knight = b.card(90021120).unwrap(); // 2/2
    let mammoth = b.card(10002120).unwrap(); // 10/10
    let cfg = GameConfig { starting_player: Some(0), enable_mulligan: false, ..GameConfig::official() };
    let mut e = Engine::new(vec![knight; 40], vec![knight; 40], 2, 2, 11, cfg);
    e.reset(Some(11));
    {
        let p = e.pm(0);
        p.mana = 10;
        p.max_mana = 10;
        p.cooperation = 10;
    }
    for _ in 0..2 {
        let id = e.state.allocate_entity_id();
        e.pm(0).board.push(BoardCard::Unit(Unit::summon(knight, id, CardOrigin::Deck, None).with_oid(id as u64)));
    }
    let mid = e.state.allocate_entity_id();
    e.pm(1).board.push(BoardCard::Unit(Unit::summon(mammoth, mid, CardOrigin::Deck, None).with_oid(mid as u64)));
    let id = e.state.allocate_entity_id();
    e.pm(0).hand.push(Engine::make_hand_card(spell, id, CardOrigin::Deck, None, &[]));
    e.pm(0).hand_entity_ids.push(id);
    let hand_index = e.p(0).hand.len() as i64 - 1;
    e.apply(&Command::PlayCard { player_index: 0, hand_index, mode_id: "normal".into() });
    assert!(e.state.pending_choice.is_none(), "Rally branch has no target prompt");
    assert_eq!(e.find_board_entity(Some(mid)).as_unit().unwrap().health, 8);
}
