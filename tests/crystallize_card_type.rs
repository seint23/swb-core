//! A follower played with Crystallize (结晶) is an amulet on the board, so
//! event filters on `card_type` must see "护符", not the printed "随从".
use swb_core::bundle::load_bundle;
use swb_core::engine::{Engine, GameConfig};
use swb_core::state::{Amulet, BoardCard, CardOrigin, Command, CostModifier};

const RESEARCH_FACILITY: i64 = 10332210; // 护符: 己方打出费用变动的随从时 抽1张, 倒数-1
const MIRACLE_BUNNY: i64 = 10962120; // 随从 3费, 结晶_1 (倒数3; 仅在法力不足原费用时可选)

/// Plays the bunny (cost modified 3 -> 2) in `mode_id` with the facility on
/// board and `mana` available; returns how many cards player 0 drew.
fn draws_after_play(mode_id: &'static str, mana: i64) -> usize {
    let b = load_bundle(concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")).unwrap();
    let facility = b.card(RESEARCH_FACILITY).unwrap();
    let bunny = b.card(MIRACLE_BUNNY).unwrap();
    let filler = b.card(90021120).unwrap(); // 铁甲骑士
    let cfg = GameConfig { starting_player: Some(0), enable_mulligan: false, ..GameConfig::official() };
    let mut e = Engine::new(vec![filler; 40], vec![filler; 40], 2, 2, 11, cfg);
    e.reset(Some(11));
    {
        let p = e.pm(0);
        p.mana = mana;
        p.max_mana = 10;
        p.turns_started = 10;
    }
    let fid = e.state.allocate_entity_id();
    let mut a = Amulet::new(facility, fid, CardOrigin::Deck).with_oid(fid as u64);
    a.countdown = Some(5);
    e.pm(0).board.push(BoardCard::Amulet(a));
    let id = e.state.allocate_entity_id();
    let mut hc = Engine::make_hand_card(bunny, id, CardOrigin::Deck, None, &[]);
    hc.cost_modifiers.push(CostModifier { modifier_id: 1, mode: "subtract", amount: 1, duration: "permanent", expires_for_player: None });
    e.pm(0).hand.push(hc);
    e.pm(0).hand_entity_ids.push(id);
    let deck_before = e.p(0).deck.len();
    let hand_index = e.p(0).hand.len() as i64 - 1;
    e.apply(&Command::PlayCard { player_index: 0, hand_index, mode_id: mode_id.into() });
    assert!(e.state.pending_choice.is_none());
    let expect = if mode_id == "normal" { "随从" } else { "护符" };
    assert_eq!(e.p(0).board.last().unwrap().effective_card_type(), expect);
    deck_before - e.p(0).deck.len()
}

#[test]
fn normal_play_is_a_follower_play() {
    assert_eq!(draws_after_play("normal", 10), 1, "control: a cost-changed follower play triggers the facility");
}

#[test]
fn crystallize_play_is_not_a_follower_play() {
    assert_eq!(draws_after_play("crystallize_1", 1), 0, "a crystallized follower enters as an amulet");
}
