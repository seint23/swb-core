//! Meta operations (conditional / repeat / target_exists / choose_one /
//! optional) and emblem lifecycle.

use super::*;
use crate::dict;
use crate::eval::*;
use crate::val::Val;
use crate::{illegal, unsupported};

pub const MAX_REPEAT_COUNT: i64 = 100;

impl Engine {
    pub fn execute_conditional(&mut self, effect: &OpRef, fid: u64) {
        let f = self.fr(fid).clone();
        let mut target_snapshot: Option<BoundTargetSnapshot> = None;
        if let Some(k) = &effect.condition_target_key {
            let snaps = f.binding_snapshots(k).cloned().unwrap_or_default();
            if snaps.is_empty() {
                return;
            }
            if snaps.len() != 1 {
                illegal!("condition_target_key requires exactly one bound target snapshot");
            }
            target_snapshot = Some(snaps[0].clone());
        }
        let matches = {
            let mut c = self.ectx(f.controller);
            c.source_entity_id = f.source_entity_id;
            c.source_card_id = Some(f.source_card_id);
            c.source_fusion_count = f.fusion_materials.len() as i64;
            c.source_spellboost_count = f.source_spellboost_count;
            c.source_cost = f.source_cost;
            c.distributed_value = f.distributed_value;
            c.listener_activation_count = f.listener_activation_count;
            c.event_source_entity_id = f.event_source_entity_id;
            c.event_source_base_cost = f.event_source_base_cost;
            c.source_snapshot = f.source_snapshot.as_ref();
            c.attack_target_entity_id = f.attack_target_entity_id;
            c.target_snapshot = target_snapshot.as_ref();
            c.bound_target_snapshots = Some(&f.target_binding_snapshots);
            c.rally_override = f.rally_override;
            if target_snapshot.is_none() {
                evaluate_conditions_without_target(&effect.conditions, &c) == Partial::True
            } else {
                effect.conditions.iter().all(|x| evaluate_condition(x, Some(&c)))
            }
        };
        let branch = if matches { &effect.then_operations } else { &effect.else_operations };
        if !branch.is_empty() {
            let label = format!("{}/conditional", f.label);
            self.queue_effects_from_frame(&f, branch.clone(), &label, None);
        }
    }

    pub fn execute_repeat(&mut self, effect: &OpRef, fid: u64) {
        let n = effect.amount.max(0);
        if n == 0 || effect.repeat_operations.is_empty() {
            return;
        }
        if n > MAX_REPEAT_COUNT {
            std::panic::panic_any(EngineError::Loop(format!("Repeat count {n} exceeds maximum")));
        }
        let mut ops: Vec<OpRef> = Vec::with_capacity(effect.repeat_operations.len() * n as usize);
        for _ in 0..n {
            ops.extend(effect.repeat_operations.iter().cloned());
        }
        let f = self.fr(fid).clone();
        let label = format!("{}/repeat×{}", f.label, n);
        self.queue_effects_from_frame(&f, Ops::from(ops), &label, None);
    }

    pub fn execute_target_exists(&mut self, effect: &OpRef, fid: u64) {
        let f = self.fr(fid).clone();
        let exists = self.target_exists_for(effect, f.controller, f.source_entity_id, f.fusion_materials.len() as i64);
        let branch = if exists { &effect.then_operations } else { &effect.else_operations };
        if !branch.is_empty() {
            let label = format!("{}/target_exists", f.label);
            self.queue_effects_from_frame(&f, branch.clone(), &label, None);
        }
    }

