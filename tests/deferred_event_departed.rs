use swb_core::bundle::load_bundle;
use swb_core::engine::{Engine, GameConfig};
use swb_core::state::{BoardCard, CardOrigin, Command, FaithInstance, HandCard, StatModifier, Unit};

fn make_engine() -> (Engine, &'static swb_core::bundle::Bundle) {
    let b = load_bundle(concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")).unwrap();
    let filler = b.card(10002120).unwrap();
    let cfg = GameConfig { starting_player: Some(0), enable_mulligan: false, ..GameConfig::official() };
    let mut e = Engine::new(vec![filler; 40], vec![filler; 40], 2, 3, 42, cfg);
    e.reset(Some(42));
    e.pm(0).mana = 10;
    e.pm(0).max_mana = 10;
    e.pm(0).hand.clear();
    e.pm(0).hand_entity_ids.clear();
    (e, b)
}

fn add_zero_hp_squad_leader_to_hand(e: &mut Engine, b: &'static swb_core::bundle::Bundle) {
    // 10723110: 響爪の分班長 (5コス 3/2、ファンファーレ: ナイト3体召喚 + 2択モード選択)
    // 手札に health_delta = -2 の修正が付いている状態で出すと、ファンファーレ途中で
    // zero_health により場を離れ(departed)、モード選択の pending_choice で apply() が返る。
    let squad_leader = b.card(10723110).unwrap();
    let eid = e.state.allocate_entity_id();
    let mut hc = HandCard::new(squad_leader, eid);
    let mid = e.allocate_modifier_id();
    hc.add_stat_modifier(StatModifier {
        modifier_id: mid,
        attack_delta: 4,
        health_delta: -2,
        duration: "permanent",
        expires_for_player: None,
    });
    e.pm(0).hand.push(hc);
    e.pm(0).hand_entity_ids.push(eid);
}

#[test]
fn prune_departed_preserves_deferred_event_source_across_fanfare_choice_with_board_listener() {
    let (mut e, b) = make_engine();
    // 10824120: 焦がれし炎将・マーズ (味方 follower_summoned で event_card_filter_matches を呼ぶ)
    let mars = b.card(10824120).unwrap();
    let mars_eid = e.state.allocate_entity_id();
    let mars_oid = e.new_oid();
    let mars_unit = Unit::summon(mars, mars_eid, CardOrigin::Deck, None).with_oid(mars_oid);
    e.pm(0).board.push(BoardCard::Unit(mars_unit));

    add_zero_hp_squad_leader_to_hand(&mut e, b);

    // 1. 響爪の分班長をプレイ -> ファンファーレ途中で体力0破壊され、モード選択待ちで返る
    e.apply(&Command::PlayCard { player_index: 0, hand_index: 0, mode_id: "normal".into() });
    let req = e.state.pending_choice.as_ref().expect("mode choice should be pending");
    assert_eq!(req.options.len(), 2);
    assert!(!e.state.effect_stack.is_empty());
    assert!(!e.state.effect_stack[0].deferred_events.is_empty());

    // 2. 両方の選択肢とも、deferred_events 解決時に triggers.rs:480 で panic しないこと
    for opt in &req.options {
        let mut branch = e.clone();
        branch.apply(&Command::Choose { player_index: 0, option_id: opt.option_id.clone() });
        assert!(branch.state.pending_choice.is_none());
    }
}

#[test]
fn prune_departed_preserves_deferred_event_source_across_fanfare_choice_with_faith_listener() {
    let (mut e, b) = make_engine();
    // 10634120 の信仰 (eld_crystals) は follower_summoned に event_filter を持つ
    let faith_def = b.faith_for(10634120).unwrap();
    let fid = e.state.allocate_entity_id();
    let fseq = e.pm(0).next_faith_sequence;
    e.pm(0).next_faith_sequence += 1;
    e.pm(0).faiths.push(FaithInstance {
        definition: faith_def,
        entity_id: fid,
        controller: 0,
        created_sequence: fseq,
        value: 0,
        granted_abilities: vec![],
        next_granted_ability_sequence: 1,
        mode_selection_bonus: 0,
    });

    add_zero_hp_squad_leader_to_hand(&mut e, b);

    e.apply(&Command::PlayCard { player_index: 0, hand_index: 0, mode_id: "normal".into() });
    let opt_id = e.state.pending_choice.as_ref().expect("mode choice should be pending").options[0].option_id.clone();

    e.apply(&Command::Choose { player_index: 0, option_id: opt_id });
    assert!(e.state.pending_choice.is_none());
}
