//! `ShadowverseEnv` action layer: `action-112-v2` encoding, masks, page turns,
//! truncation. Observation encoding lives in `obs.rs`.

use std::panic::{catch_unwind, AssertUnwindSafe};

use crate::bundle::{bundle, Card};
use crate::engine::{Engine, EngineError, GameConfig};
use crate::state::*;
use crate::types::Str;

pub const MAX_HAND: usize = 9;
pub const MAX_BOARD: usize = 5;
pub const END_TURN: usize = 0;
pub const PLAY_OFFSET: usize = 1;
pub const ATTACK_OFFSET: usize = PLAY_OFFSET + MAX_HAND;
pub const TARGETS_PER_ATTACKER: usize = 1 + MAX_BOARD;
pub const EVOLVE_OFFSET: usize = ATTACK_OFFSET + MAX_BOARD * TARGETS_PER_ATTACKER;
pub const CHOICE_OFFSET: usize = EVOLVE_OFFSET + MAX_BOARD;
pub const MAX_CHOICE_OPTIONS: usize = 16;
pub const GRAVEYARD_PAGE_SIZE: usize = 16;
pub const GRAVEYARD_CHOICE_OFFSET: usize = CHOICE_OFFSET + MAX_CHOICE_OPTIONS;
pub const GRAVEYARD_PREV_PAGE: usize = GRAVEYARD_CHOICE_OFFSET;
pub const GRAVEYARD_NEXT_PAGE: usize = GRAVEYARD_CHOICE_OFFSET + 1;
pub const GRAVEYARD_SLOT_OFFSET: usize = GRAVEYARD_CHOICE_OFFSET + 2;
pub const MAX_SPECIAL_MODES: usize = 3;
pub const MODE_PLAY_OFFSET: usize = GRAVEYARD_SLOT_OFFSET + GRAVEYARD_PAGE_SIZE;
pub const SUPER_EVOLVE_OFFSET: usize = MODE_PLAY_OFFSET + MAX_HAND * MAX_SPECIAL_MODES;
pub const USE_EXTRA_PP: usize = SUPER_EVOLVE_OFFSET + MAX_BOARD;
pub const ACTION_SIZE: usize = USE_EXTRA_PP + 1;

pub type Mask = [bool; ACTION_SIZE];

pub struct Env {
    pub core: Engine,
    pub graveyard_page: usize,
    pub last_choice_key: Option<(Str, i64)>,
    pub truncated: bool,
    pub agent_steps: i64,
    pub max_game_turns: Option<i64>,
    pub max_agent_steps: Option<i64>,
    mask_cache: Option<(Mask, Vec<Command>)>,
}

impl Clone for Env {
    /// Search-friendly clone: the derived mask cache is not copied.
    fn clone(&self) -> Self {
        Env {
            core: self.core.clone(),
            graveyard_page: self.graveyard_page,
            last_choice_key: self.last_choice_key.clone(),
            truncated: self.truncated,
            agent_steps: self.agent_steps,
            max_game_turns: self.max_game_turns,
            max_agent_steps: self.max_agent_steps,
            mask_cache: None,
        }
    }
}

#[derive(Debug, Clone)]
pub struct StepOut {
    pub reward: f32,
    pub terminated: bool,
    pub truncated: bool,
}

pub fn guard<T>(f: impl FnOnce() -> T) -> Result<T, EngineError> {
    match catch_unwind(AssertUnwindSafe(f)) {
        Ok(v) => Ok(v),
        Err(p) => {
            if let Some(e) = p.downcast_ref::<EngineError>() {
                Err(e.clone())
            } else if let Some(s) = p.downcast_ref::<String>() {
                Err(EngineError::Internal(s.clone()))
            } else if let Some(s) = p.downcast_ref::<&str>() {
                Err(EngineError::Internal(s.to_string()))
            } else {
                Err(EngineError::Internal("panic".into()))
            }
        }
    }
}

/// Silence the default panic printer for engine-raised errors.
pub fn install_quiet_panic_hook() {
    use std::sync::Once;
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        let prev = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            if info.payload().downcast_ref::<EngineError>().is_some() {
                return;
            }
            prev(info);
        }));
    });
}

pub fn deck_from_ids(ids: &[i64]) -> Result<Vec<Card>, String> {
    ids.iter().map(|&i| bundle().card(i).ok_or_else(|| format!("unknown card id {i}"))).collect()
}

