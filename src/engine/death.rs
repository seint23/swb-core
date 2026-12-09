//! `_stabilize`, death batches, last words, banish, game over.

use super::combat::death_cause_get;
use super::*;
use crate::val::ObjRef;
use crate::dict;
use crate::kw::AbilityKeyword;
use crate::val::{Dict, Val};
use crate::internal;

impl Engine {
    pub fn event_trigger_batch_active(&self) -> bool {
        if self.suspended_event_stack.is_empty() {
            return false;
        }
        self.state.effect_stack.iter().any(|f| f.emblem_batch_id.is_some() || f.listener_batch_id.is_some())
    }

    #[inline]
    pub fn has_active_effect_ops(&self) -> bool {
        self.state.effect_stack.iter().any(|f| (f.next_index as usize) < f.operations.len())
    }

    pub fn begin_last_words_deferral(&mut self) {
        if self.defer_last_words || !self.deferred_death_batches.is_empty() {
            internal!("last-words deferral is already active");
        }
        self.defer_last_words = true;
    }
    pub fn abort_last_words_deferral(&mut self) {
        self.defer_last_words = false;
        self.deferred_death_batches.clear();
    }
    pub fn flush_deferred_death_batches(&mut self) -> bool {
        while self.suspended_batch.is_some() || !self.deferred_death_batches.is_empty() {
            if self.suspended_batch.is_none() {
                let (b, lw) = self.deferred_death_batches.remove(0);
                self.suspended_batch = Some(b);
                self.suspended_lw_records = lw;
            }
            self.stabilize();
            if self.state.pending_choice.is_some() {
                return false;
            }
            if self.suspended_batch.is_some() {
                internal!("deferred last-words batch did not make progress");
            }
        }
        true
    }

    pub fn stabilize(&mut self) {
        if self.stabilizing || self.state.pending_choice.is_some() || self.event_trigger_batch_active() {
            return;
        }
        self.stabilizing = true;
        // Python's try/finally resets the flag even on early return.
        if self.suspended_record.is_some() {
            self.resume_death_batch();
        }
        while self.suspended_batch.is_some() {
            self.continue_batch_lws();
            if self.state.pending_choice.is_some() {
                self.stabilizing = false;
                return;
            }
        }
        self.do_stabilize();
        self.stabilizing = false;
        if !self.terminated()
            && !self.defer_last_words
            && self.state.effect_stack.is_empty()
            && self.state.pending_choice.is_none()
            && !self.event_trigger_batch_active()
            && !self.deferred_death_batches.is_empty()
        {
            self.flush_deferred_death_batches();
        }
    }

    fn resume_death_batch(&mut self) {
        let record = self.suspended_record.take().unwrap();
        let md = match &self.suspended_batch {
            Some(b) => self.death_event_metadata(b, &record),
            None => dict! {"card_id" => record.card_id},
        };
        let mut ev = GameEvent::new(EventType::LastWordsComplete, record.owner);
        ev.source_id = Some(record.entity_id);
        ev.metadata = md;
        self.emit(ev);
    }

    fn continue_batch_lws(&mut self) {
        let batch = self.suspended_batch.clone().unwrap();
        let mut lw = self.suspended_lw_records.clone();
        while !lw.is_empty() {
            let record = lw[0].clone();
            self.suspended_lw_records = lw[1..].to_vec();
            let depth = self.state.effect_stack.len();
            self.execute_last_words(&record, &batch);
            self.continue_effects_depth(Some(depth));
            if self.state.pending_choice.is_some() {
                self.suspended_record = Some(record);
                self.suspended_batch = Some(batch);
                self.stabilizing = false;
                return;
            }
            let mut ev = GameEvent::new(EventType::LastWordsComplete, record.owner);
            ev.source_id = Some(record.entity_id);
            ev.metadata = self.death_event_metadata(&batch, &record);
            self.emit(ev);
            lw = self.suspended_lw_records.clone();
        }
        let mut ev = GameEvent::new(EventType::DeathBatchEnd, self.current_player());
        ev.metadata = self.death_batch_event_metadata(&batch);
        self.emit(ev);
        self.resolve_event_queue();
        self.suspended_batch = None;
    }

