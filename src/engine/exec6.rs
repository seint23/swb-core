//! Ported per-kind executors (batch 4): grants, restrictions, shadows,
//! leader barrier, replay fanfare, spellboost.

use super::exec::expires_for_player;
use super::*;
use crate::dict;
use crate::val::Val;
use crate::illegal;

enum Grantable {
    Hand(i64, usize),
    Board(i64),
}

impl Engine {
    pub fn execute_add_shadows(&mut self, effect: &OpRef, fid: u64) {
        if effect.amount < 0 {
            illegal!("add_shadows amount must be non-negative");
        }
        if effect.amount == 0 {
            return;
        }
        let f = self.fr(fid);
        let (controller, seid, scid) = (f.controller, f.source_entity_id, f.source_card_id);
        let pi = if effect.target == TargetKind::EnemyLeader { 1 - controller } else { controller };
        let p = self.pm(pi);
        let before = p.shadows;
        p.add_shadows(effect.amount);
        let after = p.shadows;
        let mut ev = GameEvent::new(EventType::ShadowsChanged, pi);
        ev.source_id = seid;
        ev.amount = effect.amount;
        ev.metadata = dict! {
            "change" => "gain",
            "shadows_before" => before,
            "shadows_after" => after,
            "source_card_id" => scid,
            "target_player" => pi,
        };
        self.emit(ev);
    }

    pub fn execute_add_random_keywords(&mut self, effect: &OpRef, fid: u64, target_id: Option<i64>) {
        if effect.keywords.is_empty() || effect.amount > effect.keywords.len() as i64 {
            illegal!("add_random_keywords requires enough keyword candidates");
        }
        let picked = self.rng.sample(&effect.keywords, effect.amount.max(0) as usize);
        for k in picked {
            let mut o = (**effect).clone();
            o.kind = EffectKind::AddKeyword;
            o.keyword = Some(k);
            o.keywords = vec![];
            self.execute_keyword_change(&OpRef::new(o), fid, target_id, true);
        }
    }

    fn grantable_follower_target(&self, target_id: Option<i64>) -> Option<Grantable> {
        let t = target_id?;
        for o in 0..2 {
            if let Some(i) = self.find_hand_card(o, t) {
                return if self.p(o).hand[i].definition.is_follower { Some(Grantable::Hand(o, i)) } else { None };
            }
        }
        match self.try_find_board_entity(t) {
            Some(BoardCard::Unit(_)) => Some(Grantable::Board(t)),
            _ => None,
        }
    }

    fn ability_granted(&mut self, fid: u64, tid: i64, cid: i64, ability: &'static str, zone: &'static str) {
        let f = self.fr(fid);
        let mut ev = GameEvent::new(EventType::CardAbilityGranted, f.controller);
        ev.source_id = f.source_entity_id;
        ev.target_id = Some(tid);
        ev.metadata = dict! {"card_id" => cid, "ability" => ability, "zone" => zone, "source_card_id" => f.source_card_id};
        self.emit(ev);
    }

    pub fn execute_grant_last_words(&mut self, effect: &OpRef, fid: u64, target_id: Option<i64>) {
        let t = match self.grantable_follower_target(target_id) {
            None => return,
            Some(t) => t,
        };
        if effect.granted_operations.is_empty() {
            illegal!("grant_last_words requires operations");
        }
        let ops = effect.granted_operations.clone();
        match t {
            Grantable::Hand(o, i) => {
                let c = &mut self.pm(o).hand[i];
                c.granted_last_words.push(ops);
                let (eid, cid) = (c.entity_id, c.card_id());
                self.ability_granted(fid, eid, cid, "last_words", "hand");
            }
            Grantable::Board(id) => {
                let u = self.find_unit_mut(id);
                u.granted_last_words.push(ops);
                let cid = u.definition.card_id;
                self.ability_granted(fid, id, cid, "last_words", "board");
            }
        }
    }

