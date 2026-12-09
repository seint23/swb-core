//! reset / mulligan / command dispatch / legal commands / extra PP / modes.

use super::*;
use crate::val::ObjRef;
use crate::dict;
use crate::eval::*;
use crate::kw::Rt;
use crate::types::Trigger;
use crate::val::Val;
use crate::{illegal, internal};

impl Engine {
    pub fn reset(&mut self, seed: Option<u64>) {
        if let Some(s) = seed {
            self.rng.seed(s);
        }
        let first_player = match self.cfg.starting_player {
            None => self.rng.randrange(2),
            Some(p) => p,
        };
        let mut decks: Vec<Vec<Card>> = self.deck_lists.iter().map(|d| d.to_vec()).collect();
        for d in decks.iter_mut() {
            self.rng.shuffle(d);
        }
        let mut st = GameState::empty();
        st.active_player = first_player;
        st.first_player = first_player;
        for (index, deck) in decks.into_iter().enumerate() {
            let cls = self.player_classes[index];
            let mut p = PlayerState::new(
                deck.into_iter().map(DeckEntry::plain).collect(),
                cls,
                CLASS_NAMES[cls as usize].into(),
            );
            p.health = self.cfg.starting_health;
            p.max_health = self.cfg.starting_health;
            p.evolution_points = self.cfg.starting_evolution_points;
            p.super_evolution_points = self.cfg.starting_super_evolution_points;
            p.extra_pp_available = index as i64 != first_player;
            st.players[index] = p;
        }
        self.state = st;
        self.next_modifier_id = 1;
        self.next_choice_request_id = 1;
        self.suspended_batch = None;
        self.suspended_record = None;
        self.suspended_lw_records.clear();
        self.defer_last_words = false;
        self.deferred_death_batches.clear();
        self.suspended_action = None;
        self.suspended_action_state = None;
        self.suspended_event_stack.clear();
        self.active_super_evolution_attack = None;
        self.spellboost_pending = None;
        self.pending_spellboost_player = 0;
        self.pending_spellboost_source_card_id = 0;
        self.pending_spellboost_source_entity_id = None;
        self.emblem_batches.clear();
        self.next_emblem_batch_id = 1;
        self.listener_batches.clear();
        self.next_listener_batch_id = 1;
        self.emblem_expiration_batches.clear();
        self.next_emblem_expiration_batch_id = 1;
        self.stabilizing = false;
        self.departed.clear();
        self.public_log = Default::default();
        self.recorded_events.clear();
        self.next_event_seq = 0;
        self.turn_end_invocation_turn = None;
        self.initialize_faiths();
        for pi in 0..2i64 {
            for _ in 0..self.cfg.starting_hand {
                let card = self.pm(pi).deck.pop().unwrap();
                self.append_hand_card(pi, card, CardOrigin::Deck, None);
            }
        }
        if self.cfg.enable_mulligan {
            self.state.phase = Phase::Mulligan;
            self.request_mulligan(first_player);
        } else {
            self.state.mulligan_completed = [true, true];
            self.start_turn(first_player);
            self.resolve_event_queue();
        }
        self.state_version += 1;
    }

    pub fn request_mulligan(&mut self, pi: i64) {
        let n = self.p(pi).hand.len();
        let mut options = Vec::with_capacity(1 << n);
        for mask in 0..(1usize << n) {
            let names: Vec<&str> = self
                .p(pi)
                .hand
                .iter()
                .enumerate()
                .filter(|(i, _)| mask & (1 << i) != 0)
                .map(|(_, c)| &*c.definition.name)
                .collect();
            let label = if names.is_empty() { "保留全部".to_string() } else { format!("更换：{}", names.join("、")) };
            options.push(ChoiceOption::simple(format!("mulligan:{mask}"), label));
        }
        self.state.active_player = pi;
        self.state.phase = Phase::Mulligan;
        let rid = self.allocate_choice_request_id();
        self.state.pending_choice = Some(ChoiceRequest {
            player_index: pi,
            prompt: "选择要重新抽取的起手牌".into(),
            options,
            continuation_id: "match_mulligan".into(),
            choice_kind: ChoiceKind::Generic,
            request_id: rid,
            target_count: 1,
            allow_duplicate_targets: false,
            selected_options: vec![],
        });
    }

    pub fn resolve_mulligan_choice(&mut self, player_index: i64, option_id: &str) {
        let mask: i64 = match option_id.split_once(':').and_then(|(_, m)| m.parse().ok()) {
            Some(m) => m,
            None => illegal!("Mulligan option is malformed"),
        };
        let n = self.p(player_index).hand.len();
        if mask < 0 || mask >= (1i64 << n) {
            illegal!("Mulligan mask is out of range");
        }
        let original: Vec<HandCard> = self.p(player_index).hand.clone();
        let mut replacements: Vec<(usize, HandCard)> = vec![];
        let mut returned: Vec<Card> = vec![];
        for (index, card) in original.iter().enumerate() {
            if mask & (1 << index) == 0 {
                continue;
            }
            if self.p(player_index).deck.is_empty() {
                illegal!("Mulligan replacement requires a deck card");
            }
            let src = self.pm(player_index).deck.pop().unwrap();
            self.append_hand_card(player_index, src, CardOrigin::Deck, None);
            let p = self.pm(player_index);
            let rep = p.hand.pop().unwrap();
            p.hand_entity_ids.pop();
            replacements.push((index, rep));
            returned.push(card.definition);
        }
        let p = self.pm(player_index);
        p.hand = original
            .into_iter()
            .enumerate()
            .map(|(i, c)| match replacements.iter().position(|(ri, _)| *ri == i) {
                Some(pos) => replacements[pos].1.clone(),
                None => c,
            })
            .collect();
        p.hand_entity_ids = p.hand.iter().map(|c| c.entity_id).collect();
        p.deck.extend(returned.into_iter().map(DeckEntry::plain));
        let mut deck = std::mem::take(&mut self.pm(player_index).deck);
        self.rng.shuffle(&mut deck);
        self.pm(player_index).deck = deck;
        self.state.mulligan_completed[player_index as usize] = true;
        self.state.pending_choice = None;
        let other = 1 - player_index;
        if !self.state.mulligan_completed[other as usize] {
            self.request_mulligan(other);
            return;
        }
        self.state.active_player = self.state.first_player;
        self.state.phase = Phase::Main;
        let fp = self.state.first_player;
        self.start_turn(fp);
    }

