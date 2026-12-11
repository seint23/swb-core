//! Live positions: the contract between the real-client observer and search.
//!
//! [`LiveSpec`] holds what one player can see in the client (own hand and
//! deck list, both boards with displayed stats, public counters, the cards the
//! opponent has revealed). [`build`] turns it into an engine position with the
//! viewer as player 0 to act in its main phase; [`view`] projects an engine
//! position back to a `LiveSpec`, so the reconstruction can be checked against
//! the true state in simulation.
//!
//! Approximations (documented, not hidden): displayed stats become base stats
//! (temporary buffs turn permanent), non-observed counters are not carried,
//! and the opponent's hidden hand/deck are placeholders that the
//! search belief redraws. The opponent's initial list is set to
//! `revealed + placeholders`, so `determinize::revealed` returns exactly the
//! observed reveals.

use serde::{Deserialize, Serialize};

use crate::bundle::{bundle, Card};
use crate::engine::Engine;
use crate::env::{Env, CHOICE_OFFSET};
use crate::kw::{rt_names_sorted, AbilityKeyword, Rt};
use crate::state::*;

use super::determinize::revealed;
use super::plan::legal;

#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq)]
pub struct LiveUnit {
    pub card: i64,
    pub atk: i64,
    pub hp: i64,
    #[serde(default)]
    pub max_hp: Option<i64>,
    /// None: inferred from `summoned_this_turn`, `attacked` and keywords.
    #[serde(default)]
    pub can_attack: Option<bool>,
    #[serde(default)]
    pub summoned_this_turn: bool,
    /// Already used its attack this turn.
    #[serde(default)]
    pub attacked: bool,
    #[serde(default)]
    pub evolved: bool,
    #[serde(default)]
    pub super_evolved: bool,
    /// Runtime keywords beyond the printed ones (granted by effects).
    #[serde(default)]
    pub kw: Vec<String>,
    /// Printed runtime keywords an effect removed.
    #[serde(default)]
    pub kw_removed: Vec<String>,
    #[serde(default)]
    pub barrier: Option<i64>,
    /// Can attack the enemy leader now (None: inferred; false with
    /// `can_attack` = followers only).
    #[serde(default)]
    pub leader_attack: Option<bool>,
    /// Ambush still active (None: printed Ambush and not yet attacked).
    #[serde(default)]
    pub ambush: Option<bool>,
}

#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq)]
pub struct LiveAmulet {
    pub card: i64,
    #[serde(default)]
    pub countdown: Option<i64>,
    #[serde(default)]
    pub activated: bool,
    /// Earth Sigils stacked on this amulet (None: 1 if it is an Earth Sigil amulet).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub earth_sigils: Option<i64>,
    /// Clues stacked on this amulet (None: 1 if it is a Clue amulet).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clues: Option<i64>,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum LiveBoard {
    Unit(LiveUnit),
    Amulet(LiveAmulet),
}

#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq)]
pub struct LiveHand {
    /// Displayed cost.
    #[serde(default)]
    pub cost: Option<i64>,
    #[serde(default)]
    pub spellboost: i64,
    /// Union-burst gauge on top of turns started.
    #[serde(default)]
    pub ub_bonus: i64,
    /// Fusion already used with this card this turn.
    #[serde(default)]
    pub fusion_used: bool,
    /// Whether this hand card's identity is publicly known to both players.
    #[serde(default)]
    pub public_known: bool,
}

#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq)]
pub struct LiveKnownHand {
    pub slot: usize,
    pub card: i64,
}

fn twenty() -> i64 {
    20
}

#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq)]
pub struct LiveEmblem {
    pub id: String,
    #[serde(default)]
    pub countdown: Option<i64>,
    #[serde(default)]
    pub activation_counts: Vec<(i64, i64)>,
    #[serde(default)]
    pub once_per_turn_used: Vec<i64>,
}