impl Env {
    pub fn new(deck_a: Vec<Card>, class_a: i64, deck_b: Vec<Card>, class_b: i64, seed: u64) -> Self {
        let core = Engine::new(deck_a, deck_b, class_a, class_b, seed, GameConfig::official());
        Env {
            core,
            graveyard_page: 0,
            last_choice_key: None,
            truncated: false,
            agent_steps: 0,
            max_game_turns: Some(200),
            max_agent_steps: Some(2000),
            mask_cache: None,
        }
    }

    pub fn reset(&mut self, seed: u64) -> Result<(), EngineError> {
        self.graveyard_page = 0;
        self.last_choice_key = None;
        self.truncated = false;
        self.agent_steps = 0;
        self.mask_cache = None;
        let core = &mut self.core;
        guard(|| core.reset(Some(seed)))?;
        self.sync_choice_page();
        Ok(())
    }

    pub fn decision_player(&self) -> i64 {
        match &self.core.state.pending_choice {
            Some(r) => r.player_index,
            None => self.core.current_player(),
        }
    }

    fn sync_choice_page(&mut self) {
        let key = self.core.state.pending_choice.as_ref().map(|r| (r.continuation_id.clone(), r.request_id));
        if key != self.last_choice_key {
            self.graveyard_page = 0;
            self.last_choice_key = key;
            self.mask_cache = None;
        }
    }

    fn legal(&mut self) -> Result<Vec<Command>, EngineError> {
        let core = &mut self.core;
        guard(|| core.legal_commands())
    }

    fn special_hand_commands(&self, cmds: &[Command], hand_index: usize) -> Vec<Command> {
        let cp = self.core.current_player();
        let hand = &self.core.p(cp).hand;
        if hand_index >= hand.len() {
            return vec![];
        }
        let eid = hand[hand_index].entity_id;
        cmds.iter()
            .filter(|c| match c {
                Command::BeginFusion { fusion_entity_id, .. } => *fusion_entity_id == eid,
                Command::PlayCard { hand_index: h, mode_id, .. } => *h as usize == hand_index && &**mode_id != "normal",
                _ => false,
            })
            .cloned()
            .collect()
    }

    pub fn special_command_at(&mut self, hand_index: usize, slot: usize) -> Option<Command> {
        let cmds = match &self.mask_cache {
            Some((_, c)) if !c.is_empty() => c.clone(),
            _ => self.legal().ok()?,
        };
        let sp = self.special_hand_commands(&cmds, hand_index);
        sp.get(slot).cloned()
    }

    fn unit_index(board: &[BoardCard], id: i64) -> Option<usize> {
        board.iter().position(|e| e.entity_id() == id)
    }

    fn encode(&self, c: &Command, cmds: &[Command]) -> Option<usize> {
        let cp = self.core.current_player();
        match c {
            Command::EndTurn { .. } => Some(END_TURN),
            Command::UseExtraPP { .. } => Some(USE_EXTRA_PP),
            Command::Choose { option_id, .. } => {
                let req = self.core.state.pending_choice.as_ref()?;
                if req.choice_kind == ChoiceKind::Graveyard {
                    let idx = req.options.iter().position(|o| o.option_id == *option_id)?;
                    let start = self.graveyard_page * GRAVEYARD_PAGE_SIZE;
                    if idx >= start && idx < start + GRAVEYARD_PAGE_SIZE {
                        return Some(GRAVEYARD_SLOT_OFFSET + idx - start);
                    }
                    return None;
                }
                req.options.iter().take(MAX_CHOICE_OPTIONS).position(|o| o.option_id == *option_id).map(|i| CHOICE_OFFSET + i)
            }
            Command::PlayCard { hand_index, mode_id, .. } => {
                if &**mode_id == "normal" {
                    return Some(PLAY_OFFSET + *hand_index as usize);
                }
                let sp = self.special_hand_commands(cmds, *hand_index as usize);
                sp.iter()
                    .position(|x| x == c)
                    .filter(|&i| i < MAX_SPECIAL_MODES)
                    .map(|i| MODE_PLAY_OFFSET + *hand_index as usize * MAX_SPECIAL_MODES + i)
            }
            Command::BeginFusion { fusion_entity_id, .. } => {
                let hi = self.core.p(cp).hand.iter().position(|h| h.entity_id == *fusion_entity_id)?;
                let sp = self.special_hand_commands(cmds, hi);
                sp.iter()
                    .position(|x| x == c)
                    .filter(|&i| i < MAX_SPECIAL_MODES)
                    .map(|i| MODE_PLAY_OFFSET + hi * MAX_SPECIAL_MODES + i)
            }
            Command::ActivateAmulet { amulet_id, .. } => Self::unit_index(&self.core.p(cp).board, *amulet_id).map(|i| EVOLVE_OFFSET + i),
            Command::Evolve { unit_id, .. } => Self::unit_index(&self.core.p(cp).board, *unit_id).map(|i| EVOLVE_OFFSET + i),
            Command::SuperEvolve { unit_id, .. } => {
                Self::unit_index(&self.core.p(cp).board, *unit_id).map(|i| SUPER_EVOLVE_OFFSET + i)
            }
            Command::Attack { attacker_id, target_id, .. } => {
                let ai = Self::unit_index(&self.core.p(cp).board, *attacker_id)?;
                let base = ATTACK_OFFSET + ai * TARGETS_PER_ATTACKER;
                match target_id {
                    None => Some(base),
                    Some(t) => Self::unit_index(&self.core.p(1 - cp).board, *t).map(|ti| base + 1 + ti),
                }
            }
        }
    }