    pub fn initialize_faiths(&mut self) {
        for pi in 0..2i64 {
            // dict {source_card_id: definition} in first-seen order
            let mut cands: Vec<&'static FaithDefinition> = vec![];
            for card in self.deck_lists[pi as usize].iter() {
                if let Some(d) = rb().faith_for(card.card_id) {
                    if let Some(slot) = cands.iter_mut().find(|x| x.source_card_id == d.source_card_id) {
                        *slot = *d;
                    } else {
                        cands.push(*d);
                    }
                }
            }
            cands.sort_by(|a, b| (&*a.faith_id, a.source_card_id).cmp(&(&*b.faith_id, b.source_card_id)));
            let mut seen: Vec<Str> = vec![];
            for d in cands {
                if seen.contains(&d.faith_id) {
                    continue;
                }
                seen.push(d.faith_id.clone());
                if !self.leader_area_has_capacity(pi) {
                    continue;
                }
                let seq = self.p(pi).next_faith_sequence;
                self.pm(pi).next_faith_sequence += 1;
                let eid = self.state.allocate_entity_id();
                let inst = FaithInstance {
                    definition: d,
                    entity_id: eid,
                    controller: pi,
                    created_sequence: seq,
                    value: d.initial_value,
                    granted_abilities: vec![],
                    next_granted_ability_sequence: 1,
                    mode_selection_bonus: 0,
                };
                let value = inst.value;
                self.pm(pi).faiths.push(inst);
                let mut ev = GameEvent::new(EventType::FaithPlaced, pi);
                ev.source_id = Some(eid);
                ev.amount = value;
                ev.metadata = dict! {
                    "faith_id" => Val::Str(d.faith_id.clone()),
                    "source_card_id" => d.source_card_id,
                    "initial_value" => value,
                };
                self.emit(ev);
            }
        }
    }

    pub fn leader_area_has_capacity(&self, pi: i64) -> bool {
        let p = self.p(pi);
        p.faiths.len() + p.emblems.len() < self.cfg.leader_area_limit
    }

    // ------------------------------------------------------------ apply

    /// `GameEngine.apply` (errors are panics with `EngineError` payloads).
    pub fn apply(&mut self, command: &Command) {
        self.ensure_entity_ids();
        if self.terminated() {
            illegal!("The match has ended");
        }
        let is_choose = matches!(command, Command::Choose { .. });
        if self.state.pending_choice.is_some() && !is_choose {
            illegal!("A pending choice must be resolved first");
        }
        if is_choose {
            if let Some(req) = &self.state.pending_choice {
                if command.player_index() != req.player_index {
                    illegal!("Choice command belongs to the wrong player");
                }
            }
        } else if command.player_index() != self.current_player() {
            illegal!("Command belongs to the non-active player");
        }
        match command {
            Command::EndTurn { .. } => self.end_turn(),
            Command::PlayCard { hand_index, mode_id, .. } => self.play_card(*hand_index, mode_id),
            Command::Attack { attacker_id, target_id, .. } => self.attack(*attacker_id, *target_id),
            Command::Evolve { unit_id, .. } => self.evolve_cmd(*unit_id, false),
            Command::SuperEvolve { unit_id, .. } => self.evolve_cmd(*unit_id, true),
            Command::BeginFusion { fusion_entity_id, .. } => self.begin_fusion(*fusion_entity_id),
            Command::ActivateAmulet { amulet_id, .. } => self.activate_amulet(*amulet_id),
            Command::UseExtraPP { player_index } => self.use_extra_pp(*player_index),
            Command::Choose { player_index, option_id } => self.choose(*player_index, option_id),
        }
        self.resolve_event_queue();
        self.stabilize();
        self.resume_suspended_action();
        if self.suspended_action != Some("attack") {
            self.active_super_evolution_attack = None;
        }
        self.prune_departed();
        self.state_version += 1;
    }

    pub fn resume_suspended_action(&mut self) {
        while self.suspended_action.is_some() && self.state.pending_choice.is_none() {
            let action = self.suspended_action.unwrap();
            let st = self.suspended_action_state.clone();
            match action {
                "attack" => self.resume_attack(st.unwrap()),
                "evolve" | "super_evolve" => {
                    self.suspended_action = None;
                    self.suspended_action_state = None;
                }
                "turn_end" => self.resume_end_turn(st.unwrap()),
                "turn_start" => self.resume_start_turn(st.unwrap()),
                "play_follower" => {
                    self.suspended_action = None;
                    self.suspended_action_state = None;
                    self.finish_follower_play_from_state(st.unwrap());
                }
                _ => {
                    self.suspended_action = None;
                    self.suspended_action_state = None;
                }
            }
            self.resolve_event_queue();
            self.stabilize();
        }
    }

