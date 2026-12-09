//! Ported per-kind executors (batch 3): transform, set_stats, necromancy,
//! reanimate, faith, earth sigil entry.

use super::combat::death_cause_get;
use super::exec::expires_for_player;
use super::*;
use crate::val::ObjRef;
use crate::dict;
use crate::val::Val;
use crate::illegal;

pub const MAX_RANDOM_DISTRIBUTION_TOTAL: i64 = 10_000;

impl Engine {
    fn transformed_md(snap: Val, old: Card, new: Card) -> crate::val::Dict {
        dict! {
            "source" => snap,
            "old_definition" => Val::Card(old),
            "new_definition" => Val::Card(new),
            "old_card_id" => old.card_id,
            "new_card_id" => new.card_id,
            "old_card_type" => Val::Str(old.card_type.clone()),
            "new_card_type" => Val::Str(new.card_type.clone()),
        }
    }

    pub fn execute_transform(&mut self, effect: &OpRef, fid: u64, target_id: Option<i64>) {
        let rid = match effect.card_id {
            None => illegal!("TRANSFORM requires a card_id"),
            Some(c) => c,
        };
        let replacement = match rb().card(rid) {
            None => illegal!("Card {rid} not found for TRANSFORM"),
            Some(c) => c,
        };
        self.execute_transform_to(effect, fid, target_id, replacement);
    }

