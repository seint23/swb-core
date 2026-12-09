//! `_continue_effects`, target selection/binding helpers and `_checked_execute`.

use super::*;
use crate::eval::*;
use crate::targeting::*;
use crate::val::Val;
use crate::{illegal, internal};

pub fn is_meta(kind: EffectKind) -> bool {
    matches!(kind, EffectKind::Conditional | EffectKind::ChooseOne | EffectKind::Optional | EffectKind::TargetExists)
}

pub fn produces_output_binding(op: &Op) -> bool {
    use EffectKind::*;
    matches!(
        op.kind,
        Summon
            | SummonExactCopy
            | SummonHandCopy
            | SummonFromDeck
            | SummonDestroyedAmulets
            | Draw
            | DrawFiltered
            | Reanimate
            | AddCard
            | CopyRandomEnemyDeckToHand
    ) || (op.kind == Destroy && op.bind_successful_targets)
}

fn source_required_self_target(kind: EffectKind) -> bool {
    use EffectKind::*;
    matches!(
        kind,
        DamageUnit | HealUnit | HealUnitAndLeader | BuffUnit | Destroy | Banish | ReturnToHand | ReturnToDeck | ReduceCountdown
            | IncreaseCountdown | AddKeyword | AddRandomKeywords | RemoveKeyword | RemoveAllAbilities | RemoveLastWords
            | GrantAttacksPerTurn | GrantTurnEndAbility | GrantTurnEndBanish | SummonExactCopy | Transform | SetStats
            | AddAttackRestriction | RemoveAttackRestriction | AddTargetingRestriction | RemoveTargetingRestriction
            | ReplaySourceFanfare
    )
}

fn event_source_board_effect(kind: EffectKind) -> bool {
    source_required_self_target(kind) || matches!(kind, EffectKind::EvolveUnit | EffectKind::SuperEvolveUnit)
}

fn condition_depends_on_source(c: &Condition) -> bool {
    matches!(c.ctype, ConditionType::SourceEvolved | ConditionType::SourceHasKeyword | ConditionType::SourceCardTypeIs)
        || c.conditions.iter().any(condition_depends_on_source)
}

fn expression_depends_on_source(e: Option<&ValueExpression>) -> bool {
    match e {
        None => false,
        Some(e) => {
            matches!(e.etype, ExprType::SourceAttack | ExprType::SourceHealth | ExprType::SourceMissingHealth)
                || e.values.iter().any(|v| expression_depends_on_source(Some(v)))
        }
    }
}

pub fn expression_bindings_available(e: Option<&ValueExpression>, b: &[(Str, Vec<BoundTargetSnapshot>)]) -> bool {
    let e = match e {
        None => return true,
        Some(e) => e,
    };
    let get = |k: &Option<Str>| -> Option<&Vec<BoundTargetSnapshot>> {
        let key: &str = k.as_deref().unwrap_or("");
        b.iter().find(|(kk, _)| &**kk == key).map(|(_, v)| v)
    };
    match e.etype {
        ExprType::BoundTargetCount => {
            // `binding_key not in bindings` (None key never present)
            let present = match &e.binding_key {
                None => false,
                Some(k) => b.iter().any(|(kk, _)| kk == k),
            };
            if !present {
                return false;
            }
        }
        ExprType::BoundCardCost | ExprType::BoundTargetHealth => {
            if get(&e.binding_key).map_or(0, |v| v.len()) != 1 {
                return false;
            }
        }
        _ => {}
    }
    e.values.iter().all(|v| expression_bindings_available(Some(v), b))
}

impl Engine {
    pub fn step(&mut self) {
        self.state.resolution_steps += 1;
        if self.state.resolution_steps > MAX_RESOLUTION_STEPS {
            std::panic::panic_any(EngineError::Loop(format!(
                "Resolution step limit exceeded at turn {}",
                self.turn()
            )));
        }
    }

    pub fn bctx<'a>(&'a self, f: &'a EffectFrame, target: Option<i64>) -> EvalContext<'a> {
        let mut c = self.ectx(f.controller);
        c.source_entity_id = f.source_entity_id;
        c.target_entity_id = target;
        c.source_card_id = Some(f.source_card_id);
        c.source_fusion_count = f.fusion_materials.len() as i64;
        let mut names: Vec<&str> = f.fusion_materials.iter().map(|m| &*m.definition.name).collect();
        names.sort();
        names.dedup();
        c.source_fusion_distinct_name_count = names.len() as i64;
        c.source_spellboost_count = f.source_spellboost_count;
        c.source_cost = f.source_cost;
        c.distributed_value = f.distributed_value;
        c.listener_activation_count = f.listener_activation_count;
        c.event_source_entity_id = f.event_source_entity_id;
        c.event_source_base_cost = f.event_source_base_cost;
        c.source_snapshot = f.source_snapshot.as_ref();
        c.attack_target_entity_id = f.attack_target_entity_id;
        c.bound_target_snapshots = Some(&f.target_binding_snapshots);
        c.rally_override = f.rally_override;
        c
    }

    /// `_continue_effects(stop_at_depth=...)`.
    pub fn continue_effects(&mut self) {
        self.continue_effects_depth(None)
    }

