//! Ported per-kind executors (batch 7): history copies, graveyard moves,
//! earth sigils / rites, random choice, faith grants, redraw, deck adds.

use super::*;
use crate::val::ObjRef;
use crate::dict;
use crate::eval::hand_filter_matches_card;
use crate::kw::AbilityKeyword;
use crate::val::Val;
use crate::illegal;

impl Engine {
    fn hand_full_to_graveyard(&mut self, controller: i64, def: Card) {
        let origin = origin_for_added_card(def);
        let token = def.is_token() || origin == CardOrigin::Token;
        self.send_to_graveyard_full(controller, def, "hand_full", None, true, origin, token, None);
    }

    pub fn execute_copy_leftmost_hand_to_hand(&mut self, effect: &OpRef, fid: u64) {
        let controller = self.fr(fid).controller;
        let n = (effect.amount.max(0) as usize).min(self.p(controller).hand.len());
        let sources: Vec<HandCard> = self.p(controller).hand[..n].to_vec();
        for src in &sources {
            let origin = origin_for_added_card(src.definition);
            if self.p(controller).hand.len() >= self.cfg.max_hand {
                self.hand_full_to_graveyard(controller, src.definition);
                continue;
            }
            let eid = self.state.allocate_entity_id();
            let mut c = Self::make_hand_card(src.definition, eid, origin, Some(src.source_origin.unwrap_or(src.origin)), &src.fused_material_ids);
            c.cost_modifiers = src
                .cost_modifiers
                .iter()
                .map(|m| {
                    let mut m = m.clone();
                    m.modifier_id = self.allocate_modifier_id();
                    m
                })
                .collect();
            c.stat_modifiers = src
                .stat_modifiers
                .iter()
                .map(|m| {
                    let mut m = m.clone();
                    m.modifier_id = self.allocate_modifier_id();
                    m
                })
                .collect();
            c.spellboost_count = src.spellboost_count;
            c.spellboost_cost_reduction = src.spellboost_cost_reduction;
            c.cannot_be_played = src.cannot_be_played;
            c.fusion_used_turn = src.fusion_used_turn;
            c.evolutions_while_in_hand = src.evolutions_while_in_hand;
            c.union_burst_gauge_bonus = src.union_burst_gauge_bonus;
            c.printed_keyword_overrides = src.printed_keyword_overrides;
            c.permanent_keywords = src.permanent_keywords;
            c.temporary_keywords = src.temporary_keywords.clone();
            c.removed_keywords = src.removed_keywords;
            c.temporary_keyword_removals = src.temporary_keyword_removals.clone();
            c.granted_last_words = src.granted_last_words.clone();
            c.effect_destroy_immunity = src.effect_destroy_immunity;
            let p = self.pm(controller);
            p.hand.push(c.clone());
            p.hand_entity_ids.push(eid);
            let mut ev = GameEvent::new(EventType::CardAddedToHand, controller);
            ev.source_id = Some(eid);
            ev.metadata = dict! {
                "card_id" => c.card_id(),
                "card" => Val::Card(c.definition),
                "source" => Val::Hand(Box::new(c.clone())),
                "origin" => c.origin.as_str(),
                "derived" => true,
                "token" => c.definition.is_token(),
                "copied_from_entity_id" => src.entity_id,
                "revealed" => false,
                "exact_copy" => true,
                "cost_after" => c.current_cost(),
            };
            self.emit(ev);
        }
    }

