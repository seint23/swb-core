//! Spellboost timing for a played spell (feedback #3; verified live V22/V23/V24).
//!
//! Real-client verified order:
//! 1. Playing a spell applies its +1 play Spellboost to cards ALREADY in hand
//!    BEFORE the spell's own text resolves (so cards drawn by the spell do NOT
//!    receive the play +1).
//! 2. Returning a hand card to the deck preserves its Spellboost count (V24).
//! 3. Together, these satisfy the official Over Dimension (10134310) Q&A:
//!    cards in hand before Over Dimension get +1 before being shuffled into the
//!    deck (keeping their count), and if redrawn by the "draw 5" they then get
//!    the text's +5 (e.g. 4 + 1 + 5 = 10 -> cost 0); fresh cards that started
//!    in the deck receive only the text's +5 (not 1 + 5 = 6).
use swb_core::bundle::load_bundle;
use swb_core::engine::{Engine, GameConfig};
use swb_core::state::{CardOrigin, Command, DeckEntry};

const FILLER: i64 = 10001110; // 不屈的剑斗士, plain 2-cost follower
const OVER_DIMENSION: i64 = 10134310; // 超越次元
const BLAZE_DESTROYER: i64 = 10032120; // 魔焰毁灭者, cost 10, -1 per Spellboost
const STORM_BLAST: i64 = 10131320; // 暴风破, X = 2 + Spellboost count
const SLAVE_CALL: i64 = 10731310; // 召唤仆从, draw 2 + earth sigil
const TETRA_LATICA: i64 = 10834110; // 坦忒拉&拉缇卡, X = Spellboost count