    pub fn continue_effects_depth(&mut self, stop_at_depth: Option<usize>) {
        while !self.state.effect_stack.is_empty() && self.state.pending_choice.is_none() {
            if let Some(d) = stop_at_depth {
                if self.state.effect_stack.len() <= d {
                    break;
                }
            }
            if self.terminated() {
                for f in self.state.effect_stack.iter_mut() {
                    f.next_index = f.operations.len() as i64;
                }
            }
            self.step();
            let top = self.state.effect_stack.last().unwrap();
            if top.defer_stabilize {
                break;
            }
            let fid = top.fid;
            if top.next_index as usize >= top.operations.len() {
                let frame = self.pop_frame();
                // Resolved by the next op-level / command-level resolve_event_queue.
                self.state.event_queue.extend(frame.deferred_events.iter().cloned());
                if frame.move_source_to_graveyard {
                    self.send_to_graveyard(
                        frame.controller,
                        frame.source_card,
                        "spell_resolved",
                        frame.hand_source_entity_id,
                        frame.hand_source_origin.unwrap_or(CardOrigin::Unknown),
                        frame.hand_source_origin_parent,
                    );
                    let mut ev = GameEvent::new(EventType::SpellResolved, frame.controller);
                    ev.metadata = crate::dict! {"card_id" => frame.source_card_id};
                    self.emit(ev);
                }
                if let Some(b) = frame.emblem_batch_id {
                    self.record_emblem_frame_activation(&frame);
                    self.queue_next_emblem_trigger(b);
                }
                if let Some(b) = frame.listener_batch_id {
                    self.queue_next_card_listener(b);
                }
                if let Some(b) = frame.emblem_expiration_batch_id {
                    self.complete_emblem_expiration(b, frame.expiring_emblem_owner, frame.expiring_emblem_entity_id);
                }
                continue;
            }
            let op: OpRef = top.operations[top.next_index as usize].clone();
            if let Some(tk) = &op.target_key {
                if op.target != TargetKind::PreviousTarget
                    && produces_output_binding(&op)
                    && !self.fr(fid).target_bindings.iter().any(|(k, _)| k == tk)
                {
                    self.bind_targets(fid, tk, &[], &op, None);
                }
            }
            if !self.bound_expression_inputs_available(&op, fid) {
                self.frm(fid).next_index += 1;
                continue;
            }
            let condition_state = if !is_meta(op.kind) {
                let f = self.fr(fid);
                let cs = evaluate_conditions_without_target(&op.conditions, &self.bctx(f, None));
                if cs == Partial::False {
                    self.frm(fid).next_index += 1;
                    continue;
                }
                cs
            } else {
                Partial::True
            };

            if op.kind == EffectKind::TargetExists {
                self.checked_execute(&op, fid, None);
                self.frm(fid).next_index += 1;
                self.resolve_event_queue();
                self.stabilize();
                continue;
            }
            if matches!(
                op.kind,
                EffectKind::DistributeDamage
                    | EffectKind::RandomChoice
                    | EffectKind::RandomDistribute
                    | EffectKind::SummonDestroyedAmulets
                    | EffectKind::BanishDeckFiltered
                    | EffectKind::RedrawHand
            ) {
                self.checked_execute(&op, fid, None);
                self.frm(fid).next_index += 1;
                self.resolve_event_queue();
                self.stabilize();
                continue;
            }
            if op.target == TargetKind::PreviousTarget {
                let tk = match &op.target_key {
                    Some(k) => k.clone(),
                    None => illegal!("PREVIOUS_TARGET requires a bound target_key"),
                };
                let ids: Vec<i64> = self.fr(fid).binding_ids(&tk).cloned().unwrap_or_default();
                if ids.is_empty() {
                    self.frm(fid).next_index += 1;
                    continue;
                }
                self.frm(fid).defer_stabilize = true;
                for bid in ids {
                    if !self.previous_target_still_legal(fid, &tk, bid, &op) {
                        continue;
                    }
                    self.checked_execute(&op, fid, Some(bid));
                }
                self.frm(fid).defer_stabilize = false;
                self.frm(fid).next_index += 1;
                self.resolve_event_queue();
                self.stabilize();
                continue;
            }
            let controller = self.fr(fid).controller;
            let mut target_id: Option<i64> = None;
            {
                let f = self.fr(fid);
                if is_graveyard_target(op.target)
                    && is_choice_target(op.target)
                    && f.pending_target_id.is_none()
                    && f.pending_target_ids.is_empty()
                {
                    let c = graveyard_candidates(&op, controller, &self.state.players);
                    let options = build_graveyard_choice_options(&c);
                    if options.is_empty() {
                        self.frm(fid).next_index += 1;
                        continue;
                    }
                    let prompt = format!("为 {} 从墓地选择目标", f.source_name);
                    let started = self.request_target_choice(&op, fid, options, ChoiceKind::Graveyard, &prompt);
                    if !started {
                        self.frm(fid).next_index += 1;
                        continue;
                    }
                    if self.state.pending_choice.is_some() {
                        return;
                    }
                }
            }
            if is_graveyard_target(op.target) && is_all_target(op.target) && !self.fr(fid).defer_stabilize {
                let ids: Vec<i64> =
                    graveyard_candidates(&op, controller, &self.state.players).iter().map(|g| g.entity_id).collect();
                if ids.is_empty() {
                    self.frm(fid).next_index += 1;
                    continue;
                }
                self.frm(fid).defer_stabilize = true;
                for gid in ids {
                    // `gc not in graveyard` uses dataclass equality; ids are unique.
                    if !self.p(controller).graveyard.iter().any(|g| g.entity_id == gid) {
                        continue;
                    }
                    self.checked_execute(&op, fid, Some(gid));
                }
                self.resolve_event_queue();
                self.stabilize();
                self.frm(fid).defer_stabilize = false;
                self.frm(fid).next_index += 1;
                continue;
            }
            if is_graveyard_target(op.target) && is_random_target(op.target) && self.fr(fid).pending_target_id.is_none() {
                let ids: Vec<i64> =
                    graveyard_candidates(&op, controller, &self.state.players).iter().map(|g| g.entity_id).collect();
                if ids.is_empty() {
                    self.frm(fid).next_index += 1;
                    continue;
                }
                let i = self.rng.choice_index(ids.len());
                target_id = Some(ids[i]);
            }
            {
                let f = self.fr(fid);
                if is_choice_target(op.target)
                    && !is_graveyard_target(op.target)
                    && f.pending_target_id.is_none()
                    && f.pending_target_ids.is_empty()
                {
                    let options = self.target_choice_options(&op, fid);
                    if options.is_empty() {
                        self.frm(fid).next_index += 1;
                        continue;
                    }
                    let kind = if op.target == TargetKind::OwnHand {
                        ChoiceKind::Hand
                    } else if op.target != TargetKind::OwnGraveyardCard {
                        ChoiceKind::Board
                    } else {
                        ChoiceKind::Generic
                    };
                    let prompt = format!("为 {} 选择目标", self.fr(fid).source_name);
                    let started = self.request_target_choice(&op, fid, options, kind, &prompt);
                    if !started {
                        self.frm(fid).next_index += 1;
                        continue;
                    }
                    if self.state.pending_choice.is_some() {
                        return;
                    }
                }
            }
            if !self.fr(fid).pending_target_ids.is_empty() {
                let ids: Vec<i64> = std::mem::take(&mut self.frm(fid).pending_target_ids);
                let pending_snaps = match self.frm(fid).decision_meta.remove("pending_target_snapshots") {
                    Some(Val::List(v)) => Some(
                        v.into_iter()
                            .map(|x| match x {
                                Val::Bound(b) => *b,
                                _ => internal!("bad pending snapshot"),
                            })
                            .collect::<Vec<_>>(),
                    ),
                    _ => None,
                };
                let output = produces_output_binding(&op);
                if let Some(tk) = &op.target_key {
                    if !output {
                        self.bind_targets(fid, tk, &ids, &op, pending_snaps.clone());
                    }
                }
                self.frm(fid).defer_stabilize = true;
                let mut legal_ids: Vec<i64> = vec![];
                let mut legal_snaps: Vec<BoundTargetSnapshot> = vec![];
                for (si, &tid) in ids.iter().enumerate() {
                    if !self.target_id_still_legal(&op, fid, tid) {
                        continue;
                    }
                    legal_ids.push(tid);
                    if let Some(ps) = &pending_snaps {
                        if !output {
                            legal_snaps.push(ps[si].clone());
                        }
                    }
                    self.checked_execute(&op, fid, Some(tid));
                }
                self.frm(fid).defer_stabilize = false;
                if let Some(tk) = &op.target_key {
                    if !output && legal_ids.len() != ids.len() {
                        let snaps = if pending_snaps.is_some() { Some(legal_snaps) } else { None };
                        self.bind_targets(fid, tk, &legal_ids, &op, snaps);
                    }
                }
                self.frm(fid).next_index += 1;
                self.resolve_event_queue();
                self.stabilize();
                continue;
            }
            if is_all_target(op.target) && !self.fr(fid).defer_stabilize {
                if op.target == TargetKind::AllEnemyUnitsAndLeader {
                    let mut ids: Vec<i64> =
                        self.p(1 - controller).board.iter().filter(|e| e.is_unit()).map(|e| e.entity_id()).collect();
                    ids.push(leader_target_id(1 - controller));
                    self.frm(fid).defer_stabilize = true;
                    for tid in ids {
                        if tid >= 0 && !self.p(1 - controller).board.iter().any(|e| e.entity_id() == tid) {
                            continue;
                        }
                        self.checked_execute(&op, fid, Some(tid));
                    }
                    self.frm(fid).defer_stabilize = false;
                    self.frm(fid).next_index += 1;
                    self.resolve_event_queue();
                    self.stabilize();
                    continue;
                }
                if op.target == TargetKind::AllOwnEmblems {
                    let ids: Vec<i64> = self
                        .p(controller)
                        .emblems
                        .iter()
                        .filter(|e| e.countdown.is_some() && op.emblem_id.as_ref().map_or(true, |id| *id == e.emblem_id))
                        .map(|e| e.entity_id)
                        .collect();
                    if ids.is_empty() {
                        self.frm(fid).next_index += 1;
                        continue;
                    }
                    self.frm(fid).defer_stabilize = true;
                    for eid in ids {
                        if !self.p(controller).emblems.iter().any(|e| e.entity_id == eid) {
                            continue;
                        }
                        self.checked_execute(&op, fid, Some(eid));
                    }
                    self.frm(fid).defer_stabilize = false;
                    self.frm(fid).next_index += 1;
                    self.resolve_event_queue();
                    self.stabilize();
                    continue;
                }
                if op.target == TargetKind::AllLeaders {
                    let ids = leader_target_ids(&op, &self.state.players);
                    self.frm(fid).defer_stabilize = true;
                    for tid in ids {
                        self.checked_execute(&op, fid, Some(tid));
                    }
                    self.frm(fid).defer_stabilize = false;
                    self.frm(fid).next_index += 1;
                    self.resolve_event_queue();
                    self.stabilize();
                    continue;
                }
                if matches!(op.target, TargetKind::AllOwnHand | TargetKind::AllEnemyHand) {
                    let sid = self.fr(fid).source_entity_id;
                    let (owner, idx) = hand_candidates(&op, controller, &self.state.players, sid);
                    let ids: Vec<i64> = idx.iter().map(|&i| self.p(owner).hand[i].entity_id).collect();
                    if ids.is_empty() {
                        self.frm(fid).next_index += 1;
                        continue;
                    }
                    // Whole-hand discard / return can bind the cards (e.g. for
                    // `bound_target_count`).
                    if let Some(tk) = &op.target_key {
                        if matches!(op.kind, EffectKind::Discard | EffectKind::ReturnToDeck) && op.target == TargetKind::AllOwnHand {
                            let snaps: Vec<BoundTargetSnapshot> = ids
                                .iter()
                                .map(|&h| {
                                    let i = self.find_hand_card(controller, h).unwrap();
                                    Self::bound_hand_snapshot(controller, &self.p(controller).hand[i])
                                })
                                .collect();
                            self.bind_targets(fid, tk, &ids, &op, Some(snaps));
                        }
                    }
                    self.frm(fid).defer_stabilize = true;
                    for hid in ids {
                        self.checked_execute(&op, fid, Some(hid));
                    }
                    self.frm(fid).defer_stabilize = false;
                    self.frm(fid).next_index += 1;
                    continue;
                }
                let sid = self.fr(fid).source_entity_id;
                let mut cands = target_candidates(&op, controller, &self.state.players, sid);
                if condition_state == Partial::DependsOnTarget {
                    let fc = self.fr(fid).fusion_materials.len() as i64;
                    cands.retain(|&e| self.target_conditions_met(&op.conditions, e, controller, sid, fc));
                }
                if cands.is_empty() {
                    self.frm(fid).next_index += 1;
                    continue;
                }
                self.frm(fid).defer_stabilize = true;
                for eid in cands {
                    if !self.state.players.iter().any(|p| p.board.iter().any(|e| e.entity_id() == eid)) {
                        continue;
                    }
                    self.checked_execute(&op, fid, Some(eid));
                }
                self.resolve_event_queue();
                self.stabilize();
                self.frm(fid).defer_stabilize = false;
                self.frm(fid).next_index += 1;
                continue;
            }
            let mut pending_snaps: Option<Vec<BoundTargetSnapshot>> = None;
            if is_random_target(op.target) && self.fr(fid).pending_target_id.is_none() {
                let sid = self.fr(fid).source_entity_id;
                if matches!(op.target, TargetKind::RandomOwnHand | TargetKind::RandomEnemyHand) {
                    let (owner, idx) = hand_candidates(&op, controller, &self.state.players, sid);
                    if idx.is_empty() {
                        self.frm(fid).next_index += 1;
                        continue;
                    }
                    let pick = idx[self.rng.choice_index(idx.len())];
                    let tid = self.p(owner).hand[pick].entity_id;
                    self.checked_execute(&op, fid, Some(tid));
                    self.frm(fid).next_index += 1;
                    self.resolve_event_queue();
                    self.stabilize();
                    continue;
                }
                let mut cands = target_candidates(&op, controller, &self.state.players, sid);
                if condition_state == Partial::DependsOnTarget {
                    let fc = self.fr(fid).fusion_materials.len() as i64;
                    cands.retain(|&e| self.target_conditions_met(&op.conditions, e, controller, sid, fc));
                }
                if op.exclude_attack_target {
                    if let Some(at) = self.fr(fid).attack_target_entity_id {
                        cands.retain(|&e| e != at);
                    }
                }
                if let Some(xk) = &op.exclude_target_key {
                    let excluded: Vec<i64> = self.fr(fid).binding_ids(xk).cloned().unwrap_or_default();
                    cands.retain(|e| !excluded.contains(e));
                }
                let mut ids = cands;
                if op.target == TargetKind::RandomEnemyUnitOrLeader {
                    ids.push(leader_target_id(1 - controller));
                } else if op.target == TargetKind::RandomAnyUnitOrLeader {
                    ids.push(leader_target_id(controller));
                    ids.push(leader_target_id(1 - controller));
                }
                let mut tc = self.resolved_target_count(&op, fid);
                if tc <= 0 || ids.is_empty() {
                    self.frm(fid).next_index += 1;
                    continue;
                }
                if !op.allow_duplicate_targets {
                    tc = tc.min(ids.len() as i64);
                }
                let selected: Vec<i64>;
                if tc == 1 {
                    target_id = Some(ids[self.rng.choice_index(ids.len())]);
                    selected = vec![];
                } else if op.allow_duplicate_targets {
                    selected = (0..tc).map(|_| ids[self.rng.choice_index(ids.len())]).collect();
                } else {
                    selected = self.rng.sample(&ids, tc as usize);
                }
                if tc > 1 {
                    if let Some(tk) = &op.target_key {
                        self.bind_targets(fid, tk, &selected, &op, None);
                    }
                    self.frm(fid).defer_stabilize = true;
                    for tid in selected {
                        if !is_leader_target_id(Some(tid))
                            && !self.state.players.iter().any(|p| p.board.iter().any(|e| e.entity_id() == tid))
                        {
                            continue;
                        }
                        self.checked_execute(&op, fid, Some(tid));
                    }
                    self.frm(fid).defer_stabilize = false;
                    self.frm(fid).next_index += 1;
                    self.resolve_event_queue();
                    self.stabilize();
                    continue;
                }
            } else {
                let f = self.frm(fid);
                target_id = f.pending_target_id.take();
                pending_snaps = match f.decision_meta.remove("pending_target_snapshots") {
                    Some(Val::List(v)) => Some(
                        v.into_iter()
                            .map(|x| match x {
                                Val::Bound(b) => *b,
                                _ => internal!("bad pending snapshot"),
                            })
                            .collect(),
                    ),
                    _ => None,
                };
            }
            if let Some(tk) = &op.target_key {
                if !produces_output_binding(&op) {
                    let tid = match target_id {
                        Some(t) => t,
                        None => illegal!("target_key requires a resolved board or hand entity"),
                    };
                    if pending_snaps.is_none() && self.try_find_board_entity(tid).is_none() {
                        illegal!("target_key requires a resolved board or hand entity");
                    }
                    self.bind_targets(fid, tk, &[tid], &op, pending_snaps);
                }
            }
            self.checked_execute(&op, fid, target_id);
            self.frm(fid).next_index += 1;
            self.stabilize();
            self.resolve_event_queue();
            self.stabilize();
        }
    }