    // ------------------------------------------------------------ legal commands

    pub fn legal_commands(&mut self) -> Vec<Command> {
        self.ensure_entity_ids();
        if self.terminated() {
            return vec![];
        }
        if let Some(req) = &self.state.pending_choice {
            return req
                .options
                .iter()
                .map(|o| Command::Choose { player_index: req.player_index, option_id: o.option_id.clone() })
                .collect();
        }
        let cp = self.current_player();
        let mut cmds = vec![Command::EndTurn { player_index: cp }];
        if self.can_use_extra_pp(cp) {
            cmds.push(Command::UseExtraPP { player_index: cp });
        }
        let hand_len = self.p(cp).hand.len().min(self.cfg.max_hand);
        for index in 0..hand_len {
            let card_id = self.p(cp).hand[index].card_id();
            let eid = self.p(cp).hand[index].entity_id;
            if self.can_begin_fusion(cp, index) {
                cmds.push(Command::BeginFusion { player_index: cp, fusion_entity_id: eid });
            }
            if self.is_mode_playable(cp, index, None) {
                cmds.push(Command::PlayCard { player_index: cp, hand_index: index as i64, mode_id: "normal".into() });
            }
            for mode in rb().modes_for(card_id) {
                if self.is_mode_playable(cp, index, Some(mode)) {
                    cmds.push(Command::PlayCard { player_index: cp, hand_index: index as i64, mode_id: mode.mode_id.clone() });
                }
            }
        }
        let amulet_ids: Vec<i64> =
            self.p(cp).board.iter().filter(|e| !e.is_unit()).map(|e| e.entity_id()).collect();
        for aid in amulet_ids {
            if self.can_activate_amulet(aid, cp) {
                cmds.push(Command::ActivateAmulet { player_index: cp, amulet_id: aid });
            }
        }
        let player = self.p(cp);
        let can_evolve = player.evolution_points > 0
            && player.turns_started >= self.evolution_unlock_turn(cp)
            && !player.evolved_this_turn;
        let can_super = player.super_evolution_points > 0
            && player.turns_started >= self.super_evolution_unlock_turn(cp)
            && !player.evolved_this_turn
            && !player.super_evolved_this_turn;
        if can_evolve || can_super {
            for e in &player.board {
                if let BoardCard::Unit(u) = e {
                    if !u.evolved {
                        if can_evolve {
                            cmds.push(Command::Evolve { player_index: cp, unit_id: u.entity_id });
                        }
                        if can_super {
                            cmds.push(Command::SuperEvolve { player_index: cp, unit_id: u.entity_id });
                        }
                    }
                }
            }
        }
        let opponent = self.p(1 - cp);
        let guards: Vec<i64> = opponent
            .board
            .iter()
            .filter_map(|e| e.as_unit())
            .filter(|u| u.has_guard() && Self::is_follower_attack_target(u))
            .map(|u| u.entity_id)
            .collect();
        for e in &player.board {
            let u = match e.as_unit() {
                Some(u) => u,
                None => continue,
            };
            if !u.can_attack || u.attacks_remaining <= 0 || reached_name_limit(&player.attackers_this_turn, u.definition) {
                continue;
            }
            let effective_guards: &[i64] = if self.unit_ignores_ward(u) { &[] } else { &guards };
            if effective_guards.is_empty() && u.can_attack_leader() {
                cmds.push(Command::Attack { player_index: cp, attacker_id: u.entity_id, target_id: None });
            }
            if u.can_attack_units() {
                let targets: Vec<i64> = if !effective_guards.is_empty() {
                    effective_guards.to_vec()
                } else {
                    opponent
                        .board
                        .iter()
                        .filter_map(|t| t.as_unit())
                        .filter(|t| Self::is_follower_attack_target(t))
                        .map(|t| t.entity_id)
                        .collect()
                };
                for t in targets {
                    cmds.push(Command::Attack { player_index: cp, attacker_id: u.entity_id, target_id: Some(t) });
                }
            }
        }
        cmds
    }

    // ------------------------------------------------------------ extra PP

    pub fn can_use_extra_pp(&self, pi: i64) -> bool {
        let p = self.p(pi);
        self.state.phase == Phase::Main
            && pi != self.state.first_player
            && p.extra_pp_available
            && p.extra_pp_uses < 2
            && p.extra_pp_active_turn.is_none()
    }

    pub fn use_extra_pp(&mut self, pi: i64) {
        if !self.can_use_extra_pp(pi) {
            illegal!("Extra PP is not available");
        }
        let turn = self.turn();
        let p = self.pm(pi);
        let before = p.mana;
        p.extra_pp_available = false;
        p.extra_pp_active_turn = Some(turn);
        p.extra_pp_pending = true;
        p.mana += 1;
        let (after, maxm, uses) = (p.mana, p.max_mana, p.extra_pp_uses);
        let mut ev = GameEvent::new(EventType::ExtraPpActivated, pi);
        ev.amount = 1;
        ev.metadata = dict! {"before" => before, "after" => after, "max_mana" => maxm, "uses" => uses, "pending" => true};
        self.emit(ev);
    }