    pub fn execute_transform_to(&mut self, effect: &OpRef, fid: u64, target_id: Option<i64>, replacement: Card) {
        let controller = self.fr(fid).controller;
        if let Some(hi) = target_id.and_then(|t| self.find_hand_card(controller, t)) {
            let mut ev = self.transform_hand_card(controller, hi, replacement, false);
            if let Some(mode) = effect.mode {
                let mid = self.allocate_modifier_id();
                let m = CostModifier {
                    modifier_id: mid,
                    mode: mode.as_str().into(),
                    amount: effect.amount,
                    duration: effect.duration.as_str().into(),
                    expires_for_player: expires_for_player(effect.duration, controller, Some(self.state.active_player)),
                };
                let hc = &mut self.pm(controller).hand[hi];
                hc.cost_modifiers.push(m);
                let ca = hc.current_cost();
                ev.metadata.set("cost_after", ca);
                ev.metadata.set("cost_mode", mode.as_str());
                ev.metadata.set("cost_amount", effect.amount);
                ev.metadata.set("cost_duration", effect.duration.as_str());
            }
            self.emit(ev);
            return;
        }
        let tid = self.find_board_entity(target_id).entity_id();
        if !replacement.is_follower && !replacement.is_amulet {
            illegal!("TRANSFORM board replacement must be a follower or amulet");
        }
        let owner = self.entity_owner(tid);
        let idx = self.board_index(owner, tid).unwrap();
        let old = self.p(owner).board[idx].definition();
        let target = self.p(owner).board[idx].clone();
        if replacement.is_amulet {
            let prev = target.source_origin().unwrap_or(target.origin());
            let mut a = Amulet::new(replacement, tid, CardOrigin::Transformed).with_oid(self.new_oid());
            a.countdown = rb().countdown_for(replacement.card_id);
            a.entered_turn = self.turn();
            a.source_origin = Some(prev);
            a.fused_material_ids = target.fused_material_ids().clone();
            self.replace_board_at(owner, idx, BoardCard::Amulet(a));
            self.death_causes.retain(|(k, _)| *k != tid);
            let snap = Val::Board(ObjRef::of(&self.p(owner).board[idx]));
            let mut ev = GameEvent::new(EventType::BoardCardTransformed, owner);
            ev.source_id = Some(tid);
            ev.metadata = Self::transformed_md(snap, old, replacement);
            self.emit(ev);
            self.initialize_earth_sigil(tid, owner);
            return;
        }
        if let BoardCard::Amulet(a) = &target {
            let prev = a.source_origin.unwrap_or(a.origin);
            let mut fresh = Unit::summon(replacement, tid, CardOrigin::Transformed, Some(prev)).with_oid(self.new_oid());
            fresh.fused_material_ids = a.fused_material_ids.clone();
            Self::apply_initial_keyword_overrides(&mut fresh);
            Self::apply_initial_passives(&mut fresh);
            fresh.synchronize_keyword_state();
            self.replace_board_at(owner, idx, BoardCard::Unit(fresh));
            self.death_causes.retain(|(k, _)| *k != tid);
            let snap = Val::Board(ObjRef::of(&self.p(owner).board[idx]));
            let mut ev = GameEvent::new(EventType::BoardCardTransformed, owner);
            ev.source_id = Some(tid);
            ev.metadata = Self::transformed_md(snap, old, replacement);
            self.emit(ev);
            return;
        }
        let t = match &mut self.pm(owner).board[idx] {
            BoardCard::Unit(u) => u,
            _ => unreachable!(),
        };
        let prev = t.source_origin.unwrap_or(t.origin);
        let fresh = Unit::summon(replacement, tid, CardOrigin::Transformed, Some(prev)); // fields only; the target object keeps its identity
        t.definition = fresh.definition;
        t.base_attack = fresh.base_attack;
        t.base_health = fresh.base_health;
        t.attack = fresh.attack;
        t.health = fresh.health;
        t.max_health = fresh.max_health;
        t.origin = fresh.origin;
        t.source_origin = fresh.source_origin;
        // The transformed follower is a different follower that has just entered play
        // (client BTT_10531065-66, BattlePuzzleHint_0138): attacks used and summoning
        // sickness reset; Storm/Rush of the new form is applied by synchronize_keyword_state.
        t.attacks_remaining = fresh.attacks_remaining;
        t.can_attack = fresh.can_attack;
        t.evolved = false;
        t.super_evolved = false;
        t.super_evolved_turn = None;
        t.rush_only = fresh.rush_only;
        t.barrier_charges = fresh.barrier_charges;
        t.ambush_active = fresh.ambush_active;
        t.summoned_this_turn = fresh.summoned_this_turn;
        t.permanent_keywords = 0;
        t.temporary_keywords.clear();
        t.removed_keywords = 0;
        t.temporary_keyword_removals.clear();
        t.stat_modifiers.clear();
        t.attack_capacity_modifiers.clear();
        t.attack_restrictions.clear();
        t.targeting_restrictions.clear();
        t.printed_abilities_removed = false;
        t.last_words_removed = false;
        t.granted_last_words.clear();
        t.effect_destroy_immunity = false;
        t.turn_end_destroy_timings = 0;
        t.turn_end_banish_timings = 0;
        Self::apply_initial_keyword_overrides(t);
        Self::apply_initial_passives(t);
        t.synchronize_keyword_state();
        self.death_causes.retain(|(k, _)| *k != tid);
        let snap = Val::Board(ObjRef::of(&self.p(owner).board[idx]));
        let mut ev = GameEvent::new(EventType::BoardCardTransformed, owner);
        ev.source_id = Some(tid);
        ev.metadata = Self::transformed_md(snap, old, replacement);
        self.emit(ev);
    }

    pub fn execute_set_stats(&mut self, effect: &OpRef, _fid: u64, target_id: Option<i64>) {
        let tid = self.find_board_entity(target_id).entity_id();
        let u = match self.find_board_entity_mut(tid) {
            BoardCard::Unit(u) => u,
            _ => illegal!("SET_STATS target must be a follower"),
        };
        // amount_expr / secondary_expr were resolved by `_checked_execute`.
        let a = if effect.set_attack { Some(effect.amount.max(0)) } else { None };
        let h = if effect.set_health { Some(effect.secondary_amount.max(1)) } else { None };
        u.set_stats(a, h);
    }