    pub fn try_spellboost_hand(&mut self) {
        if self.state.pending_choice.is_some() || self.terminated() {
            return;
        }
        let amount = match self.spellboost_pending.take() {
            None => return,
            Some(a) => a,
        };
        let pi = self.pending_spellboost_player;
        let scid = self.pending_spellboost_source_card_id;
        let seid = self.pending_spellboost_source_entity_id;
        let n = self.p(pi).hand.len();
        for i in 0..n {
            let c = &mut self.pm(pi).hand[i];
            c.apply_spellboost(amount);
            let (eid, cid, cnt) = (c.entity_id, c.card_id(), c.spellboost_count);
            let mut ev = GameEvent::new(EventType::Spellboosted, pi);
            ev.source_id = Some(eid);
            ev.amount = amount;
            ev.metadata = crate::dict! {
                "card_id" => cid,
                "spellboost_count" => cnt,
                "source_card_id" => scid,
                "source_entity_id" => seid,
            };
            self.emit(ev);
        }
    }

    pub fn is_card_playable(&self, pi: i64, hand_index: usize) -> bool {
        let card = &self.p(pi).hand[hand_index];
        let player = self.p(pi);
        if card.current_cost() > player.mana {
            return false;
        }
        let def = card.definition;
        if def.is_follower {
            return player.board.len() < self.cfg.max_board;
        }
        if !def.is_spell && !def.is_amulet {
            return false;
        }
        if def.is_amulet && player.board.len() >= self.cfg.max_board {
            return false;
        }
        let ops = rb().operations_for(def.card_id, Trigger::Play);
        let has_ub = !rb().union_bursts_for(def.card_id).is_empty();
        if def.is_amulet
            && (!ops.is_empty()
                || has_ub
                || rb().countdown_for(def.card_id).is_some()
                || rb().activation_for(def.card_id).is_some()
                || [Trigger::TurnStart, Trigger::TurnEnd, Trigger::LastWords]
                    .iter()
                    .any(|t| !rb().operations_for(def.card_id, *t).is_empty())
                || def.has_listeners)
        {
        } else if ops.is_empty() && !has_ub {
            return false;
        }
        if ops.is_empty() {
            return true;
        }
        let sid = Some(card.entity_id);
        if ops.iter().any(|op| op.requires_target && !self.has_candidates(op, sid)) {
            return false;
        }
        // Only spells are blocked when every op consumes a target with no legal
        // candidate; amulets enter the board like followers (verified live on
        // 10763210 海蚀三叉戟).
        if def.is_spell {
            let all_req = ops.iter().all(|op| Self::operation_consumes_target(op));
            if all_req && ops.iter().all(|op| !self.has_candidates(op, sid)) {
                return false;
            }
        }
        true
    }