    pub fn execute_copy_random_enemy_deck_to_hand(&mut self, effect: &OpRef, fid: u64) {
        let controller = self.fr(fid).controller;
        let deck_len = self.p(1 - controller).deck.len();
        if deck_len == 0 {
            if let Some(tk) = &effect.target_key {
                self.bind_targets(fid, tk, &[], effect, None);
            }
            return;
        }
        let mut copied: Vec<HandCard> = vec![];
        let k = (effect.amount.max(0) as usize).min(deck_len);
        let idx = self.rng.sample_indices(deck_len, k);
        let selected: Vec<DeckEntry> = idx.iter().map(|&i| self.p(1 - controller).deck[i].clone()).collect();
        for raw in selected {
            let def = raw.card;
            let origin = origin_for_added_card(def);
            if self.p(controller).hand.len() >= self.cfg.max_hand {
                self.hand_full_to_graveyard(controller, def);
                continue;
            }
            let hid = self.append_hand_card(controller, DeckEntry::plain(def), origin, Some(CardOrigin::Deck));
            let hi = self.find_hand_card(controller, hid).unwrap();
            if let Some(m) = &raw.mods {
                let mods: Vec<CostModifier> = m
                    .cost_modifiers
                    .iter()
                    .map(|c| {
                        let mut c = c.clone();
                        c.modifier_id = self.allocate_modifier_id();
                        c
                    })
                    .collect();
                self.pm(controller).hand[hi].cost_modifiers = mods;
            }
            let hc = self.p(controller).hand[hi].clone();
            let mut ev = GameEvent::new(EventType::CardAddedToHand, controller);
            ev.source_id = Some(hid);
            ev.metadata = dict! {
                "card_id" => def.card_id,
                "card" => Val::Card(def),
                "source" => Val::Hand(Box::new(hc.clone())),
                "origin" => hc.origin.as_str(),
                "derived" => true,
                "token" => def.is_token() || hc.origin == CardOrigin::Token,
                "copied_from_zone" => "enemy_deck",
                "revealed" => false,
                "exact_copy" => true,
                "cost_after" => hc.current_cost(),
            };
            copied.push(hc);
            self.emit(ev);
        }
        if let Some(tk) = &effect.target_key {
            // Snapshots of the copies as they are now (still in hand while
            // their events wait in the queue).
            let snaps: Vec<BoundTargetSnapshot> = copied
                .iter()
                .map(|c| match self.find_hand_card(controller, c.entity_id) {
                    Some(i) => Self::bound_hand_snapshot(controller, &self.p(controller).hand[i]),
                    None => Self::bound_hand_snapshot(controller, c),
                })
                .collect();
            let ids: Vec<i64> = copied.iter().map(|c| c.entity_id).collect();
            self.bind_targets(fid, tk, &ids, effect, Some(snaps));
        }
    }

    pub fn execute_copy_destroyed_followers_to_hand(&mut self, effect: &OpRef, fid: u64) {
        let controller = self.fr(fid).controller;
        let mut recs: Vec<DestroyedFollowerRecord> = self.state.destroyed_followers.to_vec();
        recs.sort_by_key(|r| r.death_sequence);
        recs.retain(|r| r.owner == controller && effect.history_filter.as_ref().map_or(true, |f| hand_filter_matches_card(f, r.definition)));
        if effect.distinct_card_names {
            let mut out: Vec<DestroyedFollowerRecord> = vec![];
            for r in recs {
                if !out.iter().any(|o| o.definition.name == r.definition.name) {
                    out.push(r);
                }
            }
            recs = out;
        }
        if recs.is_empty() {
            return;
        }
        let k = (effect.amount.max(0) as usize).min(recs.len());
        let selected = self.rng.sample(&recs, k);
        for r in selected {
            let def = r.definition;
            let origin = origin_for_added_card(def);
            if self.p(controller).hand.len() >= self.cfg.max_hand {
                self.hand_full_to_graveyard(controller, def);
                continue;
            }
            let hid = self.append_hand_card(controller, DeckEntry::plain(def), origin, None);
            let hi = self.find_hand_card(controller, hid).unwrap();
            let hc = self.p(controller).hand[hi].clone();
            let mut ev = GameEvent::new(EventType::CardAddedToHand, controller);
            ev.source_id = Some(hid);
            ev.metadata = dict! {
                "card_id" => def.card_id,
                "card" => Val::Card(def),
                "source" => Val::Hand(Box::new(hc.clone())),
                "origin" => origin.as_str(),
                "derived" => true,
                "token" => def.is_token() || origin == CardOrigin::Token,
                "copied_from_death_sequence" => r.death_sequence,
                "revealed" => false,
                "cost_after" => hc.current_cost(),
            };
            self.emit(ev);
        }
    }

