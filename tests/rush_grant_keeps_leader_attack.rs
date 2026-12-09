use swb_core::bundle::load_bundle;
use swb_core::engine::{Engine, GameConfig};
use swb_core::kw::Rt;
use swb_core::state::{Amulet, BoardCard, CardOrigin, Command, Unit};

const MAMMOTH: i64 = 10002120; // 商队猛犸象 10/10, no keywords
const GUILD: i64 = 10002210; // 冒险者公会: 【启动】破坏本卡牌。选择自己的战场上的1个随从，使其获得【突进】。

fn engine() -> Engine {
    let b = load_bundle(concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")).unwrap();
    let mammoth = b.card(MAMMOTH).unwrap();
    let cfg = GameConfig { starting_player: Some(0), enable_mulligan: false, ..GameConfig::official() };
    let mut e = Engine::new(vec![mammoth; 40], vec![mammoth; 40], 0, 0, 11, cfg);
    e.reset(Some(11));
    assert_eq!(e.current_player(), 0);
    e
}

fn push_unit(e: &mut Engine, old: bool) -> i64 {
    let b = load_bundle(concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")).unwrap();
    let id = e.state.allocate_entity_id();
    let oid = e.new_oid();
    let mut u = Unit::summon(b.card(MAMMOTH).unwrap(), id, CardOrigin::Deck, None).with_oid(oid);
    if old {
        // State after start_turn for a follower that entered on an earlier turn.
        u.summoned_this_turn = false;
        u.can_attack = true;
        u.rush_only = false;
    }
    e.pm(0).board.push(BoardCard::Unit(u));
    id
}

fn activate_guild_on(e: &mut Engine, target: i64) {
    let b = load_bundle(concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")).unwrap();
    let aid = e.state.allocate_entity_id();
    let oid = e.new_oid();
    e.pm(0).board.push(BoardCard::Amulet(Amulet::new(b.card(GUILD).unwrap(), aid, CardOrigin::Deck).with_oid(oid)));
    e.apply(&Command::ActivateAmulet { player_index: 0, amulet_id: aid });
    let mut n = 0;
    while let Some(req) = e.state.pending_choice.as_ref() {
        assert!(n < 4, "choices failed to settle");
        let opt = req.options.iter().find(|o| o.entity_id == Some(target)).unwrap_or(&req.options[0]);
        let c = Command::Choose { player_index: req.player_index, option_id: opt.option_id.clone() };
        e.apply(&c);
        n += 1;
    }
    assert!(e.find_unit(target).has_rt(Rt::Rush), "guild must grant Rush to the chosen follower");
}

#[test]
fn granting_rush_to_old_follower_keeps_leader_attack() {
    let mut e = engine();
    let uid = push_unit(&mut e, true);
    assert!(e.find_unit(uid).can_attack_leader());
    activate_guild_on(&mut e, uid);
    let u = e.find_unit(uid);
    assert!(!u.rush_only, "Rush must not restrict a follower that could already attack the leader");
    assert!(u.can_attack_leader());
    assert!(u.can_attack_units());
    assert!(e
        .legal_commands()
        .contains(&Command::Attack { player_index: 0, attacker_id: uid, target_id: None }));
}

#[test]
fn granting_rush_to_follower_that_entered_this_turn_is_followers_only() {
    let mut e = engine();
    let uid = push_unit(&mut e, false);
    assert!(!e.find_unit(uid).can_attack);
    activate_guild_on(&mut e, uid);
    let u = e.find_unit(uid);
    assert!(u.can_attack_units());
    assert!(u.rush_only);
    assert!(!u.can_attack_leader());
    assert!(!e
        .legal_commands()
        .contains(&Command::Attack { player_index: 0, attacker_id: uid, target_id: None }));
}

#[test]
fn add_keyword_rush_state_transitions() {
    let b = load_bundle(concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")).unwrap();
    let mammoth = b.card(MAMMOTH).unwrap();

    // Old follower, temporary Rush (e.g. 响爪分队长 mode 1 grants Rush to existing followers).
    let mut old = Unit::summon(mammoth, 1, CardOrigin::Deck, None);
    old.summoned_this_turn = false;
    old.can_attack = true;
    old.rush_only = false;
    old.add_keyword(Rt::Rush, "until_end_of_turn", Some(0));
    assert!(old.can_attack_leader());
    old.expire_keywords("until_end_of_turn", 0);
    assert!(old.can_attack_leader());

    // Old follower that already attacked: Rush restores nothing.
    let mut spent = Unit::summon(mammoth, 2, CardOrigin::Deck, None);
    spent.summoned_this_turn = false;
    spent.can_attack = true;
    spent.consume_attack();
    spent.add_keyword(Rt::Rush, "permanent", None);
    assert!(!spent.can_attack && !spent.rush_only);

    // Fresh follower: Rush -> followers only; Storm then Rush -> leader allowed.
    let mut fresh = Unit::summon(mammoth, 3, CardOrigin::Deck, None);
    fresh.add_keyword(Rt::Rush, "permanent", None);
    assert!(fresh.can_attack_units() && !fresh.can_attack_leader());
    let mut stormy = Unit::summon(mammoth, 4, CardOrigin::Deck, None);
    stormy.add_keyword(Rt::Storm, "permanent", None);
    stormy.add_keyword(Rt::Rush, "permanent", None);
    assert!(stormy.can_attack_leader());
}