    pub fn commit_extra_pp_for_cost(&mut self, pi: i64, cost: i64) {
        let p = self.pm(pi);
        if !p.extra_pp_pending {
            return;
        }
        let base_remaining = p.mana - 1;
        if cost <= base_remaining {
            return;
        }
        p.extra_pp_pending = false;
        p.extra_pp_uses += 1;
        let (mana, maxm, uses) = (p.mana, p.max_mana, p.extra_pp_uses);
        let mut ev = GameEvent::new(EventType::ExtraPpUsed, pi);
        ev.amount = 1;
        ev.metadata = dict! {"cost" => cost, "base_pp_remaining" => base_remaining, "mana_before_payment" => mana, "max_mana" => maxm, "uses" => uses};
        self.emit(ev);
    }

    pub fn refund_pending_extra_pp(&mut self, pi: i64) {
        let p = self.pm(pi);
        if !p.extra_pp_pending {
            return;
        }
        if p.mana < 1 {
            illegal!("Pending Extra PP has no refundable mana remaining");
        }
        let before = p.mana;
        p.mana -= 1;
        p.extra_pp_available = true;
        p.extra_pp_pending = false;
        let (after, maxm, uses) = (p.mana, p.max_mana, p.extra_pp_uses);
        let mut ev = GameEvent::new(EventType::ExtraPpRefunded, pi);
        ev.amount = 1;
        ev.metadata = dict! {"before" => before, "after" => after, "max_mana" => maxm, "uses" => uses};
        self.emit(ev);
    }

    pub fn effective_mana_cap(&self, pi: i64) -> i64 {
        let p = self.p(pi);
        p.max_mana + (p.extra_pp_active_turn == Some(self.turn())) as i64
    }

    pub fn is_follower_attack_target(t: &Unit) -> bool {
        !t.ambush_active && !t.has_intimidate()
    }

    pub fn unit_ignores_ward(&self, u: &Unit) -> bool {
        !u.printed_abilities_removed && rb().ignores_ward(u.definition.card_id)
    }

    // ------------------------------------------------------------ amulet activation

    pub fn can_activate_amulet(&self, amulet_id: i64, pi: i64) -> bool {
        if pi != self.current_player() {
            return false;
        }
        let a = match self.p(pi).board.iter().find(|e| e.entity_id() == amulet_id).and_then(|e| e.as_amulet()) {
            Some(a) => a,
            None => return false,
        };
        let def = match rb().activation_for(a.definition.card_id) {
            Some(d) => d,
            None => return false,
        };
        if a.activated_turn == Some(self.turn()) || reached_name_limit(&self.p(pi).amulets_activated_this_turn, a.definition) {
            return false;
        }
        if self.p(pi).mana < def.cost {
            return false;
        }
        let ops = rb().operations_for(a.definition.card_id, Trigger::Activate);
        if ops.is_empty() {
            return false;
        }
        let fused = a.fused_material_ids.len() as i64;
        if ops.iter().any(|op| op.requires_target && !self.has_candidates_for(op, pi, Some(amulet_id), fused)) {
            return false;
        }
        let all_consume = ops.iter().all(|op| Self::operation_consumes_target(op));
        if all_consume && ops.iter().all(|op| !self.has_candidates_for(op, pi, Some(amulet_id), fused)) {
            return false;
        }
        true
    }

    pub fn activate_amulet(&mut self, amulet_id: i64) {
        let cp = self.current_player();
        let exists = self.p(cp).board.iter().any(|e| !e.is_unit() && e.entity_id() == amulet_id);
        if !exists {
            illegal!("Amulet is not controlled by the active player");
        }
        if !self.can_activate_amulet(amulet_id, cp) {
            illegal!("Amulet activation is not currently available");
        }
        let def_card = self.find_board_entity(Some(amulet_id)).definition();
        let def = match rb().activation_for(def_card.card_id) {
            Some(d) => d,
            None => illegal!("Amulet activation definition is unavailable"),
        };
        let ops = rb().operations_for(def_card.card_id, Trigger::Activate).clone();
        self.commit_extra_pp_for_cost(cp, def.cost);
        self.pm(cp).mana -= def.cost;
        let turn = self.turn();
        let snapshot = {
            let e = self.find_board_entity_mut(amulet_id);
            e.as_amulet_mut().unwrap().activated_turn = Some(turn);
            e.clone()
        };
        self.pm(cp).amulets_activated_this_turn.push(snapshot.definition());
        let mut ev = GameEvent::new(EventType::AmuletActivated, cp);
        ev.source_id = Some(amulet_id);
        ev.metadata = dict! {"source" => Val::Board(ObjRef::of(&snapshot)), "card_id" => def_card.card_id, "cost" => def.cost};
        self.emit(ev);
        let frame = self.queue_effects(def_card, Some(amulet_id), ops, cp, "策动", StartOpts::default());
        self.state.effect_stack[frame].amulet_activation = true;
        self.continue_effects();
    }

    pub fn evolution_unlock_turn(&self, pi: i64) -> i64 {
        if pi == self.state.first_player {
            self.cfg.evolution_unlock_turn
        } else {
            self.cfg.second_player_evolution_unlock_turn
        }
    }
    pub fn super_evolution_unlock_turn(&self, pi: i64) -> i64 {
        if pi == self.state.first_player {
            self.cfg.first_player_super_evolution_unlock_turn
        } else {
            self.cfg.second_player_super_evolution_unlock_turn
        }
    }
    pub fn super_evolution_is_unlocked(&self, pi: i64) -> bool {
        self.p(pi).turns_started >= self.super_evolution_unlock_turn(pi)
    }