#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq)]
pub struct LiveSide {
    pub class_id: i64,
    #[serde(default = "twenty")]
    pub hp: i64,
    #[serde(default)]
    pub max_hp: Option<i64>,
    #[serde(default)]
    pub pp: i64,
    #[serde(default)]
    pub max_pp: i64,
    #[serde(default)]
    pub evo: i64,
    #[serde(default)]
    pub super_evo: i64,
    #[serde(default)]
    pub turns_started: i64,
    #[serde(default)]
    pub evolved_this_turn: bool,
    #[serde(default)]
    pub super_evolved_this_turn: bool,
    #[serde(default)]
    pub cards_played_this_turn: i64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub cards_used_this_turn: Vec<i64>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub attackers_this_turn: Vec<i64>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub amulets_activated_this_turn: Vec<i64>,
    #[serde(default)]
    pub shadows: i64,
    #[serde(default)]
    pub extra_pp_available: Option<bool>,
    #[serde(default)]
    pub extra_pp_uses: Option<i64>,
    /// Viewer: the full hand. Opponent: publicly known cards in hand.
    #[serde(default)]
    pub hand: Vec<i64>,
    /// Optional per-card details, parallel to `hand` (viewer).
    #[serde(default)]
    pub hand_info: Vec<LiveHand>,
    /// Cards in this side's hand whose identity is publicly known to both players,
    /// along with their current hand slot index.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub known_hand: Vec<LiveKnownHand>,
    /// Opponent: number of unknown cards in hand.
    #[serde(default)]
    pub hand_hidden: usize,
    /// Viewer: remaining deck (multiset). Opponent: ignored.
    #[serde(default)]
    pub deck: Vec<i64>,
    /// Opponent: deck size.
    #[serde(default)]
    pub deck_count: usize,
    /// Viewer: the initial deck list.
    #[serde(default)]
    pub deck_list: Vec<i64>,
    /// Opponent: cards seen leaving the hidden hand/deck (multiset).
    #[serde(default)]
    pub revealed: Vec<i64>,
    #[serde(default)]
    pub graveyard: Vec<i64>,
    #[serde(default)]
    pub played: Vec<i64>,
    /// Followers that entered this side's board this game, in order, including
    /// summons. Nothing else in the snapshot records entry history, so effects
    /// that count "followers entered this game" rebuild from zero without it.
    #[serde(default)]
    pub entered: Vec<i64>,
    #[serde(default)]
    pub emblems: Vec<LiveEmblem>,
    #[serde(default)]
    pub board: Vec<LiveBoard>,
}

#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq)]
pub struct LiveSpec {
    #[serde(default)]
    pub seed: u64,
    /// Global turn counter; default `me.turns_started + opp.turns_started`.
    #[serde(default)]
    pub turn: Option<i64>,
    /// 0 = the viewer went first, 1 = the opponent did.
    #[serde(default)]
    pub first: i64,
    pub me: LiveSide,
    pub opp: LiveSide,
}

fn card(id: i64) -> Result<Card, String> {
    bundle().card(id).ok_or_else(|| format!("unknown card id {id}"))
}

fn placeholder(class_id: i64) -> Result<Card, String> {
    let b = bundle();
    let mut best: Option<Card> = None;
    for &id in &b.vanilla_card_ids {
        if let Some(c) = b.card(id) {
            if c.is_follower && (c.class_id == class_id || c.class_id == 0) {
                if best.map_or(true, |x| (x.class_id != class_id && c.class_id == class_id) || c.card_id < x.card_id && x.class_id == c.class_id) {
                    best = Some(c);
                }
            }
        }
    }
    best.ok_or_else(|| format!("no placeholder follower for class {class_id}"))
}

fn ids(v: &[i64]) -> Result<Vec<Card>, String> {
    v.iter().map(|&i| card(i)).collect()
}

