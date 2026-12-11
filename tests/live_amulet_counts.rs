//! Live positions carry the Earth Sigil and Clue counts of amulets on the board.
use swb_core::bundle::load_bundle;
use swb_core::search::live::{build, view, LiveAmulet, LiveBoard, LiveSide, LiveSpec};
use swb_core::state::BoardCard;

const EARTH_SIGIL: i64 = 90031210; // 大地の魔片 (token)
const CAULDRON: i64 = 10031210; // 魔女の錬金釜, a deck card that is an Earth Sigil amulet
const CLUE: i64 = 90001210; // 神域の物証 (token)
const OTHER: i64 = 10072210; // an amulet with neither

fn spec(amulets: Vec<LiveAmulet>) -> LiveSpec {
    load_bundle(concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")).unwrap();
    let side = |board| LiveSide { class_id: 3, hp: 20, turns_started: 5, board, ..Default::default() };
    LiveSpec { me: side(amulets.into_iter().map(LiveBoard::from).collect()), opp: side(vec![]), ..Default::default() }
}

fn counts(spec: &LiveSpec) -> Vec<(i64, i64)> {
    let env = build(spec).unwrap();
    env.core
        .p(0)
        .board
        .iter()
        .map(|b| match b {
            BoardCard::Amulet(a) => (a.earth_sigil_count, a.clue_count),
            _ => panic!("not an amulet"),
        })
        .collect()
}

fn amulet(card: i64, earth_sigils: Option<i64>, clues: Option<i64>) -> LiveAmulet {
    LiveAmulet { card, earth_sigils, clues, ..Default::default() }
}

#[test]
fn given_counts_are_used() {
    let s = spec(vec![amulet(EARTH_SIGIL, Some(6), None), amulet(CLUE, None, Some(3))]);
    assert_eq!(counts(&s), [(6, 0), (0, 3)]);
}

#[test]
fn unread_counts_default_to_one() {
    let s = spec(vec![amulet(CAULDRON, None, None), amulet(CLUE, None, None), amulet(OTHER, None, None)]);
    assert_eq!(counts(&s), [(1, 0), (0, 1), (0, 0)]);
}

#[test]
fn view_round_trips_the_counts() {
    let s = spec(vec![amulet(EARTH_SIGIL, Some(4), None), amulet(CLUE, None, Some(2)), amulet(OTHER, None, None)]);
    let seen = view(&build(&s).unwrap(), 0, 0);
    let json = serde_json::to_string(&seen).unwrap();
    let back: LiveSpec = serde_json::from_str(&json).unwrap();
    assert_eq!(counts(&back), [(4, 0), (0, 2), (0, 0)]);
}

#[test]
fn specs_without_the_fields_still_parse() {
    let b: LiveBoard = serde_json::from_str(r#"{"kind":"amulet","card":90031210,"countdown":null}"#).unwrap();
    assert_eq!(b, LiveBoard::Amulet(amulet(EARTH_SIGIL, None, None)));
}