    pub fn execute_choose_one(&mut self, effect: &OpRef, fid: u64) {
        if effect.choose_count < 1 || effect.choose_count > effect.choose_one_options.len() as i64 {
            illegal!("choose_count must be positive and cannot exceed the number of modes");
        }
        let f = self.fr(fid).clone();
        let mut legal: Vec<ChooseOneOption> = vec![];
        for o in &effect.choose_one_options {
            if !o.conditions.is_empty() {
                let mut c = self.ectx(f.controller);
                c.source_entity_id = f.source_entity_id;
                c.source_fusion_count = f.fusion_materials.len() as i64;
                c.rally_override = f.rally_override;
                if evaluate_conditions_without_target(&o.conditions, &c) != Partial::True {
                    continue;
                }
            }
            legal.push(o.clone());
        }
        let bonus: i64 = self.p(f.controller).faiths.iter().map(|x| x.mode_selection_bonus).sum();
        let eff = (legal.len() as i64).min(effect.choose_count + bonus);
        if eff < 1 {
            return;
        }
        if f.auto_resolve_choices {
            let sampled = self.rng.sample_indices(legal.len(), eff as usize);
            let chosen: Vec<&ChooseOneOption> = legal.iter().enumerate().filter(|(i, _)| sampled.contains(i)).map(|(_, o)| o).collect();
            let mut ev = GameEvent::new(EventType::ModeSelected, f.controller);
            ev.source_id = f.source_entity_id;
            ev.amount = chosen.len() as i64;
            ev.metadata = dict! {
                "source_card_id" => f.source_card_id,
                "option_ids" => Val::List(chosen.iter().map(|o| Val::Str(o.option_id.clone())).collect()),
            };
            self.emit(ev);
            let ops: Vec<OpRef> = chosen.iter().flat_map(|o| o.operations.iter().cloned()).collect();
            let labels: Vec<&str> = chosen.iter().map(|o| &*o.label).collect();
            let label = format!("{}/choose/{}", f.label, labels.join("+"));
            self.queue_effects_from_frame(&f, Ops::from(ops), &label, None);
            return;
        }
        let rid = self.allocate_choice_request_id();
        let opts: Vec<ChoiceOption> =
            legal.iter().map(|o| ChoiceOption::simple(format!("choose_one:{}", o.option_id), o.label.clone())).collect();
        self.frm(fid).decision_meta.set("choose_one_options", Val::List(legal.into_iter().map(|o| Val::ChooseOpt(Box::new(o))).collect()));
        self.state.pending_choice = Some(ChoiceRequest {
            player_index: f.controller,
            prompt: format!("{} 选择 {} 项", f.source_name, eff).into(),
            options: opts,
            continuation_id: format!("{}:{}", f.source_card_id, f.next_index).into(),
            choice_kind: ChoiceKind::Mode,
            request_id: rid,
            target_count: eff,
            allow_duplicate_targets: false,
            selected_options: vec![],
        });
        self.state.phase = Phase::AwaitingChoice;
    }

    pub fn resolve_choose_one_choice(&mut self, fid: u64, option_ids: &[Str]) {
        let f = self.fr(fid).clone();
        let stored: Vec<ChooseOneOption> = match f.decision_meta.get("choose_one_options") {
            Some(Val::List(v)) => v
                .iter()
                .filter_map(|x| match x {
                    Val::ChooseOpt(o) => Some((**o).clone()),
                    _ => None,
                })
                .collect(),
            _ => vec![],
        };
        let selected: Vec<ChooseOneOption> =
            stored.into_iter().filter(|o| option_ids.iter().any(|s| **s == *format!("choose_one:{}", o.option_id))).collect();
        if selected.len() != option_ids.len() {
            illegal!("Selected mode option is invalid");
        }
        let mut ev = GameEvent::new(EventType::ModeSelected, f.controller);
        ev.source_id = f.source_entity_id;
        ev.amount = selected.len() as i64;
        ev.metadata = dict! {
            "source_card_id" => f.source_card_id,
            "option_ids" => Val::List(selected.iter().map(|o| Val::Str(o.option_id.clone())).collect()),
        };
        self.emit(ev);
        let ops: Vec<OpRef> = selected.iter().flat_map(|o| o.operations.iter().cloned()).collect();
        if !ops.is_empty() {
            let labels: Vec<&str> = selected.iter().map(|o| &*o.label).collect();
            let label = format!("{}/choose/{}", f.label, labels.join("+"));
            self.queue_effects_from_frame(&f, Ops::from(ops), &label, None);
        }
    }

