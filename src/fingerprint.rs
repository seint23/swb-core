//! `GameEngine.deterministic_fingerprint()` (state / internals / rng parts),
//! emitted as JSON with tuples as arrays. Immutable card definitions are
//! represented by `card_id` and emblem definitions by `emblem_id`.

use serde_json::{json, Map, Value};

use crate::bundle::Card;
use crate::engine::Engine;
use crate::kw::Rt;
use crate::state::*;
use crate::types::*;
use crate::val::{Dict, Val};

fn s(x: &str) -> Value {
    Value::String(x.to_string())
}
fn os(x: &Option<Str>) -> Value {
    match x {
        None => Value::Null,
        Some(v) => s(v),
    }
}
fn oi(x: Option<i64>) -> Value {
    match x {
        None => Value::Null,
        Some(v) => json!(v),
    }
}
fn ob(x: Option<bool>) -> Value {
    match x {
        None => Value::Null,
        Some(v) => json!(v),
    }
}
fn ints(v: &[i64]) -> Value {
    Value::Array(v.iter().map(|&i| json!(i)).collect())
}
fn card(c: Card) -> Value {
    json!(c.card_id)
}
fn origin(o: Option<CardOrigin>) -> Value {
    match o {
        None => Value::Null,
        Some(o) => s(o.as_str()),
    }
}
fn strs(v: &[&str]) -> Value {
    Value::Array(v.iter().map(|x| s(x)).collect())
}

pub fn op_fp(o: &Op) -> Value {
    let ops = |v: &Ops| Value::Array(v.iter().map(|x| op_fp(x)).collect());
    Value::Array(vec![
        s(o.kind.as_str()),
        s(o.target.as_str()),
        json!(o.amount),
        json!(o.secondary_amount),
        oi(o.card_id),
        ints(&o.card_ids),
        json!(o.shuffle),
        match o.empty_deck_outcome {
            None => Value::Null,
            Some(e) => s(e.as_str()),
        },
        os(&o.emblem_id),
        os(&o.keyword),
        Value::Array(o.keywords.iter().map(|k| s(k)).collect()),
        os(&o.restriction),
        Value::Array(o.conditions.iter().map(cond_fp).collect()),
        expr_fp(o.amount_expr.as_ref()),
        expr_fp(o.secondary_expr.as_ref()),
        match o.mode {
            None => Value::Null,
            Some(m) => s(m.as_str()),
        },
        s(o.leader_damage_mode.as_str()),
        s(o.duration.as_str()),
        json!(o.set_attack),
        json!(o.set_health),
        os(&o.target_key),
        json!(o.bind_successful_targets),
        os(&o.condition_target_key),
        ops(&o.earth_rite_operations),
        ops(&o.necromancy_operations),
        os(&o.faith_id),
        os(&o.faith_ability_id),
        os(&o.faith_trigger),
        s(&o.faith_stacking),
        ops(&o.faith_operations),
        oi(o.graveyard_cost_max),
        oi(o.graveyard_cost_min),
        json!(o.graveyard_follower_only),
        os(&o.graveyard_card_type),
        deck_filter_fp(o.deck_filter.as_ref()),
        expr_fp(o.deck_filter_cost_expr.as_ref()),
        board_filter_fp(o.board_filter.as_ref()),
        ops(&o.then_operations),
        ops(&o.else_operations),
        Value::Array(
            o.choose_one_options
                .iter()
                .map(|c| {
                    json!([
                        s(&c.option_id),
                        s(&c.label),
                        Value::Array(c.conditions.iter().map(cond_fp).collect()),
                        ops(&c.operations)
                    ])
                })
                .collect(),
        ),
        json!(o.choose_count),
        os(&o.optional_prompt),
        ops(&o.optional_operations),
        ops(&o.repeat_operations),
        ops(&o.granted_operations),
        Value::Array(
            o.random_choice_options
                .iter()
                .map(|c| json!([s(&c.option_id), s(&c.label), ops(&c.operations)]))
                .collect(),
        ),
        Value::Array(o.random_distribution_operations.iter().map(ops).collect()),
        os(&o.random_choice_history_key),
        s(&o.emblem_remove_mode),
        json!(o.requires_target),
        json!(o.requires_full_target_count),
        json!(o.target_count),
        expr_fp(o.target_count_expr.as_ref()),
        json!(o.allow_duplicate_targets),
        json!(o.exclude_source),
        json!(o.exclude_attack_target),
        hand_filter_fp(o.hand_filter.as_ref()),
        hand_filter_fp(o.history_filter.as_ref()),
        json!(o.distinct_card_names),
        json!(o.highest_base_cost_only),
        json!(o.include_leader),
        match o.candidate_extreme {
            None => Value::Null,
            Some(c) => s(c.as_str()),
        },
        timing(o.turn_end_destroy_timing),
        timing(o.turn_end_banish_timing),
        timing(o.turn_end_ability_timing),
    ])
}