    fn do_stabilize(&mut self) {
        loop {
            self.step();
            let (batch, banish_replacements) = self.collect_death_batch();
            if batch.records.is_empty() {
                if banish_replacements > 0 {
                    self.resolve_event_queue();
                    if self.state.pending_choice.is_some() {
                        return;
                    }
                    continue;
                }
                break;
            }
            hist_mut(&mut self.state.death_queue).push(batch.clone());
            let mut ev = GameEvent::new(EventType::DeathBatchStart, self.current_player());
            ev.metadata = self.death_batch_event_metadata(&batch);
            self.emit(ev);
            let ordered = self.death_batch_ordered_records(&batch);
            for r in &ordered {
                let mut md = self.death_event_metadata(&batch, r);
                md.set("definition", Val::Card(r.definition));
                if &*r.card_type == "护符" {
                    let mut ev = GameEvent::new(EventType::AmuletDestroyed, r.owner);
                    ev.source_id = Some(r.entity_id);
                    ev.metadata = md.clone();
                    self.emit(ev);
                } else {
                    self.pm(r.owner).followers_destroyed_this_turn += 1;
                    let mut ev = GameEvent::new(EventType::FollowerDestroyed, r.owner);
                    ev.source_id = Some(r.entity_id);
                    ev.metadata = md.clone();
                    self.emit(ev);
                }
                let mut ev = GameEvent::new(EventType::EntityLeftPlay, r.owner);
                ev.source_id = Some(r.entity_id);
                ev.metadata = md;
                self.emit(ev);
            }
            let lw: Vec<DeathRecord> = ordered.into_iter().filter(|r| r.allows_last_words).collect();
            self.resolve_event_queue();
            if self.terminated() {
                return;
            }
            let defer_lw = self.defer_last_words || !self.state.effect_stack.is_empty();
            if self.state.pending_choice.is_some() {
                if defer_lw {
                    self.deferred_death_batches.push((batch, lw));
                } else {
                    self.suspended_batch = Some(batch);
                    self.suspended_lw_records = lw;
                }
                return;
            }
            if defer_lw {
                self.deferred_death_batches.push((batch, lw));
                continue;
            }
            self.suspended_batch = Some(batch);
            self.suspended_lw_records = lw;
            self.continue_batch_lws();
            if self.state.pending_choice.is_some() {
                return;
            }
        }
        if !self.has_active_effect_ops() {
            self.check_game_over();
        }
    }

