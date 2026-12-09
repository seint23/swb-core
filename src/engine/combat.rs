//! Damage, effect destruction, graveyard and history records.

use super::*;
use crate::val::ObjRef;
use crate::dict;
use crate::kw::Rt;
use crate::val::Val;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DamageType {
    Combat,
    Effect,
    Leader,
    Ability,
}

impl DamageType {
    pub fn as_str(self) -> &'static str {
        match self {
            DamageType::Combat => "combat",
            DamageType::Effect => "effect",
            DamageType::Leader => "leader",
            DamageType::Ability => "ability",
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct DamageResult {
    pub requested_amount: i64,
    pub prevented_amount: i64,
    pub actual_amount: i64,
    pub target_health_before: i64,
    pub target_health_after: i64,
    pub barrier_consumed: bool,
    pub lethal: bool,
}

pub fn death_cause_set(v: &mut Vec<(i64, DeathCause)>, id: i64, c: DeathCause) {
    if let Some(slot) = v.iter_mut().find(|(k, _)| *k == id) {
        slot.1 = c;
    } else {
        v.push((id, c));
    }
}
pub fn death_cause_setdefault(v: &mut Vec<(i64, DeathCause)>, id: i64, c: DeathCause) {
    if !v.iter().any(|(k, _)| *k == id) {
        v.push((id, c));
    }
}
pub fn death_cause_get(v: &[(i64, DeathCause)], id: i64) -> Option<DeathCause> {
    v.iter().find(|(k, _)| *k == id).map(|(_, c)| *c)
}

impl Engine {
    /// `apply_damage(source, target, amount, type, controller, attacker=, target_player_index=)`.
    /// `source` is a unit entity id (damage sources in this engine are units or None).
    pub fn apply_damage(
        &mut self,
        source_unit: Option<i64>,
        target: Option<i64>,
        amount: i64,
        dt: DamageType,
        controller: i64,
        target_player_index: Option<i64>,
    ) -> DamageResult {
        self.apply_damage_full(source_unit, target, amount, dt, controller, None, target_player_index)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn apply_damage_full(
        &mut self,
        source_unit: Option<i64>,
        target: Option<i64>,
        amount: i64,
        dt: DamageType,
        controller: i64,
        attacker: Option<i64>,
        target_player_index: Option<i64>,
    ) -> DamageResult {
        let target_unit = target.filter(|t| self.try_find_board_entity(*t).map_or(false, |e| e.is_unit()));
        let zero_combat_contact = amount == 0 && target_unit.is_some() && dt == DamageType::Combat && attacker.is_some();
        let zero_barrier_contact = amount == 0
            && (target_unit.map_or(false, |t| self.find_unit(t).barrier_charges > 0)
                || (target.is_none()
                    && self.p(target_player_index.unwrap_or(1 - controller)).leader_barrier_charges > 0));
        if amount < 0 || (amount == 0 && !zero_combat_contact && !zero_barrier_contact) {
            return DamageResult { requested_amount: amount, ..Default::default() };
        }
        if let Some(t) = target_unit {
            return self.apply_damage_to_unit(source_unit, t, amount, dt, controller, attacker);
        }
        let pi = target_player_index.unwrap_or(1 - controller);
        self.apply_damage_to_leader(source_unit, pi, amount, dt, controller)
    }

    fn super_evolution_protection_active(&self, t: &Unit) -> bool {
        t.super_evolved && self.entity_owner(t.entity_id) == self.state.active_player
    }

    pub fn effect_destroy_immunity_active(&self, t: &Unit) -> bool {
        // remove_all_abilities() clears the granted flag, so a set flag means it was granted after any
        // silence (same model as granted_last_words in death.rs); only the printed passive is gated.
        t.effect_destroy_immunity
            || (!t.printed_abilities_removed && rb().cannot_be_destroyed_by_effects(t.definition.card_id))
    }

    pub fn attempt_effect_destroy_unit(
        &mut self,
        tid: i64,
        controller: i64,
        source_entity_id: Option<i64>,
        source_card_id: Option<i64>,
    ) -> bool {
        self.attempt_effect_destroy_unit_ab(tid, controller, source_entity_id, source_card_id, None)
    }

    pub fn attempt_effect_destroy_unit_ab(
        &mut self,
        tid: i64,
        controller: i64,
        source_entity_id: Option<i64>,
        source_card_id: Option<i64>,
        ability: Option<&'static str>,
    ) -> bool {
        let t = self.find_unit(tid);
        if self.effect_destroy_immunity_active(t) {
            let printed = !t.printed_abilities_removed && rb().cannot_be_destroyed_by_effects(t.definition.card_id);
            let mut md = dict! {
                "source_card_id" => source_card_id,
                "protected_card_id" => t.definition.card_id,
                "printed_ability" => printed,
                "granted_ability" => t.effect_destroy_immunity,
            };
            if let Some(a) = ability {
                md.set("ability", a);
            }
            let mut ev = GameEvent::new(EventType::EffectDestroyPrevented, controller);
            ev.source_id = source_entity_id;
            ev.target_id = Some(tid);
            ev.metadata = md;
            self.emit(ev);
            return false;
        }
        if self.super_evolution_protection_active(t) {
            return false;
        }
        death_cause_set(&mut self.death_causes, tid, DeathCause::EffectDestroy);
        self.find_unit_mut(tid).health = 0;
        true
    }

    fn apply_damage_to_unit(
        &mut self,
        source_unit: Option<i64>,
        tid: i64,
        mut amount: i64,
        dt: DamageType,
        controller: i64,
        attacker: Option<i64>,
    ) -> DamageResult {
        let requested = amount;
        let t = self.find_unit(tid);
        let health_before = t.health;
        let tcard = t.definition;
        let mut prevented = 0;
        let mut barrier_consumed = false;
        if amount > 0 && self.super_evolution_protection_active(t) {
            prevented += amount;
            let mut ev = GameEvent::new(EventType::DamagePrevented, controller);
            ev.source_id = source_unit;
            ev.target_id = Some(tid);
            ev.amount = amount;
            ev.metadata = dict! {"super_evolved" => true, "damage_type" => dt.as_str()};
            self.emit(ev);
            amount = 0;
        }
        let t = self.find_unit(tid);
        let replacement = if t.printed_abilities_removed { None } else { rb().incoming_damage_replacement(tcard.card_id) };
        if let Some((threshold, rep)) = replacement {
            if amount >= threshold {
                let pr = amount - rep;
                amount = rep;
                prevented += pr;
                let mut ev = GameEvent::new(EventType::DamagePrevented, controller);
                ev.source_id = source_unit;
                ev.target_id = Some(tid);
                ev.amount = pr;
                ev.metadata = dict! {
                    "incoming_damage_replacement" => true,
                    "damage_type" => dt.as_str(),
                    "threshold" => threshold,
                    "requested_amount" => requested,
                    "replacement_amount" => rep,
                    "card_id" => tcard.card_id,
                };
                self.emit(ev);
            }
        }
        if amount >= 0 && self.find_unit(tid).barrier_charges > 0 {
            self.find_unit_mut(tid).barrier_charges -= 1;
            prevented += amount;
            barrier_consumed = true;
            let mut ev = GameEvent::new(EventType::DamagePrevented, controller);
            ev.source_id = source_unit;
            ev.target_id = Some(tid);
            ev.amount = amount;
            ev.metadata = dict! {"barrier" => true};
            self.emit(ev);
            let mut ev = GameEvent::new(EventType::BarrierConsumed, controller);
            ev.target_id = Some(tid);
            ev.metadata = dict! {"card_id" => tcard.card_id};
            self.emit(ev);
        }
        let actual = if barrier_consumed { 0 } else { amount.min(health_before) };
        self.find_unit_mut(tid).health -= actual;
        let mut health_after = self.find_unit(tid).health;
        let mut lethal = health_after <= 0;
        if actual > 0 {
            let mut ev = GameEvent::new(EventType::DamageApplied, controller);
            ev.source_id = source_unit;
            ev.target_id = Some(tid);
            ev.amount = actual;
            ev.metadata = dict! {"damage_type" => dt.as_str()};
            self.emit(ev);
        }
        match dt {
            DamageType::Combat => {
                if lethal {
                    death_cause_set(&mut self.death_causes, tid, DeathCause::Combat);
                }
            }
            DamageType::Effect => {
                if lethal {
                    death_cause_setdefault(&mut self.death_causes, tid, DeathCause::ZeroHealth);
                }
            }
            _ => {}
        }
        if dt == DamageType::Combat {
            if let Some(a) = attacker {
                if self.find_unit(a).has_rt(Rt::Bane) {
                    let acard = self.find_unit(a).definition.card_id;
                    let mut ev = GameEvent::new(EventType::BaneTriggered, controller);
                    ev.source_id = Some(a);
                    ev.target_id = Some(tid);
                    ev.metadata = dict! {"card_id" => acard};
                    self.emit(ev);
                    if self.attempt_effect_destroy_unit_ab(tid, controller, Some(a), Some(acard), Some("必杀")) {
                        health_after = 0;
                        lethal = true;
                    }
                }
            }
        }
        // Drain: only combat damage dealt by a follower on its owner's turn (never the
        // defender's counter-damage); the heal is the damage dealt after prevention, so
        // overkill counts in full while a consumed barrier heals nothing.
        let drain_dealt = if barrier_consumed { 0 } else { amount };
        if dt == DamageType::Combat && drain_dealt > 0 {
            if let Some(a) = attacker {
                if self.find_unit(a).has_rt(Rt::Drain) && self.entity_owner(a) == self.state.active_player {
                    let owner = self.entity_owner(a);
                    let acard = self.find_unit(a).definition.card_id;
                    let heal = drain_dealt;
                    let p = self.pm(owner);
                    let bh = p.health;
                    p.health = (p.health + heal).min(p.max_health);
                    let ah = p.health - bh;
                    let mut ev = GameEvent::new(EventType::DrainHealed, owner);
                    ev.source_id = Some(a);
                    ev.amount = ah;
                    ev.metadata = dict! {"card_id" => acard};
                    self.emit(ev);
                    if ah > 0 {
                        let mut ev = GameEvent::new(EventType::LeaderHealed, owner);
                        ev.source_id = Some(a);
                        ev.amount = ah;
                        ev.metadata = dict! {"card_id" => acard};
                        self.emit(ev);
                    }
                }
            }
        }
        if actual > 0 && self.find_unit(tid).health > 0 {
            let owner = self.entity_owner(tid);
            let src_card = source_unit.and_then(|s| self.try_find_board_entity(s)).map(|e| e.definition().card_id);
            let snap = Val::Board(ObjRef::of(self.find_board_entity(Some(tid))));
            let hnow = self.find_unit(tid).health;
            let mut ev = GameEvent::new(EventType::FollowerDamagedSurvived, owner);
            ev.source_id = Some(tid);
            ev.amount = actual;
            ev.metadata = dict! {
                "source" => snap,
                "card_id" => tcard.card_id,
                "damage_type" => dt.as_str(),
                "damage_source_card_id" => src_card,
                "damage_source_entity_id" => source_unit,
                "health_before" => health_before,
                "health_after" => hnow,
            };
            self.emit(ev);
        }
        DamageResult {
            requested_amount: requested,
            prevented_amount: prevented,
            actual_amount: actual,
            target_health_before: health_before,
            target_health_after: health_after,
            barrier_consumed,
            lethal,
        }
    }

    /// Ambush is lost when the follower attacks (turns.rs) or deals damage with its own
    /// ability. `source_entity_id` must be the follower whose ability is resolving (callers
    /// pass None for emblem frames, whose source is the triggering event's source); spells,
    /// amulets and departed units never match, and taking damage never removes Ambush.
    pub fn ability_damage_breaks_ambush(&mut self, source_entity_id: Option<i64>, amount: i64) {
        let sid = match source_entity_id {
            Some(s) if amount > 0 => s,
            _ => return,
        };
        if !self.try_find_board_entity(sid).and_then(|e| e.as_unit()).map_or(false, |u| u.ambush_active) {
            return;
        }
        let owner = self.entity_owner(sid);
        self.find_unit_mut(sid).ambush_active = false;
        let mut ev = GameEvent::new(EventType::AmbushLost, owner);
        ev.source_id = Some(sid);
        self.emit(ev);
    }

    fn leader_damage_modifier_active(&self, m: &LeaderDamageModifier) -> bool {
        if &*m.duration != "while_source_in_play" {
            return true;
        }
        let (sc, se, scid) = match (m.source_controller, m.source_entity_id, m.source_card_id) {
            (Some(c), Some(e), Some(i)) if c == 0 || c == 1 => (c, e, i),
            _ => return false,
        };
        self.p(sc).board.iter().any(|e| e.entity_id() == se && e.definition().card_id == scid)
    }

    fn apply_damage_to_leader(
        &mut self,
        source_unit: Option<i64>,
        pi: i64,
        amount: i64,
        dt: DamageType,
        controller: i64,
    ) -> DamageResult {
        let health_before = self.p(pi).health;
        let active: Vec<LeaderDamageModifier> = self
            .p(pi)
            .leader_damage_modifiers
            .iter()
            .filter(|m| self.leader_damage_modifier_active(m))
            .cloned()
            .collect();
        let modifier_amount: i64 = active.iter().filter(|m| &*m.mode == "additive").map(|m| m.amount).sum();
        let mut modified = 0.max(amount + modifier_amount);
        let rep_ids: Vec<i64> = active.iter().filter(|m| &*m.mode == "set_zero_if_positive").map(|m| m.modifier_id).collect();
        let mut prevented = 0;
        let mut barrier_consumed = false;
        if modified > 0 && !rep_ids.is_empty() {
            prevented = modified;
            modified = 0;
            let mut ev = GameEvent::new(EventType::DamagePrevented, controller);
            ev.source_id = source_unit;
            ev.amount = prevented;
            ev.metadata = dict! {
                "target_player" => pi,
                "leader_damage_replacement" => true,
                "damage_type" => dt.as_str(),
                "requested_amount" => amount,
                "modifier_ids" => Val::ints(&rep_ids),
            };
            self.emit(ev);
        } else if modified >= 0 && self.p(pi).leader_barrier_charges > 0 {
            self.pm(pi).leader_barrier_charges -= 1;
            prevented = modified;
            modified = 0;
            barrier_consumed = true;
            let mut ev = GameEvent::new(EventType::DamagePrevented, controller);
            ev.source_id = source_unit;
            ev.amount = prevented;
            ev.metadata = dict! {"target_player" => pi, "barrier" => true, "damage_type" => dt.as_str()};
            self.emit(ev);
            let mut ev = GameEvent::new(EventType::BarrierConsumed, controller);
            ev.metadata = dict! {"target_player" => pi, "leader_barrier" => true};
            self.emit(ev);
        }
        let actual = modified.min(health_before);
        self.pm(pi).health -= actual;
        let mut ev = GameEvent::new(EventType::DamageApplied, controller);
        ev.source_id = source_unit;
        ev.amount = actual;
        ev.metadata = dict! {
            "target_player" => pi,
            "damage_type" => dt.as_str(),
            "base_amount" => amount,
            "modifier_amount" => modifier_amount,
            "replacement_modifier_ids" => Val::ints(&rep_ids),
            "barrier_consumed" => barrier_consumed,
        };
        self.emit(ev);
        if let Some(s) = source_unit.filter(|_| dt == DamageType::Combat) {
            let has_drain = self.try_find_board_entity(s).and_then(|e| e.as_unit()).map_or(false, |u| u.has_rt(Rt::Drain));
            if has_drain && self.entity_owner(s) == self.state.active_player {
                let owner = self.entity_owner(s);
                let scard = self.find_unit(s).definition.card_id;
                let p = self.pm(owner);
                let bh = p.health;
                p.health = (p.health + modified).min(p.max_health);
                let ah = p.health - bh;
                let mut ev = GameEvent::new(EventType::DrainHealed, owner);
                ev.source_id = Some(s);
                ev.amount = ah;
                ev.metadata = dict! {"card_id" => scard};
                self.emit(ev);
                if ah > 0 {
                    let mut ev = GameEvent::new(EventType::LeaderHealed, owner);
                    ev.source_id = Some(s);
                    ev.amount = ah;
                    ev.metadata = dict! {"card_id" => scard};
                    self.emit(ev);
                }
            }
        }
        let after = self.p(pi).health;
        DamageResult {
            requested_amount: amount,
            prevented_amount: prevented,
            actual_amount: actual,
            target_health_before: health_before,
            target_health_after: after,
            barrier_consumed,
            lethal: after <= 0,
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn send_to_graveyard_full(
        &mut self,
        pi: i64,
        card: Card,
        cause: &'static str,
        source_entity_id: Option<i64>,
        derived: bool,
        origin: CardOrigin,
        token: bool,
        source_origin: Option<CardOrigin>,
    ) -> GraveyardCard {
        let eid = match source_entity_id {
            Some(e) => e,
            None => self.state.allocate_entity_id(),
        };
        let p = self.pm(pi);
        let seq = p.next_graveyard_sequence;
        p.next_graveyard_sequence += 1;
        let gc = GraveyardCard::new(card, eid, pi, seq, cause.into(), derived, origin, token, source_origin);
        hist_mut(&mut p.graveyard).push(gc.clone());
        let before = p.shadows;
        p.add_shadows(1);
        let after = p.shadows;
        let mut ev = GameEvent::new(EventType::GraveyardEntered, pi);
        ev.source_id = source_entity_id;
        ev.amount = 1;
        ev.metadata = dict! {
            "card_id" => card.card_id,
            "entity_id" => eid,
            "cause" => cause,
            "derived" => derived,
            "origin" => origin.as_str(),
            "token" => token,
            "shadows_before" => before,
            "shadows_after" => after,
        };
        self.emit(ev);
        let mut ev = GameEvent::new(EventType::ShadowsChanged, pi);
        ev.amount = 1;
        ev.metadata = dict! {"change" => "gain", "shadows_before" => before, "shadows_after" => after};
        self.emit(ev);
        gc
    }

    pub fn send_to_graveyard(
        &mut self,
        pi: i64,
        card: Card,
        cause: &'static str,
        source_entity_id: Option<i64>,
        origin: CardOrigin,
        source_origin: Option<CardOrigin>,
    ) -> GraveyardCard {
        self.send_to_graveyard_full(pi, card, cause, source_entity_id, false, origin, false, source_origin)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn record_destroyed_follower(
        &mut self,
        pi: i64,
        def: Card,
        cause: DeathCause,
        derived: bool,
        token: bool,
        origin: CardOrigin,
        source_origin: Option<CardOrigin>,
    ) {
        let r = DestroyedFollowerRecord::new(
            def,
            pi,
            self.state.next_death_sequence,
            cause,
            derived,
            token,
            origin,
            source_origin,
            self.turn(),
        );
        hist_mut(&mut self.state.destroyed_followers).push(r);
        self.state.next_death_sequence += 1;
    }

    #[allow(clippy::too_many_arguments)]
    pub fn record_destroyed_amulet(
        &mut self,
        pi: i64,
        def: Card,
        cause: DeathCause,
        derived: bool,
        token: bool,
        origin: CardOrigin,
        source_origin: Option<CardOrigin>,
        play_mode_id: Option<Str>,
        summon_countdown: Option<i64>,
    ) {
        let r = DestroyedAmuletRecord::new(
            def,
            pi,
            self.state.next_death_sequence,
            cause,
            derived,
            token,
            origin,
            source_origin,
            self.turn(),
            play_mode_id,
            summon_countdown,
        );
        hist_mut(&mut self.state.destroyed_amulets).push(r);
        self.state.next_death_sequence += 1;
    }

    pub fn record_follower_entry(&mut self, pi: i64, def: Card, cause: &'static str) {
        let r = FollowerEntryRecord {
            definition: def,
            owner: pi,
            entry_sequence: self.state.next_follower_entry_sequence,
            entered_turn: self.turn(),
            entry_cause: cause.into(),
        };
        hist_mut(&mut self.state.follower_entries).push(r);
        self.state.next_follower_entry_sequence += 1;
    }
}
