//! `_execute_effect` dispatcher and its inline operation kinds.

use super::effects::set_kv;
use super::*;
use crate::val::ObjRef;
use crate::dict;
use crate::val::Val;
use crate::{illegal, unsupported};

pub fn expires_for_player(d: ModifierDuration, controller: i64, active_player: Option<i64>) -> Option<i64> {
    use ModifierDuration::*;
    match d {
        Permanent => None,
        UntilEndOfTurn => Some(active_player.unwrap_or(controller)),
        UntilStartOfNextTurn => Some(controller),
        UntilEndOfControllerTurn | UntilStartOfControllerNextTurn => Some(controller),
        UntilEndOfOpponentTurn => Some(1 - controller),
        WhileSourceInPlay => Some(controller),
    }
}

/// `_expire_duration_values`
pub fn expire_duration_values(d: ModifierDuration) -> &'static [&'static str] {
    match d {
        ModifierDuration::UntilEndOfTurn => &["until_end_of_turn", "until_end_of_controller_turn", "until_end_of_opponent_turn"],
        ModifierDuration::UntilStartOfNextTurn => &["until_start_of_next_turn", "until_start_of_controller_next_turn"],
        ModifierDuration::Permanent => &["permanent"],
        ModifierDuration::UntilEndOfControllerTurn => &["until_end_of_controller_turn"],
        ModifierDuration::UntilEndOfOpponentTurn => &["until_end_of_opponent_turn"],
        ModifierDuration::UntilStartOfControllerNextTurn => &["until_start_of_controller_next_turn"],
        ModifierDuration::WhileSourceInPlay => &["while_source_in_play"],
    }
}