    fn collect_death_batch(&mut self) -> (DeathBatch, i64) {
        let mut records = vec![];
        let mut banish_replacements = 0;
        let batch_id = self.state.death_queue.len() as i64 + 1;
        for pi in 0..2i64 {
            // Keep the original board positions while snapshotting only entities that will leave.
            let snapshot: Vec<_> = self.p(pi).board.iter().enumerate().filter_map(|(pos, entity)| {
                match entity {
                    BoardCard::Unit(u) if u.health <= 0 => Some((pos, entity.clone())),
                    BoardCard::Amulet(a) if a.pending_destroy => Some((pos, entity.clone())),
                    _ => None,
                }
            }).collect();
            for &(pos, ref entity) in &snapshot {
                match entity {
                    BoardCard::Unit(u) if u.health <= 0 => {
                        let cause = match death_cause_get(&self.death_causes, u.entity_id) {
                            Some(c) => {
                                self.death_causes.retain(|(k, _)| *k != u.entity_id);
                                c
                            }
                            None => DeathCause::ZeroHealth,
                        };
                        if self.banishes_on_leave(entity) {
                            self.banish_board_entity(u.entity_id, pi, Some(cause));
                            banish_replacements += 1;
                            continue;
                        }
                        let allows_printed_lw = !(u.printed_abilities_removed || u.last_words_removed);
                        let record = DeathRecord {
                            owner: pi,
                            entity_id: u.entity_id,
                            card_id: u.definition.card_id,
                            card_name: u.definition.name.clone(),
                            card_type: "随从".into(),
                            definition: u.definition,
                            cause,
                            source_player: None,
                            source_entity_id: None,
                            board_position: pos as i64,
                            allows_last_words: allows_printed_lw || !u.granted_last_words.is_empty(),
                            allows_printed_last_words: allows_printed_lw,
                            effective_keywords: u.effective_keywords().into_iter().map(Str::from).collect(),
                            attack: Some(u.attack),
                            health: Some(u.health),
                            evolved: u.evolved,
                            super_evolved: u.super_evolved,
                            granted_last_words: if u.granted_last_words.is_empty() {
                                vec![]
                            } else {
                                vec![u.granted_last_words.iter().flat_map(|o| o.iter().cloned()).collect::<Vec<_>>().into()]
                            },
                        };
                        let origin = u.origin;
                        let so = u.source_origin;
                        let derived = origin.is_derived();
                        let token = is_token(u.definition, Some(origin)) || so == Some(CardOrigin::Token);
                        let idx = self.board_index(pi, u.entity_id).unwrap();
                        self.remove_board_at(pi, idx);
                        self.send_to_graveyard_full(pi, u.definition, cause.as_str(), Some(u.entity_id), derived, origin, token, so);
                        self.record_destroyed_follower(pi, u.definition, cause, derived, token, origin, so);
                        records.push(record);
                    }
                    BoardCard::Amulet(a) if a.pending_destroy => {
                        let cause = if Self::is_earth_sigil_amulet(entity) && a.earth_sigil_count == 0 {
                            DeathCause::EarthSigilDepleted
                        } else if a.countdown.map_or(false, |c| c <= 0) {
                            DeathCause::CountdownExpired
                        } else {
                            DeathCause::EffectDestroy
                        };
                        let record = DeathRecord {
                            owner: pi,
                            entity_id: a.entity_id,
                            card_id: a.definition.card_id,
                            card_name: a.definition.name.clone(),
                            card_type: "护符".into(),
                            definition: a.definition,
                            cause,
                            source_player: None,
                            source_entity_id: None,
                            board_position: pos as i64,
                            allows_last_words: true,
                            allows_printed_last_words: true,
                            effective_keywords: vec![],
                            attack: None,
                            health: None,
                            evolved: false,
                            super_evolved: false,
                            granted_last_words: vec![],
                        };
                        let origin = a.origin;
                        let so = a.source_origin;
                        let derived = origin.is_derived();
                        let token = is_token(a.definition, Some(origin)) || so == Some(CardOrigin::Token);
                        let idx = self.board_index(pi, a.entity_id).unwrap();
                        self.remove_board_at(pi, idx);
                        self.send_to_graveyard_full(pi, a.definition, cause.as_str(), Some(a.entity_id), derived, origin, token, so);
                        let mode = rb().modes_for(a.definition.card_id).iter().find(|m| Some(&m.mode_id) == a.play_mode_id.as_ref());
                        let sc = match mode {
                            Some(m) => m.countdown,
                            None => rb().countdown_for(a.definition.card_id),
                        };
                        self.record_destroyed_amulet(pi, a.definition, cause, derived, token, origin, so, a.play_mode_id.clone(), sc);
                        records.push(record);
                    }
                    _ => {}
                }
            }
        }
        (DeathBatch { records, batch_id }, banish_replacements)
    }

