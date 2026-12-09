//! `_resolve_event_queue` and its suspension/resume.

use super::triggers::{val_unit, AbilityEvent};
use super::*;
use crate::dict;
use crate::val::{Dict, Val};

impl Engine {
    pub fn resolve_event_queue(&mut self) {
        if self.card_listener_batch_active() {
            return;
        }
        loop {
            while let Some(ev) = {
                if self.state.event_queue.front().is_some_and(|ev| ev.etype == EventType::AmuletDestroyed)
                    && self.state.effect_stack.iter().any(|frame| frame.amulet_activation)
                {
                    return;
                }
                if self.state.event_queue.is_empty() {
                    None
                } else {
                    self.step();
                    self.state.event_queue.pop_front()
                }
            } {
                if self.terminated() {
                    continue;
                }
                if ev.etype == EventType::FollowerDestroyed {
                    self.resolve_super_evolution_attack_bonus(&ev);
                    if self.terminated() {
                        continue;
                    }
                }
                if self.event_is_enhanced_card_play(&ev) {
                    self.advance_faiths_for_event(ev.player_index, FaithTrigger::CardEnhanced, &ev);
                }
                if ev.etype == EventType::FollowerSummoned {
                    self.advance_faiths_for_event(ev.player_index, FaithTrigger::FollowerSummoned, &ev);
                }
                let counts_as_evolution = Self::event_counts_as_evolution(&ev);
                if counts_as_evolution {
                    self.advance_faiths_for_event(ev.player_index, FaithTrigger::FollowerEvolved, &ev);
                }
                if ev.etype == EventType::AmuletDestroyed {
                    self.advance_faiths_for_event(ev.player_index, FaithTrigger::AmuletDestroyed, &ev);
                }
                if ev.etype == EventType::ModeSelected {
                    self.advance_faiths_for_event(ev.player_index, FaithTrigger::ModeSelected, &ev);
                }
                let mut ability_event = AbilityEvent::for_event(ev.etype);
                let trigger_keywords = ev.metadata.get("trigger_abilities") != Some(&Val::Bool(false));
                if !trigger_keywords && !matches!(ev.etype, EventType::FollowerEvolved | EventType::FollowerSuperEvolved) {
                    ability_event = None;
                }
                if ev.etype == EventType::FollowerSummoned && ev.metadata.get("via").and_then(|v| v.as_str()) != Some("play") {
                    ability_event = None;
                }
                let mut source = ev.metadata.getv("source").clone();
                if source.is_none() {
                    source = ev.metadata.getv("definition").clone();
                }
                let target = ev.metadata.getv("target").clone();
                if self.state.pending_choice.is_some() {
                    self.save_event_continuation(ev, source, target, ability_event, "faith_done");
                    return;
                }
                if let Some(ae) = ability_event {
                    if !source.is_none() {
                        if let Some(su) = val_unit(self, &source) {
                            let tu = val_unit(self, &target);
                            self.dispatch_ability(ae, &su, tu.as_ref(), ev.player_index, trigger_keywords, counts_as_evolution);
                        }
                        if self.state.pending_choice.is_some() {
                            self.save_event_continuation(ev, source, target, ability_event, "source_done");
                            return;
                        }
                        if ev.etype == EventType::CombatStarted {
                            if let Some(tu) = val_unit(self, &target) {
                                let su = val_unit(self, &source);
                                self.dispatch_ability(ae, &tu, su.as_ref(), 1 - ev.player_index, true, false);
                                if self.state.pending_choice.is_some() {
                                    self.save_event_continuation(ev, source, target, ability_event, "target_done");
                                    return;
                                }
                            }
                        }
                    }
                }
                self.dispatch_card_listeners(&ev);
                if self.state.pending_choice.is_some() {
                    self.save_event_continuation(ev, source, target, ability_event, "listeners_done");
                    return;
                }
                if let Some(et) = Self::emblem_trigger_for_event(&ev) {
                    let es = ev.emblem_sources.clone();
                    self.dispatch_emblem_triggers(et, Some(ev.player_index), ev.source_id, Some(&ev.metadata), es.as_deref(), false);
                    if self.state.pending_choice.is_some() {
                        self.save_event_continuation(ev, source, target, ability_event, "emblems_done");
                        return;
                    }
                }
            }
            if !self.suspended_event_stack.is_empty() && self.state.pending_choice.is_none() && !self.event_trigger_batch_active() {
                if self.resume_event_queue() {
                    continue;
                }
            }
            break;
        }
    }