fn make_unit(env: &mut Env, u: &LiveUnit) -> Result<BoardCard, String> {
    let c = card(u.card)?;
    if !c.is_follower {
        return Err(format!("card {} is not a follower", u.card));
    }
    let eid = env.core.state.allocate_entity_id();
    let oid = env.core.new_oid();
    let mut unit = Unit::summon(c, eid, CardOrigin::Deck, None).with_oid(oid);
    Engine::apply_initial_keyword_overrides(&mut unit);
    Engine::apply_initial_passives(&mut unit);
    let max_hp = u.max_hp.unwrap_or(u.hp).max(u.hp).max(1);
    unit.attack = u.atk.max(0);
    unit.base_attack = u.atk.max(0);
    unit.health = u.hp;
    unit.max_health = max_hp;
    unit.base_health = max_hp;
    unit.evolved = u.evolved || u.super_evolved;
    unit.super_evolved = u.super_evolved;
    for k in &u.kw {
        let rt = Rt::from_name_normalized(k).ok_or_else(|| format!("unknown keyword {k}"))?;
        unit.removed_keywords &= !rt.bit();
        unit.permanent_keywords |= rt.bit();
    }
    for k in &u.kw_removed {
        let rt = Rt::from_name_normalized(k).ok_or_else(|| format!("unknown keyword {k}"))?;
        unit.permanent_keywords &= !rt.bit();
        unit.removed_keywords |= rt.bit();
    }
    unit.barrier_charges = match u.barrier {
        Some(b) => b,
        None if unit.has_rt(Rt::Barrier) => 1,
        None => 0,
    };
    unit.ambush_active = u.ambush.unwrap_or_else(|| unit.has_rt(Rt::Ambush) && !u.attacked);
    unit.summoned_this_turn = u.summoned_this_turn;
    let storm = unit.has_rt(Rt::Storm);
    let rush = unit.has_rt(Rt::Rush);
    // A follower that entered this turn without Storm attacks followers only
    // (Rush, or evolved the turn it was played).
    let (can, rush_only) = match u.can_attack {
        _ if u.attacked => (false, false),
        Some(v) => (v, v && u.summoned_this_turn && !storm),
        None if !u.summoned_this_turn || storm => (true, false),
        None if rush || u.evolved || u.super_evolved => (true, true),
        None => (false, false),
    };
    unit.can_attack = can;
    unit.rush_only = match u.leader_attack {
        Some(v) => can && !v,
        None => rush_only,
    };
    unit.attacks_remaining = if u.attacked { 0 } else { unit.attacks_per_turn() };
    Ok(BoardCard::Unit(unit))
}

fn make_amulet(env: &mut Env, a: &LiveAmulet, turn: i64) -> Result<BoardCard, String> {
    let c = card(a.card)?;
    let eid = env.core.state.allocate_entity_id();
    let oid = env.core.new_oid();
    let mut am = Amulet::new(c, eid, CardOrigin::Deck).with_oid(oid);
    am.countdown = a.countdown.or_else(|| bundle().countdown_for(c.card_id));
    am.entered_turn = turn - 1;
    am.activated_turn = a.activated.then_some(turn);
    // One on the board always holds at least one: at zero it is destroyed.
    if c.has_ability(AbilityKeyword::EarthSigil) {
        am.earth_sigil_count = a.earth_sigils.unwrap_or(1).max(1);
    }
    if c.has_ability(AbilityKeyword::Clue) {
        am.clue_count = a.clues.unwrap_or(1).max(1);
    }
    Ok(BoardCard::Amulet(am))
}