    pub fn has_candidates(&self, op: &Op, source_entity_id: Option<i64>) -> bool {
        self.has_candidates_for(op, self.current_player(), source_entity_id, 0)
    }

    fn not_enemy_ambush(&self, ids: Vec<i64>, controller: i64) -> Vec<i64> {
        ids.into_iter()
            .filter(|&e| {
                let ent = self.find_board_entity(Some(e));
                !(ent.as_unit().map_or(false, |u| u.ambush_active) && self.entity_owner(e) != controller)
            })
            .collect()
    }

    pub fn has_candidates_for(&self, op: &Op, controller: i64, sid: Option<i64>, fusion_count: i64) -> bool {
        if is_choice_target(op.target) && self.requested_target_count_for(op, controller, sid) <= 0 {
            return false;
        }
        let cs = {
            let mut c = self.ectx(controller);
            c.source_entity_id = sid;
            c.source_fusion_count = fusion_count;
            evaluate_conditions_without_target(&op.conditions, &c)
        };
        if cs == Partial::False {
            return true;
        }
        match op.target {
            TargetKind::OwnHand | TargetKind::RandomOwnHand | TargetKind::RandomEnemyHand => {
                let (_, idx) = hand_candidates(op, controller, &self.state.players, sid);
                return self.candidate_count_is_sufficient(op, controller, idx.len() as i64, sid);
            }
            TargetKind::AllOwnHand | TargetKind::AllEnemyHand => {
                return !op.requires_target || !hand_candidates(op, controller, &self.state.players, sid).1.is_empty();
            }
            TargetKind::AllLeaders => return !leader_target_ids(op, &self.state.players).is_empty(),
            TargetKind::AllEnemyUnitsAndLeader => return true,
            TargetKind::RandomEnemyUnitOrLeader | TargetKind::RandomAnyUnitOrLeader => return true,
            _ => {}
        }
        if is_graveyard_target(op.target) {
            let n = graveyard_candidates(op, controller, &self.state.players).len() as i64;
            return self.candidate_count_is_sufficient(op, controller, n, sid);
        }
        let mut cands = target_candidates(op, controller, &self.state.players, sid);
        if is_choice_target(op.target) {
            cands = self.not_enemy_ambush(cands, controller);
        }
        if cs == Partial::DependsOnTarget {
            cands.retain(|&e| self.target_conditions_met(&op.conditions, e, controller, sid, fusion_count));
        }
        let leaders = if cs != Partial::DependsOnTarget {
            leader_choice_options(op.target, controller, Some(&self.state.players)).len()
        } else {
            0
        };
        self.candidate_count_is_sufficient(op, controller, (cands.len() + leaders) as i64, sid)
    }