    pub fn execute_optional(&mut self, effect: &OpRef, fid: u64) {
        let ops = effect.optional_operations.clone();
        if ops.is_empty() {
            return;
        }
        let f = self.fr(fid).clone();
        let fc = f.fusion_materials.len() as i64;
        if ops.iter().any(|op| op.requires_target && !self.has_candidates_for(op, f.controller, f.source_entity_id, fc)) {
            return;
        }
        let all_need = ops.iter().all(|op| Self::operation_consumes_target(op));
        if all_need && ops.iter().all(|op| !self.has_candidates_for(op, f.controller, f.source_entity_id, fc)) {
            return;
        }
        if f.auto_resolve_choices {
            let label = format!("{}/optional", f.label);
            self.queue_effects_from_frame(&f, ops, &label, None);
            return;
        }
        let rid = self.allocate_choice_request_id();
        let prompt: Str = effect.optional_prompt.clone().unwrap_or_else(|| "是否发动？".into());
        self.frm(fid).decision_meta.set("optional_operations", Val::Ops(ops));
        self.state.pending_choice = Some(ChoiceRequest {
            player_index: f.controller,
            prompt,
            options: vec![ChoiceOption::simple("optional:yes", "发动"), ChoiceOption::simple("optional:no", "不发动")],
            continuation_id: format!("{}:{}", f.source_card_id, f.next_index).into(),
            choice_kind: ChoiceKind::Confirm,
            request_id: rid,
            target_count: 1,
            allow_duplicate_targets: false,
            selected_options: vec![],
        });
        self.state.phase = Phase::AwaitingChoice;
    }

    // ------------------------------------------------------------ emblems

    pub fn execute_gain_emblem(&mut self, effect: &OpRef, fid: u64) {
        let id = match &effect.emblem_id {
            Some(i) if !i.is_empty() => i.clone(),
            _ => illegal!("GAIN_EMBLEM requires emblem_id"),
        };
        let def = match rb().emblem_def(&id) {
            None => return,
            Some(d) => *d,
        };
        let f = self.fr(fid);
        let pi = if effect.target == TargetKind::EnemyLeader { 1 - f.controller } else { f.controller };
        let src = f.source_card;
        self.add_emblem_to_player(pi, def, src);
    }

    pub fn add_emblem_to_player(&mut self, pi: i64, def: &'static EmblemDefinition, source_card: Card) {
        let source_card_id = source_card.card_id;
        let existing = self.p(pi).emblems.iter().any(|e| e.emblem_id == def.emblem_id);
        if def.stacking == EmblemStacking::Replace {
            let ids: Vec<i64> = self.p(pi).emblems.iter().filter(|e| e.emblem_id == def.emblem_id).map(|e| e.entity_id).collect();
            for id in ids {
                self.remove_emblem_instance(pi, id, "replace");
            }
        } else if existing {
            return;
        }
        if !self.leader_area_has_capacity(pi) {
            return;
        }
        let seq = self.p(pi).next_emblem_sequence;
        self.pm(pi).next_emblem_sequence += 1;
        let eid = self.state.allocate_entity_id();
        let inst = EmblemInstance {
            emblem_id: def.emblem_id.clone(),
            definition: def,
            entity_id: eid,
            controller: pi,
            created_sequence: seq,
            countdown: def.countdown,
            countdown_before: def.countdown,
            activation_counts: vec![],
            random_choice_history: vec![],
            once_per_turn_used: vec![],
        };
        self.pm(pi).emblems.push(inst);
        let mut ev = GameEvent::new(EventType::EmblemGained, pi);
        ev.source_id = Some(eid);
        ev.metadata = dict! {
            "emblem_id" => Val::Str(def.emblem_id.clone()),
            "entity_id" => eid,
            "source_card_id" => source_card_id,
            "controller" => pi,
            "countdown" => def.countdown,
            "stacking" => def.stacking.as_str(),
        };
        self.emit(ev);
        if !def.on_gain.is_empty() {
            self.queue_effects(source_card, Some(eid), def.on_gain.clone(), pi, "纹章 获得时", StartOpts::default());
        }
    }

