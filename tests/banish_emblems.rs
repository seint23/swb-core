use swb_core::bundle::load_bundle;
use swb_core::engine::{Engine, GameConfig};
use swb_core::state::{BoardCard, CardOrigin, Command, Unit};

const GOLIATH: i64 = 10001130; // 激震的歌利亚 4/5 vanilla 守护
const BAHAMUT: i64 = 10804110; // 阿尔比昂巴哈姆特: 模式(3) 使所有纹章消失
const WITCH: i64 = 10532110; // 失眠女巫: 纹章谢幕曲 = 对所有随从造成3点伤害; 进化时 破坏自己的纹章
const BELIAL: i64 = 10454120; // 狡诈的堕天司·彼列: 纹章谢幕曲 = 对敌方主战者造成20点伤害
const WANDERER: i64 = 11074120; // 次元异客: 纹章谢幕曲 = 召唤次元异客

fn engine(seed: u64) -> (Engine, &'static swb_core::bundle::Bundle) {
    let b = load_bundle(concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")).unwrap();
    let filler = b.card(GOLIATH).unwrap();
    let cfg = GameConfig { starting_player: Some(0), enable_mulligan: false, ..GameConfig::official() };
    let mut e = Engine::new(vec![filler; 40], vec![filler; 40], 0, 0, seed, cfg);
    e.reset(Some(seed));
    (e, b)
}

fn push_unit(e: &mut Engine, pi: i64, card: swb_core::bundle::Card) -> i64 {
    let id = e.state.allocate_entity_id();
    e.pm(pi).board.push(BoardCard::Unit(Unit::summon(card, id, CardOrigin::Deck, None).with_oid(id as u64)));
    id
}

fn unit_health(e: &Engine, pi: i64, id: i64) -> i64 {
    match e.p(pi).board.iter().find(|x| x.entity_id() == id) {
        Some(BoardCard::Unit(u)) => u.health,
        _ => panic!("unit {id} missing"),
    }
}

#[test]
fn bahamut_banishing_emblems_does_not_fire_emblem_last_words() {
    let (mut e, b) = engine(41);
    let goliath = b.card(GOLIATH).unwrap();
    // Own 失眠女巫 crest (LW: 3 to all followers); enemy 彼列 crest (LW: 20 to its enemy leader = us)
    // and enemy 次元异客 crest (LW: summon).
    e.add_emblem_to_player(0, *b.emblem_def("insomniac_witch").unwrap(), b.card(WITCH).unwrap());
    e.add_emblem_to_player(1, *b.emblem_def("belial_archangel_of_cunning").unwrap(), b.card(BELIAL).unwrap());
    e.add_emblem_to_player(1, *b.emblem_def("dimensional_wanderer").unwrap(), b.card(WANDERER).unwrap());
    e.resolve_event_queue();
    assert_eq!(e.p(0).emblems.len(), 1);
    assert_eq!(e.p(1).emblems.len(), 2);
    let enemy_unit = push_unit(&mut e, 1, goliath);

    let hid = e.state.allocate_entity_id();
    e.pm(0).hand.push(Engine::make_hand_card(b.card(BAHAMUT).unwrap(), hid, CardOrigin::Deck, None, &[]));
    e.pm(0).hand_entity_ids.push(hid);
    e.pm(0).max_mana = 10;
    e.pm(0).mana = 10;
    let hand_index = e.p(0).hand.len() as i64 - 1;
    let (own_hp, enemy_hp, enemy_board) = (e.p(0).health, e.p(1).health, e.p(1).board.len());

    e.apply(&Command::PlayCard { player_index: 0, hand_index, mode_id: "normal".into() });
    let req = e.state.pending_choice.as_ref().expect("Bahamut mode choice");
    assert!(req.options.iter().any(|o| &*o.option_id == "choose_one:banish_emblems"));
    e.apply(&Command::Choose { player_index: 0, option_id: "choose_one:banish_emblems".into() });

    assert!(e.state.pending_choice.is_none());
    assert!(!e.terminated(), "彼列 crest banished: its 20-damage 谢幕曲 must not fire");
    assert!(e.p(0).emblems.is_empty() && e.p(1).emblems.is_empty(), "all crests banished");
    assert_eq!(e.p(0).health, own_hp);
    assert_eq!(e.p(1).health, enemy_hp);
    // 失眠女巫 crest LW (3 to all followers) must not fire.
    let bahamut = e.p(0).board.iter().find(|x| x.definition().card_id == BAHAMUT).expect("Bahamut on board").entity_id();
    assert_eq!(unit_health(&e, 0, bahamut), 13);
    assert_eq!(unit_health(&e, 1, enemy_unit), 5);
    // 次元异客 crest LW (summon) must not fire.
    assert_eq!(e.p(1).board.len(), enemy_board);
    assert!(e.state.effect_stack.is_empty());
}

#[test]
fn destroying_own_witch_crest_on_evolve_still_fires_its_last_words() {
    // Pins the destroy path (「破坏自己的『纹章：失眠女巫』」 = remove_emblem) which must keep firing 谢幕曲.
    let (mut e, b) = engine(42);
    let goliath = b.card(GOLIATH).unwrap();
    e.add_emblem_to_player(0, *b.emblem_def("insomniac_witch").unwrap(), b.card(WITCH).unwrap());
    e.resolve_event_queue();
    let witch = push_unit(&mut e, 0, b.card(WITCH).unwrap());
    let enemy_unit = push_unit(&mut e, 1, goliath);
    e.pm(0).turns_started = 10;
    e.pm(0).evolution_points = 2;
    e.apply(&Command::Evolve { player_index: 0, unit_id: witch });
    assert!(e.state.pending_choice.is_none());
    assert!(e.p(0).emblems.is_empty(), "witch crest destroyed on evolve");
    assert_eq!(unit_health(&e, 1, enemy_unit), 5 - 3, "crest 谢幕曲 deals 3 to all followers");
    assert_eq!(unit_health(&e, 0, witch), 3 + 2 - 3);
}
