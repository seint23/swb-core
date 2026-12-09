use swb_core::bundle::load_bundle;
use swb_core::engine::{Engine, GameConfig, StartOpts};
use swb_core::refs::{OpRef, Ops};
use swb_core::state::{BoardCard, CardOrigin, Unit};
use swb_core::types::{EffectKind, Trigger};

const JASPER: i64 = 10273110; // 暗狱的余晖·贾丝珀: evolve grants 「不会被能力破坏」 (only grant op in bundle)
const MAMMOTH: i64 = 10002120;

fn bundle_path() -> &'static str {
    concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")
}

fn setup() -> (Engine, OpRef, u64) {
    let b = load_bundle(bundle_path()).unwrap();
    let jasper = b.card(JASPER).unwrap();
    let mammoth = b.card(MAMMOTH).unwrap();
    let grant = b.operations_for(JASPER, Trigger::Evolve)[2].clone();
    assert_eq!(grant.kind, EffectKind::GrantEffectDestroyImmunity);
    let cfg = GameConfig { starting_player: Some(0), enable_mulligan: false, ..GameConfig::official() };
    let mut e = Engine::new(vec![mammoth; 40], vec![mammoth; 40], 0, 0, 31, cfg);
    e.reset(Some(31));
    let idx = e.queue_effects(jasper, None, Ops::default(), 0, "进化时", StartOpts::default());
    let fid = e.state.effect_stack[idx].fid;
    (e, grant, fid)
}

fn push_unit(e: &mut Engine, owner: i64) -> i64 {
    let b = load_bundle(bundle_path()).unwrap();
    let id = e.state.allocate_entity_id();
    let u = Unit::summon(b.card(MAMMOTH).unwrap(), id, CardOrigin::Deck, None).with_oid(id as u64);
    e.pm(owner).board.push(BoardCard::Unit(u));
    id
}

#[test]
fn board_grant_does_not_panic_and_blocks_effect_destroy() {
    let (mut e, grant, fid) = setup();
    let control = push_unit(&mut e, 0);
    let target = push_unit(&mut e, 0);
    // Before the fix this panics with EngineError::Internal("AttributeError: ... 'name'").
    e.execute_effect(&grant, fid, Some(target));
    assert!(e.find_unit(target).effect_destroy_immunity);
    assert!(!e.find_unit(control).effect_destroy_immunity);
    assert!(!e.attempt_effect_destroy_unit(target, 1, None, None));
    assert!(e.find_unit(target).health > 0);
    assert!(e.attempt_effect_destroy_unit(control, 1, None, None));
    assert_eq!(e.find_unit(control).health, 0);
}

// Exercises the combat.rs hunk; drop this test if only the exec6.rs hunk is adopted.
#[test]
fn board_grant_after_silence_still_protects() {
    let (mut e, grant, fid) = setup();
    let target = push_unit(&mut e, 0);
    e.find_unit_mut(target).remove_all_abilities();
    e.execute_effect(&grant, fid, Some(target));
    assert!(e.find_unit(target).printed_abilities_removed);
    assert!(!e.attempt_effect_destroy_unit(target, 1, None, None));
    // A silence after the grant still removes it.
    e.find_unit_mut(target).remove_all_abilities();
    assert!(e.attempt_effect_destroy_unit(target, 1, None, None));
}

#[test]
fn hand_grant_unchanged() {
    let b = load_bundle(bundle_path()).unwrap();
    let (mut e, grant, fid) = setup();
    let id = e.state.allocate_entity_id();
    e.pm(0).hand.push(Engine::make_hand_card(b.card(MAMMOTH).unwrap(), id, CardOrigin::Deck, None, &[]));
    e.pm(0).hand_entity_ids.push(id);
    e.execute_effect(&grant, fid, Some(id));
    assert!(e.p(0).hand.last().unwrap().effect_destroy_immunity);
}
