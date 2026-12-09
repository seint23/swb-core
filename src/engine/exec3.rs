//! Ported per-kind executors (batch 1): evolution ops, keywords, abilities,
//! leader modifiers, cost changes, add/copy to hand.

use super::exec::expires_for_player;
use super::*;
use crate::dict;
use crate::kw::Rt;
use crate::val::Val;
use crate::{illegal, internal};

pub fn rt_strict(name: &str) -> Rt {
    match Rt::from_name_normalized(name) {
        Some(r) => r,
        None => internal!("ValueError: Keyword {name:?} is not a supported runtime unit keyword"),
    }
}

impl Engine {
    pub fn execute_evolve_unit_op(&mut self, _fid: u64, target_id: Option<i64>, sup: bool) {
        let tid = match target_id {
            Some(t) if self.try_find_board_entity(t).is_some() => t,
            _ => return,
        };
        match self.find_board_entity(Some(tid)) {
            BoardCard::Unit(u) if !u.evolved => {}
            _ => return,
        }
        let owner = self.entity_owner(tid);
        self.apply_evolution_state(tid, owner, sup, "effect", false);
    }

    pub fn execute_keyword_change(&mut self, effect: &OpRef, fid: u64, target_id: Option<i64>, add: bool) {
        let kw = match &effect.keyword {
            None => illegal!("{} requires a keyword", effect.kind.as_str()),
            Some(k) => k.clone(),
        };
        let f = self.fr(fid);
        let in_hand_listener = f.listener_activation_zone.as_deref() == Some("hand");
        let resolved = if effect.target == TargetKind::SelfTarget {
            if in_hand_listener {
                f.listener_activation_entity_id
            } else {
                f.source_entity_id
            }
        } else {
            target_id
        };
        let controller = f.controller;
        let hand_required = matches!(
            effect.target,
            TargetKind::OwnHand | TargetKind::RandomOwnHand | TargetKind::RandomEnemyHand | TargetKind::AllOwnHand | TargetKind::AllEnemyHand
        ) || (effect.target == TargetKind::SelfTarget && in_hand_listener);
        let mut hand_target: Option<(i64, usize)> = None;
        if hand_required || effect.target == TargetKind::PreviousTarget {
            let found = resolved.and_then(|id| (0..2).find_map(|o| self.find_hand_card(o, id).map(|i| (o, i))));
            match found {
                Some(x) => hand_target = Some(x),
                None => {
                    if hand_required {
                        match resolved {
                            None => illegal!("A hand target is required"),
                            Some(id) => illegal!("Hand entity {id} does not exist"),
                        }
                    }
                }
            }
        }
        let efp = expires_for_player(effect.duration, controller, Some(self.state.active_player));
        let rt = rt_strict(&kw);
        let dur = effect.duration.as_str();
        if let Some((o, i)) = hand_target {
            let c = &mut self.pm(o).hand[i];
            if !c.definition.is_follower {
                illegal!("Keyword target must be a follower");
            }
            if add {
                c.add_keyword(rt, dur, efp);
            } else {
                c.remove_keyword(rt, dur, efp);
            }
            return;
        }
        let id = match resolved {
            None => illegal!("A board entity target is required"),
            Some(i) => i,
        };
        let u = match self.find_board_entity_mut(id) {
            BoardCard::Unit(u) => u,
            _ => illegal!("Keyword target must be a follower"),
        };
        if add {
            u.add_keyword(rt, dur, efp);
        } else {
            u.remove_keyword(rt, dur, efp);
        }
    }

    pub fn execute_remove_all_abilities(&mut self, fid: u64, target_id: Option<i64>) {
        let tid = self.find_board_entity(target_id).entity_id();
        let u = match self.find_board_entity_mut(tid) {
            BoardCard::Unit(u) => u,
            _ => illegal!("remove_all_abilities target must be a follower"),
        };
        u.remove_all_abilities();
        let cid = u.definition.card_id;
        let f = self.fr(fid);
        let mut ev = GameEvent::new(EventType::FollowerAbilitiesRemoved, f.controller);
        ev.source_id = f.source_entity_id;
        ev.target_id = Some(tid);
        ev.metadata = dict! {"card_id" => cid};
        self.emit(ev);
    }