    pub fn execute_summon_destroyed_amulets(&mut self, effect: &OpRef, fid: u64) {
        let controller = self.fr(fid).controller;
        let slots = self.cfg.max_board as i64 - self.p(controller).board.len() as i64;
        if slots <= 0 {
            if let Some(tk) = &effect.target_key {
                self.bind_targets(fid, tk, &[], effect, None);
            }
            return;
        }
        let mut recs: Vec<DestroyedAmuletRecord> = self.state.destroyed_amulets.to_vec();
        recs.sort_by_key(|r| r.death_sequence);
        recs.retain(|r| {
            r.owner == controller
                && effect.history_filter.as_ref().map_or(true, |f| {
                    let mut f = f.clone();
                    f.card_type = None;
                    hand_filter_matches_card(&f, r.definition)
                })
        });
        if effect.highest_base_cost_only && !recs.is_empty() {
            let hc = recs.iter().map(|r| r.definition.cost).max().unwrap();
            recs.retain(|r| r.definition.cost == hc);
        }
        if effect.distinct_card_names {
            let mut out: Vec<DestroyedAmuletRecord> = vec![];
            for r in recs {
                if !out.iter().any(|o| o.definition.name == r.definition.name) {
                    out.push(r);
                }
            }
            recs = out;
        }
        if recs.is_empty() {
            if let Some(tk) = &effect.target_key {
                self.bind_targets(fid, tk, &[], effect, None);
            }
            return;
        }
        let k = (effect.amount.max(0) as usize).min(slots as usize).min(recs.len());
        let selected = self.rng.sample(&recs, k);
        let mut ids = vec![];
        for r in selected {
            let def = r.definition;
            let origin = origin_for_summoned_card(def);
            let eid = self.state.allocate_entity_id();
            let mut a = Amulet::new(def, eid, origin).with_oid(self.new_oid());
            a.countdown = r.summon_countdown;
            a.play_mode_id = r.play_mode_id.clone();
            a.entered_turn = self.turn();
            a.source_origin = Some(r.source_origin.unwrap_or(r.origin));
            self.pm(controller).board.push(BoardCard::Amulet(a));
            ids.push(eid);
            let snap = Val::Board(ObjRef::of(self.find_board_entity(Some(eid))));
            let mut ev = GameEvent::new(EventType::AmuletEntered, controller);
            ev.source_id = Some(eid);
            ev.metadata = dict! {
                "source" => snap,
                "card_id" => def.card_id,
                "origin" => origin.as_str(),
                "derived" => true,
                "token" => def.is_token() || origin == CardOrigin::Token,
                "via" => "destroyed_amulet_history",
                "copied_from_death_sequence" => r.death_sequence,
            };
            self.emit(ev);
            self.initialize_earth_sigil(eid, controller);
        }
        if let Some(tk) = &effect.target_key {
            self.bind_targets(fid, tk, &ids, effect, None);
        }
    }

    pub fn execute_redraw_hand(&mut self, fid: u64) {
        let controller = self.fr(fid).controller;
        self.ensure_entity_ids();
        let cards: Vec<HandCard> = self.p(controller).hand.clone();
        let ids: Vec<i64> = self.p(controller).hand_entity_ids.clone();
        if cards.is_empty() {
            return;
        }
        let p = self.pm(controller);
        p.hand.clear();
        p.hand_entity_ids.clear();
        for (c, eid) in cards.iter().zip(ids.iter()) {
            let n = self.p(controller).deck.len() as i64;
            let pos = self.rng.randint(0, n) as usize;
            self.pm(controller).deck.insert(pos, DeckEntry::from_hand_card(c));
            let mut ev = GameEvent::new(EventType::CardReturnedToDeck, controller);
            ev.source_id = Some(*eid);
            ev.metadata = dict! {
                "source" => Val::Hand(Box::new(c.clone())),
                "definition" => Val::Card(c.definition),
                "card_id" => c.card_id(),
                "from_zone" => "hand",
            };
            self.emit(ev);
        }
        for _ in 0..cards.len() {
            self.draw(controller);
            if self.terminated() {
                break;
            }
        }
    }