    fn grave_page_mask(&self) -> Mask {
        let mut m = [false; ACTION_SIZE];
        let req = match &self.core.state.pending_choice {
            Some(r) if r.choice_kind == ChoiceKind::Graveyard => r,
            _ => return m,
        };
        let total = req.options.len();
        let start = self.graveyard_page * GRAVEYARD_PAGE_SIZE;
        let end = (start + GRAVEYARD_PAGE_SIZE).min(total);
        for i in start..end {
            m[GRAVEYARD_SLOT_OFFSET + (i - start)] = true;
        }
        if self.graveyard_page > 0 {
            m[GRAVEYARD_PREV_PAGE] = true;
        }
        if end < total {
            m[GRAVEYARD_NEXT_PAGE] = true;
        }
        m
    }

    pub fn action_mask(&mut self) -> Result<Mask, EngineError> {
        self.sync_choice_page();
        if let Some((m, _)) = &self.mask_cache {
            return Ok(*m);
        }
        let mut m = [false; ACTION_SIZE];
        let mut cmds = vec![];
        if self.core.terminated() || self.truncated {
        } else if matches!(&self.core.state.pending_choice, Some(r) if r.choice_kind == ChoiceKind::Graveyard) {
            m = self.grave_page_mask();
        } else {
            cmds = self.legal()?;
            let pending = self.core.state.pending_choice.is_some();
            for c in &cmds {
                let is_choose = matches!(c, Command::Choose { .. });
                if is_choose != pending {
                    continue;
                }
                if let Some(a) = self.encode(c, &cmds) {
                    m[a] = true;
                }
            }
        }
        self.mask_cache = Some((m, cmds));
        Ok(m)
    }

