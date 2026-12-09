use swb_core::bundle::load_bundle;
use swb_core::engine::{Engine, GameConfig};
use swb_core::state::{Amulet, BoardCard, CardOrigin, DeathCause, Unit};

#[test]
fn death_batch_keeps_original_positions_around_survivor_and_banish() {
    let b = load_bundle(concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")).unwrap();
    let mammoth = b.card(10002120).unwrap();
    let banishing = b.card(90051130).unwrap();
    let church = b.card(10161210).unwrap();
    let cfg = GameConfig { starting_player: Some(0), enable_mulligan: false, ..GameConfig::official() };
    let mut e = Engine::new(vec![mammoth; 40], vec![mammoth; 40], 0, 0, 23, cfg);
    e.reset(Some(23));
    let mut ids = Vec::new();
    for (c, lethal) in [(mammoth, true), (mammoth, false), (banishing, true), (mammoth, true)] {
        let id = e.state.allocate_entity_id();
        ids.push(id);
        let mut unit = Unit::summon(c, id, CardOrigin::Deck, None).with_oid(id as u64);
        if lethal { unit.health = 0; }
        e.pm(0).board.push(BoardCard::Unit(unit));
    }
    let aid = e.state.allocate_entity_id();
    let mut amulet = Amulet::new(church, aid, CardOrigin::Deck).with_oid(aid as u64);
    amulet.pending_destroy = true;
    amulet.countdown = Some(0);
    e.pm(1).board.push(BoardCard::Amulet(amulet));
    e.begin_last_words_deferral();
    e.stabilize();
    let batch = e.state.death_queue.last().unwrap();
    let actual: Vec<_> = batch.records.iter().map(|r| (r.owner, r.entity_id, r.board_position, r.cause)).collect();
    assert_eq!(actual, [
        (0, ids[0], 0, DeathCause::ZeroHealth),
        (0, ids[3], 3, DeathCause::ZeroHealth),
        (1, aid, 0, DeathCause::CountdownExpired),
    ]);
    assert_eq!(e.p(0).board.len(),1);
    assert_eq!(e.p(0).board[0].entity_id(),ids[1]);
    assert!(!e.p(0).graveyard.iter().any(|c| c.entity_id == ids[2]));
    assert_eq!(e.deferred_death_batches.len(),1);
}