fn apply_side(env: &mut Env, pi: i64, s: &LiveSide, viewer: bool, turn: i64) -> Result<(), String> {
    let filler = placeholder(s.class_id)?;
    let mut hand = vec![];
    for (i, c) in ids(&s.hand)?.into_iter().enumerate() {
        let eid = env.core.state.allocate_entity_id();
        // Known cards in the opponent's hand are public (tokens, returns).
        let origin = if viewer { CardOrigin::Deck } else { origin_for_added_card(c) };
        let mut h = Engine::make_hand_card(c, eid, origin, None, &[]);
        h.public_known = !viewer;
        if let Some(info) = s.hand_info.get(i) {
            h.spellboost_count = info.spellboost;
            h.union_burst_gauge_bonus = info.ub_bonus;
            h.fusion_used_turn = info.fusion_used.then_some(turn);
            h.public_known = info.public_known;
            if let Some(cost) = info.cost {
                let delta = cost - h.current_cost();
                if delta != 0 {
                    let modifier_id = env.core.allocate_modifier_id();
                    h.cost_modifiers.push(CostModifier {
                        modifier_id,
                        mode: if delta > 0 { "add" } else { "subtract" },
                        amount: delta.abs(),
                        duration: "permanent",
                        expires_for_player: None,
                    });
                }
            }
        }
        hand.push(h);
    }
    if !viewer {
        for _ in 0..s.hand_hidden {
            let eid = env.core.state.allocate_entity_id();
            hand.push(HandCard::new(filler, eid));
        }
    }
    let deck: Vec<Card> = if viewer { ids(&s.deck)? } else { vec![filler; s.deck_count] };
    let mut board = vec![];
    for b in &s.board {
        board.push(match b {
            LiveBoard::Unit(u) => make_unit(env, u)?,
            LiveBoard::Amulet(a) => make_amulet(env, a, turn)?,
        });
    }
    let mut graveyard = vec![];
    for (k, c) in ids(&s.graveyard)?.into_iter().enumerate() {
        let eid = env.core.state.allocate_entity_id();
        graveyard.push(GraveyardCard::new(c, eid, pi, k as i64 + 1, "live", false, CardOrigin::Deck, false, None));
    }
    let played = ids(&s.played)?;
    let entered = ids(&s.entered)?;
    let mut emblems = Vec::new();
    for (index, item) in s.emblems.iter().enumerate() {
        let definition = *bundle().emblem_def(&item.id).ok_or_else(|| format!("unknown emblem {}", item.id))?;
        emblems.push(EmblemInstance {
            emblem_id: definition.emblem_id.clone(),
            definition,
            entity_id: env.core.state.allocate_entity_id(),
            controller: pi,
            created_sequence: index as i64 + 1,
            countdown: item.countdown,
            countdown_before: item.countdown,
            activation_counts: item.activation_counts.clone(),
            random_choice_history: vec![],
            once_per_turn_used: item.once_per_turn_used.clone(),
        });
    }
    let list: Vec<Card> = if viewer {
        if s.deck_list.is_empty() { ids(&s.deck)? } else { ids(&s.deck_list)? }
    } else {
        let mut v = ids(&s.revealed)?;
        v.extend(std::iter::repeat(filler).take(s.hand_hidden + s.deck_count));
        v
    };
    env.core.deck_lists[pi as usize] = list.into();
    env.core.player_classes[pi as usize] = s.class_id;
    for c in &played {
        hist_mut(&mut env.core.public_log).push(PubCard {
            owner: pi as u8,
            kind: 1,
            turn: turn.clamp(0, 255) as u8,
            card: (c.index + 1).min(u16::MAX as u32) as u16,
        });
    }
    for c in &entered {
        env.core.record_follower_entry(pi, *c, "live");
    }
    let p = env.core.pm(pi);
    p.class_id = s.class_id;
    p.hand = hand;
    p.hand_entity_ids = p.hand.iter().map(|c| c.entity_id).collect();
    p.board = board;
    p.deck = deck.into_iter().map(DeckEntry::plain).collect();
    p.graveyard = graveyard.into();
    p.played_cards = played.into();
    p.next_emblem_sequence = emblems.len() as i64 + 1;
    p.emblems = emblems;
    p.health = s.hp;
    p.max_health = s.max_hp.unwrap_or(20).max(s.hp);
    p.max_mana = s.max_pp;
    p.mana = s.pp;
    p.evolution_points = s.evo;
    p.super_evolution_points = s.super_evo;
    p.turns_started = s.turns_started;
    p.evolved_this_turn = s.evolved_this_turn;
    p.super_evolved_this_turn = s.super_evolved_this_turn;
    p.cards_played_this_turn = s.cards_played_this_turn;
    p.cards_used_this_turn = ids(&s.cards_used_this_turn)?;
    p.attackers_this_turn = ids(&s.attackers_this_turn)?;
    p.amulets_activated_this_turn = ids(&s.amulets_activated_this_turn)?;
    p.shadows = s.shadows;
    if let Some(v) = s.extra_pp_available {
        p.extra_pp_available = v;
    }
    if let Some(v) = s.extra_pp_uses {
        p.extra_pp_uses = v;
    }
    p.next_graveyard_sequence = p.graveyard.len() as i64 + 1;
    Ok(())
}

