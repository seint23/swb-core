//! Ported per-kind executors (batch 2): summon, deck summon, bounce, damage
//! distribution, countdowns, discard.

use super::*;
use crate::val::ObjRef;
use crate::dict;
use crate::eval::deck_filter_matches_entry;
use crate::val::Val;
use crate::illegal;

impl Engine {
    pub fn execute_summon(&mut self, effect: &OpRef, fid: u64) {
        let cid = match effect.card_id {
            None => illegal!("SUMMON requires a card_id"),
            Some(c) => c,
        };
        let def = match rb().card(cid) {
            None => illegal!("Card {cid} not found for SUMMON"),
            Some(d) => d,
        };
        let controller = self.fr(fid).controller;
        let owner = if effect.target == TargetKind::EnemyLeader { 1 - controller } else { controller };
        if self.p(owner).board.len() >= self.cfg.max_board {
            if let Some(tk) = &effect.target_key {
                self.bind_targets(fid, tk, &[], effect, None);
            }
            return;
        }
        if def.is_follower {
            let origin = origin_for_summoned_card(def);
            let uid = match self.summon_follower_to_board(owner, def, "effect_summon", None, origin, None, &[]) {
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
            let u = self.find_unit(uid);
            let o = u.origin;
            let snap = Val::Board(ObjRef::of(self.find_board_entity(Some(uid))));
            let mut ev = GameEvent::new(EventType::FollowerSummoned, owner);
            ev.source_id = Some(uid);
            ev.metadata = dict! {
                "source" => snap,
                "card_id" => def.card_id,
                "origin" => o.as_str(),
                "derived" => o.is_derived(),
                "token" => def.is_token() || o == CardOrigin::Token,
                "via" => "effect_summon",
            };
            self.emit(ev);
        } else if def.is_amulet {
            let origin = origin_for_summoned_card(def);
            let eid = self.state.allocate_entity_id();
            let mut a = Amulet::new(def, eid, origin).with_oid(self.new_oid());
            a.countdown = rb().countdown_for(def.card_id);
            a.entered_turn = self.turn();
            self.pm(owner).board.push(BoardCard::Amulet(a));
            if let Some(tk) = &effect.target_key {
                self.bind_targets(fid, tk, &[eid], effect, None);
            }
            let snap = Val::Board(ObjRef::of(self.find_board_entity(Some(eid))));
            let mut ev = GameEvent::new(EventType::AmuletEntered, owner);
            ev.source_id = Some(eid);
            ev.metadata = dict! {"source" => snap};
            self.emit(ev);
            self.initialize_earth_sigil(eid, owner);
        } else if let Some(tk) = &effect.target_key {
            self.bind_targets(fid, tk, &[], effect, None);
        }
    }

    pub fn execute_summon_from_deck(&mut self, effect: &OpRef, fid: u64) {
        if effect.amount <= 0 {
            illegal!("SUMMON_FROM_DECK requires a positive amount");
        }
        let df = match &effect.deck_filter {
            Some(f) if matches!(f.card_type.as_deref(), Some("随从") | Some("护符")) => f.clone(),
            _ => illegal!("SUMMON_FROM_DECK requires a follower or amulet deck filter"),
        };
        let f = self.fr(fid);
        let (controller, scid) = (f.controller, f.source_card_id);
        let slots = self.cfg.max_board as i64 - self.p(controller).board.len() as i64;
        if slots <= 0 {
            if let Some(tk) = &effect.target_key {
                self.bind_targets(fid, tk, &[], effect, None);
            }
            return;
        }
        let mut cands: Vec<(usize, Card)> = self
            .p(controller)
            .deck
            .iter()
            .enumerate()
            .filter(|(_, c)| deck_filter_matches_entry(&df, c))
            .map(|(i, c)| (i, c.card))
            .collect();
        let mut selected: Vec<(usize, Card)> = vec![];
        let limit = effect.amount.min(slots) as usize;
        while !cands.is_empty() && selected.len() < limit {
            let ch = cands[self.rng.choice_index(cands.len())];
            selected.push(ch);
            cands.retain(|c| c.1.name != ch.1.name);
        }
        if selected.is_empty() {
            if let Some(tk) = &effect.target_key {
                self.bind_targets(fid, tk, &[], effect, None);
            }
            return;
        }
        let mut order = selected.clone();
        order.sort_by(|a, b| b.0.cmp(&a.0));
        for (di, _) in &order {
            self.pm(controller).deck.remove(*di);
        }
        let count = selected.len() as i64;
        let mut ids = vec![];
        for (si, (_, def)) in selected.iter().enumerate() {
            let mut md = dict! {
                "card_id" => def.card_id,
                "origin" => "deck",
                "derived" => false,
                "token" => def.is_token(),
                "via" => "deck_summon",
                "source_card_id" => scid,
                "deck_summon_index" => si as i64,
                "deck_summon_count" => count,
            };
            if def.is_follower {
                let uid = match self.summon_follower_to_board(controller, def, "deck_summon", None, CardOrigin::Deck, None, &[]) {
                    None => illegal!("Board capacity changed during direct-summon resolution"),
                    Some(u) => u,
                };
                md.set("source", Val::Board(ObjRef::of(self.find_board_entity(Some(uid)))));
                ids.push(uid);
                let mut ev = GameEvent::new(EventType::FollowerSummoned, controller);
                ev.source_id = Some(uid);
                ev.metadata = md;
                self.emit(ev);
                continue;
            }
            let eid = self.state.allocate_entity_id();
            let mut a = Amulet::new(def, eid, CardOrigin::Deck).with_oid(self.new_oid());
            a.countdown = rb().countdown_for(def.card_id);
            a.entered_turn = self.turn();
            self.pm(controller).board.push(BoardCard::Amulet(a));
            ids.push(eid);
            md.set("source", Val::Board(ObjRef::of(self.find_board_entity(Some(eid)))));
            let mut ev = GameEvent::new(EventType::AmuletEntered, controller);
            ev.source_id = Some(eid);
            ev.metadata = md;
            self.emit(ev);
            self.initialize_earth_sigil(eid, controller);
        }
        if let Some(tk) = &effect.target_key {
            self.bind_targets(fid, tk, &ids, effect, None);
        }
    }

    fn left_play_md(snap: &Val, def: Card, card_type: &'static str, owner: i64, cause: &'static str) -> crate::val::Dict {
        dict! {
            "source" => snap.clone(),
            "definition" => Val::Card(def),
            "card_id" => def.card_id,
            "card_type" => card_type,
            "owner" => owner,
            "cause" => cause,
        }
    }

    pub fn execute_return_to_hand(&mut self, target_id: Option<i64>, _fid: u64) {
        let eid = self.find_board_entity(target_id).entity_id();
        let owner = self.entity_owner(eid);
        if self.banishes_on_leave(self.find_board_entity(Some(eid))) {
            self.banish_board_entity(eid, owner, Some(DeathCause::ReturnToHand));
            return;
        }
        let idx = self.board_index(owner, eid).unwrap();
        let entity = self.remove_board_at(owner, idx);
        let def = entity.definition();
        let snap = Val::Board(ObjRef::of(&entity));
        if self.p(owner).hand.len() < self.cfg.max_hand {
            let fused = entity.fused_material_ids().clone();
            let hid = self.append_hand_card_fused(owner, DeckEntry::plain(def), entity.origin(), entity.source_origin(), &fused);
            if let Some(hi) = self.find_hand_card(owner, hid) {
                self.pm(owner).hand[hi].public_known = true;
            }
            let mut ev = GameEvent::new(EventType::CardReturnedToHand, owner);
            ev.source_id = Some(eid);
            ev.metadata = dict! {"source" => snap.clone()};
            self.emit(ev);
        } else {
            self.pm(owner).banished.push(def);
            let mut ev = GameEvent::new(EventType::CardBanished, owner);
            ev.source_id = Some(eid);
            ev.metadata = dict! {"source" => snap.clone()};
            self.emit(ev);
        }
        let mut ev = GameEvent::new(EventType::EntityLeftPlay, owner);
        ev.source_id = Some(eid);
        ev.metadata = Self::left_play_md(&snap, def, entity.effective_card_type(), owner, "return_to_hand");
        self.emit(ev);
    }

    pub fn execute_return_to_deck(&mut self, target_id: Option<i64>, fid: u64) {
        let tid = match target_id {
            None => return,
            Some(t) => t,
        };
        let controller = self.fr(fid).controller;
        if let Some(idx) = self.p(controller).hand_entity_ids.iter().position(|e| *e == tid) {
            let p = self.pm(controller);
            let hc = p.hand.remove(idx);
            p.hand_entity_ids.remove(idx);
            let n = p.deck.len() as i64;
            let pos = self.rng.randint(0, n) as usize;
            self.pm(controller).deck.insert(pos, DeckEntry::from_hand_card(&hc));
            let mut ev = GameEvent::new(EventType::CardReturnedToDeck, controller);
            ev.source_id = Some(tid);
            ev.metadata = dict! {"source" => Val::Card(hc.definition)};
            self.emit(ev);
            return;
        }
        let eid = self.find_board_entity(Some(tid)).entity_id();
        let owner = self.entity_owner(eid);
        if self.banishes_on_leave(self.find_board_entity(Some(eid))) {
            self.banish_board_entity(eid, owner, Some(DeathCause::ReturnToDeck));
            return;
        }
        let idx = self.board_index(owner, eid).unwrap();
        let entity = self.remove_board_at(owner, idx);
        let def = entity.definition();
        let n = self.p(owner).deck.len() as i64;
        let pos = self.rng.randint(0, n) as usize;
        self.pm(owner).deck.insert(pos, DeckEntry::plain(def));
        let snap = Val::Board(ObjRef::of(&entity));
        let mut ev = GameEvent::new(EventType::CardReturnedToDeck, owner);
        ev.source_id = Some(eid);
        ev.metadata = dict! {"source" => snap.clone()};
        self.emit(ev);
        let mut ev = GameEvent::new(EventType::EntityLeftPlay, owner);
        ev.source_id = Some(eid);
        ev.metadata = Self::left_play_md(&snap, def, entity.effective_card_type(), owner, "return_to_deck");
        self.emit(ev);
    }

    pub fn execute_distribute_damage(&mut self, effect: &OpRef, fid: u64) {
        let mut remaining = effect.amount.max(0);
        if remaining == 0 {
            return;
        }
        let controller = self.fr(fid).controller;
        let ambush_source = {
            let f = self.fr(fid);
            if f.emblem_batch_id.is_none() { f.source_entity_id } else { None }
        };
        let tp = 1 - controller;
        let followers: Vec<(i64, i64)> =
            self.p(tp).board.iter().filter_map(|e| e.as_unit()).map(|u| (u.entity_id, u.health)).collect();
        let mut alloc: Vec<(i64, i64)> = vec![];
        for (i, (id, h)) in followers.iter().enumerate() {
            if remaining <= 0 {
                break;
            }
            let last = i == followers.len() - 1;
            let amount = if effect.include_leader || !last { remaining.min((*h).max(0)) } else { remaining };
            if amount > 0 {
                alloc.push((*id, amount));
                remaining -= amount;
            }
        }
        let mut dealt = 0;
        for (id, amount) in alloc {
            self.apply_damage(None, Some(id), amount, DamageType::Effect, controller, None);
            dealt += amount;
        }
        if effect.include_leader && remaining > 0 {
            self.apply_damage(None, None, remaining, DamageType::Effect, controller, Some(tp));
            dealt += remaining;
        }
        self.ability_damage_breaks_ambush(ambush_source, dealt);
    }

    pub fn execute_countdown_change(&mut self, effect: &OpRef, fid: u64, target_id: Option<i64>, sign: i64) {
        let delta = sign * effect.amount;
        let tid = match target_id {
            Some(t) if effect.amount > 0 => t,
            _ => return,
        };
        let f = self.fr(fid);
        let (scid, seid) = (f.source_card_id, f.source_entity_id);
        if self.try_find_board_entity(tid).is_none() {
            let owner = match (0..2).find(|&o| self.p(o).emblems.iter().any(|e| e.entity_id == tid)) {
                None => return,
                Some(o) => o,
            };
            let e = self.pm(owner).emblems.iter_mut().find(|e| e.entity_id == tid).unwrap();
            let prev = match e.countdown {
                None => return,
                Some(c) => c,
            };
            e.countdown_before = Some(prev);
            let now = (prev + delta).max(0);
            e.countdown = Some(now);
            let (emid, escid) = (e.emblem_id.clone(), e.definition.source_card_id);
            let mut ev = GameEvent::new(EventType::EmblemCountdownChanged, owner);
            ev.source_id = Some(tid);
            ev.amount = now - prev;
            ev.metadata = dict! {
                "emblem_id" => Val::Str(emid),
                "entity_id" => tid,
                "source_card_id" => escid,
                "controller" => owner,
                "countdown_before" => prev,
                "countdown_after" => now,
                "effect_source_card_id" => scid,
                "effect_source_entity_id" => seid,
            };
            self.emit(ev);
            if now == 0 {
                let bid = self.next_emblem_expiration_batch_id;
                self.next_emblem_expiration_batch_id += 1;
                let recs = Val::List(vec![Val::List(vec![Val::Int(owner), Val::Int(tid)])]);
                self.emblem_expiration_batches.push((bid, dict! {"records" => recs}));
                self.queue_next_emblem_expiration(bid);
            }
            return;
        }
        let owner = self.entity_owner(tid);
        let a = match self.find_board_entity_mut(tid) {
            BoardCard::Amulet(a) if a.countdown.is_some() && !a.pending_destroy => a,
            _ => return,
        };
        let prev = a.countdown.unwrap();
        let now = (prev + delta).max(0);
        a.countdown = Some(now);
        let cid = a.definition.card_id;
        let snap = Val::Board(ObjRef::of(self.find_board_entity(Some(tid))));
        let mut ev = GameEvent::new(EventType::AmuletCountdownChanged, owner);
        ev.source_id = Some(tid);
        ev.amount = now - prev;
        ev.metadata = dict! {
            "source" => snap,
            "card_id" => cid,
            "countdown_before" => prev,
            "countdown_after" => now,
            "effect_source_card_id" => scid,
            "effect_source_entity_id" => seid,
        };
        self.emit(ev);
        if now == 0 {
            self.find_board_entity_mut(tid).as_amulet_mut().unwrap().pending_destroy = true;
        }
    }

    pub fn execute_discard(&mut self, target_id: Option<i64>, fid: u64) {
        let tid = match target_id {
            None => return,
            Some(t) => t,
        };
        let controller = self.fr(fid).controller;
        let idx = match self.p(controller).hand_entity_ids.iter().position(|e| *e == tid) {
            None => return,
            Some(i) => i,
        };
        let hc = self.p(controller).hand[idx].clone();
        let def = hc.definition;
        let cost = hc.current_cost();
        let origin = hc.origin;
        let p = self.pm(controller);
        p.hand.remove(idx);
        p.hand_entity_ids.remove(idx);
        let token = def.is_token() || origin == CardOrigin::Token;
        self.send_to_graveyard_full(controller, def, "discard", Some(tid), origin.is_derived(), origin, token, None);
        let mut ev = GameEvent::new(EventType::CardDiscarded, controller);
        ev.source_id = Some(tid);
        ev.metadata = dict! {
            "card_id" => def.card_id,
            "card" => Val::Card(def),
            "source" => Val::Hand(Box::new(hc.clone())),
            "origin" => origin.as_str(),
            "cost" => cost,
        };
        self.emit(ev);
        let ops = rb().operations_for(def.card_id, Trigger::Discarded).clone();
        if !ops.is_empty() {
            self.queue_effects(
                def,
                Some(tid),
                ops,
                controller,
                "被弃置",
                StartOpts { source_spellboost_count: hc.spellboost_count, source_cost: Some(cost), ..Default::default() },
            );
        }
    }
}