    pub fn execute_necromancy(&mut self, effect: &OpRef, fid: u64, _target_id: Option<i64>) {
        let cost = effect.amount;
        let f = self.fr(fid).clone();
        let p = self.pm(f.controller);
        let before = p.shadows;
        if !p.consume_shadows(cost) {
            return;
        }
        let after = p.shadows;
        let mut ev = GameEvent::new(EventType::NecromancyActivated, f.controller);
        ev.amount = cost;
        ev.metadata = dict! {"shadows_before" => before, "shadows_after" => after, "source_card_id" => f.source_card_id};
        self.emit(ev);
        let mut ev = GameEvent::new(EventType::ShadowsChanged, f.controller);
        ev.amount = cost;
        ev.metadata = dict! {"change" => "spend", "shadows_before" => before, "shadows_after" => after};
        self.emit(ev);
        self.queue_effects_from_frame(&f, effect.necromancy_operations.clone(), "死灵术", None);
    }

    pub fn execute_reanimate(&mut self, effect: &OpRef, fid: u64, _target_id: Option<i64>) {
        let f = self.fr(fid);
        let (controller, scid) = (f.controller, f.source_card_id);
        let max_cost = effect.amount;
        let cands: Vec<DestroyedFollowerRecord> = self
            .state
            .destroyed_followers
            .iter()
            .filter(|r| r.owner == controller && r.definition.cost <= max_cost && r.definition.is_follower)
            .cloned()
            .collect();
        if cands.is_empty() {
            if let Some(tk) = &effect.target_key {
                self.bind_targets(fid, tk, &[], effect, None);
            }
            return;
        }
        let mc = cands.iter().map(|r| r.definition.cost).max().unwrap();
        let best: Vec<&DestroyedFollowerRecord> = cands.iter().filter(|r| r.definition.cost == mc).collect();
        let chosen = best[self.rng.choice_index(best.len())].clone();
        let so = chosen.source_origin.unwrap_or(chosen.origin);
        let uid = match self.summon_follower_to_board(controller, chosen.definition, "reanimate", None, CardOrigin::Reanimated, Some(so), &[]) {
            None => {
                if let Some(tk) = &effect.target_key {
                    self.bind_targets(fid, tk, &[], effect, None);
                }
                return;
            }
            Some(u) => u,
        };
        if let Some(tk) = &effect.target_key {
            self.bind_targets(fid, tk, &[uid], effect, None);
        }
        let mut ev = GameEvent::new(EventType::ReanimateResolved, controller);
        ev.amount = max_cost;
        ev.metadata = dict! {
            "reanimated_card_id" => chosen.definition.card_id,
            "new_entity_id" => uid,
            "source_card_id" => scid,
            "origin" => "reanimated",
            "derived" => true,
            "token" => chosen.definition.is_token() || chosen.token,
            "was_derived" => chosen.derived,
            "was_token" => chosen.token,
            "source_origin" => so.as_str(),
        };
        self.emit(ev);
        let u = self.find_unit(uid);
        let (o, d) = (u.origin, u.definition);
        let snap = Val::Board(ObjRef::of(self.find_board_entity(Some(uid))));
        let mut ev = GameEvent::new(EventType::FollowerSummoned, controller);
        ev.source_id = Some(uid);
        ev.metadata = dict! {
            "source" => snap,
            "card_id" => d.card_id,
            "via" => "reanimate",
            "origin" => o.as_str(),
            "derived" => o.is_derived(),
            "token" => d.is_token() || o == CardOrigin::Token,
        };
        self.emit(ev);
    }