    fn lw_order_key(&self, r: &DeathRecord) -> (i64, i64, i64) {
        (if r.owner == self.state.active_player { 0 } else { 1 }, r.owner, r.board_position)
    }
    pub fn death_batch_ordered_records(&self, b: &DeathBatch) -> Vec<DeathRecord> {
        let mut v = b.records.clone();
        v.sort_by_key(|r| self.lw_order_key(r));
        v
    }
    fn death_record_order_index(&self, ordered: &[DeathRecord], r: &DeathRecord) -> i64 {
        ordered.iter().position(|c| c.entity_id == r.entity_id).map_or(-1, |i| i as i64)
    }
    fn death_batch_composition(b: &DeathBatch) -> (i64, i64, Val) {
        let mut tf = 0;
        let mut ta = 0;
        let mut owners = vec![];
        for owner in 0..2i64 {
            let recs: Vec<&DeathRecord> = b.records.iter().filter(|r| r.owner == owner).collect();
            let fc = recs.iter().filter(|r| &*r.card_type != "护符").count() as i64;
            let ac = recs.iter().filter(|r| &*r.card_type == "护符").count() as i64;
            tf += fc;
            ta += ac;
            owners.push(Val::Dict(dict! {
                "owner" => owner,
                "record_count" => recs.len() as i64,
                "follower_count" => fc,
                "amulet_count" => ac,
            }));
        }
        (tf, ta, Val::List(owners))
    }
    pub fn death_batch_event_metadata(&self, b: &DeathBatch) -> Dict {
        let ordered = self.death_batch_ordered_records(b);
        let (tf, ta, oc) = Self::death_batch_composition(b);
        let summaries: Vec<Val> = ordered
            .iter()
            .map(|r| {
                Val::Dict(dict! {
                    "batch_order_index" => self.death_record_order_index(&ordered, r),
                    "owner" => r.owner,
                    "entity_id" => r.entity_id,
                    "card_id" => r.card_id,
                    "card_type" => Val::Str(r.card_type.clone()),
                    "board_position" => r.board_position,
                    "cause" => r.cause.as_str(),
                    "allows_last_words" => r.allows_last_words,
                    "keywords" => Val::List(r.effective_keywords.iter().map(|k| Val::Str(k.clone())).collect()),
                })
            })
            .collect();
        dict! {
            "batch_id" => b.batch_id,
            "count" => b.records.len() as i64,
            "batch_record_count" => b.records.len() as i64,
            "active_player" => self.state.active_player,
            "follower_count" => tf,
            "amulet_count" => ta,
            "owner_counts" => oc,
            "ordered_records" => Val::List(summaries),
        }
    }
    pub fn death_event_metadata(&self, b: &DeathBatch, r: &DeathRecord) -> Dict {
        let (tf, ta, oc) = Self::death_batch_composition(b);
        let ordered = self.death_batch_ordered_records(b);
        dict! {
            "card_id" => r.card_id,
            "cause" => r.cause.as_str(),
            "batch_id" => b.batch_id,
            "batch_order_index" => self.death_record_order_index(&ordered, r),
            "batch_record_count" => b.records.len() as i64,
            "batch_follower_count" => tf,
            "batch_amulet_count" => ta,
            "batch_owner_counts" => oc,
            "active_player" => self.state.active_player,
            "owner" => r.owner,
            "card_type" => Val::Str(r.card_type.clone()),
            "board_position" => r.board_position,
            "keywords" => Val::List(r.effective_keywords.iter().map(|k| Val::Str(k.clone())).collect()),
            "attack" => r.attack,
            "health" => r.health,
            "evolved" => r.evolved,
            "super_evolved" => r.super_evolved,
        }
    }