fn timing(t: Option<TurnEndDestroyTiming>) -> Value {
    match t {
        None => Value::Null,
        Some(t) => s(t.as_str()),
    }
}

pub fn cond_fp(c: &Condition) -> Value {
    json!([
        s(c.ctype.as_str()),
        c.value,
        os(&c.keyword),
        os(&c.card_type),
        board_filter_fp(c.board_filter.as_ref()),
        hand_filter_fp(c.card_filter.as_ref()),
        Value::Array(c.conditions.iter().map(cond_fp).collect())
    ])
}

pub fn expr_fp(e: Option<&ValueExpression>) -> Value {
    match e {
        None => Value::Null,
        Some(e) => json!([
            s(e.etype.as_str()),
            e.value,
            os(&e.binding_key),
            hand_filter_fp(e.card_filter.as_ref()),
            board_filter_fp(e.board_filter.as_ref()),
            Value::Array(e.values.iter().map(|v| expr_fp(Some(v))).collect())
        ]),
    }
}

fn deck_filter_fp(f: Option<&DeckFilter>) -> Value {
    match f {
        None => Value::Null,
        Some(f) => json!([
            os(&f.card_type),
            oi(f.class_id),
            os(&f.class_name),
            oi(f.cost_min),
            oi(f.cost_max),
            ints(&f.costs),
            oi(f.card_id),
            ints(&f.card_ids),
            os(&f.card_name),
            oi(f.tribe_id),
            os(&f.tribe_name),
            oi(f.life_min),
            oi(f.life_max)
        ]),
    }
}

fn board_filter_fp(f: Option<&BoardFilter>) -> Value {
    match f {
        None => Value::Null,
        Some(f) => json!([
            os(&f.card_type),
            oi(f.class_id),
            os(&f.class_name),
            oi(f.cost_min),
            oi(f.cost_max),
            oi(f.card_id),
            os(&f.card_name),
            oi(f.tribe_id),
            os(&f.tribe_name),
            os(&f.exclude_tribe_name),
            ob(f.evolved),
            ob(f.super_evolved),
            ob(f.damaged),
            ob(f.attacked_this_turn),
            os(&f.keyword)
        ]),
    }
}

fn hand_filter_fp(f: Option<&HandFilter>) -> Value {
    match f {
        None => Value::Null,
        Some(f) => json!([
            os(&f.card_type),
            oi(f.class_id),
            os(&f.class_name),
            oi(f.cost_min),
            oi(f.cost_max),
            oi(f.card_id),
            ints(&f.exclude_card_ids),
            os(&f.card_name),
            oi(f.tribe_id),
            os(&f.tribe_name),
            os(&f.keyword)
        ]),
    }
}

fn event_filter_fp(f: Option<&EventCardFilter>) -> Value {
    match f {
        None => Value::Null,
        Some(f) => json!([
            os(&f.card_type),
            oi(f.class_id),
            os(&f.class_name),
            oi(f.tribe_id),
            os(&f.tribe_name),
            oi(f.cost_min),
            oi(f.cost_max),
            ints(&f.current_costs),
            oi(f.card_id),
            os(&f.card_name),
            os(&f.keyword),
            ob(f.enhanced),
            ob(f.cost_changed)
        ]),
    }
}

fn cost_mod(m: &CostModifier) -> Value {
    json!([m.modifier_id, s(&m.mode), m.amount, s(&m.duration), oi(m.expires_for_player)])
}
fn stat_mod(m: &StatModifier) -> Value {
    json!([m.modifier_id, m.attack_delta, m.health_delta, s(&m.duration), oi(m.expires_for_player)])
}
fn kw_mod(m: &KeywordModifier) -> Value {
    json!([s(m.keyword.as_str()), s(&m.duration), oi(m.expires_for_player)])
}
fn rt_sorted(mask: crate::kw::RtMask) -> Value {
    strs(&crate::kw::rt_names_sorted(mask))
}
fn ops_list(v: &[Ops]) -> Value {
    Value::Array(v.iter().map(|g| Value::Array(g.iter().map(|o| op_fp(o)).collect())).collect())
}

pub fn deck_entry_fp(e: &DeckEntry) -> Value {
    match &e.mods {
        None => card(e.card),
        Some(m) => {
            let mut v = json!({
                "zone_type": "DeckCard",
                "definition": card(e.card),
                "current_cost": e.cost(),
                "attack": oi(e.attack()),
                "life": oi(e.life()),
                "cost_modifiers": Value::Array(m.cost_modifiers.iter().map(cost_mod).collect()),
                "stat_modifiers": Value::Array(m.stat_modifiers.iter().map(stat_mod).collect()),
            });
            if m.spellboost_count != 0 {
                v.as_object_mut().unwrap().insert("spellboost_count".into(), json!(m.spellboost_count));
            }
            v
        }
    }
}