    pub fn execute_add_card_to_deck(&mut self, effect: &OpRef, fid: u64) {
        let cid = match effect.card_id {
            None => illegal!("ADD_CARD_TO_DECK requires a card_id"),
            Some(c) => c,
        };
        let def = match rb().card(cid) {
            None => illegal!("Card {cid} not found for ADD_CARD_TO_DECK"),
            Some(d) => d,
        };
        let f = self.fr(fid);
        let (controller, seid, scid) = (f.controller, f.source_entity_id, f.source_card_id);
        let n = self.p(controller).deck.len() as i64;
        let pos = self.rng.randint(0, n) as usize;
        self.pm(controller).deck.insert(pos, DeckEntry::plain(def));
        let mut ev = GameEvent::new(EventType::CardAddedToDeck, controller);
        ev.source_id = seid;
        ev.metadata = dict! {"card_id" => def.card_id, "card" => Val::Card(def), "source_card_id" => scid, "derived" => true};
        self.emit(ev);
    }

    pub fn execute_banish_same_name(&mut self, effect: &OpRef, fid: u64, target_id: Option<i64>) {
        let snap = match self.bound_snapshot_for_effect(effect, fid, target_id) {
            None => return,
            Some(s) => s,
        };
        let opp = 1 - self.fr(fid).controller;
        let ids: Vec<i64> = self
            .p(opp)
            .board
            .iter()
            .filter(|e| e.is_unit() && e.definition().name == snap.card_name)
            .map(|e| e.entity_id())
            .collect();
        for id in ids {
            if let Some(owner) = self.try_entity_owner(id) {
                self.banish_board_entity(id, owner, None);
            }
        }
    }

    fn graveyard_index(&self, pi: i64, id: Option<i64>) -> Option<usize> {
        let id = id?;
        self.p(pi).graveyard.iter().position(|g| g.entity_id == id)
    }

    pub fn execute_summon_from_graveyard(&mut self, _effect: &OpRef, fid: u64, target_id: Option<i64>) {
        let f = self.fr(fid);
        let (controller, scid) = (f.controller, f.source_card_id);
        let gi = match self.graveyard_index(controller, target_id) {
            None => return,
            Some(i) => i,
        };
        let gc = self.p(controller).graveyard[gi].clone();
        let uid = match self.summon_follower_to_board(controller, gc.definition, "summon_from_graveyard", Some(gc.entity_id), gc.origin, gc.source_origin, &[]) {
            None => return,
            Some(u) => u,
        };
        if let Some(i) = self.p(controller).graveyard.iter().position(|g| *g == gc) {
            hist_mut(&mut self.pm(controller).graveyard).remove(i);
        }
        let mut ev = GameEvent::new(EventType::GraveyardCardSummoned, controller);
        ev.source_id = Some(uid);
        ev.metadata = dict! {
            "card_id" => gc.definition.card_id,
            "entity_id" => uid,
            "source_card_id" => scid,
            "from_zone" => "graveyard",
            "to_zone" => "board",
            "cause" => "summon_from_graveyard",
            "origin" => gc.origin.as_str(),
            "derived" => gc.derived,
            "token" => gc.token,
        };
        self.emit(ev);
        let (o, d) = {
            let u = self.find_unit(uid);
            (u.origin, u.definition)
        };
        let snap = Val::Board(ObjRef::of(self.find_board_entity(Some(uid))));
        let mut ev = GameEvent::new(EventType::FollowerSummoned, controller);
        ev.source_id = Some(uid);
        ev.metadata = dict! {
            "source" => snap,
            "card_id" => d.card_id,
            "via" => "summon_from_graveyard",
            "origin" => o.as_str(),
            "derived" => o.is_derived(),
            "token" => d.is_token() || o == CardOrigin::Token,
        };
        self.emit(ev);
    }