fn engine() -> Engine {
    let b = load_bundle(concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")).unwrap();
    let filler = b.card(FILLER).unwrap();
    let cfg = GameConfig { starting_player: Some(0), enable_mulligan: false, ..GameConfig::official() };
    let mut e = Engine::new(vec![filler; 40], vec![filler; 40], 3, 3, 11, cfg);
    e.reset(Some(11));
    let p = e.pm(0);
    p.hand.clear();
    p.hand_entity_ids.clear();
    p.max_mana = 10;
    p.mana = 10;
    e
}

fn put_hand(e: &mut Engine, card_id: i64, spellboost: i64) -> i64 {
    let b = load_bundle(concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")).unwrap();
    let id = e.state.allocate_entity_id();
    let mut hc = Engine::make_hand_card(b.card(card_id).unwrap(), id, CardOrigin::Deck, None, &[]);
    hc.spellboost_count = spellboost;
    e.pm(0).hand.push(hc);
    e.pm(0).hand_entity_ids.push(id);
    id
}

/// Deck order is bottom..top; `deck.pop()` draws the last entry first.
fn set_deck(e: &mut Engine, ids: &[i64]) {
    let b = load_bundle(concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")).unwrap();
    e.pm(0).deck = ids.iter().map(|&c| DeckEntry::plain(b.card(c).unwrap())).collect();
}

fn play(e: &mut Engine, entity_id: i64) {
    let idx = e.p(0).hand_entity_ids.iter().position(|&x| x == entity_id).unwrap();
    e.apply(&Command::PlayCard { player_index: 0, hand_index: idx as i64, mode_id: "normal".into() });
    assert!(e.state.pending_choice.is_none());
}

fn counts_of(e: &Engine, card_id: i64) -> Vec<i64> {
    e.p(0).hand.iter().filter(|c| c.card_id() == card_id).map(|c| c.spellboost_count).collect()
}

#[test]
fn draw_spell_does_not_spellboost_cards_it_drew() {
    // Verified live (V22, cpu seq=18): casting 召唤仆从 boosts cards already in
    // hand (+1), while newly drawn cards remain at 0 Spellboost.
    let mut e = engine();
    set_deck(&mut e, &[FILLER, FILLER, FILLER, TETRA_LATICA, BLAZE_DESTROYER]);
    let held = put_hand(&mut e, BLAZE_DESTROYER, 0);
    let spell = put_hand(&mut e, SLAVE_CALL, 0);
    play(&mut e, spell);

    let hand = &e.p(0).hand;
    assert_eq!(hand.len(), 3);
    let held_card = hand.iter().find(|c| c.entity_id == held).unwrap();
    assert_eq!(held_card.spellboost_count, 1);
    assert_eq!(held_card.current_cost(), 9);
    let drawn_blaze = hand.iter().find(|c| c.card_id() == BLAZE_DESTROYER && c.entity_id != held).unwrap();
    assert_eq!(drawn_blaze.spellboost_count, 0);
    assert_eq!(drawn_blaze.current_cost(), 10);
    assert_eq!(counts_of(&e, TETRA_LATICA), vec![0]);
}

#[test]
fn over_dimension_fresh_deck_cards_get_text_five_only() {
    // Verified live (V23): fresh deck cards drawn by Over Dimension were not in
    // hand when the spell was played, so they receive only the text's +5.
    let mut e = engine();
    set_deck(&mut e, &[FILLER, FILLER, FILLER, STORM_BLAST, BLAZE_DESTROYER]);
    let od = put_hand(&mut e, OVER_DIMENSION, 18);
    assert_eq!(e.p(0).hand[0].current_cost(), 0);
    play(&mut e, od);

    assert_eq!(e.p(0).hand.len(), 5);
    assert!(e.p(0).deck.is_empty());
    assert_eq!(counts_of(&e, BLAZE_DESTROYER), vec![5]);
    let blaze = e.p(0).hand.iter().find(|c| c.card_id() == BLAZE_DESTROYER).unwrap();
    assert_eq!(blaze.current_cost(), 5);
    assert_eq!(counts_of(&e, STORM_BLAST), vec![5]); // X = 2 + 5 = 7
}

/// Official Q&A case verbatim (V23 + V24):
/// Blaze Destroyer (4 boosts, cost 6) -> +1 play = 5 -> shuffled keeping 5 ->
/// redrawn -> +5 text = 10 (cost 0).
/// Storm Blast (2 boosts, X 4) -> +1 play = 3 -> shuffled keeping 3 ->
/// redrawn -> +5 text = 8 (X 10).
#[test]
fn over_dimension_official_qa_returned_cards_keep_boosts() {
    let mut e = engine();
    set_deck(&mut e, &[FILLER, FILLER, FILLER]);
    let od = put_hand(&mut e, OVER_DIMENSION, 18);
    put_hand(&mut e, BLAZE_DESTROYER, 4); // cost 6
    put_hand(&mut e, STORM_BLAST, 2); // X 4
    play(&mut e, od);
    assert_eq!(e.p(0).hand.len(), 5);
    assert_eq!(counts_of(&e, BLAZE_DESTROYER), vec![10]);
    let blaze = e.p(0).hand.iter().find(|c| c.card_id() == BLAZE_DESTROYER).unwrap();
    assert_eq!(blaze.current_cost(), 0);
    assert_eq!(counts_of(&e, STORM_BLAST), vec![8]); // X = 2 + 8 = 10
}

/// Verified live (V24, private seq=119): a card boosted in hand (e.g. cost 2 ->
/// +1 play -> cost 1) and returned to the deck keeps its Spellboost count even
/// if it stays in the deck and is redrawn later by another card.
#[test]
fn returned_hand_card_retains_spellboost_in_deck_until_later_draw() {
    let mut e = engine();
    // Large enough deck so Blaze Destroyer may stay in deck, or draw all remaining.
    set_deck(&mut e, &[FILLER; 10]);
    let od = put_hand(&mut e, OVER_DIMENSION, 18);
    put_hand(&mut e, BLAZE_DESTROYER, 8); // cost 2 -> +1 play -> 9 (cost 1) before shuffle
    play(&mut e, od);

    let in_hand = e.p(0).hand.iter().find(|c| c.card_id() == BLAZE_DESTROYER);
    if let Some(hc) = in_hand {
        // Redrawn immediately by Over Dimension: 8 + 1 (play) + 5 (text) = 14 (cost 0)
        assert_eq!(hc.spellboost_count, 14);
        assert_eq!(hc.current_cost(), 0);
    } else {
        // Still in deck: must preserve 9 Spellboosts (cost 1) until drawn later
        let de = e.p(0).deck.iter().find(|d| d.card.card_id == BLAZE_DESTROYER).unwrap();
        assert_eq!(de.mods.as_ref().unwrap().spellboost_count, 9);
        assert_eq!(de.cost(), 1);
        // Move to top and draw it
        let pos = e.p(0).deck.iter().position(|d| d.card.card_id == BLAZE_DESTROYER).unwrap();
        let entry = e.pm(0).deck.remove(pos);
        e.pm(0).deck.push(entry);
        e.draw(0);
        let redrawn = e.p(0).hand.last().unwrap();
        assert_eq!(redrawn.card_id(), BLAZE_DESTROYER);
        assert_eq!(redrawn.spellboost_count, 9);
        assert_eq!(redrawn.current_cost(), 1);
    }
}