    pub fn emblem_effect_source_card(&self, def: &EmblemDefinition) -> Card {
        match rb().card(def.source_card_id) {
            Some(c) => c,
            None => unsupported!("emblem source card {} missing", def.source_card_id),
        }
    }

    pub fn execute_remove_emblem(&mut self, effect: &OpRef, fid: u64) {
        let id = match &effect.emblem_id {
            Some(i) if !i.is_empty() => i.clone(),
            _ => illegal!("REMOVE_EMBLEM requires emblem_id"),
        };
        let f = self.fr(fid);
        let pi = if effect.target == TargetKind::EnemyLeader { 1 - f.controller } else { f.controller };
        let removed: Vec<EmblemInstance> = self.p(pi).emblems.iter().filter(|e| e.emblem_id == id).cloned().collect();
        if removed.is_empty() {
            return;
        }
        let targets: Vec<EmblemInstance> = if &*effect.emblem_remove_mode == "all" { removed } else { removed[..1].to_vec() };
        for t in &targets {
            self.remove_emblem_instance(pi, t.entity_id, "effect");
        }
        for t in targets.iter().rev() {
            if !t.definition.last_words.is_empty() {
                let sc = self.emblem_effect_source_card(&t.definition);
                self.queue_effects(sc, None, t.definition.last_words.clone(), pi, "纹章 谢幕曲", StartOpts::default());
            }
        }
    }

    /// 「使所有纹章消失」: banish is not destruction, so emblem 谢幕曲 never fire here
    /// (only countdown expiry and explicit 破坏 via `execute_remove_emblem` do).
    pub fn execute_remove_all_emblems(&mut self, _fid: u64, target_id: Option<i64>) {
        if !is_leader_target_id(target_id) {
            illegal!("REMOVE_ALL_EMBLEMS requires a leader target");
        }
        let pi = leader_index_from_target_id(target_id.unwrap());
        let targets: Vec<i64> = self.p(pi).emblems.iter().map(|e| e.entity_id).collect();
        for eid in targets {
            self.remove_emblem_instance(pi, eid, "effect");
        }
    }

    pub fn remove_emblem_instance(&mut self, pi: i64, eid: i64, cause: &'static str) {
        let i = match self.p(pi).emblems.iter().position(|e| e.entity_id == eid) {
            None => return,
            Some(i) => i,
        };
        let t = self.pm(pi).emblems.remove(i);
        let mut ev = GameEvent::new(EventType::EmblemRemoved, pi);
        ev.source_id = Some(eid);
        ev.metadata = dict! {
            "emblem_id" => Val::Str(t.emblem_id.clone()),
            "emblem_entity_id" => eid,
            "owner" => pi,
            "cause" => cause,
            "countdown_before" => t.countdown_before,
            "countdown_after" => t.countdown,
            "entity_id" => eid,
            "source_card_id" => t.definition.source_card_id,
            "controller" => pi,
            "removal_cause" => cause,
        };
        self.emit(ev);
    }