    pub fn execute_remove_last_words(&mut self, fid: u64, target_id: Option<i64>) {
        // A bound hand follower loses Last Words when it is played later.
        if let Some(t) = target_id {
            let hit = (0..2i64).find_map(|pi| self.find_hand_card(pi, t).map(|i| (pi, i)));
            if let Some((pi, i)) = hit {
                let hc = &mut self.pm(pi).hand[i];
                if !hc.definition.is_follower {
                    illegal!("remove_last_words hand target must be a follower");
                }
                hc.last_words_removed = true;
                return;
            }
        }
        let tid = self.find_board_entity(target_id).entity_id();
        let u = match self.find_board_entity_mut(tid) {
            BoardCard::Unit(u) => u,
            _ => illegal!("remove_last_words target must be a follower"),
        };
        u.last_words_removed = true;
        let cid = u.definition.card_id;
        let f = self.fr(fid);
        let mut ev = GameEvent::new(EventType::FollowerLastWordsRemoved, f.controller);
        ev.source_id = f.source_entity_id;
        ev.target_id = Some(tid);
        ev.metadata = dict! {"card_id" => cid};
        self.emit(ev);
    }

    pub fn execute_add_leader_damage_modifier(&mut self, effect: &OpRef, fid: u64) {
        let f = self.fr(fid);
        let (controller, seid, scid) = (f.controller, f.source_entity_id, f.source_card_id);
        let pi = if effect.target == TargetKind::OwnLeader { controller } else { 1 - controller };
        let bound = effect.duration == ModifierDuration::WhileSourceInPlay;
        let mid = self.allocate_modifier_id();
        let m = LeaderDamageModifier {
            modifier_id: mid,
            amount: effect.amount,
            duration: effect.duration.as_str().into(),
            expires_for_player: expires_for_player(effect.duration, controller, Some(self.state.active_player)),
            source_controller: if bound { Some(controller) } else { None },
            source_entity_id: if bound { seid } else { None },
            source_card_id: if bound { Some(scid) } else { None },
            mode: effect.leader_damage_mode.as_str().into(),
        };
        self.pm(pi).leader_damage_modifiers.push(m);
        let mut ev = GameEvent::new(EventType::LeaderDamageModifierAdded, controller);
        ev.source_id = seid;
        ev.amount = effect.amount;
        ev.metadata = dict! {
            "target_player" => pi,
            "duration" => effect.duration.as_str(),
            "modifier_id" => mid,
            "damage_mode" => effect.leader_damage_mode.as_str(),
        };
        self.emit(ev);
    }

    pub fn execute_add_combo(&mut self, effect: &OpRef, fid: u64) {
        if effect.amount < 0 {
            illegal!("add_combo amount must be non-negative");
        }
        let f = self.fr(fid);
        let (controller, seid, scid) = (f.controller, f.source_entity_id, f.source_card_id);
        let pi = if effect.target == TargetKind::EnemyLeader { 1 - controller } else { controller };
        self.record_combo(pi, effect.amount, Some(scid), seid, "effect");
    }

    fn cost_modifier(&mut self, effect: &Op, controller: i64) -> CostModifier {
        let mid = self.allocate_modifier_id();
        CostModifier {
            modifier_id: mid,
            mode: effect.mode.unwrap().as_str().into(),
            amount: effect.amount,
            duration: effect.duration.as_str().into(),
            expires_for_player: expires_for_player(effect.duration, controller, Some(self.state.active_player)),
        }
    }

    pub fn execute_change_cost(&mut self, effect: &OpRef, fid: u64, target_id: Option<i64>) {
        if effect.mode.is_none() {
            illegal!("CHANGE_COST requires a mode");
        }
        let controller = self.fr(fid).controller;
        let owner = if effect.target == TargetKind::AllEnemyHand { 1 - controller } else { controller };
        let hi = self.find_hand_card_req(owner, target_id);
        let m = self.cost_modifier(effect, controller);
        self.pm(owner).hand[hi].cost_modifiers.push(m);
    }