    pub fn execute_return_from_graveyard_to_hand(&mut self, _effect: &OpRef, fid: u64, target_id: Option<i64>) {
        let f = self.fr(fid);
        let (controller, seid, scid) = (f.controller, f.source_entity_id, f.source_card_id);
        let gi = match self.graveyard_index(controller, target_id) {
            None => return,
            Some(i) => i,
        };
        if self.p(controller).hand.len() >= self.cfg.max_hand {
            return;
        }
        let gc = hist_mut(&mut self.pm(controller).graveyard).remove(gi);
        let c = Self::make_hand_card(gc.definition, gc.entity_id, gc.origin, gc.source_origin, &[]);
        let p = self.pm(controller);
        p.hand.push(c);
        p.hand_entity_ids.push(gc.entity_id);
        let mut ev = GameEvent::new(EventType::GraveyardCardReturned, controller);
        ev.source_id = seid;
        ev.target_id = Some(gc.entity_id);
        ev.metadata = dict! {
            "card_id" => gc.definition.card_id,
            "entity_id" => gc.entity_id,
            "source_card_id" => scid,
            "from_zone" => "graveyard",
            "to_zone" => "hand",
            "cause" => "return_from_graveyard",
            "origin" => gc.origin.as_str(),
            "derived" => gc.derived,
            "token" => gc.token,
        };
        self.emit(ev);
    }

    pub fn execute_banish_from_graveyard(&mut self, _effect: &OpRef, fid: u64, target_id: Option<i64>) {
        let f = self.fr(fid);
        let (controller, seid, scid) = (f.controller, f.source_entity_id, f.source_card_id);
        let gi = match self.graveyard_index(controller, target_id) {
            None => return,
            Some(i) => i,
        };
        let gc = hist_mut(&mut self.pm(controller).graveyard).remove(gi);
        self.pm(controller).banished.push(gc.definition);
        let mut ev = GameEvent::new(EventType::GraveyardCardBanished, controller);
        ev.source_id = seid;
        ev.target_id = Some(gc.entity_id);
        ev.metadata = dict! {
            "card_id" => gc.definition.card_id,
            "entity_id" => gc.entity_id,
            "source_card_id" => scid,
            "from_zone" => "graveyard",
            "to_zone" => "banished",
            "cause" => "banish_from_graveyard",
        };
        self.emit(ev);
    }

    fn earth_sigil_ids(&self, pi: i64) -> Vec<i64> {
        self.p(pi).board.iter().filter(|e| Self::is_earth_sigil_amulet(e)).map(|e| e.entity_id()).collect()
    }

    pub fn execute_add_earth_sigils(&mut self, effect: &OpRef, fid: u64) {
        let amount = effect.amount;
        if amount <= 0 {
            return;
        }
        let f = self.fr(fid);
        let (controller, scid) = (f.controller, f.source_card_id);
        let sigils = self.earth_sigil_ids(controller);
        if let Some(&sid) = sigils.first() {
            let a = self.find_board_entity_mut(sid).as_amulet_mut().unwrap();
            let before = a.earth_sigil_count;
            a.earth_sigil_count += amount;
            let after = a.earth_sigil_count;
            self.emit_earth_sigils_changed(controller, Some(sid), before, after, "gain", Some(scid));
            return;
        }
        if self.p(controller).board.len() >= self.cfg.max_board {
            return;
        }
        let token = match rb().card(EARTH_SIGIL_TOKEN_CARD_ID) {
            None => illegal!("Card {EARTH_SIGIL_TOKEN_CARD_ID} not found for Earth Sigil token"),
            Some(t) => t,
        };
        if !token.is_amulet || !token.has_ability(AbilityKeyword::EarthSigil) {
            illegal!("Earth Sigil token definition is invalid");
        }
        let eid = self.state.allocate_entity_id();
        let mut a = Amulet::new(token, eid, CardOrigin::Token).with_oid(self.new_oid());
        a.countdown = rb().countdown_for(token.card_id);
        a.entered_turn = self.turn();
        self.pm(controller).board.push(BoardCard::Amulet(a));
        let snap = Val::Board(ObjRef::of(self.find_board_entity(Some(eid))));
        let mut ev = GameEvent::new(EventType::AmuletEntered, controller);
        ev.source_id = Some(eid);
        ev.metadata = dict! {"source" => snap, "origin" => "token", "token" => true, "via" => "earth_sigil_gain"};
        self.emit(ev);
        self.initialize_earth_sigil_n(eid, controller, amount);
    }