pub fn hand_fp(c: &HandCard) -> Value {
    let mut v = json!({
        "zone_type": "HandCard",
        "definition": card(c.definition),
        "entity_id": c.entity_id,
        "current_cost": c.current_cost(),
        "spellboost_count": c.spellboost_count,
        "spellboost_cost_reduction": c.spellboost_cost_reduction,
        "cannot_be_played": c.cannot_be_played,
        "origin": s(c.origin.as_str()),
        "source_origin": origin(c.source_origin),
        "cost_modifiers": Value::Array(c.cost_modifiers.iter().map(cost_mod).collect()),
        "stat_modifiers": Value::Array(c.stat_modifiers.iter().map(stat_mod).collect()),
        "fused_material_ids": ints(&c.fused_material_ids),
        "fusion_used_turn": oi(c.fusion_used_turn),
        "evolutions_while_in_hand": c.evolutions_while_in_hand,
        "union_burst_gauge_bonus": c.union_burst_gauge_bonus,
        "effective_keywords": strs(&c.effective_keywords()),
        "printed_keyword_overrides": rt_sorted(c.printed_keyword_overrides),
        "permanent_keywords": rt_sorted(c.permanent_keywords),
        "temporary_keywords": Value::Array(c.temporary_keywords.iter().map(kw_mod).collect()),
        "removed_keywords": rt_sorted(c.removed_keywords),
        "temporary_keyword_removals": Value::Array(c.temporary_keyword_removals.iter().map(|m| json!([s(m.keyword.as_str()), s(&m.duration), m.expires_for_player])).collect()),
        "granted_last_words": ops_list(&c.granted_last_words),
        "effect_destroy_immunity": c.effect_destroy_immunity,
    });
    // Pack 9/10 keys appear only when non-default (old fingerprints unchanged).
    if c.last_words_removed {
        v.as_object_mut().unwrap().insert("last_words_removed".into(), json!(true));
    }
    v
}

fn timings(mask: u8) -> Value {
    let mut v = vec![];
    // sorted by value: "opponent_turn" < "owner_turn"
    if mask & TIMING_OPPONENT != 0 {
        v.push(s("opponent_turn"));
    }
    if mask & TIMING_OWNER != 0 {
        v.push(s("owner_turn"));
    }
    Value::Array(v)
}

fn history(h: &[(Str, Vec<i64>)]) -> Value {
    let mut v: Vec<&(Str, Vec<i64>)> = h.iter().collect();
    v.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.cmp(&b.1)));
    Value::Array(v.iter().map(|(k, ids)| json!([s(k), ints(ids)])).collect())
}