    pub fn execute_add_card(&mut self, effect: &OpRef, fid: u64) {
        let cid = match effect.card_id {
            None => illegal!("ADD_CARD requires a card_id"),
            Some(c) => c,
        };
        let def = match rb().card(cid) {
            None => illegal!("Card {cid} not found for ADD_CARD"),
            Some(d) => d,
        };
        let controller = self.fr(fid).controller;
        let origin = origin_for_added_card(def);
        let token = def.is_token() || origin == CardOrigin::Token;
        if self.p(controller).hand.len() >= self.cfg.max_hand {
            if let Some(tk) = &effect.target_key {
                self.bind_targets(fid, tk, &[], effect, None);
            }
            self.send_to_graveyard_full(controller, def, "hand_full", None, origin.is_derived(), origin, token, None);
            return;
        }
        let hid = self.append_hand_card(controller, DeckEntry::plain(def), origin, None);
        let hi = self.find_hand_card(controller, hid).unwrap();
        self.pm(controller).hand[hi].public_known = true;
        if let Some(tk) = &effect.target_key {
            let snap = Self::bound_hand_snapshot(controller, &self.p(controller).hand[hi]);
            self.bind_targets(fid, tk, &[hid], effect, Some(vec![snap]));
        }
        if effect.mode.is_some() {
            let m = self.cost_modifier(effect, controller);
            self.pm(controller).hand[hi].cost_modifiers.push(m);
        }
        let cost_after = self.p(controller).hand[hi].current_cost();
        let mut ev = GameEvent::new(EventType::CardAddedToHand, controller);
        ev.metadata = dict! {
            "card_id" => def.card_id,
            "entity_id" => hid,
            "card" => Val::Card(def),
            "origin" => origin.as_str(),
            "derived" => origin.is_derived(),
            "token" => token,
            "cost_after" => cost_after,
        };
        self.emit(ev);
    }

    pub fn bound_snapshot_for_effect(&self, effect: &Op, fid: u64, target_id: Option<i64>) -> Option<BoundTargetSnapshot> {
        let (tk, tid) = match (&effect.target_key, target_id) {
            (Some(k), Some(t)) => (k, t),
            _ => return None,
        };
        self.fr(fid).binding_snapshots(tk).and_then(|v| v.iter().find(|s| s.entity_id == tid)).cloned()
    }

    pub fn execute_copy_to_hand(&mut self, effect: &OpRef, fid: u64, target_id: Option<i64>) {
        let mut target_def: Option<Card> = None;
        if let Some(t) = target_id {
            target_def = match self.try_find_board_entity(t) {
                Some(e) => Some(e.definition()),
                None => (0..2).find_map(|o| self.find_hand_card(o, t).map(|i| self.p(o).hand[i].definition)),
            };
        }
        let snap = self.bound_snapshot_for_effect(effect, fid, target_id);
        let def = match (target_def, snap) {
            (Some(d), _) => d,
            (None, Some(s)) => s.definition,
            _ => return,
        };
        let controller = self.fr(fid).controller;
        let origin = origin_for_added_card(def);
        if self.p(controller).hand.len() >= self.cfg.max_hand {
            self.send_to_graveyard_full(controller, def, "hand_full", None, true, origin, def.is_token(), None);
            return;
        }
        let hid = self.append_hand_card(controller, DeckEntry::plain(def), origin, None);
        let hi = self.find_hand_card(controller, hid).unwrap();
        if effect.mode.is_some() {
            let m = self.cost_modifier(effect, controller);
            self.pm(controller).hand[hi].cost_modifiers.push(m);
        }
        let hc = self.p(controller).hand[hi].clone();
        let mut ev = GameEvent::new(EventType::CardAddedToHand, controller);
        ev.source_id = Some(hid);
        ev.metadata = dict! {
            "card_id" => def.card_id,
            "card" => Val::Card(def),
            "source" => Val::Hand(Box::new(hc.clone())),
            "origin" => origin.as_str(),
            "derived" => true,
            "token" => def.is_token(),
            "copied_from_entity_id" => target_id,
            "revealed" => false,
            "cost_after" => hc.current_cost(),
        };
        self.emit(ev);
    }
}