    pub fn execute_earth_rite(&mut self, effect: &OpRef, fid: u64) {
        let f = self.fr(fid).clone();
        let sigils = self.earth_sigil_ids(f.controller);
        let sid = match sigils.first() {
            None => return,
            Some(&s) => s,
        };
        let cost = effect.amount;
        let a = self.find_board_entity_mut(sid).as_amulet_mut().unwrap();
        let before = a.earth_sigil_count;
        if before < cost {
            return;
        }
        a.earth_sigil_count -= cost;
        let after = a.earth_sigil_count;
        let mut ev = GameEvent::new(EventType::EarthRiteActivated, f.controller);
        ev.source_id = f.source_entity_id;
        ev.amount = cost;
        ev.metadata = dict! {
            "earth_sigils_before" => before,
            "earth_sigils_after" => after,
            "earth_sigil_entity_id" => sid,
            "source_card_id" => f.source_card_id,
        };
        self.emit(ev);
        self.emit_earth_sigils_changed(f.controller, Some(sid), before, after, "spend", Some(f.source_card_id));
        if after == 0 {
            self.find_board_entity_mut(sid).as_amulet_mut().unwrap().pending_destroy = true;
        }
        self.queue_effects_from_frame(&f, effect.earth_rite_operations.clone(), "土之秘术", None);
    }