    /// `_eval_context(controller)` with the engine-supplied fields filled in.
    pub fn ectx(&self, controller: i64) -> EvalContext<'_> {
        let mut c = EvalContext::new(controller, &self.state.players);
        c.controller_super_evolution_unlocked = self.super_evolution_is_unlocked(controller);
        c.opponent_super_evolution_unlocked = self.super_evolution_is_unlocked(1 - controller);
        c.turn = self.turn();
        c.destroyed_followers = &self.state.destroyed_followers;
        c.follower_entries = &self.state.follower_entries;
        c
    }

    pub fn target_conditions_met(
        &self,
        conditions: &[Condition],
        entity_id: i64,
        controller: i64,
        source_entity_id: Option<i64>,
        source_fusion_count: i64,
    ) -> bool {
        let mut c = self.ectx(controller);
        c.source_entity_id = source_entity_id;
        c.target_entity_id = Some(entity_id);
        c.source_fusion_count = source_fusion_count;
        conditions.iter().all(|x| evaluate_condition(x, Some(&c)))
    }

    pub fn player_has_emblem_passive(&self, pi: i64, passive: EmblemPassive) -> bool {
        self.p(pi).emblems.iter().any(|e| e.definition.passives.contains(&passive))
    }

    pub fn selected_enhance_mode(&self, pi: i64, hand_index: usize) -> Option<&'static PlayModeDefinition> {
        let card = &self.p(pi).hand[hand_index];
        let mana = self.p(pi).mana;
        let mut best: Option<&'static PlayModeDefinition> = None;
        for m in rb().modes_for(card.card_id()) {
            if !m.is_enhance() || m.cost > mana {
                continue;
            }
            if !m.conditions.is_empty() {
                let ctx = self.ectx(self.current_player());
                if evaluate_conditions_without_target(&m.conditions, &ctx) != Partial::True {
                    continue;
                }
            }
            // max(..., key=cost) keeps the first maximal element
            if best.map_or(true, |b| m.cost > b.cost) {
                best = Some(m);
            }
        }
        best
    }

    pub fn is_mode_playable(&self, pi: i64, hand_index: usize, mode: Option<&'static PlayModeDefinition>) -> bool {
        let card = &self.p(pi).hand[hand_index];
        let player = self.p(pi);
        if card.cannot_be_played || reached_name_limit(&player.cards_used_this_turn, card.definition) {
            return false;
        }
        let selected = self.selected_enhance_mode(pi, hand_index);
        match mode {
            None => {
                if selected.is_some() {
                    return false;
                }
            }
            Some(m) => {
                if m.is_enhance() && selected.map_or(true, |s| !std::ptr::eq(s, m)) {
                    return false;
                }
            }
        }
        let cost = match mode {
            Some(m) => m.cost,
            None => card.current_cost(),
        };
        if cost > player.mana {
            return false;
        }
        let mut effective_type: &str = &card.definition.card_type;
        if let Some(m) = mode {
            if m.is_accelerate() || m.is_crystallize() {
                if player.mana >= card.current_cost() {
                    return false;
                }
                effective_type = if m.is_accelerate() { "法术" } else { "护符" };
            } else if let Some(t) = &m.resulting_card_type {
                if !t.is_empty() {
                    effective_type = t;
                }
            }
        }
        if (effective_type == "随从" || effective_type == "护符") && player.board.len() >= self.cfg.max_board {
            return false;
        }
        let m = match mode {
            None => return self.is_card_playable(pi, hand_index),
            Some(m) => m,
        };
        if !m.conditions.is_empty() {
            let ctx = self.ectx(self.current_player());
            if evaluate_conditions_without_target(&m.conditions, &ctx) != Partial::True {
                return false;
            }
        }
        let is_follower = card.definition.is_follower;
        let cp = self.current_player();
        let suppress_enhance =
            is_follower && m.is_enhance() && self.player_has_emblem_passive(cp, EmblemPassive::SuppressFollowerEnhance);
        let suppress_fanfare = is_follower && self.player_has_emblem_passive(cp, EmblemPassive::SuppressFollowerFanfare);
        let mut ops: Vec<OpRef> = if suppress_enhance { vec![] } else { m.operations.to_vec() };
        if m.is_enhance() && !m.replace_base_operations && !suppress_fanfare {
            let trig = if is_follower { Trigger::Fanfare } else { Trigger::Play };
            let mut base = rb().operations_for(card.card_id(), trig).to_vec();
            base.extend(ops);
            ops = base;
        }
        if !ops.is_empty() {
            let sid = Some(card.entity_id);
            if ops.iter().any(|op| op.requires_target && !self.has_candidates(op, sid)) {
                return false;
            }
            if effective_type == "法术" {
                let all_req = ops.iter().all(|op| Self::operation_consumes_target(op));
                if all_req && ops.iter().all(|op| !self.has_candidates(op, sid)) {
                    return false;
                }
            }
        }
        true
    }

    pub fn record_cooperation(
        &mut self,
        pi: i64,
        amount: i64,
        source_card_id: Option<i64>,
        source_entity_id: Option<i64>,
        summon_cause: &'static str,
    ) {
        if amount == 0 {
            return;
        }
        let p = self.pm(pi);
        let before = p.cooperation;
        p.add_cooperation(amount);
        let after = p.cooperation;
        let mut ev = GameEvent::new(EventType::CooperationChanged, pi);
        ev.amount = amount;
        ev.source_id = source_entity_id;
        ev.metadata = dict! {
            "cooperation_before" => before,
            "cooperation_after" => after,
            "source_card_id" => source_card_id,
            "source_entity_id" => source_entity_id,
            "summon_cause" => summon_cause,
        };
        self.emit(ev);
    }

    pub fn record_combo(&mut self, pi: i64, amount: i64, source_card_id: Option<i64>, source_entity_id: Option<i64>, cause: &'static str) {
        if amount == 0 {
            return;
        }
        let p = self.pm(pi);
        let before = p.cards_played_this_turn;
        p.add_combo(amount);
        let after = p.cards_played_this_turn;
        let mut ev = GameEvent::new(EventType::ComboChanged, pi);
        ev.amount = amount;
        ev.source_id = source_entity_id;
        ev.metadata = dict! {
            "combo_before" => before,
            "combo_after" => after,
            "source_card_id" => source_card_id,
            "source_entity_id" => source_entity_id,
            "cause" => cause,
        };
        self.emit(ev);
    }

    /// Returns the new unit's entity id (None when the board is full).
    pub fn summon_follower_to_board(
        &mut self,
        pi: i64,
        def: Card,
        summon_cause: &'static str,
        entity_id: Option<i64>,
        origin: CardOrigin,
        source_origin: Option<CardOrigin>,
        fused_material_ids: &[i64],
    ) -> Option<i64> {
        if self.p(pi).board.len() >= self.cfg.max_board {
            return None;
        }
        let eid = match entity_id {
            Some(e) => e,
            None => self.state.allocate_entity_id(),
        };
        let mut unit = Unit::summon(def, eid, origin, source_origin).with_oid(self.new_oid());
        Self::apply_initial_keyword_overrides(&mut unit);
        Self::apply_initial_passives(&mut unit);
        unit.fused_material_ids.extend_from_slice(fused_material_ids);
        self.pm(pi).board.push(BoardCard::Unit(unit));
        self.record_follower_entry(pi, def, summon_cause);
        self.record_cooperation(pi, 1, Some(def.card_id), Some(eid), summon_cause);
        Some(eid)
    }

    pub fn apply_initial_keyword_overrides(unit: &mut Unit) {
        let excluded = rb().non_intrinsic_keywords(unit.definition.card_id);
        if excluded.is_empty() {
            return;
        }
        for k in excluded {
            match Rt::from_str_opt(&k) {
                Some(rt) => unit.removed_keywords |= rt.bit(),
                None => internal!("non-runtime non_intrinsic_keyword {k}"),
            }
        }
        unit.synchronize_keyword_state();
    }

    pub fn apply_initial_passives(unit: &mut Unit) {
        let apt = rb().attacks_per_turn(unit.definition.card_id);
        if apt > 1 {
            unit.grant_attacks_per_turn(apt, "permanent", None);
        }
        if rb().forces_enemy_ability_target(unit.definition.card_id) {
            unit.add_targeting_restriction(TargetingRestriction::ForcesEnemyAbilityTarget, "permanent", None);
        }
    }

    // ------------------------------------------------------------ fusion

    pub fn fusion_material_candidates(&self, pi: i64, fusion_entity_id: i64) -> Vec<usize> {
        let p = self.p(pi);
        let card = p.hand.iter().find(|c| c.entity_id == fusion_entity_id).unwrap();
        let def = match rb().fusion_for(card.card_id()) {
            None => return vec![],
            Some(d) => d,
        };
        p.hand
            .iter()
            .enumerate()
            .filter(|(_, c)| c.entity_id != fusion_entity_id && deck_filter_matches(&def.material_filter, c.definition))
            .map(|(i, _)| i)
            .collect()
    }

    pub fn fusion_transform_result<'a>(def: &'a FusionDefinition, mats: &[Card]) -> Option<&'a FusionTransformResult> {
        let total = mats.len() as i64;
        let cost: i64 = mats.iter().map(|c| c.cost).sum();
        let mut ids: Vec<i64> = mats.iter().map(|c| c.card_id).collect();
        ids.sort();
        ids.dedup();
        let distinct = ids.len() as i64;
        for r in &def.transform_results {
            if r.min_total_materials.map_or(false, |m| total < m) {
                continue;
            }
            if r.max_total_materials.map_or(false, |m| total > m) {
                continue;
            }
            if r.min_total_material_cost.map_or(false, |m| cost < m) {
                continue;
            }
            if r.max_total_material_cost.map_or(false, |m| cost > m) {
                continue;
            }
            if r.min_distinct_material_cards.map_or(false, |m| distinct < m) {
                continue;
            }
            if let Some(f) = &r.material_filter {
                let matches: Vec<bool> = mats.iter().map(|c| deck_filter_matches(f, c)).collect();
                if &*r.material_match == "all" && !matches.iter().all(|x| *x) {
                    continue;
                }
                if &*r.material_match == "any" && !matches.iter().any(|x| *x) {
                    continue;
                }
            }
            return Some(r);
        }
        None
    }

    /// `_transform_hand_card`; returns the HAND_CARD_TRANSFORMED event.
    pub fn transform_hand_card(&mut self, pi: i64, hand_index: usize, replacement: Card, preserve_fused: bool) -> GameEvent {
        let c = &mut self.state.players[pi as usize].hand[hand_index];
        let old = c.definition;
        let previous_origin = c.source_origin.unwrap_or(c.origin);
        let fused: Vec<i64> = if preserve_fused { c.fused_material_ids.clone() } else { vec![] };
        c.definition = replacement;
        c.cost_modifiers.clear();
        c.stat_modifiers.clear();
        c.printed_keyword_overrides = 0;
        for k in rb().non_intrinsic_keywords(replacement.card_id) {
            if let Some(rt) = Rt::from_str_opt(&k) {
                c.printed_keyword_overrides |= rt.bit();
            }
        }
        c.permanent_keywords = 0;
        c.temporary_keywords.clear();
        c.removed_keywords = 0;
        c.temporary_keyword_removals.clear();
        c.granted_last_words.clear();
        c.effect_destroy_immunity = false;
        c.spellboost_count = 0;
        c.spellboost_cost_reduction = rb().spellboost_cost_reduction(replacement.card_id);
        c.cannot_be_played = rb().cannot_be_played(replacement.card_id);
        c.origin = CardOrigin::Transformed;
        c.source_origin = Some(previous_origin);
        c.fused_material_ids = fused.clone();
        c.fusion_used_turn = None;
        c.evolutions_while_in_hand = 0;
        c.union_burst_gauge_bonus = 0;
        c.public_known = false;
        let mut ev = GameEvent::new(EventType::HandCardTransformed, pi);
        ev.source_id = Some(c.entity_id);
        ev.metadata = dict! {
            "from_card_id" => old.card_id,
            "to_card_id" => replacement.card_id,
            "fused_material_ids" => Val::ints(&fused),
        };
        ev
    }

    pub fn can_begin_fusion(&self, pi: i64, hand_index: usize) -> bool {
        let card = &self.p(pi).hand[hand_index];
        let def = match rb().fusion_for(card.card_id()) {
            None => return false,
            Some(d) => d,
        };
        if card.fusion_used_turn == Some(self.turn()) {
            return false;
        }
        self.fusion_material_candidates(pi, card.entity_id).len() as i64 >= def.min_materials
    }

    fn fusion_material_option(card: &HandCard) -> ChoiceOption {
        ChoiceOption {
            option_id: format!("hand:{}", card.entity_id).into(),
            label: card.definition.name.clone(),
            entity_id: Some(card.entity_id),
            leader_player_index: None,
        }
    }

    pub fn begin_fusion(&mut self, fusion_entity_id: i64) {
        let cp = self.current_player();
        let idx = match self.p(cp).hand.iter().position(|c| c.entity_id == fusion_entity_id) {
            Some(i) => i,
            None => illegal!("Fusion card is not in hand"),
        };
        let card = &self.p(cp).hand[idx];
        let def = match rb().fusion_for(card.card_id()) {
            Some(d) => d,
            None => illegal!("Card has no structured fusion definition"),
        };
        if card.fusion_used_turn == Some(self.turn()) {
            illegal!("This card has already fused this turn");
        }
        let cands = self.fusion_material_candidates(cp, fusion_entity_id);
        if (cands.len() as i64) < def.min_materials {
            illegal!("Not enough legal fusion materials");
        }
        let maximum = (cands.len() as i64).min(def.max_materials.unwrap_or(cands.len() as i64));
        let mut options: Vec<ChoiceOption> =
            cands.iter().map(|&i| Self::fusion_material_option(&self.p(cp).hand[i])).collect();
        options.push(ChoiceOption::simple("fusion:cancel", "取消融合"));
        let name = card.definition.name.clone();
        let rid = self.allocate_choice_request_id();
        self.state.pending_choice = Some(ChoiceRequest {
            player_index: cp,
            prompt: format!("为 {name} 选择融合材料").into(),
            options,
            continuation_id: format!("fusion:{fusion_entity_id}").into(),
            choice_kind: ChoiceKind::Fusion,
            request_id: rid,
            target_count: maximum,
            allow_duplicate_targets: false,
            selected_options: vec![],
        });
        self.state.phase = Phase::AwaitingChoice;
    }

    fn fusion_choice_target(&self, req: &ChoiceRequest) -> usize {
        let tid: i64 = match req.continuation_id.split_once(':').and_then(|(_, x)| x.parse().ok()) {
            Some(t) => t,
            None => illegal!("Fusion continuation is malformed"),
        };
        match self.p(req.player_index).hand.iter().position(|c| c.entity_id == tid) {
            Some(i) => i,
            None => illegal!("Fusion card left hand"),
        }
    }

    pub fn resolve_fusion_choice(&mut self, option_id: &str, req: ChoiceRequest) {
        let pi = req.player_index;
        let fidx = self.fusion_choice_target(&req);
        let fusion_eid = self.p(pi).hand[fidx].entity_id;
        let def = match rb().fusion_for(self.p(pi).hand[fidx].card_id()) {
            Some(d) => d,
            None => illegal!("Fusion definition is no longer available"),
        };
        if self.p(pi).hand[fidx].fusion_used_turn == Some(self.turn()) {
            illegal!("This card has already fused this turn");
        }
        if option_id == "fusion:cancel" {
            self.state.pending_choice = None;
            self.state.phase = Phase::Main;
            return;
        }
        if option_id == "fusion:confirm" {
            let selected: Vec<i64> = req.selected_options.iter().filter_map(|o| o.entity_id).collect();
            if (selected.len() as i64) < def.min_materials {
                illegal!("Fusion requires more selected materials");
            }
            if def.max_materials.map_or(false, |m| selected.len() as i64 > m) {
                illegal!("Fusion selected too many materials");
            }
            let mut mats: Vec<HandCard> = vec![];
            for mid in &selected {
                let m = self.p(pi).hand.iter().find(|c| c.entity_id == *mid).cloned();
                match m {
                    Some(m) if m.entity_id != fusion_eid && deck_filter_matches(&def.material_filter, m.definition) => {
                        mats.push(m)
                    }
                    _ => illegal!("Selected fusion material is no longer legal"),
                }
            }
            let fused_ids = self.p(pi).hand[fidx].fused_material_ids.clone();
            let existing = self.fusion_material_records(pi, &fused_ids);
            let mut prospective: Vec<Card> = existing.iter().map(|r| r.definition).collect();
            prospective.extend(mats.iter().map(|m| m.definition));
            let result = Self::fusion_transform_result(def, &prospective).cloned();
            let replacement = result.as_ref().map(|r| match rb().card(r.card_id) {
                Some(c) => c,
                None => illegal!("Fusion transform card {} not found", r.card_id),
            });
            for m in &mats {
                let p = self.pm(pi);
                let index = p.hand.iter().position(|c| c.entity_id == m.entity_id).unwrap();
                p.hand.remove(index);
                p.hand_entity_ids.remove(index);
                let rec = FusionMaterial {
                    definition: m.definition,
                    entity_id: m.entity_id,
                    owner: pi,
                    consumed_sequence: p.next_fusion_sequence,
                    fused_into_entity_id: fusion_eid,
                    origin: m.origin,
                    source_origin: m.source_origin,
                    inherited_material_ids: m.fused_material_ids.clone(),
                };
                p.next_fusion_sequence += 1;
                p.fusion_materials.push(rec);
                let fc = p.hand.iter_mut().find(|c| c.entity_id == fusion_eid).unwrap();
                fc.fused_material_ids.push(m.entity_id);
            }
            let turn = self.turn();
            let fidx = self.p(pi).hand.iter().position(|c| c.entity_id == fusion_eid).unwrap();
            let fc = &mut self.pm(pi).hand[fidx];
            fc.fusion_used_turn = Some(turn);
            let fused_from_definition = fc.definition;
            let fused_from_card_id = fc.card_id();
            let fusion_count = fc.fused_material_ids.len() as i64;
            let transform_event = replacement
                .map(|r| self.transform_hand_card(pi, fidx, r, result.as_ref().unwrap().preserve_fused_materials));
            // The client shows the opponent which card fused (and an artifact fusion's result);
            // the sacrificed materials stay hidden.
            self.pm(pi).hand[fidx].public_known = true;
            self.state.pending_choice = None;
            self.state.phase = Phase::Main;
            let result_card_id = self.p(pi).hand[fidx].card_id();
            let mut ev = GameEvent::new(EventType::CardFused, pi);
            ev.source_id = Some(fusion_eid);
            ev.amount = mats.len() as i64;
            ev.metadata = dict! {
                "source" => Val::Card(fused_from_definition),
                "fusion_card_id" => fused_from_card_id,
                "result_card_id" => result_card_id,
                "material_entity_ids" => Val::ints(&selected),
                "material_card_ids" => Val::List(mats.iter().map(|m| Val::Int(m.card_id())).collect()),
                "material_definitions" => Val::List(mats.iter().map(|m| Val::Card(m.definition)).collect()),
                "fusion_count" => fusion_count,
            };
            self.emit(ev);
            if let Some(te) = transform_event {
                self.emit(te);
            }
            return;
        }
        if let Some(rest) = option_id.strip_prefix("hand:") {
            let mid: i64 = rest.parse().unwrap_or_else(|_| illegal!("bad fusion option"));
            let m = self.p(pi).hand.iter().find(|c| c.entity_id == mid).cloned();
            let m = match m {
                Some(m) if m.entity_id != fusion_eid && deck_filter_matches(&def.material_filter, m.definition) => m,
                _ => illegal!("Fusion material is no longer legal"),
            };
            if req.selected_options.iter().any(|o| o.entity_id == Some(m.entity_id)) {
                illegal!("Fusion material was already selected");
            }
            let mut selected = req.selected_options.clone();
            selected.push(Self::fusion_material_option(&m));
            let maximum = req.target_count;
            let mut remaining: Vec<usize> = self
                .fusion_material_candidates(pi, fusion_eid)
                .into_iter()
                .filter(|&i| {
                    let e = self.p(pi).hand[i].entity_id;
                    !selected.iter().any(|o| o.entity_id == Some(e))
                })
                .collect();
            if selected.len() as i64 >= maximum {
                remaining.clear();
            }
            let mut options: Vec<ChoiceOption> =
                remaining.iter().map(|&i| Self::fusion_material_option(&self.p(pi).hand[i])).collect();
            if selected.len() as i64 >= def.min_materials {
                options.push(ChoiceOption::simple("fusion:confirm", "确认融合"));
            }
            options.push(ChoiceOption::simple("fusion:cancel", "取消融合"));
            let rid = self.allocate_choice_request_id();
            let mut new_req = req.clone();
            new_req.options = options;
            new_req.request_id = rid;
            new_req.selected_options = selected;
            self.state.pending_choice = Some(new_req);
            return;
        }
        illegal!("Unknown fusion choice");
    }

    pub fn fusion_material_records(&self, pi: i64, ids: &[i64]) -> Vec<FusionMaterial> {
        let p = self.p(pi);
        ids.iter()
            .map(|id| {
                // dict comprehension: last record with this id wins
                match p.fusion_materials.iter().rev().find(|r| r.entity_id == *id) {
                    Some(r) => r.clone(),
                    None => illegal!("Fusion material record {id} is missing"),
                }
            })
            .collect()
    }
}