    pub fn execute_consume_faith(&mut self, effect: &OpRef, fid: u64) {
        let faith_id = match &effect.faith_id {
            None => illegal!("consume_faith requires faith_id"),
            Some(f) => f.clone(),
        };
        let f = self.fr(fid).clone();
        let cost = effect.amount;
        let idx = self.p(f.controller).faiths.iter().position(|x| *x.faith_id() == faith_id);
        let ok = idx.map_or(false, |i| self.p(f.controller).faiths[i].value >= cost);
        if !ok {
            let (eid, val) = match idx {
                None => (None, None),
                Some(i) => {
                    let x = &self.p(f.controller).faiths[i];
                    (Some(x.entity_id), Some(x.value))
                }
            };
            let mut ev = GameEvent::new(EventType::FaithConsumeFailed, f.controller);
            ev.source_id = f.source_entity_id;
            ev.amount = cost;
            ev.metadata = dict! {
                "faith_id" => Val::Str(faith_id),
                "faith_entity_id" => eid,
                "faith_value" => val,
                "source_card_id" => f.source_card_id,
                "reason" => if idx.is_none() { "missing" } else { "insufficient" },
            };
            self.emit(ev);
            return;
        }
        let x = &mut self.pm(f.controller).faiths[idx.unwrap()];
        let before = x.value;
        x.value -= cost;
        let (after, xeid, xfid) = (x.value, x.entity_id, x.faith_id().clone());
        let mut ev = GameEvent::new(EventType::FaithConsumed, f.controller);
        ev.source_id = f.source_entity_id;
        ev.target_id = Some(xeid);
        ev.amount = cost;
        ev.metadata = dict! {
            "faith_id" => Val::Str(xfid.clone()),
            "faith_value_before" => before,
            "faith_value_after" => after,
            "source_card_id" => f.source_card_id,
        };
        self.emit(ev);
        let mut ev = GameEvent::new(EventType::FaithValueChanged, f.controller);
        ev.source_id = Some(xeid);
        ev.amount = -cost;
        ev.metadata = dict! {
            "faith_id" => Val::Str(xfid),
            "faith_value_before" => before,
            "faith_value_after" => after,
            "change" => "spend",
            "source_card_id" => f.source_card_id,
        };
        self.emit(ev);
        self.queue_effects_from_frame(&f, effect.faith_operations.clone(), "信仰消费", None);
    }

    pub fn execute_random_distribute(&mut self, effect: &OpRef, fid: u64) {
        let faith_id = match &effect.faith_id {
            None => illegal!("random_distribute requires faith_id"),
            Some(f) => f.clone(),
        };
        let buckets = &effect.random_distribution_operations;
        if buckets.len() < 2 || buckets.iter().any(|b| b.is_empty()) {
            illegal!("random_distribute requires at least two non-empty buckets");
        }
        let f = self.fr(fid).clone();
        let inst = self.p(f.controller).faiths.iter().find(|x| *x.faith_id() == faith_id).map(|x| (x.entity_id, x.value));
        let total = inst.map_or(0, |x| x.1);
        if !(0..=MAX_RANDOM_DISTRIBUTION_TOTAL).contains(&total) {
            illegal!("random_distribute total out of range: {total}");
        }
        let mut counts = vec![0i64; buckets.len()];
        for _ in 0..total {
            let i = self.rng.randrange(buckets.len() as i64) as usize;
            counts[i] += 1;
        }
        let mut ev = GameEvent::new(EventType::RandomDistributionResolved, f.controller);
        ev.source_id = f.source_entity_id;
        ev.target_id = inst.map(|x| x.0);
        ev.amount = total;
        ev.metadata = dict! {
            "faith_id" => Val::Str(faith_id),
            "faith_entity_id" => inst.map(|x| x.0),
            "source_card_id" => f.source_card_id,
            "bucket_values" => Val::ints(&counts),
            "bucket_count" => buckets.len() as i64,
            "missing_faith" => inst.is_none(),
        };
        self.emit(ev);
        for bi in (0..buckets.len()).rev() {
            let dv = counts[bi];
            if dv == 0 {
                continue;
            }
            self.queue_effects_from_frame(&f, buckets[bi].clone(), &format!("随机分配:{bi}"), Some(dv));
        }
    }

    pub fn execute_grant_faith_mode_selection_bonus(&mut self, effect: &OpRef, fid: u64) {
        let faith_id = match &effect.faith_id {
            Some(f) if effect.amount > 0 => f.clone(),
            _ => illegal!("grant_faith_mode_selection_bonus payload is incomplete"),
        };
        let f = self.fr(fid).clone();
        let x = match self.pm(f.controller).faiths.iter_mut().find(|x| *x.faith_id() == faith_id) {
            None => return,
            Some(x) => x,
        };
        let before = x.mode_selection_bonus;
        x.mode_selection_bonus += effect.amount;
        let (after, xeid, xfid) = (x.mode_selection_bonus, x.entity_id, x.faith_id().clone());
        let mut ev = GameEvent::new(EventType::FaithModeSelectionBonusGranted, f.controller);
        ev.source_id = f.source_entity_id;
        ev.target_id = Some(xeid);
        ev.amount = effect.amount;
        ev.metadata = dict! {
            "faith_id" => Val::Str(xfid),
            "source_card_id" => f.source_card_id,
            "before" => before,
            "after" => after,
        };
        self.emit(ev);
    }