    pub fn execute_random_choice(&mut self, effect: &OpRef, fid: u64) {
        let options = &effect.random_choice_options;
        let k = effect.amount;
        if options.len() < 2 || k < 1 || k > options.len() as i64 || options.iter().any(|o| o.operations.is_empty()) {
            illegal!("random_choice payload is invalid");
        }
        let f = self.fr(fid).clone();
        // history holder: emblem or board unit
        enum H {
            None,
            Emblem(i64, usize),
            Unit(i64),
        }
        let mut holder = H::None;
        let mut previous: Vec<i64> = vec![];
        if let Some(hk) = &effect.random_choice_history_key {
            // An on_expire frame shares the history of the expiring emblem.
            let emblem = if f.emblem_activation_owner.is_some() {
                (f.emblem_activation_owner, f.emblem_activation_entity_id)
            } else {
                (f.expiring_emblem_owner, f.expiring_emblem_entity_id)
            };
            if let (Some(o), Some(eid)) = emblem {
                if let Some(i) = self.p(o).emblems.iter().position(|e| e.entity_id == eid) {
                    holder = H::Emblem(o, i);
                }
            } else if let Some(sid) = f.source_entity_id {
                if let Some(BoardCard::Unit(_)) = self.try_find_board_entity(sid) {
                    holder = H::Unit(sid);
                }
            }
            let hist: Option<&Vec<(Str, Vec<i64>)>> = match &holder {
                H::None => None,
                H::Emblem(o, i) => Some(&self.p(*o).emblems[*i].random_choice_history),
                H::Unit(id) => Some(&self.find_unit(*id).random_choice_history),
            };
            if let Some(h) = hist {
                previous = h.iter().find(|(kk, _)| kk == hk).map(|(_, v)| v.clone()).unwrap_or_default();
            }
        }
        let available: Vec<i64> = (0..options.len() as i64).filter(|i| !previous.contains(i)).collect();
        if (available.len() as i64) < k {
            return;
        }
        let chosen_idx: Vec<i64> = self.rng.sample(&available, k as usize);
        let mut activated: Vec<i64> = previous.clone();
        activated.extend(chosen_idx.iter().copied());
        if let Some(hk) = &effect.random_choice_history_key {
            let hist: Option<&mut Vec<(Str, Vec<i64>)>> = match &holder {
                H::None => None,
                H::Emblem(o, i) => Some(&mut self.pm(*o).emblems[*i].random_choice_history),
                H::Unit(id) => Some(&mut self.find_unit_mut(*id).random_choice_history),
            };
            if let Some(h) = hist {
                super::effects::set_kv(h, hk, activated.clone());
            }
        }
        let chosen: Vec<&ChooseOneOption> = chosen_idx.iter().map(|&i| &options[i as usize]).collect();
        let mut ev = GameEvent::new(EventType::RandomChoicesSelected, f.controller);
        ev.source_id = f.source_entity_id;
        ev.amount = k;
        ev.metadata = dict! {
            "source_card_id" => f.source_card_id,
            "option_ids" => Val::List(chosen.iter().map(|o| Val::Str(o.option_id.clone())).collect()),
            "option_indices" => Val::ints(&chosen_idx),
            "option_count" => options.len() as i64,
            "history_key" => effect.random_choice_history_key.clone().map_or(Val::None, Val::Str),
            "previous_option_indices" => Val::ints(&previous),
            "activated_option_indices" => if effect.random_choice_history_key.is_none() { Val::List(vec![]) } else { Val::ints(&activated) },
        };
        self.emit(ev);
        let ops: Vec<OpRef> = chosen.iter().flat_map(|o| o.operations.iter().cloned()).collect();
        let ids: Vec<&str> = chosen.iter().map(|o| &*o.option_id).collect();
        let label = format!("{}/random/{}", f.label, ids.join("+"));
        self.queue_effects_from_frame(&f, Ops::from(ops), &label, None);
    }

    pub fn execute_grant_faith_ability(&mut self, effect: &OpRef, fid: u64) {
        let (faith_id, aid, trig) = match (&effect.faith_id, &effect.faith_ability_id, &effect.faith_trigger) {
            (Some(a), Some(b), Some(c)) => (a.clone(), b.clone(), c.clone()),
            _ => illegal!("grant_faith_ability payload is incomplete"),
        };
        let trigger = match FaithTrigger::from_str_opt(&trig) {
            Some(t) => t,
            None => crate::internal!("ValueError: unknown faith trigger {trig}"),
        };
        let f = self.fr(fid).clone();
        let x = match self.pm(f.controller).faiths.iter_mut().find(|x| *x.faith_id() == faith_id) {
            None => return,
            Some(x) => x,
        };
        let unique = &*effect.faith_stacking == "unique";
        if unique && x.granted_abilities.iter().any(|a| a.ability_id == aid) {
            return;
        }
        let gs = x.next_granted_ability_sequence;
        x.next_granted_ability_sequence += 1;
        x.granted_abilities.push(FaithGrantedAbility { ability_id: aid.clone(), trigger, operations: effect.faith_operations.clone(), granted_sequence: gs });
        let (xeid, xfid) = (x.entity_id, x.faith_id().clone());
        let mut ev = GameEvent::new(EventType::FaithAbilityGranted, f.controller);
        ev.source_id = f.source_entity_id;
        ev.target_id = Some(xeid);
        ev.metadata = dict! {
            "faith_id" => Val::Str(xfid),
            "ability_id" => Val::Str(aid),
            "faith_trigger" => trigger.as_str(),
            "granted_sequence" => gs,
            "stacking" => if unique { "unique" } else { "allow" },
            "source_card_id" => f.source_card_id,
        };
        self.emit(ev);
    }
}