    pub fn execute_grant_effect_destroy_immunity(&mut self, fid: u64, target_id: Option<i64>) {
        match self.grantable_follower_target(target_id) {
            None => {}
            Some(Grantable::Hand(o, i)) => {
                let c = &mut self.pm(o).hand[i];
                c.effect_destroy_immunity = true;
                let (eid, cid) = (c.entity_id, c.card_id());
                self.ability_granted(fid, eid, cid, "cannot_be_destroyed_by_effects", "hand");
            }
            Some(Grantable::Board(id)) => {
                let u = self.find_unit_mut(id);
                u.effect_destroy_immunity = true;
                let cid = u.definition.card_id;
                self.ability_granted(fid, id, cid, "cannot_be_destroyed_by_effects", "board");
            }
        }
    }

    pub fn execute_add_leader_barrier(&mut self, effect: &OpRef, fid: u64) {
        let f = self.fr(fid);
        let (controller, seid) = (f.controller, f.source_entity_id);
        let pi = if effect.target == TargetKind::OwnLeader { controller } else { 1 - controller };
        self.pm(pi).leader_barrier_charges += effect.amount;
        let charges = self.p(pi).leader_barrier_charges;
        let mut ev = GameEvent::new(EventType::LeaderBarrierGranted, controller);
        ev.source_id = seid;
        ev.amount = effect.amount;
        ev.metadata = dict! {"target_player" => pi, "charges" => charges};
        self.emit(ev);
    }

    pub fn execute_replay_source_fanfare(&mut self, fid: u64, target_id: Option<i64>) {
        let e = self.find_board_entity(target_id);
        let f = self.fr(fid).clone();
        match e {
            BoardCard::Unit(u) if Some(u.entity_id) == f.source_entity_id => {}
            _ => return,
        }
        let ops = rb().operations_for(e.definition().card_id, Trigger::Fanfare).clone();
        if ops.is_empty() {
            return;
        }
        let label = format!("{}/replay_fanfare", f.label);
        self.queue_effects_from_frame(&f, ops, &label, None);
    }

    pub fn execute_grant_attacks_per_turn(&mut self, effect: &OpRef, fid: u64, target_id: Option<i64>) {
        let tid = self.find_board_entity(target_id).entity_id();
        let f = self.fr(fid);
        let (controller, seid) = (f.controller, f.source_entity_id);
        let efp = expires_for_player(effect.duration, controller, Some(self.state.active_player));
        let u = match self.find_board_entity_mut(tid) {
            BoardCard::Unit(u) => u,
            _ => illegal!("grant_attacks_per_turn target must be a follower"),
        };
        let before = u.attacks_per_turn();
        u.grant_attacks_per_turn(effect.amount, effect.duration.as_str(), efp);
        let after = u.attacks_per_turn();
        let mut ev = GameEvent::new(EventType::FollowerAttackCapacityGranted, controller);
        ev.source_id = seid;
        ev.target_id = Some(tid);
        ev.amount = after;
        ev.metadata = dict! {"before" => before, "duration" => effect.duration.as_str()};
        self.emit(ev);
    }

    pub fn execute_grant_turn_end_destroy(&mut self, effect: &OpRef, fid: u64, target_id: Option<i64>, banish: bool) {
        let timing = if banish { effect.turn_end_banish_timing } else { effect.turn_end_destroy_timing };
        let timing = match timing {
            None => illegal!("GRANT_TURN_END_{} requires timing", if banish { "BANISH" } else { "DESTROY" }),
            Some(t) => t,
        };
        let tid = self.find_board_entity(target_id).entity_id();
        let owner = self.entity_owner(tid);
        let f = self.fr(fid);
        let (seid, scid) = (f.source_entity_id, f.source_card_id);
        let u = match self.find_board_entity_mut(tid) {
            BoardCard::Unit(u) => u,
            _ => illegal!("grant_turn_end target must be a follower"),
        };
        let bit = timing_bit(timing);
        let slot = if banish { &mut u.turn_end_banish_timings } else { &mut u.turn_end_destroy_timings };
        if *slot & bit != 0 {
            return;
        }
        *slot |= bit;
        let cid = u.definition.card_id;
        let et = if banish { EventType::FollowerTurnEndBanishGranted } else { EventType::FollowerTurnEndDestroyGranted };
        let mut ev = GameEvent::new(et, owner);
        ev.source_id = seid;
        ev.target_id = Some(tid);
        ev.metadata = dict! {"source_card_id" => scid, "target_card_id" => cid, "timing" => timing.as_str()};
        self.emit(ev);
    }

