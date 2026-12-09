//! #9: the evolve-granted right to attack followers on the turn a follower
//! entered play is a game rule, not a keyword. Removing or expiring any keyword
//! afterwards must not take it away, and must not hand out more than it gives.
use swb_core::bundle::{load_bundle, Bundle};
use swb_core::engine::{Engine, GameConfig};
use swb_core::kw::Rt;
use swb_core::state::{AttackRestriction, BoardCard, CardOrigin, Command, Unit};

const ILANTHRAE: i64 = 10544110; // 约束的《正义》·伊兰翠: Ward; on evolve loses Ward, gains Intimidate
const GOLIATH: i64 = 10001130; // 激震的歌利亚 4/5 Ward
const CENTAUR: i64 = 10021130; // 人马骑士 7/5 Storm
const MAMMOTH: i64 = 10002120; // 商队猛犸象 vanilla, used as a 0/1 enemy body

fn bundle() -> &'static Bundle {
    load_bundle(concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")).unwrap()
}

/// P0 to act on a late turn (evolve and super evolve unlocked), one vanilla enemy follower.
fn setup() -> (Engine, i64) {
    let b = bundle();
    let m = b.card(MAMMOTH).unwrap();
    let cfg = GameConfig { starting_player: Some(0), enable_mulligan: false, ..GameConfig::official() };
    let mut e = Engine::new(vec![m; 40], vec![m; 40], 0, 0, 9, cfg);
    e.reset(Some(9));
    e.pm(0).turns_started = 10;
    e.pm(0).evolution_points = 2;
    e.pm(0).super_evolution_points = 2;
    let enemy = e.state.allocate_entity_id();
    let mut body = Unit::summon(m, enemy, CardOrigin::Deck, None).with_oid(enemy as u64);
    body.set_stats(Some(0), Some(1)); // 0/1: attacks never kill the attacker
    e.pm(1).board.push(BoardCard::Unit(body));
    (e, enemy)
}

/// Puts a follower on P0's board; `fresh` = entered this turn.
fn put(e: &mut Engine, card_id: i64, fresh: bool) -> i64 {
    let c = bundle().card(card_id).unwrap();
    let id = e.state.allocate_entity_id();
    let mut u = Unit::summon(c, id, CardOrigin::Deck, None).with_oid(id as u64);
    Engine::apply_initial_keyword_overrides(&mut u);
    Engine::apply_initial_passives(&mut u);
    u.synchronize_keyword_state();
    if !fresh {
        u.summoned_this_turn = false;
        u.can_attack = true;
        u.rush_only = false;
    }
    e.pm(0).board.push(BoardCard::Unit(u));
    id
}

/// (can attack the enemy follower, can attack the enemy leader) per legal_commands.
fn attacks(e: &mut Engine, uid: i64, enemy: i64) -> (bool, bool) {
    let cmds = e.legal_commands();
    let unit = cmds.iter().any(|c| matches!(c, Command::Attack { attacker_id, target_id: Some(t), .. } if *attacker_id == uid && *t == enemy));
    let leader = cmds.iter().any(|c| matches!(c, Command::Attack { attacker_id, target_id: None, .. } if *attacker_id == uid));
    (unit, leader)
}

#[test]
fn ilanthrae_evolved_on_entry_turn_keeps_follower_attack_after_losing_ward() {
    let (mut e, enemy) = setup();
    let uid = put(&mut e, ILANTHRAE, true);
    assert_eq!(attacks(&mut e, uid, enemy), (false, false));
    e.apply(&Command::Evolve { player_index: 0, unit_id: uid });
    assert!(e.state.pending_choice.is_none());
    let u = e.find_unit(uid);
    assert!(u.evolved && !u.has_rt(Rt::Ward), "evolve ability must have removed Ward");
    assert_eq!(attacks(&mut e, uid, enemy), (true, false), "follower attack kept, leader still locked");
    e.apply(&Command::Attack { player_index: 0, attacker_id: uid, target_id: Some(enemy) });
    assert_eq!(e.find_unit(uid).attacks_remaining, 0);
}