    pub fn source_snapshot_from_death_record(r: &DeathRecord) -> SourceStateSnapshot {
        SourceStateSnapshot {
            entity_id: r.entity_id,
            controller: r.owner,
            card_id: r.card_id,
            card_type: r.card_type.clone(),
            attack: r.attack,
            health: r.health,
            evolved: r.evolved,
            super_evolved: r.super_evolved,
            effective_keywords: r.effective_keywords.iter().map(|k| -> &'static str { leak_str(k) }).collect(),
        }
    }

    fn execute_last_words(&mut self, r: &DeathRecord, b: &DeathBatch) {
        self.step();
        let mut ev = GameEvent::new(EventType::LastWordsStart, r.owner);
        ev.source_id = Some(r.entity_id);
        ev.metadata = self.death_event_metadata(b, r);
        self.emit(ev);
        let mut ops: Vec<OpRef> = if r.allows_printed_last_words {
            rb().operations_for(r.card_id, Trigger::LastWords).to_vec()
        } else {
            vec![]
        };
        for g in &r.granted_last_words {
            ops.extend(g.iter().cloned());
        }
        if ops.is_empty() && r.allows_printed_last_words && &*r.card_type == "护符" {
            ops = rb().operations_for(r.card_id, Trigger::CountdownExpired).to_vec();
        }
        if !ops.is_empty() {
            self.queue_effects(
                r.definition,
                Some(r.entity_id),
                ops.into(),
                r.owner,
                "谢幕曲",
                StartOpts { source_snapshot: Some(Self::source_snapshot_from_death_record(r)), ..Default::default() },
            );
        }
    }

    pub fn check_game_over(&mut self) {
        let dead: Vec<i64> = (0..2).filter(|&i| self.p(i).health <= 0).collect();
        if !dead.is_empty() {
            self.state.winner = if dead.len() == 2 {
                Some(1 - self.state.active_player)
            } else {
                Some(1 - dead[0])
            };
            self.state.phase = Phase::Finished;
        }
        // Upstream checks `not self.logs[-1].startswith(...)`; with text logs
        // disabled (training mode) that is always true, so GAME_ENDED is
        // emitted on every call once the match is over.
        if self.terminated() {
            let mut ev = GameEvent::new(EventType::GameEnded, self.current_player());
            ev.metadata = dict! {"winner" => self.state.winner};
            self.emit(ev);
            self.resolve_event_queue();
        }
    }

    pub fn is_earth_sigil_amulet(e: &BoardCard) -> bool {
        matches!(e, BoardCard::Amulet(a) if a.definition.has_ability(AbilityKeyword::EarthSigil))
    }

    pub fn banishes_on_leave(&self, e: &BoardCard) -> bool {
        rb().banish_on_leave(e.definition().card_id) && !matches!(e, BoardCard::Unit(u) if u.printed_abilities_removed)
    }

    pub fn banish_board_entity(&mut self, eid: i64, owner: i64, replaced: Option<DeathCause>) {
        let idx = match self.board_index(owner, eid) {
            None => return,
            Some(i) => i,
        };
        let entity = self.remove_board_at(owner, idx);
        let def = entity.definition();
        self.pm(owner).banished.push(def);
        let snap = Val::Board(ObjRef::of(&entity));
        let mut md = dict! {"source" => snap.clone()};
        if let Some(c) = replaced {
            md.set("replaced_leave_cause", c.as_str());
        }
        let mut ev = GameEvent::new(EventType::CardBanished, owner);
        ev.source_id = Some(eid);
        ev.metadata = md;
        self.emit(ev);
        let mut lm = dict! {
            "source" => snap,
            "definition" => Val::Card(def),
            "card_id" => def.card_id,
            "card_type" => entity.effective_card_type(),
            "base_cost" => entity.effective_base_cost(),
            "owner" => owner,
            "cause" => "banish",
        };
        if let Some(c) = replaced {
            lm.set("replaced_leave_cause", c.as_str());
        }
        let mut ev = GameEvent::new(EventType::EntityLeftPlay, owner);
        ev.source_id = Some(eid);
        ev.metadata = lm;
        self.emit(ev);
        // `banished` trigger: "when this card is banished from the field".
        let ops = rb().operations_for(def.card_id, Trigger::Banished).clone();
        let removed = matches!(&entity, BoardCard::Unit(u) if u.printed_abilities_removed);
        if !ops.is_empty() && !removed {
            self.queue_effects(def, Some(eid), ops, owner, "消失时", StartOpts::default());
        }
    }

    pub fn execute_banish(&mut self, target_id: Option<i64>, _fid: u64) {
        let eid = self.find_board_entity(target_id).entity_id();
        let owner = self.entity_owner(eid);
        self.banish_board_entity(eid, owner, None);
    }
}

pub fn leak_str(s: &str) -> &'static str {
    // Keyword strings come from a small closed set; intern them.
    use std::collections::HashSet;
    use std::sync::{Mutex, OnceLock};
    static SET: OnceLock<Mutex<HashSet<&'static str>>> = OnceLock::new();
    let m = SET.get_or_init(|| Mutex::new(HashSet::new()));
    let mut g = m.lock().unwrap();
    if let Some(&x) = g.get(s) {
        return x;
    }
    let l: &'static str = Box::leak(s.to_string().into_boxed_str());
    g.insert(l);
    l
}
