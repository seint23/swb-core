//! A follower played with Accelerate (激奏) is played as a spell, so
//! `card_played` filters on `card_type` must see "法术", not the printed "随从".
use swb_core::bundle::load_bundle;
use swb_core::engine::{Engine, GameConfig};
use swb_core::state::{Amulet, BoardCard, CardOrigin, Command};

const PIRATE_FLAG: i64 = 90021210; // 护符: 己方打出法术时 倒数-1
const ANCIENT_JAILER: i64 = 10901110; // 随从 6费, 激奏_1 (仅在法力不足原费用时可选)

/// Plays the jailer in `mode_id` with `mana`; returns the flag's countdown.
fn flag_countdown_after(mode_id: &'static str, mana: i64) -> Option<i64> {
    let b = load_bundle(concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")).unwrap();
    let flag = b.card(PIRATE_FLAG).unwrap();
    let jailer = b.card(ANCIENT_JAILER).unwrap();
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
    let mut a = Amulet::new(flag, fid, CardOrigin::Deck).with_oid(fid as u64);
    a.countdown = Some(5);
    e.pm(0).board.push(BoardCard::Amulet(a));
    let id = e.state.allocate_entity_id();
    e.pm(0).hand.push(Engine::make_hand_card(jailer, id, CardOrigin::Deck, None, &[]));
    e.pm(0).hand_entity_ids.push(id);
    let hand_index = e.p(0).hand.len() as i64 - 1;
    e.apply(&Command::PlayCard { player_index: 0, hand_index, mode_id: mode_id.into() });
    assert!(e.state.pending_choice.is_none());
    e.find_board_entity(Some(fid)).as_amulet().unwrap().countdown
}

#[test]
fn normal_play_is_not_a_spell_play() {
    assert_eq!(flag_countdown_after("normal", 10), Some(5));
}

#[test]
fn accelerate_play_is_a_spell_play() {
    assert_eq!(flag_countdown_after("accelerate_1", 1), Some(4), "an accelerated follower is played as a spell");
}
