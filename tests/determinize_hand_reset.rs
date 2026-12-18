use std::collections::HashMap;

use swb_core::bundle::load_bundle;
use swb_core::engine::Engine;
use swb_core::env::Env;
use swb_core::kw::Rt;
use swb_core::search::determinize::{determinize, Belief};
use swb_core::search::rng::Rng;
use swb_core::state::{
    CardOrigin, CostModifier, DeckEntry, DeckMods, KeywordModifier, StatModifier,
};

fn build_env_with_modified_opponent_hand() -> (Env, &'static swb_core::bundle::Bundle, i64, i64) {
    let b = load_bundle(concat!(env!("CARGO_MANIFEST_DIR"), "/data/bundle.json")).unwrap();
    // 10723110: 響爪の分班長 (非固有キーワードなし、3/2)
    // 10724110: ギルダリア (フォロワー)
    // 10722310: 無音の包囲 (スペル)
    let filler = b.card(10002120).unwrap();
    let squad = b.card(10723110).unwrap();
    let spell = b.card(10722310).unwrap();
    let mut env = Env::new(vec![filler; 40], 3, vec![squad; 40], 2, 123);
    env.reset(123).unwrap();

    // 相手(席1)の手札先頭(非公開 Deck 由来)に各種変化を付与
    let hidden_eid = env.core.p(1).hand[0].entity_id;
    {
        let mid1 = env.core.allocate_modifier_id();
        let mid2 = env.core.allocate_modifier_id();
        let hc = &mut env.core.pm(1).hand[0];
        hc.add_stat_modifier(StatModifier {
            modifier_id: mid1,
            attack_delta: 4,
            health_delta: -2,
            duration: "permanent",
            expires_for_player: None,
        });
        hc.cost_modifiers.push(CostModifier {
            modifier_id: mid2,
            mode: "subtract",
            amount: 2,
            duration: "permanent",
            expires_for_player: None,
        });
        hc.spellboost_count = 3;
        hc.evolutions_while_in_hand = 2;
        hc.union_burst_gauge_bonus = 1;
        hc.permanent_keywords |= Rt::Storm.bit();
        hc.temporary_keywords.push(KeywordModifier {
            keyword: Rt::Ward,
            duration: "end_of_turn",
            expires_for_player: Some(1),
        });
        hc.removed_keywords |= Rt::Rush.bit();
        hc.printed_keyword_overrides |= Rt::Ward.bit();
        hc.effect_destroy_immunity = true;
        hc.last_words_removed = true;
        hc.fusion_used_turn = Some(1);
    }

    // 公開手札(Token 由来)にも変化を付与: 配り直し対象外なので維持されること
    let token_eid = env.core.append_hand_card(1, DeckEntry::plain(squad), CardOrigin::Token, None);
    {
        let mid = env.core.allocate_modifier_id();
        let last = env.core.pm(1).hand.last_mut().unwrap();
        last.add_stat_modifier(StatModifier {
            modifier_id: mid,
            attack_delta: 1,
            health_delta: 1,
            duration: "permanent",
            expires_for_player: None,
        });
    }

    // 相手(席1)の山札先頭にも DeckMods を付与
    let mid_d = env.core.allocate_modifier_id();
    env.core.pm(1).deck[0] = DeckEntry {
        card: spell,
        mods: Some(Box::new(DeckMods {
            cost_modifiers: vec![CostModifier {
                modifier_id: mid_d,
                mode: "subtract",
                amount: 1,
                duration: "permanent",
                expires_for_player: None,
            }],
            stat_modifiers: vec![],
            spellboost_count: 2,
        })),
    };

    (env, b, hidden_eid, token_eid)
}

#[test]
fn determinize_resets_hidden_hand_and_deck_modifiers_but_keeps_public_hand() {
    let (env, b, hidden_eid, token_eid) = build_env_with_modified_opponent_hand();
    let mut pool_map = HashMap::new();
    // 2: ロイヤル。スペルと別フォロワーを混ぜたプール（adoption 相当）
    pool_map.insert(2, vec![b.card(10722310).unwrap(), b.card(10724110).unwrap(), b.card(10723110).unwrap()]);

    for belief in [Belief::Oracle, Belief::Pool(pool_map)] {
        let mut rng = Rng::new(999);
        let w = determinize(&env, 0, &belief, &mut rng);
        let opp = w.core.p(1);

        // 非公開手札(先頭)は entity_id・origin を保ちつつ、元の変化がすべて外れていること
        let hc = &opp.hand[0];
        assert_eq!(hc.entity_id, hidden_eid);
        assert_eq!(hc.origin, CardOrigin::Deck);
        assert!(hc.stat_modifiers.is_empty());
        assert!(hc.cost_modifiers.is_empty());
        // 手札の枠がいつからあるかで決まる値（spellboost_count / evolutions_while_in_hand）は引き継ぐ
        assert_eq!(hc.spellboost_count, 3);
        assert_eq!(hc.evolutions_while_in_hand, 2);
        assert_eq!(hc.union_burst_gauge_bonus, 0);
        assert_eq!(hc.permanent_keywords, 0);
        assert!(hc.temporary_keywords.is_empty());
        assert_eq!(hc.removed_keywords, 0);
        assert_eq!(hc.restore_removed_keywords, 0);
        assert!(hc.temporary_keyword_removals.is_empty());
        assert!(hc.granted_last_words.is_empty());
        assert!(!hc.effect_destroy_immunity);
        assert!(!hc.last_words_removed);
        assert_eq!(hc.fusion_used_turn, None);

        // 新しい定義に即した初期値（printed_keyword_overrides / sb_reduction / cannot_be_played）になっていること
        let expected = Engine::make_hand_card(hc.definition, hc.entity_id, hc.origin, hc.source_origin, &[]);
        assert_eq!(hc.printed_keyword_overrides, expected.printed_keyword_overrides);
        assert_eq!(hc.spellboost_cost_reduction, expected.spellboost_cost_reduction);
        assert_eq!(hc.cannot_be_played, expected.cannot_be_played);

        // 公開手札(Token)の変化はそのまま残っていること
        let tok = opp.hand.iter().find(|c| c.entity_id == token_eid).unwrap();
        assert_eq!(tok.stat_modifiers.len(), 1);
        assert_eq!(tok.stat_modifiers[0].attack_delta, 1);

        // 配り直した山札に元の DeckMods が残っていないこと
        assert!(opp.deck.iter().all(|d| d.mods.is_none()));
    }

    // Belief::Cheat では元の状態がそのまま保たれること
    let mut rng = Rng::new(999);
    let cheat = determinize(&env, 0, &Belief::Cheat, &mut rng);
    assert_eq!(cheat.core.p(1).hand[0].stat_modifiers.len(), 1);
    assert!(cheat.core.p(1).deck[0].mods.is_some());
}