    fn candidate_count_is_sufficient(&self, op: &Op, controller: i64, n: i64, sid: Option<i64>) -> bool {
        if n <= 0 {
            return false;
        }
        if !op.requires_full_target_count {
            return true;
        }
        n >= self.requested_target_count_for(op, controller, sid)
    }

    pub fn requested_target_count_for(&self, op: &Op, controller: i64, sid: Option<i64>) -> i64 {
        match &op.target_count_expr {
            None => op.target_count,
            Some(e) => {
                let mut c = self.ectx(controller);
                c.source_entity_id = sid;
                evaluate_expression(Some(e), Some(&c)).max(0)
            }
        }
    }

    pub fn operation_consumes_target(op: &Op) -> bool {
        if is_meta(op.kind) {
            return false;
        }
        is_choice_target(op.target)
    }

    pub fn target_exists_for(&self, op: &Op, controller: i64, sid: Option<i64>, fusion_count: i64) -> bool {
        let cs = {
            let mut c = self.ectx(controller);
            c.source_entity_id = sid;
            c.source_fusion_count = fusion_count;
            evaluate_conditions_without_target(&op.conditions, &c)
        };
        if cs == Partial::False {
            return false;
        }
        match op.target {
            TargetKind::OwnHand
            | TargetKind::RandomOwnHand
            | TargetKind::RandomEnemyHand
            | TargetKind::AllOwnHand
            | TargetKind::AllEnemyHand => {
                return !hand_candidates(op, controller, &self.state.players, sid).1.is_empty();
            }
            TargetKind::AllLeaders => return !leader_target_ids(op, &self.state.players).is_empty(),
            TargetKind::AllEnemyUnitsAndLeader => return true,
            _ => {}
        }
        if is_graveyard_target(op.target) {
            return !graveyard_candidates(op, controller, &self.state.players).is_empty();
        }
        let mut cands = target_candidates(op, controller, &self.state.players, sid);
        if is_choice_target(op.target) {
            cands = self.not_enemy_ambush(cands, controller);
        }
        if cs == Partial::DependsOnTarget {
            cands.retain(|&e| self.target_conditions_met(&op.conditions, e, controller, sid, fusion_count));
        }
        !cands.is_empty()
            || (cs != Partial::DependsOnTarget
                && !leader_choice_options(op.target, controller, Some(&self.state.players)).is_empty())
    }