    pub fn emit_earth_sigils_changed(&mut self, pi: i64, source_id: Option<i64>, before: i64, after: i64, change: &'static str, scid: Option<i64>) {
        let mut ev = GameEvent::new(EventType::EarthSigilsChanged, pi);
        ev.source_id = source_id;
        ev.amount = (after - before).abs();
        ev.metadata = dict! {
            "change" => change,
            "earth_sigils_before" => before,
            "earth_sigils_after" => after,
            "source_card_id" => scid,
        };
        self.emit(ev);
    }

    pub fn initialize_earth_sigil(&mut self, amulet_id: i64, pi: i64) {
        self.initialize_earth_sigil_n(amulet_id, pi, 1)
    }

    pub fn initialize_earth_sigil_n(&mut self, amulet_id: i64, pi: i64, initial_count: i64) {
        if matches!(self.try_find_board_entity(amulet_id), Some(e) if Self::is_clue_amulet(e) && e.as_amulet().map_or(false, |a| a.clue_count == 0)) {
            self.initialize_clue(amulet_id, pi);
        }
        if initial_count <= 0 {
            illegal!("Earth Sigil initial count must be positive");
        }
        let a = match self.try_find_board_entity(amulet_id) {
            Some(e) if Self::is_earth_sigil_amulet(e) => e,
            _ => return,
        };
        let _ = a;
        let existing: Vec<BoardCard> = self
            .p(pi)
            .board
            .iter()
            .filter(|e| Self::is_earth_sigil_amulet(e) && e.entity_id() != amulet_id)
            .cloned()
            .collect();
        let before: i64 = existing.iter().map(|e| e.as_amulet().unwrap().earth_sigil_count).sum();
        let mut merged = vec![];
        for e in &existing {
            let idx = match self.board_index(pi, e.entity_id()) {
                None => continue,
                Some(i) => i,
            };
            self.remove_board_at(pi, idx);
            let def = e.definition();
            self.pm(pi).banished.push(def);
            merged.push(e.entity_id());
            let snap = Val::Board(ObjRef::of(&e));
            let mut ev = GameEvent::new(EventType::CardBanished, pi);
            ev.source_id = Some(e.entity_id());
            ev.metadata = dict! {"source" => snap.clone(), "cause" => "earth_sigil_merge"};
            self.emit(ev);
            let mut ev = GameEvent::new(EventType::EntityLeftPlay, pi);
            ev.source_id = Some(e.entity_id());
            ev.metadata = dict! {
                "source" => snap,
                "definition" => Val::Card(def),
                "card_id" => def.card_id,
                "card_type" => Val::Str(def.card_type.clone()),
                "owner" => pi,
                "cause" => "earth_sigil_merge",
            };
            self.emit(ev);
        }
        let after = before + initial_count;
        if let Some(BoardCard::Amulet(a)) = self.pm(pi).board.iter_mut().find(|e| e.entity_id() == amulet_id) {
            a.earth_sigil_count = after;
        }
        if !merged.is_empty() {
            let mut ev = GameEvent::new(EventType::EarthSigilsMerged, pi);
            ev.source_id = Some(amulet_id);
            ev.amount = after;
            ev.metadata = dict! {
                "merged_entity_ids" => Val::ints(&merged),
                "earth_sigils_before" => before,
                "earth_sigils_after" => after,
            };
            self.emit(ev);
        }
        self.emit_earth_sigils_changed(pi, Some(amulet_id), before, after, "enter", None);
        let _ = death_cause_get;
    }
}