impl Engine {
    pub fn execute_effect(&mut self, effect: &OpRef, fid: u64, target_id: Option<i64>) {
        use EffectKind as K;
        let f = self.fr(fid);
        let controller = f.controller;
        let source_entity_id = f.source_entity_id;
        let source_card_id = f.source_card_id;
        let ambush_source = if f.emblem_batch_id.is_none() { source_entity_id } else { None };
        match effect.kind {
            K::SelectTargets => {}
            K::Draw => {
                let dp = if effect.target == TargetKind::EnemyLeader { 1 - controller } else { controller };
                let mut snaps = vec![];
                for _ in 0..effect.amount.max(0) {
                    if let Some(s) = self.draw(dp) {
                        snaps.push(s);
                    }
                    if self.terminated() {
                        break;
                    }
                }
                if let Some(tk) = &effect.target_key {
                    let ids: Vec<i64> = snaps.iter().map(|s| s.entity_id).collect();
                    self.bind_targets(fid, tk, &ids, effect, Some(snaps));
                }
            }
            K::DrawFiltered => {
                let dp = if effect.target == TargetKind::EnemyLeader { 1 - controller } else { controller };
                let mut snaps: Vec<BoundTargetSnapshot> = vec![];
                let mut names: Vec<Str> = vec![];
                for _ in 0..effect.amount.max(0) {
                    let excluded: Vec<Str> = if effect.distinct_card_names { names.clone() } else { vec![] };
                    if let Some(s) = self.draw_filtered(dp, effect.deck_filter.as_ref(), &excluded) {
                        if !names.contains(&s.card_name) {
                            names.push(s.card_name.clone());
                        }
                        snaps.push(s);
                    }
                }
                if let Some(tk) = &effect.target_key {
                    let ids: Vec<i64> = snaps.iter().map(|s| s.entity_id).collect();
                    self.bind_targets(fid, tk, &ids, effect, Some(snaps));
                }
            }
            K::HealLeader => {
                let ti = if is_leader_target_id(target_id) { leader_index_from_target_id(target_id.unwrap()) } else { controller };
                let tp = self.pm(ti);
                let before = tp.health;
                tp.health = tp.max_health.min(tp.health + effect.amount);
                let actual = tp.health - before;
                if actual > 0 {
                    let mut ev = GameEvent::new(EventType::LeaderHealed, ti);
                    ev.source_id = source_entity_id;
                    ev.amount = actual;
                    ev.metadata = dict! {"card_id" => source_card_id};
                    self.emit(ev);
                }
            }
            K::HealUnit | K::HealUnitAndLeader => {
                let tid = target_id.unwrap_or_else(|| illegal!("Heal target must be a follower"));
                let owner = self.entity_owner(tid);
                let u = match self.find_board_entity_mut(tid) {
                    BoardCard::Unit(u) => u,
                    _ => illegal!("Heal target must be a follower"),
                };
                let before = u.health;
                u.health = u.max_health.min(u.health + effect.amount);
                let actual = u.health - before;
                if actual > 0 {
                    let snap = Val::Board(ObjRef::of(self.find_board_entity(Some(tid))));
                    let mut ev = GameEvent::new(EventType::FollowerHealed, owner);
                    ev.source_id = source_entity_id;
                    ev.target_id = Some(tid);
                    ev.amount = actual;
                    ev.metadata = dict! {"card_id" => source_card_id, "target" => snap};
                    self.emit(ev);
                    if effect.kind == K::HealUnitAndLeader {
                        let l = self.pm(controller);
                        let lb = l.health;
                        l.health = l.max_health.min(l.health + actual);
                        let la = l.health - lb;
                        if la > 0 {
                            let mut ev = GameEvent::new(EventType::LeaderHealed, controller);
                            ev.source_id = source_entity_id;
                            ev.amount = la;
                            ev.metadata = dict! {"card_id" => source_card_id};
                            self.emit(ev);
                        }
                    }
                }
            }
            K::DamageLeader => {
                let ti = if is_leader_target_id(target_id) {
                    leader_index_from_target_id(target_id.unwrap())
                } else if effect.target == TargetKind::EnemyLeader {
                    1 - controller
                } else {
                    controller
                };
                let is_enemy = ti != controller;
                let dt = if is_enemy { DamageType::Effect } else { DamageType::Ability };
                self.apply_damage(None, None, effect.amount, dt, controller, Some(ti));
                self.ability_damage_breaks_ambush(ambush_source, effect.amount);
            }
            K::DamageUnit => {
                if is_leader_target_id(target_id) {
                    let ti = leader_index_from_target_id(target_id.unwrap());
                    self.apply_damage(None, None, effect.amount, DamageType::Effect, controller, Some(ti));
                    self.ability_damage_breaks_ambush(ambush_source, effect.amount);
                    return;
                }
                let tid = target_id.unwrap_or_else(|| illegal!("Damage target must be a follower"));
                if !self.find_board_entity(Some(tid)).is_unit() {
                    illegal!("Damage target must be a follower");
                }
                self.apply_damage(None, Some(tid), effect.amount, DamageType::Effect, controller, None);
                self.ability_damage_breaks_ambush(ambush_source, effect.amount);
            }
            K::DistributeDamage => self.execute_distribute_damage(effect, fid),
            K::RestoreMana => {
                let cap = self.effective_mana_cap(controller);
                let p = self.pm(controller);
                let restored = effect.amount.min(cap - p.mana);
                p.mana += restored;
            }
            K::RestoreEvolutionPoints | K::RestoreSuperEvolutionPoints => {
                let is_super = effect.kind == K::RestoreSuperEvolutionPoints;
                let maximum =
                    if is_super { self.cfg.starting_super_evolution_points } else { self.cfg.starting_evolution_points };
                let p = self.pm(controller);
                let slot = if is_super { &mut p.super_evolution_points } else { &mut p.evolution_points };
                let before = *slot;
                let after = maximum.min(before + effect.amount);
                *slot = after;
                let et = if is_super { EventType::SuperEvolutionPointsRestored } else { EventType::EvolutionPointsRestored };
                let mut ev = GameEvent::new(et, controller);
                ev.source_id = source_entity_id;
                ev.amount = after - before;
                ev.metadata = dict! {
                    "source_card_id" => source_card_id,
                    "requested_amount" => effect.amount,
                    "before" => before,
                    "after" => after,
                    "maximum" => maximum,
                };
                self.emit(ev);
            }
            K::ChangeMaxMana => {
                let ti = if effect.target == TargetKind::EnemyLeader { 1 - controller } else { controller };
                let max_mana = self.cfg.max_mana;
                let p = self.pm(ti);
                let bm = p.max_mana;
                let bmana = p.mana;
                p.max_mana = 0.max(max_mana.min(bm + effect.amount));
                let cap = self.effective_mana_cap(ti);
                let p = self.pm(ti);
                p.mana = p.mana.min(cap);
                let (am, amana) = (p.max_mana, p.mana);
                let mut ev = GameEvent::new(EventType::MaxManaChanged, ti);
                ev.source_id = source_entity_id;
                ev.metadata = dict! {
                    "source_card_id" => source_card_id,
                    "requested_amount" => effect.amount,
                    "applied_amount" => am - bm,
                    "before_max_mana" => bm,
                    "after_max_mana" => am,
                    "before_mana" => bmana,
                    "after_mana" => amana,
                };
                self.emit(ev);
            }
            K::SetLeaderMaxHealth | K::ChangeLeaderMaxHealth => {
                let ti = if effect.target == TargetKind::EnemyLeader { 1 - controller } else { controller };
                let p = self.pm(ti);
                let pm = p.max_health;
                let ph = p.health;
                p.max_health = if effect.kind == K::SetLeaderMaxHealth && effect.mode == Some(CostChangeMode::HalveRoundUp) {
                    1.max((pm + 1).div_euclid(2))
                } else if effect.kind == K::SetLeaderMaxHealth {
                    effect.amount
                } else {
                    1.max(pm + effect.amount)
                };
                p.health = p.health.min(p.max_health);
                let (cm, ch) = (p.max_health, p.health);
                let mut ev = GameEvent::new(EventType::LeaderMaxHealthChanged, ti);
                ev.source_id = source_entity_id;
                ev.amount = cm - pm;
                ev.metadata = dict! {
                    "source_card_id" => source_card_id,
                    "requested_amount" => effect.amount,
                    "applied_amount" => cm - pm,
                    "previous_max_health" => pm,
                    "current_max_health" => cm,
                    "previous_health" => ph,
                    "current_health" => ch,
                };
                self.emit(ev);
            }
            K::BuffUnit => {
                let tid = match target_id.or(source_entity_id) {
                    Some(t) => t,
                    None => illegal!("Buff target must be a follower"),
                };
                if !self.find_board_entity(Some(tid)).is_unit() {
                    illegal!("Buff target must be a follower");
                }
                let mid = self.allocate_modifier_id();
                let m = StatModifier {
                    modifier_id: mid,
                    attack_delta: effect.amount,
                    health_delta: effect.secondary_amount,
                    duration: effect.duration.as_str().into(),
                    expires_for_player: expires_for_player(effect.duration, controller, Some(self.state.active_player)),
                };
                self.find_unit_mut(tid).add_stat_modifier(m);
                let owner = self.entity_owner(tid);
                let def = self.find_board_entity(Some(tid)).definition();
                if effect.amount > 0 || effect.secondary_amount > 0 {
                    let snap = Val::Board(ObjRef::of(self.find_board_entity(Some(tid))));
                    let mut ev = GameEvent::new(EventType::FollowerStatsIncreased, owner);
                    ev.source_id = Some(tid);
                    ev.amount = effect.amount.max(0);
                    ev.metadata = dict! {
                        "source" => snap,
                        "card_id" => def.card_id,
                        "attack_delta" => effect.amount.max(0),
                        "health_delta" => effect.secondary_amount.max(0),
                        "effect_source_card_id" => source_card_id,
                        "effect_source_entity_id" => source_entity_id,
                    };
                    self.emit(ev);
                }
                if effect.amount < 0 || effect.secondary_amount < 0 {
                    let snap = Val::Board(ObjRef::of(self.find_board_entity(Some(tid))));
                    let mut ev = GameEvent::new(EventType::FollowerStatsDecreased, owner);
                    ev.source_id = Some(tid);
                    ev.amount = 0.max(-effect.amount).max(-effect.secondary_amount);
                    ev.metadata = dict! {
                        "source" => snap,
                        "card_id" => def.card_id,
                        "attack_delta" => effect.amount.min(0),
                        "health_delta" => effect.secondary_amount.min(0),
                        "effect_source_card_id" => source_card_id,
                        "effect_source_entity_id" => source_entity_id,
                    };
                    self.emit(ev);
                }
            }
            K::BuffHandCard => {
                let (owner, hi) = self.find_hand_card_with_owner(target_id);
                let expected = if matches!(effect.target, TargetKind::RandomEnemyHand | TargetKind::AllEnemyHand) {
                    1 - controller
                } else {
                    controller
                };
                if owner != expected {
                    illegal!("Hand stat buff target belongs to the wrong player");
                }
                if !self.p(owner).hand[hi].definition.is_follower {
                    illegal!("Hand stat buff target must be a follower");
                }
                let mid = self.allocate_modifier_id();
                let m = StatModifier {
                    modifier_id: mid,
                    attack_delta: effect.amount,
                    health_delta: effect.secondary_amount,
                    duration: effect.duration.as_str().into(),
                    expires_for_player: expires_for_player(effect.duration, controller, Some(self.state.active_player)),
                };
                let hc = &mut self.pm(owner).hand[hi];
                hc.add_stat_modifier(m);
                let (heid, hcid) = (hc.entity_id, hc.card_id());
                if effect.amount > 0 || effect.secondary_amount > 0 {
                    let mut ev = GameEvent::new(EventType::HandFollowerStatsIncreased, owner);
                    ev.source_id = source_entity_id;
                    ev.target_id = Some(heid);
                    ev.amount = effect.amount.max(0);
                    ev.metadata = dict! {
                        "card_id" => hcid,
                        "attack_delta" => effect.amount.max(0),
                        "health_delta" => effect.secondary_amount.max(0),
                        "effect_source_card_id" => source_card_id,
                        "effect_source_entity_id" => source_entity_id,
                    };
                    self.emit(ev);
                }
            }
            K::AddUnionBurstGauge => {
                let (owner, hi) = self.find_hand_card_with_owner(target_id);
                if owner != controller {
                    illegal!("Union Burst gauge target must be in the controller's hand");
                }
                let cid = self.p(owner).hand[hi].card_id();
                if rb().union_bursts_for(cid).is_empty() {
                    return;
                }
                let ts = self.p(owner).turns_started;
                let hc = &mut self.pm(owner).hand[hi];
                let before = hc.union_burst_gauge(ts);
                hc.union_burst_gauge_bonus += effect.amount;
                let after = hc.union_burst_gauge(ts);
                let heid = hc.entity_id;
                let mut ev = GameEvent::new(EventType::UnionBurstGaugeChanged, owner);
                ev.source_id = source_entity_id;
                ev.target_id = Some(heid);
                ev.amount = effect.amount;
                ev.metadata = dict! {
                    "card_id" => cid,
                    "gauge_before" => before,
                    "gauge_after" => after,
                    "source_card_id" => source_card_id,
                };
                self.emit(ev);
            }
            K::Destroy => {
                let tid = match target_id {
                    Some(t) if self.try_find_board_entity(t).is_some() => t,
                    _ => illegal!("Entity {:?} is not on the board", target_id),
                };
                let snap = if effect.bind_successful_targets { Some(self.bound_target_snapshot(tid)) } else { None };
                if self.find_board_entity(Some(tid)).is_unit() {
                    if !self.attempt_effect_destroy_unit(tid, controller, source_entity_id, Some(source_card_id)) {
                        return;
                    }
                } else {
                    if Self::is_earth_sigil_amulet(self.find_board_entity(Some(tid))) {
                        let mut ev = GameEvent::new(EventType::EarthSigilDestroyPrevented, controller);
                        ev.source_id = source_entity_id;
                        ev.target_id = Some(tid);
                        ev.metadata = dict! {"source_card_id" => source_card_id};
                        self.emit(ev);
                        return;
                    }
                    self.find_board_entity_mut(tid).as_amulet_mut().unwrap().pending_destroy = true;
                }
                if effect.bind_successful_targets {
                    if let Some(s) = snap {
                        let tk = effect.target_key.clone().unwrap_or_else(|| "".into());
                        let f = self.fr(fid);
                        let mut ids: Vec<i64> = f.binding_ids(&tk).cloned().unwrap_or_default();
                        let mut snaps: Vec<BoundTargetSnapshot> = f.binding_snapshots(&tk).cloned().unwrap_or_default();
                        ids.push(tid);
                        snaps.push(s);
                        self.bind_targets(fid, &tk, &ids, effect, Some(snaps));
                    }
                }
            }
            K::Summon => self.execute_summon(effect, fid),
            K::SummonCopy => self.execute_summon_copy(effect, fid, target_id),
            K::SummonExactCopy => self.execute_summon_exact_copy(effect, fid, target_id),
            K::SummonHandCopy => self.execute_summon_hand_copy(effect, fid, target_id),
            K::SummonFromHand => self.execute_summon_from_hand(effect, fid, target_id),
            K::SummonFromDeck => self.execute_summon_from_deck(effect, fid),
            K::SummonDestroyedAmulets => self.execute_summon_destroyed_amulets(effect, fid),
            K::Banish => self.execute_banish(target_id, fid),
            K::BanishSameName => self.execute_banish_same_name(effect, fid, target_id),
            K::DestroySameName => self.execute_destroy_same_name(effect, fid, target_id),
            K::BanishHand => self.execute_banish_hand(fid, target_id),
            K::SwapStats => self.execute_swap_stats(fid, target_id),
            K::SummonEventSourceCopy => self.execute_summon_exact_copy(effect, fid, None),
            K::SummonDestroyedFollowers => self.execute_summon_destroyed_followers(effect, fid),
            K::CopyDestroyedFollowersToDeck => self.execute_copy_destroyed_followers_to_deck(effect, fid),
            K::SummonSourceCard => self.execute_summon_source_card(effect, fid),
            K::SpendMana => self.execute_spend_mana(effect, fid),
            K::ConsumeClues => self.execute_consume_clues(effect, fid),
            K::AddCard => self.execute_add_card(effect, fid),
            K::AddCardToDeck => self.execute_add_card_to_deck(effect, fid),
            K::CopyToHand => self.execute_copy_to_hand(effect, fid, target_id),
            K::CopyLeftmostHandToHand => self.execute_copy_leftmost_hand_to_hand(effect, fid),
            K::CopyRandomEnemyDeckToHand => self.execute_copy_random_enemy_deck_to_hand(effect, fid),
            K::CopyDestroyedFollowersToHand => self.execute_copy_destroyed_followers_to_hand(effect, fid),
            K::RedrawHand => self.execute_redraw_hand(fid),
            K::ReturnToHand => self.execute_return_to_hand(target_id, fid),
            K::ReturnToDeck => self.execute_return_to_deck(target_id, fid),
            K::ReduceCountdown => self.execute_countdown_change(effect, fid, target_id, -1),
            K::IncreaseCountdown => self.execute_countdown_change(effect, fid, target_id, 1),
            K::Discard => self.execute_discard(target_id, fid),
            K::AddKeyword => self.execute_keyword_change(effect, fid, target_id, true),
            K::AddRandomKeywords => self.execute_add_random_keywords(effect, fid, target_id),
            K::GrantLastWords => self.execute_grant_last_words(effect, fid, target_id),
            K::GrantEffectDestroyImmunity => self.execute_grant_effect_destroy_immunity(fid, target_id),
            K::RemoveKeyword => self.execute_keyword_change(effect, fid, target_id, false),
            K::RemoveAllAbilities => self.execute_remove_all_abilities(fid, target_id),
            K::RemoveLastWords => self.execute_remove_last_words(fid, target_id),
            K::GrantAttacksPerTurn => self.execute_grant_attacks_per_turn(effect, fid, target_id),
            K::GrantTurnEndDestroy => self.execute_grant_turn_end_destroy(effect, fid, target_id, false),
            K::GrantTurnEndBanish => self.execute_grant_turn_end_destroy(effect, fid, target_id, true),
            K::GrantTurnEndAbility => self.execute_grant_turn_end_ability(effect, fid, target_id),
            K::AddLeaderBarrier => self.execute_add_leader_barrier(effect, fid),
            K::AddLeaderDamageModifier => self.execute_add_leader_damage_modifier(effect, fid),
            K::ChangeCost => self.execute_change_cost(effect, fid, target_id),
            K::ChangeDeckCost => self.execute_change_deck_cost(effect, fid),
            K::BuffDeckCards => self.execute_buff_deck_cards(effect, fid),
            K::ReplaceDeck => self.execute_replace_deck(effect, fid),
            K::BanishDeckDuplicates => self.execute_banish_deck_duplicates(fid),
            K::BanishDeckFiltered => self.execute_banish_deck_filtered(effect, fid),
            K::SetEmptyDeckOutcome => self.execute_set_empty_deck_outcome(effect, fid),
            K::Transform => self.execute_transform(effect, fid, target_id),
            K::TransformBoardFromRandomOwnDeck => self.execute_transform_board_from_random_own_deck(effect, fid, target_id),
            K::TransformDeckCards => self.execute_transform_deck_cards(effect, fid),
            K::TransformHandFromRandomEnemyDeck => self.execute_transform_hand_from_random_enemy_deck(effect, fid, target_id),
            K::SetStats => self.execute_set_stats(effect, fid, target_id),
            K::EvolveUnit => self.execute_evolve_unit_op(fid, target_id, false),
            K::SuperEvolveUnit => self.execute_evolve_unit_op(fid, target_id, true),
            K::AddAttackRestriction => self.execute_attack_restriction(effect, fid, target_id, true),
            K::RemoveAttackRestriction => self.execute_attack_restriction(effect, fid, target_id, false),
            K::AddTargetingRestriction => self.execute_targeting_restriction(effect, fid, target_id, true),
            K::RemoveTargetingRestriction => self.execute_targeting_restriction(effect, fid, target_id, false),
            K::SpellboostHand => self.execute_spellboost_hand(effect, fid, target_id),
            K::AddCombo => self.execute_add_combo(effect, fid),
            K::AddShadows => self.execute_add_shadows(effect, fid),
            K::AddEarthSigils => self.execute_add_earth_sigils(effect, fid),
            K::EarthRite => self.execute_earth_rite(effect, fid),
            K::ConsumeFaith => self.execute_consume_faith(effect, fid),
            K::GrantFaithAbility => self.execute_grant_faith_ability(effect, fid),
            K::GrantFaithModeSelectionBonus => self.execute_grant_faith_mode_selection_bonus(effect, fid),
            K::RandomChoice => self.execute_random_choice(effect, fid),
            K::RandomDistribute => self.execute_random_distribute(effect, fid),
            K::Necromancy => self.execute_necromancy(effect, fid, target_id),
            K::Reanimate => self.execute_reanimate(effect, fid, target_id),
            K::SummonFromGraveyard => self.execute_summon_from_graveyard(effect, fid, target_id),
            K::ReturnFromGraveyardToHand => self.execute_return_from_graveyard_to_hand(effect, fid, target_id),
            K::BanishFromGraveyard => self.execute_banish_from_graveyard(effect, fid, target_id),
            K::GainEmblem | K::AddEmblem => self.execute_gain_emblem(effect, fid),
            K::RemoveEmblem => self.execute_remove_emblem(effect, fid),
            K::RemoveAllEmblems => self.execute_remove_all_emblems(fid, target_id),
            K::Conditional => self.execute_conditional(effect, fid),
            K::ChooseOne => self.execute_choose_one(effect, fid),
            K::Optional => self.execute_optional(effect, fid),
            K::TargetExists => self.execute_target_exists(effect, fid),
            K::Repeat => self.execute_repeat(effect, fid),
            K::ReplaySourceFanfare => self.execute_replay_source_fanfare(fid, target_id),
        }
        let _ = set_kv::<i64>;
        let _ = || unsupported!("never");
    }
}