    pub fn execute_grant_turn_end_ability(&mut self, effect: &OpRef, fid: u64, target_id: Option<i64>) {
        let timing = match effect.turn_end_ability_timing {
            Some(t) if !effect.granted_operations.is_empty() => t,
            _ => illegal!("GRANT_TURN_END_ABILITY requires timing and operations"),
        };
        let tid = self.find_board_entity(target_id).entity_id();
        let f = self.fr(fid);
        let (seid, scid) = (f.source_entity_id, f.source_card_id);
        let u = match self.find_board_entity_mut(tid) {
            BoardCard::Unit(u) => u,
            _ => illegal!("grant_turn_end_ability target must be a follower"),
        };
        u.granted_turn_end_abilities.push(GrantedTurnEndAbility { timing, operations: effect.granted_operations.clone() });
        let cid = u.definition.card_id;
        let owner = self.entity_owner(tid);
        let mut ev = GameEvent::new(EventType::FollowerTurnEndAbilityGranted, owner);
        ev.source_id = seid;
        ev.target_id = Some(tid);
        ev.metadata = dict! {
            "source_card_id" => scid,
            "target_card_id" => cid,
            "timing" => timing.as_str(),
            "operation_count" => effect.granted_operations.len() as i64,
        };
        self.emit(ev);
    }

    pub fn execute_attack_restriction(&mut self, effect: &OpRef, fid: u64, target_id: Option<i64>, add: bool) {
        let r = match effect.restriction.as_deref().and_then(AttackRestriction::from_str_opt) {
            Some(r) => r,
            None => illegal!("{} requires a restriction", effect.kind.as_str()),
        };
        let tid = self.find_board_entity(target_id).entity_id();
        let controller = self.fr(fid).controller;
        let efp = expires_for_player(effect.duration, controller, Some(self.state.active_player));
        let u = match self.find_board_entity_mut(tid) {
            BoardCard::Unit(u) => u,
            _ => illegal!("Attack restriction target must be a follower"),
        };
        if add {
            u.add_attack_restriction(r, effect.duration.as_str(), efp);
        } else {
            u.remove_attack_restriction(r);
        }
    }

    pub fn execute_targeting_restriction(&mut self, effect: &OpRef, fid: u64, target_id: Option<i64>, add: bool) {
        let r = match effect.restriction.as_deref().and_then(TargetingRestriction::from_str_opt) {
            Some(r) => r,
            None => illegal!("{} requires a restriction", effect.kind.as_str()),
        };
        let tid = self.find_board_entity(target_id).entity_id();
        let controller = self.fr(fid).controller;
        let efp = expires_for_player(effect.duration, controller, Some(self.state.active_player));
        let u = match self.find_board_entity_mut(tid) {
            BoardCard::Unit(u) => u,
            _ => illegal!("Targeting restriction target must be a follower"),
        };
        if add {
            u.add_targeting_restriction(r, effect.duration.as_str(), efp);
        } else {
            u.remove_targeting_restriction(r);
        }
    }

    pub fn execute_spellboost_hand(&mut self, effect: &OpRef, fid: u64, target_id: Option<i64>) {
        let amount = effect.amount;
        if amount <= 0 {
            return;
        }
        let tid = match target_id {
            None => return,
            Some(t) => t,
        };
        let f = self.fr(fid);
        let (controller, seid, scid) = (f.controller, f.source_entity_id, f.source_card_id);
        let hi = self.find_hand_card_req(controller, Some(tid));
        let c = &mut self.pm(controller).hand[hi];
        c.apply_spellboost(amount);
        let (eid, cid, cnt) = (c.entity_id, c.card_id(), c.spellboost_count);
        let mut ev = GameEvent::new(EventType::Spellboosted, controller);
        ev.source_id = Some(eid);
        ev.amount = amount;
        ev.metadata = dict! {
            "card_id" => cid,
            "spellboost_count" => cnt,
            "source_card_id" => scid,
            "source_entity_id" => seid,
        };
        self.emit(ev);
        let _ = Val::None;
    }
}