    fn decode(&mut self, action: usize) -> Result<Option<Command>, EngineError> {
        let cp = self.core.current_player();
        let bad = |s: String| Err(EngineError::Illegal(s));
        if action == END_TURN {
            return Ok(Some(Command::EndTurn { player_index: cp }));
        }
        if action == USE_EXTRA_PP {
            return Ok(Some(Command::UseExtraPP { player_index: cp }));
        }
        if action == GRAVEYARD_PREV_PAGE {
            self.graveyard_page = self.graveyard_page.saturating_sub(1);
            return Ok(None);
        }
        if action == GRAVEYARD_NEXT_PAGE {
            self.graveyard_page += 1;
            return Ok(None);
        }
        if (GRAVEYARD_SLOT_OFFSET..MODE_PLAY_OFFSET).contains(&action) {
            let req = match &self.core.state.pending_choice {
                Some(r) if r.choice_kind == ChoiceKind::Graveyard => r,
                _ => return bad("No graveyard choice is pending".into()),
            };
            let gi = self.graveyard_page * GRAVEYARD_PAGE_SIZE + action - GRAVEYARD_SLOT_OFFSET;
            if gi >= req.options.len() {
                return bad("Graveyard choice index out of range".into());
            }
            return Ok(Some(Command::Choose { player_index: req.player_index, option_id: req.options[gi].option_id.clone() }));
        }
        if (CHOICE_OFFSET..GRAVEYARD_CHOICE_OFFSET).contains(&action) {
            let req = match &self.core.state.pending_choice {
                Some(r) => r,
                None => return bad("No choice is pending".into()),
            };
            let oi = action - CHOICE_OFFSET;
            if oi >= req.options.len() {
                return bad("Choice index out of range".into());
            }
            return Ok(Some(Command::Choose { player_index: req.player_index, option_id: req.options[oi].option_id.clone() }));
        }
        if action >= MODE_PLAY_OFFSET {
            if action >= SUPER_EVOLVE_OFFSET {
                let bi = action - SUPER_EVOLVE_OFFSET;
                let id = self.core.p(cp).board[bi].entity_id();
                return Ok(Some(Command::SuperEvolve { player_index: cp, unit_id: id }));
            }
            let rel = action - MODE_PLAY_OFFSET;
            let hi = rel / MAX_SPECIAL_MODES;
            let slot = rel % MAX_SPECIAL_MODES;
            if hi >= self.core.p(cp).hand.len() {
                return bad("Hand index out of range".into());
            }
            let cmds = match &self.mask_cache {
                Some((_, c)) => c.clone(),
                None => self.legal()?,
            };
            let sp = self.special_hand_commands(&cmds, hi);
            if slot >= sp.len() {
                return bad("Special slot out of range".into());
            }
            return Ok(Some(sp[slot].clone()));
        }
        if action < ATTACK_OFFSET {
            return Ok(Some(Command::PlayCard { player_index: cp, hand_index: (action - PLAY_OFFSET) as i64, mode_id: "normal".into() }));
        }
        if action >= EVOLVE_OFFSET {
            let bi = action - EVOLVE_OFFSET;
            let e = &self.core.p(cp).board[bi];
            return Ok(Some(match e {
                BoardCard::Amulet(a) => Command::ActivateAmulet { player_index: cp, amulet_id: a.entity_id },
                BoardCard::Unit(u) => Command::Evolve { player_index: cp, unit_id: u.entity_id },
            }));
        }
        let rel = action - ATTACK_OFFSET;
        let ai = rel / TARGETS_PER_ATTACKER;
        let ts = rel % TARGETS_PER_ATTACKER;
        let aid = self.core.p(cp).board[ai].entity_id();
        let tid = if ts > 0 { Some(self.core.p(1 - cp).board[ts - 1].entity_id()) } else { None };
        Ok(Some(Command::Attack { player_index: cp, attacker_id: aid, target_id: tid }))
    }

    fn update_truncation(&mut self) {
        if self.core.terminated() {
            self.truncated = false;
            return;
        }
        let tl = self.max_game_turns.map_or(false, |m| self.core.turn() > m);
        let sl = self.max_agent_steps.map_or(false, |m| self.agent_steps >= m);
        self.truncated = tl || sl;
    }

    pub fn step(&mut self, action: usize) -> Result<StepOut, EngineError> {
        if self.core.terminated() || self.truncated {
            return Err(EngineError::Illegal("Cannot step a finished environment; call reset()".into()));
        }
        if action >= ACTION_SIZE {
            return Err(EngineError::Illegal(format!("Illegal action: {action}")));
        }
        let mask = self.action_mask()?;
        if !mask[action] {
            return Err(EngineError::Illegal(format!("Illegal action: {action}")));
        }
        let acting = self.decision_player();
        let cmd = match self.decode(action)? {
            None => {
                self.agent_steps += 1;
                self.update_truncation();
                self.mask_cache = None;
                return Ok(StepOut { reward: 0.0, terminated: false, truncated: self.truncated });
            }
            Some(c) => c,
        };
        self.mask_cache = None;
        let core = &mut self.core;
        guard(|| core.apply(&cmd))?;
        self.core.detached.clear();
        self.agent_steps += 1;
        self.update_truncation();
        self.sync_choice_page();
        let reward = match self.core.state.winner {
            None => 0.0,
            Some(w) if w == acting => 1.0,
            Some(_) => -1.0,
        };
        Ok(StepOut { reward, terminated: self.core.terminated(), truncated: self.truncated })
    }
}