pub fn board_fp(e: &BoardCard) -> Value {
    let mut m = Map::new();
    let (zt, def, eid, org, so, fused) = match e {
        BoardCard::Unit(u) => ("Unit", u.definition, u.entity_id, u.origin, u.source_origin, &u.fused_material_ids),
        BoardCard::Amulet(a) => ("Amulet", a.definition, a.entity_id, a.origin, a.source_origin, &a.fused_material_ids),
    };
    m.insert("zone_type".into(), s(zt));
    m.insert("definition".into(), card(def));
    m.insert("entity_id".into(), json!(eid));
    m.insert("origin".into(), s(org.as_str()));
    m.insert("source_origin".into(), origin(so));
    m.insert("fused_material_ids".into(), ints(fused));
    match e {
        BoardCard::Unit(u) => {
            let ins = |m: &mut Map<String, Value>, k: &str, v: Value| {
                m.insert(k.into(), v);
            };
            ins(&mut m, "attack", json!(u.attack));
            ins(&mut m, "health", json!(u.health));
            ins(&mut m, "max_health", json!(u.max_health));
            ins(&mut m, "base_attack", json!(u.base_attack));
            ins(&mut m, "base_health", json!(u.base_health));
            ins(&mut m, "can_attack", json!(u.can_attack));
            ins(&mut m, "attacks_remaining", json!(u.attacks_remaining));
            ins(&mut m, "attacks_per_turn", json!(u.attacks_per_turn()));
            ins(
                &mut m,
                "attack_capacity_modifiers",
                Value::Array(
                    u.attack_capacity_modifiers
                        .iter()
                        .map(|x| json!([x.attacks_per_turn, s(&x.duration), oi(x.expires_for_player)]))
                        .collect(),
                ),
            );
            ins(&mut m, "evolved", json!(u.evolved));
            ins(&mut m, "super_evolved", json!(u.super_evolved));
            ins(&mut m, "super_evolved_turn", oi(u.super_evolved_turn));
            ins(&mut m, "rush_only", json!(u.rush_only));
            ins(&mut m, "barrier_charges", json!(u.barrier_charges));
            ins(&mut m, "ambush_active", json!(u.ambush_active));
            ins(&mut m, "summoned_this_turn", json!(u.summoned_this_turn));
            ins(&mut m, "permanent_keywords", rt_sorted(u.permanent_keywords));
            ins(&mut m, "temporary_keywords", Value::Array(u.temporary_keywords.iter().map(kw_mod).collect()));
            ins(&mut m, "removed_keywords", rt_sorted(u.removed_keywords));
            if u.restore_removed_keywords != 0 {
                ins(&mut m, "restore_removed_keywords", rt_sorted(u.restore_removed_keywords));
            }
            ins(
                &mut m,
                "temporary_keyword_removals",
                Value::Array(
                    u.temporary_keyword_removals
                        .iter()
                        .map(|x| {
                            json!([s(x.keyword.as_str()), s(&x.duration), x.expires_for_player, x.restore_barrier_charge, x.restore_ambush])
                        })
                        .collect(),
                ),
            );
            ins(&mut m, "stat_modifiers", Value::Array(u.stat_modifiers.iter().map(stat_mod).collect()));
            ins(
                &mut m,
                "attack_restrictions",
                Value::Array(
                    u.attack_restrictions
                        .iter()
                        .map(|x| json!([s(x.restriction.as_str()), s(&x.duration), oi(x.expires_for_player)]))
                        .collect(),
                ),
            );
            ins(
                &mut m,
                "targeting_restrictions",
                Value::Array(
                    u.targeting_restrictions
                        .iter()
                        .map(|x| json!([s(x.restriction.as_str()), s(&x.duration), oi(x.expires_for_player)]))
                        .collect(),
                ),
            );
            ins(&mut m, "printed_abilities_removed", json!(u.printed_abilities_removed));
            ins(&mut m, "last_words_removed", json!(u.last_words_removed));
            ins(&mut m, "granted_last_words", ops_list(&u.granted_last_words));
            ins(&mut m, "effect_destroy_immunity", json!(u.effect_destroy_immunity));
            ins(&mut m, "turn_end_destroy_timings", timings(u.turn_end_destroy_timings));
            ins(&mut m, "turn_end_banish_timings", timings(u.turn_end_banish_timings));
            ins(
                &mut m,
                "granted_turn_end_abilities",
                Value::Array(
                    u.granted_turn_end_abilities
                        .iter()
                        .map(|g| json!([s(g.timing.as_str()), Value::Array(g.operations.iter().map(|o| op_fp(o)).collect())]))
                        .collect(),
                ),
            );
            ins(&mut m, "random_choice_history", history(&u.random_choice_history));
        }
        BoardCard::Amulet(a) => {
            m.insert("countdown".into(), oi(a.countdown));
            m.insert("play_mode_id".into(), os(&a.play_mode_id));
            m.insert("earth_sigil_count".into(), json!(a.earth_sigil_count));
            m.insert("entered_turn".into(), json!(a.entered_turn));
            m.insert("activated_turn".into(), oi(a.activated_turn));
            m.insert("pending_destroy".into(), json!(a.pending_destroy));
            if a.clue_count != 0 || a.definition.has_ability(crate::kw::AbilityKeyword::Clue) {
                m.insert("clue_count".into(), json!(a.clue_count));
            }
        }
    }
    Value::Object(m)
}

fn fusion_fp(m: &FusionMaterial) -> Value {
    json!([card(m.definition), m.entity_id, m.owner, m.consumed_sequence, m.fused_into_entity_id, s(m.origin.as_str()), origin(m.source_origin), ints(&m.inherited_material_ids)])
}

fn graveyard_fp(g: &GraveyardCard) -> Value {
    json!([card(g.definition), g.entity_id, g.owner, g.entered_sequence, s(&g.entry_cause), g.derived, s(g.origin.as_str()), g.token, origin(g.source_origin)])
}

fn destroyed_follower_fp(r: &DestroyedFollowerRecord) -> Value {
    json!([card(r.definition), r.owner, r.death_sequence, s(r.cause.as_str()), r.derived, r.token, s(r.origin.as_str()), origin(r.source_origin), r.destroyed_turn])
}

fn destroyed_amulet_fp(r: &DestroyedAmuletRecord) -> Value {
    json!([
        card(r.definition),
        r.owner,
        r.death_sequence,
        s(r.cause.as_str()),
        r.derived,
        r.token,
        s(r.origin.as_str()),
        origin(r.source_origin),
        r.destroyed_turn,
        os(&r.play_mode_id),
        oi(r.summon_countdown)
    ])
}

fn follower_entry_fp(r: &FollowerEntryRecord) -> Value {
    json!([card(r.definition), r.owner, r.entry_sequence, r.entered_turn, s(&r.entry_cause)])
}