    pub fn target_options(&self, op: &Op, controller: i64, sid: Option<i64>) -> Vec<ChoiceOption> {
        if op.target == TargetKind::OwnHand {
            let (owner, idx) = hand_candidates(op, controller, &self.state.players, sid);
            let cards: Vec<&HandCard> = idx.iter().map(|&i| &self.p(owner).hand[i]).collect();
            return hand_choice_options(&cards);
        }
        if is_graveyard_target(op.target) {
            let gc = graveyard_candidates(op, controller, &self.state.players);
            return build_graveyard_choice_options(&gc);
        }
        let cands = target_candidates(op, controller, &self.state.players, sid);
        let cands = self.not_enemy_ambush(cands, controller);
        let mut options = build_choice_options(&self.state.players, &cands);
        options.extend(leader_choice_options(op.target, controller, Some(&self.state.players)));
        options
    }

    pub fn target_choice_options(&self, op: &Op, fid: u64) -> Vec<ChoiceOption> {
        let f = self.fr(fid);
        let controller = f.controller;
        let sid = f.source_entity_id;
        if op.target == TargetKind::OwnHand {
            let (owner, idx) = hand_candidates(op, controller, &self.state.players, sid);
            let cards: Vec<&HandCard> = idx.iter().map(|&i| &self.p(owner).hand[i]).collect();
            return hand_choice_options(&cards);
        }
        if is_graveyard_target(op.target) {
            let gc = graveyard_candidates(op, controller, &self.state.players);
            return build_graveyard_choice_options(&gc);
        }
        let mut options = self.target_options(op, controller, sid);
        if !op.conditions.is_empty() {
            let cands = target_candidates(op, controller, &self.state.players, sid);
            let mut cands = self.not_enemy_ambush(cands, controller);
            let fc = f.fusion_materials.len() as i64;
            cands.retain(|&e| self.target_conditions_met(&op.conditions, e, controller, sid, fc));
            options = build_choice_options(&self.state.players, &cands);
            let cs = evaluate_conditions_without_target(&op.conditions, &self.bctx(f, None));
            if cs != Partial::DependsOnTarget {
                options.extend(leader_choice_options(op.target, controller, Some(&self.state.players)));
            }
        }
        options
    }

    pub fn resolved_target_count(&self, op: &Op, fid: u64) -> i64 {
        let f = self.fr(fid);
        self.requested_target_count_for(op, f.controller, f.source_entity_id)
    }

    fn effective_target_count(&self, op: &Op, fid: u64, n_options: usize) -> i64 {
        let req = self.resolved_target_count(op, fid);
        if req <= 0 || n_options == 0 {
            return 0;
        }
        if op.allow_duplicate_targets {
            return req;
        }
        if op.requires_full_target_count && (n_options as i64) < req {
            return 0;
        }
        req.min(n_options as i64)
    }

    pub fn choice_option_target_id(o: &ChoiceOption) -> Option<i64> {
        match o.leader_player_index {
            Some(l) => Some(leader_target_id(l)),
            None => o.entity_id,
        }
    }

    pub fn target_id_still_legal(&self, op: &Op, fid: u64, tid: i64) -> bool {
        self.target_choice_options(op, fid).iter().any(|o| Self::choice_option_target_id(o) == Some(tid))
    }

    fn set_auto_selected_targets(&mut self, op: &Op, fid: u64, options: Vec<ChoiceOption>, tc: i64) {
        let selected: Vec<ChoiceOption> = if tc == 1 {
            vec![options[self.rng.choice_index(options.len())].clone()]
        } else if op.allow_duplicate_targets {
            (0..tc).map(|_| options[self.rng.choice_index(options.len())].clone()).collect()
        } else {
            self.rng.sample(&options, tc as usize)
        };
        let ids: Vec<Option<i64>> = selected.iter().map(Self::choice_option_target_id).collect();
        if ids.iter().any(|t| t.is_none()) {
            illegal!("Selected target option has no target identity");
        }
        let ids: Vec<i64> = ids.into_iter().map(|t| t.unwrap()).collect();
        if op.target_key.is_some() && !produces_output_binding(op) {
            let controller = self.fr(fid).controller;
            let snaps: Vec<Val> = if op.target == TargetKind::OwnHand {
                ids.iter()
                    .map(|tid| {
                        let c = self.p(controller).hand.iter().find(|c| c.entity_id == *tid).unwrap();
                        Val::Bound(Box::new(Self::bound_hand_snapshot(controller, c)))
                    })
                    .collect()
            } else {
                ids.iter().map(|tid| Val::Bound(Box::new(self.bound_target_snapshot(*tid)))).collect()
            };
            self.frm(fid).decision_meta.set("pending_target_snapshots", Val::List(snaps));
        }
        let f = self.frm(fid);
        if tc == 1 {
            f.pending_target_id = Some(ids[0]);
        } else {
            f.pending_target_ids = ids;
        }
    }