    pub fn tick_emblem_countdowns(&mut self, pi: i64) {
        let mut expired = vec![];
        let n = self.p(pi).emblems.len();
        for i in 0..n {
            let e = &mut self.pm(pi).emblems[i];
            if let Some(c) = e.countdown {
                e.countdown_before = Some(c);
                e.countdown = Some(c - 1);
                let (eid, emid, scid, before, after) = (e.entity_id, e.emblem_id.clone(), e.definition.source_card_id, c, c - 1);
                let mut ev = GameEvent::new(EventType::EmblemCountdownChanged, pi);
                ev.source_id = Some(eid);
                ev.metadata = dict! {
                    "emblem_id" => Val::Str(emid),
                    "entity_id" => eid,
                    "source_card_id" => scid,
                    "controller" => pi,
                    "countdown_before" => before,
                    "countdown_after" => after,
                };
                self.emit(ev);
                if after <= 0 {
                    expired.push(eid);
                }
            }
        }
        if expired.is_empty() {
            return;
        }
        let bid = self.next_emblem_expiration_batch_id;
        self.next_emblem_expiration_batch_id += 1;
        let recs = Val::List(expired.iter().map(|&e| Val::List(vec![Val::Int(pi), Val::Int(e)])).collect());
        self.emblem_expiration_batches.push((bid, dict! {"records" => recs}));
        self.queue_next_emblem_expiration(bid);
        self.continue_effects();
    }

    pub fn queue_next_emblem_expiration(&mut self, bid: i64) {
        if Self::dict_get(&self.emblem_expiration_batches, bid).is_none() {
            return;
        }
        if self.terminated() {
            Self::dict_pop(&mut self.emblem_expiration_batches, bid);
            return;
        }
        loop {
            let rec = {
                let b = Self::dict_get_mut(&mut self.emblem_expiration_batches, bid).unwrap();
                match b.get_mut("records") {
                    Some(Val::List(v)) if !v.is_empty() => Some(v.remove(0)),
                    _ => None,
                }
            };
            let (pi, eid) = match rec {
                None => break,
                Some(Val::List(r)) => (r[0].as_int().unwrap(), r[1].as_int().unwrap()),
                _ => unreachable!(),
            };
            match self.p(pi).emblems.iter().find(|e| e.entity_id == eid) {
                Some(e) if e.countdown.map_or(false, |c| c <= 0) => {}
                _ => continue,
            }
            if self.start_emblem_expiration(bid, pi, eid) {
                return;
            }
        }
        Self::dict_pop(&mut self.emblem_expiration_batches, bid);
    }

    fn start_emblem_expiration(&mut self, bid: i64, pi: i64, eid: i64) -> bool {
        let ei = match self.p(pi).emblems.iter().find(|e| e.entity_id == eid) {
            None => return false,
            Some(e) => e.clone(),
        };
        let mut ev = GameEvent::new(EventType::EmblemExpired, pi);
        ev.source_id = Some(eid);
        ev.metadata = dict! {
            "emblem_id" => Val::Str(ei.emblem_id.clone()),
            "emblem_entity_id" => eid,
            "owner" => pi,
            "cause" => "countdown",
            "countdown_before" => ei.countdown_before,
            "countdown_after" => ei.countdown,
            "source_card_id" => ei.definition.source_card_id,
        };
        self.emit(ev);
        let mut ops: Vec<OpRef> = ei.definition.on_expire.to_vec();
        ops.extend(ei.definition.last_words.iter().cloned());
        if !ops.is_empty() {
            let sc = self.emblem_effect_source_card(&ei.definition);
            let fi = self.queue_effects(sc, None, Ops::from(ops), pi, "纹章 到期/谢幕曲", StartOpts::default());
            let f = &mut self.state.effect_stack[fi];
            f.emblem_expiration_batch_id = Some(bid);
            f.expiring_emblem_owner = Some(pi);
            f.expiring_emblem_entity_id = Some(eid);
            return true;
        }
        self.remove_emblem_instance(pi, eid, "countdown");
        false
    }

    pub fn complete_emblem_expiration(&mut self, bid: i64, pi: Option<i64>, eid: Option<i64>) {
        if let (Some(p), Some(e)) = (pi, eid) {
            if self.p(p).emblems.iter().any(|x| x.entity_id == e) {
                self.remove_emblem_instance(p, e, "countdown");
            }
        }
        self.queue_next_emblem_expiration(bid);
    }
}