pub fn death_record_fp(r: Option<&DeathRecord>) -> Value {
    let r = match r {
        None => return Value::Null,
        Some(r) => r,
    };
    let mut kws: Vec<&str> = r.effective_keywords.iter().map(|k| &**k).collect();
    kws.sort();
    let mut value = json!([
        r.owner,
        r.entity_id,
        r.card_id,
        s(&r.card_name),
        s(&r.card_type),
        card(r.definition),
        s(r.cause.as_str()),
        oi(r.source_player),
        oi(r.source_entity_id),
        r.board_position,
        r.allows_last_words,
        strs(&kws),
        oi(r.attack),
        oi(r.health),
        r.evolved,
        r.super_evolved,
        Value::Array(r.granted_last_words.iter().flat_map(|g| g.iter().map(|o| op_fp(o))).collect())
    ]);
    // The extra field distinguishes a granted-only record without changing old fingerprints.
    if r.allows_last_words != r.allows_printed_last_words {
        value.as_array_mut().unwrap().push(json!(r.allows_printed_last_words));
    }
    value
}

pub fn death_batch_fp(b: Option<&DeathBatch>) -> Value {
    match b {
        None => Value::Null,
        Some(b) => json!([b.batch_id, Value::Array(b.records.iter().map(|r| death_record_fp(Some(r))).collect())]),
    }
}

fn emblem_fp(e: &EmblemInstance) -> Value {
    let mut ac = e.activation_counts.clone();
    ac.sort();
    let mut once = e.once_per_turn_used.clone();
    once.sort();
    json!({
        "emblem_id": s(&e.emblem_id),
        "definition": s(&e.definition.emblem_id),
        "entity_id": e.entity_id,
        "controller": e.controller,
        "created_sequence": e.created_sequence,
        "countdown": oi(e.countdown),
        "countdown_before": oi(e.countdown_before),
        "activation_counts": Value::Array(ac.iter().map(|(k, v)| json!([k, v])).collect()),
        "random_choice_history": history(&e.random_choice_history),
        "once_per_turn_used": ints(&once),
    })
}

fn faith_fp(f: &FaithInstance) -> Value {
    json!([
        s(f.faith_id()),
        f.source_card_id(),
        f.entity_id,
        f.controller,
        f.created_sequence,
        f.value,
        f.definition.initial_value,
        Value::Array(
            f.definition
                .triggers
                .iter()
                .map(|t| json!([s(t.trigger.as_str()), t.amount, event_filter_fp(t.event_filter.as_ref())]))
                .collect()
        ),
        Value::Array(
            f.granted_abilities
                .iter()
                .map(|a| json!([s(&a.ability_id), s(a.trigger.as_str()), a.granted_sequence, Value::Array(a.operations.iter().map(|o| op_fp(o)).collect())]))
                .collect()
        ),
        f.next_granted_ability_sequence,
        f.mode_selection_bonus
    ])
}

fn player_fp(e: &Engine, p: &PlayerState) -> Value {
    let mut m = json!({
        "class_id": p.class_id,
        "class_name": s(&p.class_name),
        "health": p.health,
        "max_health": p.max_health,
        "max_mana": p.max_mana,
        "mana": p.mana,
        "extra_pp_available": p.extra_pp_available,
        "extra_pp_uses": p.extra_pp_uses,
        "extra_pp_refresh_done": p.extra_pp_refresh_done,
        "extra_pp_active_turn": oi(p.extra_pp_active_turn),
        "fatigue": p.fatigue,
        "empty_deck_outcome": s(p.empty_deck_outcome.as_str()),
        "evolution_points": p.evolution_points,
        "super_evolution_points": p.super_evolution_points,
        "turns_started": p.turns_started,
        "evolved_this_turn": p.evolved_this_turn,
        "super_evolved_this_turn": p.super_evolved_this_turn,
        "followers_evolved_this_match": p.followers_evolved_this_match,
        "cards_played_this_turn": p.cards_played_this_turn,
        "follower_attacks_this_turn": p.follower_attacks_this_turn,
        "followers_destroyed_this_turn": p.followers_destroyed_this_turn,
        "cooperation": p.cooperation,
        "shadows": p.shadows,
        "leader_barrier_charges": p.leader_barrier_charges,
        "leader_damage_modifiers": Value::Array(p.leader_damage_modifiers.iter().map(|x| json!([
            x.modifier_id, x.amount, s(&x.duration), oi(x.expires_for_player), oi(x.source_controller), oi(x.source_entity_id), oi(x.source_card_id), s(&x.mode)
        ])).collect()),
        "next_graveyard_sequence": p.next_graveyard_sequence,
        "next_emblem_sequence": p.next_emblem_sequence,
        "next_faith_sequence": p.next_faith_sequence,
        "next_fusion_sequence": p.next_fusion_sequence,
        "deck": Value::Array(p.deck.iter().map(deck_entry_fp).collect()),
        "hand": Value::Array(p.hand.iter().map(hand_fp).collect()),
        "hand_entity_ids": ints(&p.hand_entity_ids),
        "fusion_materials": Value::Array(p.fusion_materials.iter().map(fusion_fp).collect()),
        "board": Value::Array(p.board.iter().map(board_fp).collect()),
        "graveyard": Value::Array(p.graveyard.iter().map(graveyard_fp).collect()),
        "banished": Value::Array(p.banished.iter().map(|c| card(c)).collect()),
        "emblems": Value::Array(p.emblems.iter().map(emblem_fp).collect()),
        "faiths": Value::Array(p.faiths.iter().map(faith_fp).collect()),
    });
    if p.extra_pp_pending {
        m.as_object_mut().unwrap().insert("extra_pp_pending".into(), json!(true));
    }
    for (key, history) in [("cards_used_this_turn", &p.cards_used_this_turn), ("attackers_this_turn", &p.attackers_this_turn)] {
        if !history.is_empty() {
            let ids: Vec<i64> = history.iter().map(|c| c.card_id).collect();
            m.as_object_mut().unwrap().insert(key.into(), ints(&ids));
        }
    }
    if !p.amulets_activated_this_turn.is_empty() {
        let ids: Vec<i64> = p.amulets_activated_this_turn.iter().map(|d| d.card_id).collect();
        m.as_object_mut().unwrap().insert("amulets_activated_this_turn".into(), ints(&ids));
    }
    if p.follower_leader_attacks_this_turn != 0 || p.follower_leader_attacks_last_turn != 0 {
        m.as_object_mut().unwrap().insert(
            "follower_leader_attacks".into(),
            json!([p.follower_leader_attacks_this_turn, p.follower_leader_attacks_last_turn]),
        );
    }
    let _ = e;
    m
}