    pub fn request_target_choice(&mut self, op: &Op, fid: u64, options: Vec<ChoiceOption>, kind: ChoiceKind, prompt: &str) -> bool {
        let tc = self.effective_target_count(op, fid, options.len());
        if tc <= 0 {
            return false;
        }
        if self.fr(fid).auto_resolve_choices {
            self.set_auto_selected_targets(op, fid, options, tc);
            return true;
        }
        let f = self.fr(fid);
        let (controller, cont) = (f.controller, format!("{}:{}", f.source_card_id, f.next_index));
        let rid = self.allocate_choice_request_id();
        self.state.pending_choice = Some(ChoiceRequest {
            player_index: controller,
            prompt: Str::owned(prompt),
            options,
            continuation_id: cont.into(),
            choice_kind: kind,
            request_id: rid,
            target_count: tc,
            allow_duplicate_targets: op.allow_duplicate_targets,
            selected_options: vec![],
        });
        self.state.phase = Phase::AwaitingChoice;
        true
    }

    pub fn choice_option_still_legal(&self, fid: u64, req: &ChoiceRequest, o: &ChoiceOption) -> bool {
        let f = self.fr(fid);
        if f.next_index as usize >= f.operations.len() {
            return false;
        }
        let op = f.operations[f.next_index as usize].clone();
        if o.leader_player_index.is_some() {
            return self.target_choice_options(&op, fid).iter().any(|c| c.option_id == o.option_id);
        }
        if o.entity_id.is_none() {
            return true;
        }
        if req.choice_kind == ChoiceKind::Graveyard
            || o.option_id.starts_with("hand:")
            || o.option_id.starts_with("entity:")
        {
            return self.target_choice_options(&op, fid).iter().any(|c| c.option_id == o.option_id);
        }
        true
    }

    pub fn previous_target_still_legal(&self, fid: u64, key: &str, tid: i64, consuming: &Op) -> bool {
        let f = self.fr(fid);
        let bop = f.target_binding_operations.iter().find(|(k, _)| &**k == key).map(|(_, o)| o.clone());
        let snap = f.binding_snapshots(key).and_then(|v| v.iter().find(|s| s.entity_id == tid)).cloned();
        if let Some(b) = &bop {
            if matches!(b.kind, EffectKind::Draw | EffectKind::DrawFiltered | EffectKind::AddCard | EffectKind::CopyRandomEnemyDeckToHand) {
                return match &snap {
                    Some(s) if &*s.zone == "hand" => self.p(s.controller).hand.iter().any(|c| c.entity_id == tid),
                    _ => false,
                };
            }
        }
        if let Some(s) = &snap {
            if &*s.zone == "hand"
                && (consuming.kind != EffectKind::ReturnToDeck || s.controller == f.controller)
                && matches!(
                    consuming.kind,
                    EffectKind::AddKeyword
                        | EffectKind::BuffHandCard
                        | EffectKind::RemoveLastWords
                        | EffectKind::ChangeCost
                        | EffectKind::GrantLastWords
                        | EffectKind::GrantEffectDestroyImmunity
                        | EffectKind::SummonFromHand
                        | EffectKind::ReturnToDeck
                )
            {
                return self.p(s.controller).hand.iter().any(|c| c.entity_id == tid);
            }
        }
        if matches!(
            consuming.kind,
            EffectKind::BanishSameName | EffectKind::DestroySameName | EffectKind::CopyToHand | EffectKind::SummonCopy
        ) {
            return snap.is_some();
        }
        if self.try_find_board_entity(tid).is_none() {
            return false;
        }
        let b = match bop {
            None => return true,
            Some(b) => b,
        };
        if matches!(
            b.kind,
            EffectKind::Summon
                | EffectKind::SummonExactCopy
                | EffectKind::SummonHandCopy
                | EffectKind::SummonFromDeck
                | EffectKind::SummonDestroyedAmulets
                | EffectKind::Reanimate
                | EffectKind::EvolveUnit
                | EffectKind::SuperEvolveUnit
        ) {
            return true;
        }
        let want = format!("entity:{tid}");
        self.target_choice_options(&b, fid).iter().any(|o| *o.option_id == *want)
    }

    pub fn bind_targets(&mut self, fid: u64, key: &Str, ids: &[i64], op: &OpRef, snapshots: Option<Vec<BoundTargetSnapshot>>) {
        let snaps = match snapshots {
            Some(s) => s,
            None => ids.iter().map(|&t| self.bound_target_snapshot(t)).collect(),
        };
        if snaps.iter().map(|s| s.entity_id).collect::<Vec<_>>() != ids {
            illegal!("Bound target snapshots do not match target IDs");
        }
        let f = self.frm(fid);
        set_kv(&mut f.target_bindings, key, ids.to_vec());
        set_kv(&mut f.target_binding_operations, key, op.clone());
        set_kv(&mut f.target_binding_snapshots, key, snaps);
    }

    pub fn bound_target_snapshot(&self, tid: i64) -> BoundTargetSnapshot {
        let e = self.find_board_entity(Some(tid));
        let d = e.definition();
        BoundTargetSnapshot {
            entity_id: tid,
            controller: self.entity_owner(tid),
            zone: "board".into(),
            card_id: d.card_id,
            card_type: e.effective_card_type().into(),
            card_name: d.name.clone(),
            cost: d.cost,
            definition: d,
            attack: e.as_unit().map(|u| u.attack),
        }
    }

    pub fn bound_choice_snapshot(&self, fid: u64, req: &ChoiceRequest, tid: i64) -> BoundTargetSnapshot {
        let controller = self.fr(fid).controller;
        match req.choice_kind {
            ChoiceKind::Hand => match self.p(controller).hand.iter().find(|c| c.entity_id == tid) {
                None => illegal!("Selected hand target is no longer present"),
                Some(c) => Self::bound_hand_snapshot(controller, c),
            },
            ChoiceKind::Graveyard => match self.p(controller).graveyard.iter().find(|c| c.entity_id == tid) {
                None => illegal!("Selected graveyard target is no longer present"),
                Some(g) => Self::bound_graveyard_snapshot(g, None),
            },
            _ => self.bound_target_snapshot(tid),
        }
    }

    pub fn bound_hand_snapshot(controller: i64, c: &HandCard) -> BoundTargetSnapshot {
        BoundTargetSnapshot {
            entity_id: c.entity_id,
            controller,
            zone: "hand".into(),
            card_id: c.card_id(),
            card_type: c.definition.card_type.clone(),
            card_name: c.definition.name.clone(),
            cost: c.current_cost(),
            definition: c.definition,
            attack: c.attack(),
        }
    }