    fn event_is_enhanced_card_play(&self, ev: &GameEvent) -> bool {
        if ev.etype != EventType::CardPlayed {
            return false;
        }
        match (ev.metadata.get("card_id"), ev.metadata.get("mode_id")) {
            (Some(Val::Int(cid)), Some(Val::Str(mid))) => {
                rb().modes_for(*cid).iter().any(|m| m.mode_id == *mid && m.is_enhance())
            }
            _ => false,
        }
    }

    fn resolve_super_evolution_attack_bonus(&mut self, ev: &GameEvent) {
        let ctx = match &mut self.active_super_evolution_attack {
            None => return,
            Some(c) => c,
        };
        if ctx.bonus_resolved || ev.source_id != Some(ctx.target_id) {
            return;
        }
        ctx.bonus_resolved = true;
        let (controller, attacker_id, acid, tid) = (ctx.controller, ctx.attacker_id, ctx.attacker_card_id, ctx.target_id);
        let tp = 1 - controller;
        let mut e = GameEvent::new(EventType::SuperEvolutionAttackBonus, controller);
        e.source_id = Some(attacker_id);
        e.target_id = Some(leader_target_id(tp));
        e.amount = 1;
        e.metadata = dict! {"attacker_card_id" => acid, "destroyed_follower_id" => tid};
        self.emit(e);
        self.apply_damage(None, None, 1, DamageType::Effect, controller, Some(tp));
        self.check_game_over();
    }

    fn save_event_continuation(&mut self, ev: GameEvent, source: Val, target: Val, ae: Option<AbilityEvent>, phase: &'static str) {
        let remaining: Vec<Val> = self.state.event_queue.drain(..).map(|e| Val::Event(Box::new(e))).collect();
        self.suspended_event_stack.push(dict! {
            "remaining_events" => Val::List(remaining),
            "event" => Val::Event(Box::new(ev)),
            "source" => source,
            "target" => target,
            "ability_event" => match ae { Some(a) => Val::Enum(a.as_str()), None => Val::None },
            "phase" => phase,
        });
    }

    fn resume_event_queue(&mut self) -> bool {
        let mut st: Dict = match self.suspended_event_stack.pop() {
            Some(s) => s,
            None => return false,
        };
        let mut phase: String = st.get("phase").and_then(|v| v.as_str()).unwrap().to_string();
        let ev: GameEvent = match st.get("event") {
            Some(Val::Event(e)) => (**e).clone(),
            _ => unreachable!(),
        };
        let source = st.getv("source").clone();
        let target = st.getv("target").clone();
        let ae = match st.get("ability_event") {
            Some(Val::Enum(s)) => AbilityEvent::from_str(s),
            _ => None,
        };
        if phase == "faith_done" {
            if let Some(a) = ae {
                if !source.is_none() {
                    if let Some(su) = val_unit(self, &source) {
                        let tu = val_unit(self, &target);
                        let tk = ev.metadata.get("trigger_abilities") != Some(&Val::Bool(false));
                        let ce = Self::event_counts_as_evolution(&ev);
                        self.dispatch_ability(a, &su, tu.as_ref(), ev.player_index, tk, ce);
                    }
                    if self.state.pending_choice.is_some() {
                        st.set("phase", "source_done");
                        self.suspended_event_stack.push(st);
                        return false;
                    }
                }
            }
            phase = "source_done".into();
        }
        if phase == "source_done" && ev.etype == EventType::CombatStarted {
            if let Some(tu) = val_unit(self, &target) {
                let su = val_unit(self, &source);
                if let Some(a) = ae {
                    self.dispatch_ability(a, &tu, su.as_ref(), 1 - ev.player_index, true, false);
                }
                if self.state.pending_choice.is_some() {
                    st.set("phase", "target_done");
                    self.suspended_event_stack.push(st);
                    return false;
                }
            }
        }
        if phase == "source_done" || phase == "target_done" {
            self.dispatch_card_listeners(&ev);
            if self.state.pending_choice.is_some() {
                st.set("phase", "listeners_done");
                self.suspended_event_stack.push(st);
                return false;
            }
        }
        if phase == "source_done" || phase == "target_done" || phase == "listeners_done" {
            if let Some(et) = Self::emblem_trigger_for_event(&ev) {
                let es = ev.emblem_sources.clone();
                self.dispatch_emblem_triggers(et, Some(ev.player_index), ev.source_id, Some(&ev.metadata), es.as_deref(), false);
                if self.state.pending_choice.is_some() {
                    st.set("phase", "emblems_done");
                    self.suspended_event_stack.push(st);
                    return false;
                }
            }
        }
        if let Some(Val::List(rem)) = st.remove("remaining_events") {
            for e in rem {
                if let Val::Event(e) = e {
                    self.state.event_queue.push_back(*e);
                }
            }
        }
        true
    }
}