fn choice_opt(o: &ChoiceOption) -> Value {
    json!([s(&o.option_id), s(&o.label), oi(o.entity_id), oi(o.leader_player_index)])
}

pub fn choice_fp(c: Option<&ChoiceRequest>) -> Value {
    match c {
        None => Value::Null,
        Some(c) => json!({
            "player_index": c.player_index,
            "prompt": s(&c.prompt),
            "continuation_id": s(&c.continuation_id),
            "choice_kind": s(c.choice_kind.as_str()),
            "request_id": c.request_id,
            "target_count": c.target_count,
            "allow_duplicate_targets": c.allow_duplicate_targets,
            "selected_options": Value::Array(c.selected_options.iter().map(choice_opt).collect()),
            "options": Value::Array(c.options.iter().map(choice_opt).collect()),
        }),
    }
}

fn bound_fp(b: &BoundTargetSnapshot) -> Value {
    json!([b.entity_id, b.controller, s(&b.zone), b.card_id, s(&b.card_type), s(&b.card_name), b.cost, oi(b.attack), card(b.definition)])
}

fn source_fp(x: &SourceStateSnapshot) -> Value {
    let mut k = x.effective_keywords.clone();
    k.sort();
    json!([x.entity_id, x.controller, x.card_id, s(&x.card_type), oi(x.attack), oi(x.health), x.evolved, x.super_evolved, strs(&k)])
}

pub struct Fp<'a> {
    pub e: &'a Engine,
}

impl<'a> Fp<'a> {
    fn live(&self, b: &crate::val::ObjRef) -> Value {
        // Python references the live object, which may have left play.
        match self.e.resolve_object(b) {
            Some(x) => board_fp(x),
            None => json!(["unresolved_object", b.eid]),
        }
    }

    pub fn event(&self, ev: &GameEvent) -> Value {
        json!([
            s(ev.etype.as_str()),
            ev.player_index,
            oi(ev.source_id),
            oi(ev.target_id),
            ev.amount,
            self.dict(&ev.metadata),
            match &ev.listener_sources {
                None => Value::Null,
                Some(v) => Value::Array(v.iter().map(|(a, b, c, d)| json!([a, s(b), c, d])).collect()),
            },
            match &ev.emblem_sources {
                None => Value::Null,
                Some(v) => Value::Array(v.iter().map(|(a, b)| json!([a, b])).collect()),
            }
        ])
    }