    pub fn bound_graveyard_snapshot(g: &GraveyardCard, cost: Option<i64>) -> BoundTargetSnapshot {
        BoundTargetSnapshot {
            entity_id: g.entity_id,
            controller: g.owner,
            zone: "graveyard".into(),
            card_id: g.definition.card_id,
            card_type: g.definition.card_type.clone(),
            card_name: g.definition.name.clone(),
            cost: cost.unwrap_or(g.definition.cost),
            definition: g.definition,
            attack: g.definition.attack,
        }
    }

    pub fn bound_expression_inputs_available(&self, op: &Op, fid: u64) -> bool {
        let b = &self.fr(fid).target_binding_snapshots;
        expression_bindings_available(op.amount_expr.as_ref(), b)
            && expression_bindings_available(op.secondary_expr.as_ref(), b)
    }

    pub fn source_entity_in_play(&self, fid: u64) -> bool {
        let f = self.fr(fid);
        if let Some(zone) = &f.listener_activation_zone {
            return self
                .listener_source_definition(
                    f.listener_activation_owner.unwrap(),
                    zone,
                    f.listener_activation_entity_id.unwrap(),
                    f.listener_activation_card_id.unwrap(),
                )
                .is_some();
        }
        let sid = match f.source_entity_id {
            None => return false,
            Some(s) => s,
        };
        if self.state.players.iter().any(|p| p.board.iter().any(|e| e.entity_id() == sid)) {
            return true;
        }
        self.state.players.iter().any(|p| {
            p.emblems.iter().any(|e| e.entity_id == sid && e.source_card_id() == f.source_card_id)
                || p.faiths.iter().any(|e| e.entity_id == sid && e.source_card_id() == f.source_card_id)
        })
    }

    fn op_requires_source_state(op: &Op) -> bool {
        expression_depends_on_source(op.amount_expr.as_ref())
            || expression_depends_on_source(op.secondary_expr.as_ref())
            || expression_depends_on_source(op.deck_filter_cost_expr.as_ref())
            || expression_depends_on_source(op.target_count_expr.as_ref())
            || op.conditions.iter().any(condition_depends_on_source)
    }

    pub fn checked_execute(&mut self, op: &OpRef, fid: u64, target_id: Option<i64>) {
        let mut target_id = target_id;
        let in_play = self.source_entity_in_play(fid);
        if op.target == TargetKind::SelfTarget && source_required_self_target(op.kind) && !in_play {
            return;
        }
        if Self::op_requires_source_state(op) && !in_play && self.fr(fid).source_snapshot.is_none() {
            return;
        }
        let f = self.fr(fid);
        match op.target {
            TargetKind::EmblemSelf => {
                target_id = f.emblem_activation_entity_id;
                if target_id.is_none() {
                    return;
                }
            }
            TargetKind::SelfTarget => target_id = f.source_entity_id,
            TargetKind::EventSource => {
                target_id = f.event_source_entity_id;
                let tid = match target_id {
                    None => return,
                    Some(t) => t,
                };
                if event_source_board_effect(op.kind) {
                    if op.kind == EffectKind::Transform {
                        if self.find_hand_card(f.controller, tid).is_none() && self.try_find_board_entity(tid).is_none() {
                            return;
                        }
                    } else if self.try_find_board_entity(tid).is_none() {
                        return;
                    }
                }
            }
            TargetKind::AttackTarget => {
                target_id = f.attack_target_entity_id;
                match target_id {
                    None => return,
                    Some(t) => {
                        if self.try_find_board_entity(t).is_none() {
                            return;
                        }
                    }
                }
            }
            _ => {}
        }
        if let (Some(bf), Some(t)) = (&op.board_filter, target_id) {
            match self.try_find_board_entity(t) {
                None => return,
                Some(e) => {
                    if !board_filter_matches_entity(bf, e) {
                        return;
                    }
                }
            }
        }
        let (amount, secondary, resolved_df) = {
            let f = self.fr(fid);
            let ctx = self.bctx(f, target_id);
            if !is_meta(op.kind) {
                for c in &op.conditions {
                    if !evaluate_condition(c, Some(&ctx)) {
                        return;
                    }
                }
            }
            let mut amount = match &op.amount_expr {
                Some(e) => evaluate_expression(Some(e), Some(&ctx)),
                None => op.amount,
            };
            let secondary = match &op.secondary_expr {
                Some(e) => evaluate_expression(Some(e), Some(&ctx)),
                None => op.secondary_amount,
            };
            let mut df = op.deck_filter.clone();
            if let Some(e) = &op.deck_filter_cost_expr {
                let rc = evaluate_expression(Some(e), Some(&ctx)).max(0);
                let mut d = op.deck_filter.clone().unwrap_or_default();
                d.cost_min = Some(rc);
                d.cost_max = Some(rc);
                df = Some(d);
            }
            if matches!(op.kind, EffectKind::HealLeader | EffectKind::HealUnit | EffectKind::HealUnitAndLeader) {
                amount = amount.max(0);
            }
            (amount, secondary, df)
        };
        if op.amount_expr.is_some()
            || op.secondary_expr.is_some()
            || op.deck_filter_cost_expr.is_some()
            || amount != op.amount
            || secondary != op.secondary_amount
        {
            let mut r = (**op).clone();
            r.amount = amount;
            r.secondary_amount = secondary;
            r.amount_expr = None;
            r.secondary_expr = None;
            r.deck_filter = resolved_df;
            r.deck_filter_cost_expr = None;
            let r = OpRef::new(r);
            self.execute_effect(&r, fid, target_id);
        } else {
            self.execute_effect(op, fid, target_id);
        }
    }
}

pub fn set_kv<V>(v: &mut Vec<(Str, V)>, key: &Str, val: V) {
    if let Some(slot) = v.iter_mut().find(|(k, _)| k == key) {
        slot.1 = val;
    } else {
        v.push((key.clone(), val));
    }
}