/// Engine position for `spec`: the viewer is player 0, to act in its main
/// phase, with no pending choice.
pub fn build(spec: &LiveSpec) -> Result<Env, String> {
    let deck_a = vec![placeholder(spec.me.class_id)?; 40];
    let deck_b = vec![placeholder(spec.opp.class_id)?; 40];
    let mut env = Env::new(deck_a, spec.me.class_id, deck_b, spec.opp.class_id, spec.seed);
    let first = spec.first.clamp(0, 1);
    env.core.cfg.starting_player = Some(first);
    env.reset(spec.seed).map_err(|e| format!("{e:?}"))?;
    for _ in 0..4 {
        if env.core.state.phase != Phase::Mulligan {
            break;
        }
        let acts = legal(&mut env);
        let keep = CHOICE_OFFSET as u16;
        let a = if acts.contains(&keep) { keep } else { *acts.first().ok_or("no mulligan action")? };
        env.step(a as usize).map_err(|e| format!("{e:?}"))?;
    }
    let turn = spec.turn.unwrap_or(spec.me.turns_started + spec.opp.turns_started).max(1);
    let st = &mut env.core.state;
    st.turn = turn;
    st.active_player = 0;
    st.first_player = first;
    st.phase = Phase::Main;
    st.pending_choice = None;
    st.event_queue.clear();
    env.core.public_log = Default::default();
    apply_side(&mut env, 0, &spec.me, true, turn)?;
    apply_side(&mut env, 1, &spec.opp, false, turn)?;
    Ok(env.clone())
}

fn view_board(b: &BoardCard, turn: i64) -> LiveBoard {
    match b {
        BoardCard::Unit(u) => {
            let mut non_intrinsic = 0u16;
            for k in crate::engine::rb().non_intrinsic_keywords(u.definition.card_id) {
                if let Some(rt) = Rt::from_str_opt(&k) {
                    non_intrinsic |= rt.bit();
                }
            }
            let initial_rt = u.definition.orig_rt & !non_intrinsic;
            LiveUnit {
                card: u.definition.card_id,
                atk: u.attack,
                hp: u.health,
                max_hp: Some(u.max_health),
                can_attack: Some(u.can_attack && u.attacks_remaining > 0),
                summoned_this_turn: u.summoned_this_turn,
                attacked: u.attacks_remaining <= 0,
                evolved: u.evolved,
                super_evolved: u.super_evolved,
                kw: rt_names_sorted(u.effective_rt() & !initial_rt).into_iter().map(String::from).collect(),
                kw_removed: rt_names_sorted(initial_rt & !u.effective_rt()).into_iter().map(String::from).collect(),
                barrier: Some(u.barrier_charges),
                leader_attack: Some(u.can_attack_leader() && u.attacks_remaining > 0),
                ambush: Some(u.ambush_active),
            }
            .into()
        }
        BoardCard::Amulet(a) => LiveAmulet {
            card: a.definition.card_id,
            countdown: a.countdown,
            activated: a.activated_turn == Some(turn),
            earth_sigils: a.definition.has_ability(AbilityKeyword::EarthSigil).then_some(a.earth_sigil_count),
            clues: a.definition.has_ability(AbilityKeyword::Clue).then_some(a.clue_count),
        }
        .into(),
    }
}

impl From<LiveUnit> for LiveBoard {
    fn from(u: LiveUnit) -> Self {
        LiveBoard::Unit(u)
    }
}
impl From<LiveAmulet> for LiveBoard {
    fn from(a: LiveAmulet) -> Self {
        LiveBoard::Amulet(a)
    }
}

fn expand(m: &std::collections::HashMap<i64, u32>) -> Vec<i64> {
    let mut v: Vec<i64> = m.iter().flat_map(|(c, n)| std::iter::repeat(*c).take(*n as usize)).collect();
    v.sort();
    v
}