    /// `_fingerprint_value(dict)`: pairs sorted by repr(key).
    pub fn dict(&self, d: &Dict) -> Value {
        let mut items: Vec<&(&'static str, Val)> = d.0.iter().collect();
        items.sort_by(|a, b| a.0.cmp(b.0));
        Value::Array(items.iter().map(|(k, v)| json!([s(k), self.val(v)])).collect())
    }

    pub fn val(&self, v: &Val) -> Value {
        match v {
            Val::None => Value::Null,
            Val::Bool(b) => json!(b),
            Val::Int(i) => json!(i),
            Val::Str(x) => s(x),
            Val::List(v) => Value::Array(v.iter().map(|x| self.val(x)).collect()),
            Val::Set(v) => {
                let mut items: Vec<Value> = v.iter().map(|x| self.val(x)).collect();
                items.sort_by_key(|x| x.to_string());
                Value::Array(items)
            }
            Val::Dict(d) => self.dict(d),
            Val::IntDict(d) => {
                let mut items: Vec<&(i64, Val)> = d.iter().collect();
                items.sort_by_key(|(k, _)| k.to_string());
                Value::Array(items.iter().map(|(k, v)| json!([k, self.val(v)])).collect())
            }
            Val::Card(c) => card(c),
            Val::Op(o) => op_fp(o),
            Val::Ops(o) => Value::Array(o.iter().map(|x| op_fp(x)).collect()),
            Val::Board(b) => self.live(b),
            Val::Hand(h) => match self.e.state.players.iter().flat_map(|p| p.hand.iter()).find(|c| c.entity_id == h.entity_id) {
                Some(live) => hand_fp(live),
                None => hand_fp(h),
            },
            Val::Event(e) => self.event(e),
            Val::Frame(f) => self.frame(f),
            Val::Death(d) => death_record_fp(Some(d)),
            Val::Batch(b) => death_batch_fp(Some(b)),
            Val::Choice(c) => choice_fp(Some(c)),
            Val::Option(o) => choice_opt(o),
            Val::Bound(b) => bound_fp(b),
            Val::Source(x) => source_fp(x),
            Val::Graveyard(g) => graveyard_fp(g),
            Val::Origin(o) => s(o.as_str()),
            Val::Enum(x) => s(x),
            Val::ChooseOpt(o) => json!(["ChooseOneOption", s(&o.option_id), s(&o.label)]),
        }
    }

    fn sorted_pairs<V>(&self, v: &[(Str, V)], f: impl Fn(&V) -> Value) -> Value {
        let mut items: Vec<&(Str, V)> = v.iter().collect();
        items.sort_by(|a, b| a.0.cmp(&b.0));
        Value::Array(items.iter().map(|(k, x)| json!([s(k), f(x)])).collect())
    }

    pub fn frame(&self, f: &EffectFrame) -> Value {
        json!({
            "controller": f.controller,
            "source_card_id": f.source_card_id,
            "source_name": s(&f.source_name),
            "source_entity_id": oi(f.source_entity_id),
            "source_card": card(f.source_card),
            "source_snapshot": match &f.source_snapshot { None => Value::Null, Some(x) => source_fp(x) },
            "source_spellboost_count": f.source_spellboost_count,
            "source_cost": f.source_cost,
            "distributed_value": f.distributed_value,
            "operations": Value::Array(f.operations.iter().map(|o| op_fp(o)).collect()),
            "fusion_materials": Value::Array(f.fusion_materials.iter().map(fusion_fp).collect()),
            "label": s(&f.label),
            "next_index": f.next_index,
            "pending_target_id": oi(f.pending_target_id),
            "pending_target_ids": ints(&f.pending_target_ids),
            "move_source_to_graveyard": f.move_source_to_graveyard,
            "all_target_ids": ints(&f.all_target_ids),
            "all_target_index": f.all_target_index,
            "defer_stabilize": f.defer_stabilize,
            "auto_resolve_choices": f.auto_resolve_choices,
            "hand_source_entity_id": oi(f.hand_source_entity_id),
            "hand_source_origin": origin(f.hand_source_origin),
            "hand_source_origin_parent": origin(f.hand_source_origin_parent),
            "target_bindings": self.sorted_pairs(&f.target_bindings, |v| ints(v)),
            "target_binding_operations": self.sorted_pairs(&f.target_binding_operations, |o| op_fp(o)),
            "target_binding_snapshots": self.sorted_pairs(&f.target_binding_snapshots, |v| Value::Array(v.iter().map(bound_fp).collect())),
            "decision_meta": self.dict(&f.decision_meta),
            "emblem_batch_id": oi(f.emblem_batch_id),
            "emblem_activation_owner": oi(f.emblem_activation_owner),
            "emblem_activation_entity_id": oi(f.emblem_activation_entity_id),
            "emblem_activation_trigger_index": oi(f.emblem_activation_trigger_index),
            "listener_batch_id": oi(f.listener_batch_id),
            "listener_activation_owner": oi(f.listener_activation_owner),
            "listener_activation_zone": os(&f.listener_activation_zone),
            "listener_activation_entity_id": oi(f.listener_activation_entity_id),
            "listener_activation_card_id": oi(f.listener_activation_card_id),
            "listener_activation_definition_index": oi(f.listener_activation_definition_index),
            "listener_activation_count": f.listener_activation_count,
            "event_source_entity_id": oi(f.event_source_entity_id),
            "event_source_base_cost": oi(f.event_source_base_cost),
            "attack_target_entity_id": oi(f.attack_target_entity_id),
            "emblem_expiration_batch_id": oi(f.emblem_expiration_batch_id),
            "expiring_emblem_owner": oi(f.expiring_emblem_owner),
            "expiring_emblem_entity_id": oi(f.expiring_emblem_entity_id),
            "amulet_activation": f.amulet_activation,
        })
    }

    fn batches(&self, v: &[(i64, Dict)]) -> Value {
        let mut items: Vec<&(i64, Dict)> = v.iter().collect();
        items.sort_by_key(|(k, _)| *k);
        Value::Array(items.iter().map(|(k, d)| json!([k, self.dict(d)])).collect())
    }

    pub fn fingerprint(&self) -> Value {
        let e = self.e;
        let st = &e.state;
        let mut lac = st.listener_activation_counts.clone();
        lac.sort();
        let mut lop = st.listener_once_per_turn_used.clone();
        lop.sort();
        let mut dc = e.death_causes.clone();
        dc.sort_by_key(|(k, _)| *k);
        let state = json!({
            "active_player": st.active_player,
            "first_player": st.first_player,
            "mulligan_completed": [st.mulligan_completed[0], st.mulligan_completed[1]],
            "turn": st.turn,
            "phase": s(st.phase.as_str()),
            "winner": oi(st.winner),
            "resolution_steps": st.resolution_steps,
            "next_entity_id": st.next_entity_id,
            "next_death_sequence": st.next_death_sequence,
            "next_follower_entry_sequence": st.next_follower_entry_sequence,
            "players": Value::Array(st.players.iter().map(|p| player_fp(e, p)).collect()),
            "event_queue": Value::Array(st.event_queue.iter().map(|x| self.event(x)).collect()),
            "pending_choice": choice_fp(st.pending_choice.as_ref()),
            "effect_stack": Value::Array(st.effect_stack.iter().map(|f| self.frame(f)).collect()),
            "death_queue": Value::Array(st.death_queue.iter().map(|b| death_batch_fp(Some(b))).collect()),
            "destroyed_followers": Value::Array(st.destroyed_followers.iter().map(destroyed_follower_fp).collect()),
            "destroyed_amulets": Value::Array(st.destroyed_amulets.iter().map(destroyed_amulet_fp).collect()),
            "follower_entries": Value::Array(st.follower_entries.iter().map(follower_entry_fp).collect()),
            "listener_activation_counts": Value::Array(lac.iter().map(|((a, b, c), v)| json!([[a, b, c], v])).collect()),
            "listener_once_per_turn_used": Value::Array(lop.iter().map(|(a, b, c)| json!([a, b, c])).collect()),
        });
        let internals = json!({
            "death_causes": Value::Array(dc.iter().map(|(k, c)| json!([k, s(c.as_str())])).collect()),
            "suspended_batch": death_batch_fp(e.suspended_batch.as_ref()),
            "suspended_record": death_record_fp(e.suspended_record.as_ref()),
            "suspended_lw_records": Value::Array(e.suspended_lw_records.iter().map(|r| death_record_fp(Some(r))).collect()),
            "defer_last_words": e.defer_last_words,
            "deferred_death_batches": Value::Array(e.deferred_death_batches.iter().map(|(b, rs)| json!([death_batch_fp(Some(b)), Value::Array(rs.iter().map(|r| death_record_fp(Some(r))).collect())])).collect()),
            "suspended_action": match e.suspended_action { None => Value::Null, Some(a) => s(a) },
            "suspended_action_state": match &e.suspended_action_state { None => Value::Null, Some(d) => self.dict(d) },
            "suspended_event_state": match e.suspended_event_stack.as_slice() {
                [] => Value::Null,
                [d] => self.dict(d),
                stack => Value::Array(stack.iter().map(|d| self.dict(d)).collect()),
            },
            "spellboost_pending": oi(e.spellboost_pending),
            "pending_spellboost_player": e.pending_spellboost_player,
            "pending_spellboost_source_card_id": e.pending_spellboost_source_card_id,
            "pending_spellboost_source_entity_id": oi(e.pending_spellboost_source_entity_id),
            "emblem_batches": self.batches(&e.emblem_batches),
            "next_emblem_batch_id": e.next_emblem_batch_id,
            "listener_batches": self.batches(&e.listener_batches),
            "next_listener_batch_id": e.next_listener_batch_id,
            "emblem_expiration_batches": self.batches(&e.emblem_expiration_batches),
            "next_emblem_expiration_batch_id": e.next_emblem_expiration_batch_id,
            "stabilizing": e.stabilizing,
            "next_modifier_id": e.next_modifier_id,
            "next_choice_request_id": e.next_choice_request_id,
            "active_super_evolution_attack": match &e.active_super_evolution_attack {
                None => Value::Null,
                Some(a) => json!([a.controller, a.attacker_id, a.target_id, a.attacker_card_id, s(&a.attacker_name), a.bonus_resolved]),
            },
        });
        let words = e.rng.state_words();
        json!({
            "state": state,
            "internals": internals,
            "rng_state": [3, words, Value::Null],
        })
    }
}

#[allow(dead_code)]
fn _rt_unused(_: Rt) {}
