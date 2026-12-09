use swb_core::bundle::load_bundle;
use swb_core::engine::{Engine, GameConfig};
use swb_core::fingerprint::Fp;
use swb_core::state::{BoardCard, CardOrigin, Command, FaithGrantedAbility, Unit};
use swb_core::types::{FaithTrigger, Trigger};

#[test]
fn nested_faith_super_evolution_keeps_hand_listener() {
    let b = load_bundle(concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")).unwrap();
    let source = b.card(10614120).unwrap();
    let lymaga = b.card(10214120).unwrap();
    let fencer = b.card(10212120).unwrap();
    let cfg = GameConfig {
        starting_player: Some(0),
        enable_mulligan: false,
        ..GameConfig::official()
    };
    let mut e = Engine::new(vec![source; 40], vec![lymaga; 40], 2, 2, 7, cfg);
    e.reset(Some(7));
    let grant = &b.operations_for(source.card_id, Trigger::Fanfare)[0].faith_operations[1];
    e.pm(0).faiths[0]
        .granted_abilities
        .push(FaithGrantedAbility {
            ability_id: grant.faith_ability_id.clone().unwrap(),
            trigger: FaithTrigger::FollowerEvolved,
            operations: grant.faith_operations.clone(),
            granted_sequence: 1,
        });
    e.pm(0).turns_started = 10;
    let fighter = e.state.allocate_entity_id();
    e.pm(0).board.push(BoardCard::Unit(Unit::summon(
        lymaga,
        fighter,
        CardOrigin::Deck,
        None,
    )));
    for _ in 0..2 {
        let id = e.state.allocate_entity_id();
        e.pm(1).board.push(BoardCard::Unit(Unit::summon(
            lymaga,
            id,
            CardOrigin::Deck,
            None,
        )));
    }
    let id = e.state.allocate_entity_id();
    e.pm(0).hand.push(Engine::make_hand_card(
        fencer,
        id,
        CardOrigin::Deck,
        None,
        &[],
    ));
    e.pm(0).hand_entity_ids.push(id);
    assert_eq!(e.p(0).hand.last().unwrap().current_cost(), 2);
    let before = e.p(1).health;
    e.apply(&Command::SuperEvolve {
        player_index: 0,
        unit_id: fighter,
    });
    let fp = Fp { e: &e }.fingerprint();
    assert_eq!(
        fp["internals"]["suspended_event_state"]
            .as_array()
            .map(Vec::len),
        Some(2),
        "both nested continuations must be captured"
    );
    let mut fresh = e.clone();
    fresh.reset(Some(7));
    assert!(Fp { e: &fresh }.fingerprint()["internals"]["suspended_event_state"].is_null());
    let mut choices = 0;
    while let Some(request) = e.state.pending_choice.as_ref() {
        assert!(choices < 8, "choices failed to settle");
        let c = Command::Choose {
            player_index: request.player_index,
            option_id: request.options[0].option_id.clone(),
        };
        e.apply(&c);
        choices += 1;
    }
    assert_eq!(choices, 2);
    assert_eq!(e.p(1).health, before - 1);
    assert_eq!(e.p(0).hand.last().unwrap().current_cost(), 1);
    assert!(e.state.event_queue.is_empty());
}