#[test]
fn ilanthrae_super_evolved_on_entry_turn_keeps_follower_attack_after_losing_ward() {
    let (mut e, enemy) = setup();
    let uid = put(&mut e, ILANTHRAE, true);
    e.apply(&Command::SuperEvolve { player_index: 0, unit_id: uid });
    assert!(e.state.pending_choice.is_none());
    let u = e.find_unit(uid);
    assert!(u.super_evolved && !u.has_rt(Rt::Ward));
    assert_eq!(attacks(&mut e, uid, enemy), (true, false));
}

#[test]
fn evolved_entry_turn_follower_survives_removal_expiry_and_ability_loss() {
    let (mut e, enemy) = setup();
    let uid = put(&mut e, GOLIATH, true);
    e.apply(&Command::Evolve { player_index: 0, unit_id: uid });
    assert_eq!(attacks(&mut e, uid, enemy), (true, false));
    // temporary removal, then its expiry
    e.find_unit_mut(uid).remove_keyword(Rt::Ward, "until_end_of_turn", Some(0));
    assert_eq!(attacks(&mut e, uid, enemy), (true, false));
    e.find_unit_mut(uid).expire_keywords("until_end_of_turn", 0);
    assert_eq!(attacks(&mut e, uid, enemy), (true, false));
    // temporary keyword that lapses
    e.find_unit_mut(uid).add_keyword(Rt::Barrier, "until_end_of_turn", Some(0));
    e.find_unit_mut(uid).expire_keywords("until_end_of_turn", 0);
    assert_eq!(attacks(&mut e, uid, enemy), (true, false));
    // loses all abilities: the evolve permission is a rule, not an ability
    e.find_unit_mut(uid).remove_all_abilities();
    assert_eq!(attacks(&mut e, uid, enemy), (true, false));
}

#[test]
fn evolved_storm_follower_losing_storm_falls_back_to_follower_attack() {
    let (mut e, enemy) = setup();
    let uid = put(&mut e, CENTAUR, true);
    e.apply(&Command::Evolve { player_index: 0, unit_id: uid });
    assert_eq!(attacks(&mut e, uid, enemy), (true, true));
    e.find_unit_mut(uid).remove_keyword(Rt::Storm, "permanent", None);
    assert_eq!(attacks(&mut e, uid, enemy), (true, false));
}

#[test]
fn no_over_grant_for_older_unevolved_exhausted_or_restricted_followers() {
    // Follower from an earlier turn: evolve + keyword loss keeps full rights (leader too).
    let (mut e, enemy) = setup();
    let old = put(&mut e, GOLIATH, false);
    e.apply(&Command::Evolve { player_index: 0, unit_id: old });
    e.find_unit_mut(old).remove_keyword(Rt::Ward, "permanent", None);
    assert_eq!(attacks(&mut e, old, enemy), (true, true));

    // Entered this turn, not evolved: keyword loss grants nothing.
    let (mut e, enemy) = setup();
    let fresh = put(&mut e, GOLIATH, true);
    e.find_unit_mut(fresh).remove_keyword(Rt::Ward, "permanent", None);
    assert_eq!(attacks(&mut e, fresh, enemy), (false, false));

    // Evolved, already attacked: keyword loss does not refund the attack.
    let (mut e, enemy) = setup();
    let uid = put(&mut e, GOLIATH, true);
    e.apply(&Command::Evolve { player_index: 0, unit_id: uid });
    e.apply(&Command::Attack { player_index: 0, attacker_id: uid, target_id: Some(enemy) });
    e.find_unit_mut(uid).remove_keyword(Rt::Ward, "permanent", None);
    assert!(!e.find_unit(uid).can_attack);
    assert_eq!(e.find_unit(uid).attacks_remaining, 0);

    // Evolved but "cannot attack": keyword loss does not lift the restriction.
    let (mut e, enemy) = setup();
    let uid = put(&mut e, GOLIATH, true);
    e.apply(&Command::Evolve { player_index: 0, unit_id: uid });
    e.find_unit_mut(uid).add_attack_restriction(AttackRestriction::CannotAttack, "permanent", None);
    e.find_unit_mut(uid).remove_keyword(Rt::Ward, "permanent", None);
    assert_eq!(attacks(&mut e, uid, enemy), (false, false));
}