/// What `viewer` sees of `env` (the true engine state), as a `LiveSpec`.
///
/// Opponent hand visibility uses `HandCard.public_known` consistently for both
/// `hand`/`hand_hidden` and `known_hand` (separate from `determinize`'s legacy
/// `hidden_hand_indices`, so search behavior is unchanged).
pub fn view(env: &Env, viewer: i64, seed: u64) -> LiveSpec {
    let side = |pi: i64| -> LiveSide {
        let p = env.core.p(pi);
        let me = pi == viewer;
        let hidden_count = p.hand.iter().filter(|c| !c.public_known).count();
        let mut deck: Vec<i64> = p.deck.iter().map(|d| d.card.card_id).collect();
        deck.sort();
        LiveSide {
            class_id: p.class_id,
            hp: p.health,
            max_hp: Some(p.max_health),
            pp: p.mana,
            max_pp: p.max_mana,
            evo: p.evolution_points,
            super_evo: p.super_evolution_points,
            turns_started: p.turns_started,
            evolved_this_turn: p.evolved_this_turn,
            super_evolved_this_turn: p.super_evolved_this_turn,
            cards_played_this_turn: p.cards_played_this_turn,
            cards_used_this_turn: p.cards_used_this_turn.iter().map(|c| c.card_id).collect(),
            attackers_this_turn: p.attackers_this_turn.iter().map(|c| c.card_id).collect(),
            amulets_activated_this_turn: p.amulets_activated_this_turn.iter().map(|c| c.card_id).collect(),
            shadows: p.shadows,
            extra_pp_available: Some(p.extra_pp_available),
            extra_pp_uses: Some(p.extra_pp_uses),
            hand: p
                .hand
                .iter()
                .filter(|c| me || c.public_known)
                .map(|c| c.definition.card_id)
                .collect(),
            hand_info: if me {
                p.hand.iter().map(|c| LiveHand {
                    cost: Some(c.current_cost()),
                    spellboost: c.spellboost_count,
                    ub_bonus: c.evolutions_while_in_hand + c.union_burst_gauge_bonus,
                    fusion_used: c.fusion_used_turn == Some(env.core.state.turn),
                    public_known: c.public_known,
                }).collect()
            } else {
                vec![]
            },
            known_hand: p
                .hand
                .iter()
                .enumerate()
                .filter(|(_, c)| c.public_known)
                .map(|(slot, c)| LiveKnownHand { slot, card: c.definition.card_id })
                .collect(),
            hand_hidden: if me { 0 } else { hidden_count },
            deck: if me { deck } else { vec![] },
            deck_count: p.deck.len(),
            deck_list: if me { env.core.deck_lists[pi as usize].iter().map(|c| c.card_id).collect() } else { vec![] },
            revealed: if me { vec![] } else { expand(&revealed(env, pi)) },
            graveyard: p.graveyard.iter().map(|g| g.definition.card_id).collect(),
            played: p.played_cards.iter().map(|c| c.card_id).collect(),
            entered: env.core.state.follower_entries.iter()
                .filter(|r| r.owner == pi)
                .map(|r| r.definition.card_id)
                .collect(),
            emblems: p.emblems.iter().map(|crest| LiveEmblem {
                id: crest.emblem_id.to_string(),
                countdown: crest.countdown,
                activation_counts: crest.activation_counts.clone(),
                once_per_turn_used: crest.once_per_turn_used.clone(),
            }).collect(),
            board: p.board.iter().map(|b| view_board(b, env.core.state.turn)).collect(),
        }
    };
    LiveSpec {
        seed,
        turn: Some(env.core.state.turn),
        first: if env.core.state.first_player == viewer { 0 } else { 1 },
        me: side(viewer),
        opp: side(1 - viewer),
    }
}

/// Human/UI-readable description of `action` in `env` (viewer = acting player).
pub fn describe(env: &mut Env, action: usize) -> serde_json::Value {
    use crate::env::*;
    use serde_json::json;
    let cp = env.core.current_player();
    let slot_card = |env: &Env, pi: i64, i: usize| env.core.p(pi).board.get(i).map(|b| b.definition().card_id);
    if let Some(req) = env.core.state.pending_choice.clone() {
        let pick = |oi: usize| -> serde_json::Value {
            let Some(o) = req.options.get(oi) else { return json!(null) };
            let mut target = json!(null);
            if let Some(eid) = o.entity_id {
                for pi in 0..2i64 {
                    let p = env.core.p(pi);
                    if let Some(i) = p.board.iter().position(|b| b.entity_id() == eid) {
                        target = json!({"zone": "board", "owner": if pi == req.player_index { "self" } else { "opponent" }, "slot": i, "card": p.board[i].definition().card_id});
                    } else if let Some(i) = p.hand.iter().position(|h| h.entity_id == eid) {
                        target = json!({"zone": "hand", "owner": if pi == req.player_index { "self" } else { "opponent" }, "slot": i, "card": p.hand[i].definition.card_id});
                    } else if let Some(i) = p.graveyard.iter().position(|g| g.entity_id == eid) {
                        target = json!({"zone": "graveyard", "owner": if pi == req.player_index { "self" } else { "opponent" }, "slot": i, "card": p.graveyard[i].definition.card_id});
                    }
                }
            } else if let Some(l) = o.leader_player_index {
                target = json!({"zone": "leader", "owner": if l == req.player_index { "self" } else { "opponent" }});
            }
            json!({"option_id": &*o.option_id, "label": &*o.label, "target": target})
        };
        if action == GRAVEYARD_PREV_PAGE || action == GRAVEYARD_NEXT_PAGE {
            return json!({"type": "graveyard_page", "next": action == GRAVEYARD_NEXT_PAGE});
        }
        let oi = if (GRAVEYARD_SLOT_OFFSET..MODE_PLAY_OFFSET).contains(&action) {
            env.graveyard_page * GRAVEYARD_PAGE_SIZE + action - GRAVEYARD_SLOT_OFFSET
        } else {
            action.wrapping_sub(CHOICE_OFFSET)
        };
        return json!({
            "type": "choose",
            "choice_kind": req.choice_kind.as_str(),
            "prompt": &*req.prompt,
            "option_index": oi,
            "option": pick(oi),
            "option_count": req.options.len(),
        });
    }
    let p = env.core.p(cp);
    match action {
        END_TURN => json!({"type": "end_turn"}),
        USE_EXTRA_PP => json!({"type": "use_extra_pp"}),
        a if (PLAY_OFFSET..ATTACK_OFFSET).contains(&a) => {
            let hi = a - PLAY_OFFSET;
            json!({"type": "play", "hand_slot": hi, "card": p.hand.get(hi).map(|h| h.definition.card_id), "mode": "normal"})
        }
        a if (ATTACK_OFFSET..EVOLVE_OFFSET).contains(&a) => {
            let rel = a - ATTACK_OFFSET;
            let (ai, ts) = (rel / TARGETS_PER_ATTACKER, rel % TARGETS_PER_ATTACKER);
            let target = if ts == 0 {
                json!({"zone": "leader", "owner": "opponent"})
            } else {
                json!({"zone": "board", "owner": "opponent", "slot": ts - 1, "card": slot_card(env, 1 - cp, ts - 1)})
            };
            json!({"type": "attack", "attacker_slot": ai, "attacker": slot_card(env, cp, ai), "target": target})
        }
        a if (EVOLVE_OFFSET..CHOICE_OFFSET).contains(&a) => {
            let bi = a - EVOLVE_OFFSET;
            let kind = match p.board.get(bi) {
                Some(BoardCard::Amulet(_)) => "activate",
                _ => "evolve",
            };
            json!({"type": kind, "board_slot": bi, "card": slot_card(env, cp, bi)})
        }
        a if (SUPER_EVOLVE_OFFSET..USE_EXTRA_PP).contains(&a) => {
            let bi = a - SUPER_EVOLVE_OFFSET;
            json!({"type": "super_evolve", "board_slot": bi, "card": slot_card(env, cp, bi)})
        }
        a if (MODE_PLAY_OFFSET..SUPER_EVOLVE_OFFSET).contains(&a) => {
            let rel = a - MODE_PLAY_OFFSET;
            let (hi, k) = (rel / MAX_SPECIAL_MODES, rel % MAX_SPECIAL_MODES);
            let card_id = p.hand.get(hi).map(|h| h.definition.card_id);
            match env.special_command_at(hi, k) {
                Some(Command::BeginFusion { .. }) => json!({
                    "type": "begin_fusion",
                    "hand_slot": hi,
                    "card": card_id,
                    "special_index": k,
                    "mode": "fusion",
                    "mode_type": "fusion",
                }),
                Some(Command::PlayCard { mode_id, .. }) => {
                    let mode_def = card_id.and_then(|cid| {
                        crate::engine::rb().modes_for(cid).iter().find(|m| m.mode_id == mode_id)
                    });
                    let mut obj = json!({
                        "type": "play_special",
                        "hand_slot": hi,
                        "card": card_id,
                        "special_index": k,
                        "mode": &*mode_id,
                    });
                    if let Some(md) = mode_def {
                        obj["mode_type"] = json!(&*md.mode_type);
                        obj["mode_cost"] = json!(md.cost);
                    }
                    obj
                }
                _ => json!({"type": "play_special", "hand_slot": hi, "card": card_id, "special_index": k}),
            }
        }
        a => json!({"type": "unknown", "action": a}),
    }
}
