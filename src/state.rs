//! Mutable match state mirroring `swb/engine/state.py`, `commands.py`,
//! `events.py` and the runtime parts of `effects.py`.

use std::collections::VecDeque;

use crate::bundle::Card;
use crate::kw::{normalize_name, Rt, RtMask};
use crate::str_enum;
use crate::types::*;

str_enum!(Phase { Mulligan = "mulligan", Main = "main", AwaitingChoice = "awaiting_choice", Finished = "finished" });

str_enum!(CardOrigin {
    Deck = "deck",
    Generated = "generated",
    Token = "token",
    Reanimated = "reanimated",
    Returned = "returned",
    Transformed = "transformed",
    Unknown = "unknown",
});

impl CardOrigin {
    pub fn is_derived(self) -> bool {
        matches!(self, CardOrigin::Generated | CardOrigin::Token | CardOrigin::Reanimated | CardOrigin::Transformed)
    }
    pub fn is_generated_card(self) -> bool {
        matches!(self, CardOrigin::Generated | CardOrigin::Token | CardOrigin::Reanimated)
    }
}

pub fn is_token(def: Card, origin: Option<CardOrigin>) -> bool {
    def.is_token() || origin == Some(CardOrigin::Token)
}
pub fn origin_for_added_card(def: Card) -> CardOrigin {
    if def.is_token() { CardOrigin::Token } else { CardOrigin::Generated }
}
pub fn origin_for_summoned_card(def: Card) -> CardOrigin {
    origin_for_added_card(def)
}

str_enum!(DeathCause {
    Combat = "combat",
    ZeroHealth = "zero_health",
    EffectDestroy = "effect_destroy",
    CountdownExpired = "countdown_expired",
    EarthSigilDepleted = "earth_sigil_depleted",
    Banish = "banish",
    ReturnToHand = "return_to_hand",
    ReturnToDeck = "return_to_deck",
    Transform = "transform",
});

str_enum!(AttackRestriction {
    CannotAttack = "cannot_attack",
    CannotAttackLeader = "cannot_attack_leader",
    CannotAttackUnits = "cannot_attack_units",
});

str_enum!(TargetingRestriction {
    CannotBeTargetedByEnemyEffects = "cannot_be_targeted_by_enemy_effects",
    ForcesEnemyAbilityTarget = "forces_enemy_ability_target",
});

str_enum!(ChoiceKind {
    Board = "board",
    Hand = "hand",
    Graveyard = "graveyard",
    Mode = "mode",
    Confirm = "confirm",
    Generic = "generic",
    Fusion = "fusion",
});

// ---------------------------------------------------------------- records

fn derived_flag(derived: bool, origin: CardOrigin, source_origin: Option<CardOrigin>) -> bool {
    derived || origin.is_derived() || source_origin.map_or(false, |o| o.is_derived())
}
fn token_flag(token: bool, def: Card, origin: CardOrigin, source_origin: Option<CardOrigin>) -> bool {
    token || is_token(def, Some(origin)) || source_origin == Some(CardOrigin::Token)
}

#[derive(Clone, Debug, PartialEq)]
pub struct GraveyardCard {
    pub definition: Card,
    pub entity_id: i64,
    pub owner: i64,
    pub entered_sequence: i64,
    pub entry_cause: &'static str,
    pub derived: bool,
    pub origin: CardOrigin,
    pub token: bool,
    pub source_origin: Option<CardOrigin>,
}

impl GraveyardCard {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        definition: Card,
        entity_id: i64,
        owner: i64,
        entered_sequence: i64,
        entry_cause: &'static str,
        derived: bool,
        origin: CardOrigin,
        token: bool,
        source_origin: Option<CardOrigin>,
    ) -> Self {
        GraveyardCard {
            definition,
            entity_id,
            owner,
            entered_sequence,
            entry_cause,
            derived: derived_flag(derived, origin, source_origin),
            token: token_flag(token, definition, origin, source_origin),
            origin,
            source_origin,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct FusionMaterial {
    pub definition: Card,
    pub entity_id: i64,
    pub owner: i64,
    pub consumed_sequence: i64,
    pub fused_into_entity_id: i64,
    pub origin: CardOrigin,
    pub source_origin: Option<CardOrigin>,
    pub inherited_material_ids: Vec<i64>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct DeathRecord {
    pub owner: i64,
    pub entity_id: i64,
    pub card_id: i64,
    pub card_name: Str,
    pub card_type: Str,
    pub definition: Card,
    pub cause: DeathCause,
    pub source_player: Option<i64>,
    pub source_entity_id: Option<i64>,
    pub board_position: i64,
    pub allows_last_words: bool,
    pub allows_printed_last_words: bool,
    /// frozenset of keyword strings (sorted).
    pub effective_keywords: Vec<Str>,
    pub attack: Option<i64>,
    pub health: Option<i64>,
    pub evolved: bool,
    pub super_evolved: bool,
    pub granted_last_words: Vec<Ops>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct DestroyedFollowerRecord {
    pub definition: Card,
    pub owner: i64,
    pub death_sequence: i64,
    pub cause: DeathCause,
    pub derived: bool,
    pub token: bool,
    pub origin: CardOrigin,
    pub source_origin: Option<CardOrigin>,
    pub destroyed_turn: i64,
}

impl DestroyedFollowerRecord {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        definition: Card,
        owner: i64,
        death_sequence: i64,
        cause: DeathCause,
        derived: bool,
        token: bool,
        origin: CardOrigin,
        source_origin: Option<CardOrigin>,
        destroyed_turn: i64,
    ) -> Self {
        DestroyedFollowerRecord {
            definition,
            owner,
            death_sequence,
            cause,
            derived: derived_flag(derived, origin, source_origin),
            token: token_flag(token, definition, origin, source_origin),
            origin,
            source_origin,
            destroyed_turn,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct DestroyedAmuletRecord {
    pub definition: Card,
    pub owner: i64,
    pub death_sequence: i64,
    pub cause: DeathCause,
    pub derived: bool,
    pub token: bool,
    pub origin: CardOrigin,
    pub source_origin: Option<CardOrigin>,
    pub destroyed_turn: i64,
    pub play_mode_id: Option<Str>,
    pub summon_countdown: Option<i64>,
}

impl DestroyedAmuletRecord {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        definition: Card,
        owner: i64,
        death_sequence: i64,
        cause: DeathCause,
        derived: bool,
        token: bool,
        origin: CardOrigin,
        source_origin: Option<CardOrigin>,
        destroyed_turn: i64,
        play_mode_id: Option<Str>,
        summon_countdown: Option<i64>,
    ) -> Self {
        DestroyedAmuletRecord {
            definition,
            owner,
            death_sequence,
            cause,
            derived: derived_flag(derived, origin, source_origin),
            token: token_flag(token, definition, origin, source_origin),
            origin,
            source_origin,
            destroyed_turn,
            play_mode_id,
            summon_countdown,
        }
    }
    pub fn effective_cost(&self) -> i64 {
        if let Some(mid) = &self.play_mode_id {
            if let Some(m) = crate::bundle::bundle()
                .modes_for(self.definition.card_id)
                .iter()
                .find(|m| m.mode_id == *mid)
            {
                return m.cost;
            }
        }
        self.definition.cost
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct FollowerEntryRecord {
    pub definition: Card,
    pub owner: i64,
    pub entry_sequence: i64,
    pub entered_turn: i64,
    pub entry_cause: &'static str,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct DeathBatch {
    pub records: Vec<DeathRecord>,
    pub batch_id: i64,
}

// ---------------------------------------------------------------- modifiers

/// Durations are carried as strings in upstream state (`duration: str`).
#[derive(Clone, Debug, PartialEq)]
pub struct KeywordModifier {
    pub keyword: Rt,
    pub duration: &'static str,
    pub expires_for_player: Option<i64>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct KeywordRemovalModifier {
    pub keyword: Rt,
    pub duration: &'static str,
    pub expires_for_player: i64,
    pub restore_barrier_charge: bool,
    pub restore_ambush: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct StatModifier {
    pub modifier_id: i64,
    pub attack_delta: i64,
    pub health_delta: i64,
    pub duration: &'static str,
    pub expires_for_player: Option<i64>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct AttackCapacityModifier {
    pub attacks_per_turn: i64,
    pub duration: &'static str,
    pub expires_for_player: Option<i64>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct LeaderDamageModifier {
    pub modifier_id: i64,
    pub amount: i64,
    pub duration: &'static str,
    pub expires_for_player: Option<i64>,
    pub source_controller: Option<i64>,
    pub source_entity_id: Option<i64>,
    pub source_card_id: Option<i64>,
    pub mode: &'static str,
}

#[derive(Clone, Debug, PartialEq)]
pub struct AttackRestrictionModifier {
    pub restriction: AttackRestriction,
    pub duration: &'static str,
    pub expires_for_player: Option<i64>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct TargetingRestrictionModifier {
    pub restriction: TargetingRestriction,
    pub duration: &'static str,
    pub expires_for_player: Option<i64>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct CostModifier {
    pub modifier_id: i64,
    pub mode: &'static str,
    pub amount: i64,
    pub duration: &'static str,
    pub expires_for_player: Option<i64>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct GrantedTurnEndAbility {
    pub timing: TurnEndDestroyTiming,
    pub operations: Ops,
}

pub fn apply_cost_modifiers(base: i64, mods: &[CostModifier]) -> i64 {
    let mut cost = base;
    for m in mods {
        match &*m.mode {
            "set" => cost = m.amount,
            "add" => cost += m.amount,
            "subtract" => cost -= m.amount,
            "halve_round_up" => cost = (cost + 1).div_euclid(2),
            _ => {}
        }
    }
    cost
}

// ---------------------------------------------------------------- zones

#[derive(Clone, Debug, Default, PartialEq)]
pub struct DeckMods {
    pub cost_modifiers: Vec<CostModifier>,
    pub stat_modifiers: Vec<StatModifier>,
    pub spellboost_count: i64,
}

/// A deck entry: a bare `CardDefinition` (`mods == None`) or a `DeckCard`.
#[derive(Clone, Debug, PartialEq)]
pub struct DeckEntry {
    pub card: Card,
    pub mods: Option<Box<DeckMods>>,
}

impl DeckEntry {
    pub fn plain(card: Card) -> Self {
        DeckEntry { card, mods: None }
    }
    /// Preserve hand-card modifiers and Spellboost count when returned to deck (V24).
    pub fn from_hand_card(hc: &HandCard) -> Self {
        if hc.cost_modifiers.is_empty() && hc.stat_modifiers.is_empty() && hc.spellboost_count == 0 {
            Self::plain(hc.definition)
        } else {
            DeckEntry {
                card: hc.definition,
                mods: Some(Box::new(DeckMods {
                    cost_modifiers: hc.cost_modifiers.clone(),
                    stat_modifiers: hc.stat_modifiers.clone(),
                    spellboost_count: hc.spellboost_count,
                })),
            }
        }
    }
    pub fn is_deck_card(&self) -> bool {
        self.mods.is_some()
    }
    /// `.cost` (DeckCard.current_cost or definition cost).
    pub fn cost(&self) -> i64 {
        match &self.mods {
            None => self.card.cost,
            Some(m) => {
                let sb = if m.spellboost_count > 0 { m.spellboost_count * self.card.sb_reduction } else { 0 };
                (apply_cost_modifiers(self.card.cost, &m.cost_modifiers) - sb).max(0)
            }
        }
    }
    pub fn attack(&self) -> Option<i64> {
        let a = self.card.attack?;
        Some(match &self.mods {
            None => a,
            Some(m) => (a + m.stat_modifiers.iter().map(|x| x.attack_delta).sum::<i64>()).max(0),
        })
    }
    pub fn life(&self) -> Option<i64> {
        let l = self.card.life?;
        Some(match &self.mods {
            None => l,
            Some(m) => (l + m.stat_modifiers.iter().map(|x| x.health_delta).sum::<i64>()).max(1),
        })
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct HandCard {
    pub definition: Card,
    pub entity_id: i64,
    pub cost_modifiers: Vec<CostModifier>,
    pub stat_modifiers: Vec<StatModifier>,
    pub spellboost_count: i64,
    pub spellboost_cost_reduction: i64,
    pub cannot_be_played: bool,
    pub origin: CardOrigin,
    pub source_origin: Option<CardOrigin>,
    pub fused_material_ids: Vec<i64>,
    pub fusion_used_turn: Option<i64>,
    pub evolutions_while_in_hand: i64,
    pub union_burst_gauge_bonus: i64,
    pub printed_keyword_overrides: RtMask,
    pub permanent_keywords: RtMask,
    pub temporary_keywords: Vec<KeywordModifier>,
    pub removed_keywords: RtMask,
    /// Removed keywords lifted only by a timed grant (pack 9/10).
    pub restore_removed_keywords: RtMask,
    pub temporary_keyword_removals: Vec<KeywordRemovalModifier>,
    pub granted_last_words: Vec<Ops>,
    pub effect_destroy_immunity: bool,
    pub last_words_removed: bool,
    pub public_known: bool,
}

impl HandCard {
    pub fn new(definition: Card, entity_id: i64) -> Self {
        HandCard {
            definition,
            entity_id,
            cost_modifiers: vec![],
            stat_modifiers: vec![],
            spellboost_count: 0,
            spellboost_cost_reduction: 0,
            cannot_be_played: false,
            origin: CardOrigin::Deck,
            source_origin: None,
            fused_material_ids: vec![],
            fusion_used_turn: None,
            evolutions_while_in_hand: 0,
            union_burst_gauge_bonus: 0,
            printed_keyword_overrides: 0,
            permanent_keywords: 0,
            temporary_keywords: vec![],
            removed_keywords: 0,
            restore_removed_keywords: 0,
            temporary_keyword_removals: vec![],
            granted_last_words: vec![],
            effect_destroy_immunity: false,
            last_words_removed: false,
            public_known: false,
        }
    }
    pub fn current_cost(&self) -> i64 {
        let cost = apply_cost_modifiers(self.definition.cost, &self.cost_modifiers)
            - self.spellboost_count * self.spellboost_cost_reduction;
        cost.max(0)
    }
    pub fn cost(&self) -> i64 {
        self.current_cost()
    }
    pub fn card_id(&self) -> i64 {
        self.definition.card_id
    }
    pub fn attack(&self) -> Option<i64> {
        let a = self.definition.attack?;
        Some((a + self.stat_modifiers.iter().map(|m| m.attack_delta).sum::<i64>()).max(0))
    }
    pub fn life(&self) -> Option<i64> {
        let l = self.definition.life?;
        Some((l + self.stat_modifiers.iter().map(|m| m.health_delta).sum::<i64>()).max(1))
    }
    pub fn union_burst_gauge(&self, turns_started: i64) -> i64 {
        turns_started + self.evolutions_while_in_hand + self.union_burst_gauge_bonus
    }
    fn temp_mask(&self) -> RtMask {
        self.temporary_keywords.iter().fold(0, |m, k| m | k.keyword.bit())
    }
    fn temp_removed_mask(&self) -> RtMask {
        self.temporary_keyword_removals.iter().fold(0, |m, k| m | k.keyword.bit())
    }
    /// Runtime-keyword part of `effective_keywords`.
    pub fn effective_rt(&self) -> RtMask {
        ((self.definition.orig_rt & !self.printed_keyword_overrides) | self.permanent_keywords | self.temp_mask())
            & !self.removed_keywords
            & !self.temp_removed_mask()
    }
    pub fn has_keyword(&self, keyword: &str) -> bool {
        let n = normalize_name(keyword);
        match Rt::from_str_opt(n) {
            Some(rt) => self.effective_rt() & rt.bit() != 0,
            None => self.definition.orig_kw.binary_search(&n).is_ok(),
        }
    }
    /// Sorted `effective_keywords`.
    pub fn effective_keywords(&self) -> Vec<&'static str> {
        let rt = self.effective_rt();
        let mut v: Vec<&'static str> = self
            .definition
            .orig_kw
            .iter()
            .copied()
            .filter(|k| Rt::from_str_opt(k).is_none())
            .collect();
        for k in Rt::ALL {
            if rt & k.bit() != 0 {
                v.push(k.as_str());
            }
        }
        v.sort();
        v
    }
    pub fn apply_spellboost(&mut self, amount: i64) {
        assert!(amount >= 0, "spellboost amount must be non-negative");
        self.spellboost_count += amount;
    }
    pub fn add_keyword(&mut self, canonical: Rt, duration: &'static str, expires_for_player: Option<i64>) {
        assert!(self.definition.is_follower, "Only follower cards can receive hand keywords");
        if duration == "permanent" {
            self.restore_removed_keywords &= !canonical.bit();
        } else if self.removed_keywords & canonical.bit() != 0 {
            self.restore_removed_keywords |= canonical.bit();
        }
        self.removed_keywords &= !canonical.bit();
        self.temporary_keyword_removals.retain(|m| m.keyword != canonical);
        if duration == "permanent" {
            self.permanent_keywords |= canonical.bit();
        } else {
            self.temporary_keywords.push(KeywordModifier { keyword: canonical, duration, expires_for_player });
        }
    }
    pub fn remove_keyword(&mut self, canonical: Rt, duration: &'static str, expires_for_player: Option<i64>) {
        assert!(self.definition.is_follower, "Only follower cards can lose hand keywords");
        if duration == "permanent" {
            self.permanent_keywords &= !canonical.bit();
            self.temporary_keywords.retain(|m| m.keyword != canonical);
            self.removed_keywords |= canonical.bit();
        } else {
            let e = expires_for_player.expect("Temporary keyword removal requires expires_for_player");
            self.temporary_keyword_removals.push(KeywordRemovalModifier {
                keyword: canonical,
                duration,
                expires_for_player: e,
                restore_barrier_charge: false,
                restore_ambush: false,
            });
        }
    }
    pub fn expire_keywords(&mut self, duration: &'static str, player_index: i64) {
        self.temporary_keywords
            .retain(|m| !(&*m.duration == duration && m.expires_for_player == Some(player_index)));
        self.temporary_keyword_removals
            .retain(|m| !(&*m.duration == duration && m.expires_for_player == player_index));
        let lapsed = self.restore_removed_keywords & !self.permanent_keywords & !self.temp_mask();
        self.removed_keywords |= lapsed;
        self.restore_removed_keywords &= !lapsed;
    }
    pub fn expire_cost_modifiers(&mut self, duration: &'static str, player_index: i64) {
        self.cost_modifiers
            .retain(|m| !(&*m.duration == duration && m.expires_for_player == Some(player_index)));
    }
    pub fn add_stat_modifier(&mut self, m: StatModifier) {
        assert!(self.definition.is_follower, "Only follower cards can receive hand stat modifiers");
        self.stat_modifiers.push(m);
    }
    pub fn expire_stat_modifiers(&mut self, duration: &'static str, player_index: i64) {
        self.stat_modifiers
            .retain(|m| !(&*m.duration == duration && m.expires_for_player == Some(player_index)));
    }
}

pub const TIMING_OWNER: u8 = 1;
pub const TIMING_OPPONENT: u8 = 2;
pub fn timing_bit(t: TurnEndDestroyTiming) -> u8 {
    match t {
        TurnEndDestroyTiming::OwnerTurn => TIMING_OWNER,
        TurnEndDestroyTiming::OpponentTurn => TIMING_OPPONENT,
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Unit {
    /// Python object identity (not part of the fingerprint).
    pub oid: u64,
    pub definition: Card,
    pub entity_id: i64,
    pub origin: CardOrigin,
    pub source_origin: Option<CardOrigin>,
    pub fused_material_ids: Vec<i64>,
    pub attack: i64,
    pub health: i64,
    pub max_health: i64,
    pub base_attack: i64,
    pub base_health: i64,
    pub can_attack: bool,
    pub attacks_remaining: i64,
    pub evolved: bool,
    pub super_evolved: bool,
    pub super_evolved_turn: Option<i64>,
    pub rush_only: bool,
    pub barrier_charges: i64,
    pub ambush_active: bool,
    pub summoned_this_turn: bool,
    pub permanent_keywords: RtMask,
    pub temporary_keywords: Vec<KeywordModifier>,
    pub removed_keywords: RtMask,
    pub restore_removed_keywords: RtMask,
    pub temporary_keyword_removals: Vec<KeywordRemovalModifier>,
    pub stat_modifiers: Vec<StatModifier>,
    pub attack_capacity_modifiers: Vec<AttackCapacityModifier>,
    pub attack_restrictions: Vec<AttackRestrictionModifier>,
    pub targeting_restrictions: Vec<TargetingRestrictionModifier>,
    pub printed_abilities_removed: bool,
    pub last_words_removed: bool,
    pub turn_end_destroy_timings: u8,
    pub turn_end_banish_timings: u8,
    pub granted_turn_end_abilities: Vec<GrantedTurnEndAbility>,
    pub granted_last_words: Vec<Ops>,
    pub random_choice_history: Vec<(Str, Vec<i64>)>,
    pub effect_destroy_immunity: bool,
}

impl Unit {
    pub fn with_oid(mut self, oid: u64) -> Self {
        self.oid = oid;
        self
    }
    pub fn summon(card: Card, entity_id: i64, origin: CardOrigin, source_origin: Option<CardOrigin>) -> Unit {
        let (a, l) = match (card.attack, card.life) {
            (Some(a), Some(l)) => (a, l),
            _ => panic!("{} is not a playable follower", card.name),
        };
        let kw = card.orig_rt;
        let has = |r: Rt| kw & r.bit() != 0;
        Unit {
            oid: 0,
            definition: card,
            entity_id,
            origin,
            source_origin,
            fused_material_ids: vec![],
            attack: a,
            health: l,
            max_health: l,
            base_attack: a,
            base_health: l,
            can_attack: has(Rt::Storm) || has(Rt::Rush),
            attacks_remaining: 1,
            evolved: false,
            super_evolved: false,
            super_evolved_turn: None,
            rush_only: has(Rt::Rush) && !has(Rt::Storm),
            barrier_charges: if has(Rt::Barrier) { 1 } else { 0 },
            ambush_active: has(Rt::Ambush),
            summoned_this_turn: true,
            permanent_keywords: 0,
            temporary_keywords: vec![],
            removed_keywords: 0,
            restore_removed_keywords: 0,
            temporary_keyword_removals: vec![],
            stat_modifiers: vec![],
            attack_capacity_modifiers: vec![],
            attack_restrictions: vec![],
            targeting_restrictions: vec![],
            printed_abilities_removed: false,
            last_words_removed: false,
            turn_end_destroy_timings: 0,
            turn_end_banish_timings: 0,
            granted_turn_end_abilities: vec![],
            granted_last_words: vec![],
            random_choice_history: vec![],
            effect_destroy_immunity: false,
        }
    }

    fn temp_mask(&self) -> RtMask {
        self.temporary_keywords.iter().fold(0, |m, k| m | k.keyword.bit())
    }
    fn temp_removed_mask(&self) -> RtMask {
        self.temporary_keyword_removals.iter().fold(0, |m, k| m | k.keyword.bit())
    }
    pub fn effective_rt(&self) -> RtMask {
        let orig = if self.printed_abilities_removed { 0 } else { self.definition.orig_rt };
        (orig | self.permanent_keywords | self.temp_mask()) & !self.removed_keywords & !self.temp_removed_mask()
    }
    #[inline]
    pub fn has_rt(&self, k: Rt) -> bool {
        self.effective_rt() & k.bit() != 0
    }
    pub fn has_keyword(&self, keyword: &str) -> bool {
        let n = normalize_name(keyword);
        match Rt::from_str_opt(n) {
            Some(rt) => self.has_rt(rt),
            None => !self.printed_abilities_removed && self.definition.orig_kw.binary_search(&n).is_ok(),
        }
    }
    pub fn effective_keywords(&self) -> Vec<&'static str> {
        let rt = self.effective_rt();
        let mut v: Vec<&'static str> = if self.printed_abilities_removed {
            vec![]
        } else {
            self.definition.orig_kw.iter().copied().filter(|k| Rt::from_str_opt(k).is_none()).collect()
        };
        for k in Rt::ALL {
            if rt & k.bit() != 0 {
                v.push(k.as_str());
            }
        }
        v.sort();
        v
    }

    pub fn attacks_per_turn(&self) -> i64 {
        self.attack_capacity_modifiers.iter().map(|m| m.attacks_per_turn).max().unwrap_or(1)
    }

    pub fn remove_all_abilities(&mut self) {
        let old = self.attacks_per_turn();
        self.printed_abilities_removed = true;
        self.permanent_keywords = 0;
        self.temporary_keywords.clear();
        self.removed_keywords = 0;
        self.temporary_keyword_removals.clear();
        self.attack_restrictions.clear();
        self.targeting_restrictions.clear();
        self.attack_capacity_modifiers.clear();
        self.turn_end_destroy_timings = 0;
        self.turn_end_banish_timings = 0;
        self.granted_turn_end_abilities.clear();
        self.granted_last_words.clear();
        self.random_choice_history.clear();
        self.effect_destroy_immunity = false;
        self.adjust_attack_capacity(old);
        self.synchronize_keyword_state();
    }

    pub fn grant_attacks_per_turn(&mut self, attacks_per_turn: i64, duration: &'static str, expires_for_player: Option<i64>) {
        assert!(attacks_per_turn >= 1, "attacks_per_turn must be positive");
        let old = self.attacks_per_turn();
        if !self.attack_capacity_modifiers.iter().any(|m| {
            m.attacks_per_turn >= attacks_per_turn && &*m.duration == duration && m.expires_for_player == expires_for_player
        }) {
            self.attack_capacity_modifiers.push(AttackCapacityModifier {
                attacks_per_turn,
                duration,
                expires_for_player,
            });
        }
        self.adjust_attack_capacity(old);
    }

    pub fn expire_attack_capacity(&mut self, duration: &'static str, player_index: i64) {
        let old = self.attacks_per_turn();
        self.attack_capacity_modifiers
            .retain(|m| !(&*m.duration == duration && m.expires_for_player == Some(player_index)));
        self.adjust_attack_capacity(old);
    }

    pub fn consume_attack(&mut self) {
        assert!(self.attacks_remaining > 0, "cannot consume attack with no attacks remaining");
        self.attacks_remaining -= 1;
        self.can_attack = self.attacks_remaining > 0;
    }

    pub fn adjust_attack_capacity(&mut self, old_capacity: i64) {
        let used = (old_capacity - self.attacks_remaining).max(0);
        let was_exhausted = self.attacks_remaining == 0;
        self.attacks_remaining = (self.attacks_per_turn() - used).max(0);
        if self.attacks_remaining == 0 {
            self.can_attack = false;
        } else if was_exhausted
            && (!self.summoned_this_turn || self.evolved || self.has_rt(Rt::Storm) || self.has_rt(Rt::Rush))
        {
            self.can_attack = true;
        }
    }

    pub fn add_keyword(&mut self, canonical: Rt, duration: &'static str, expires_for_player: Option<i64>) {
        if duration == "permanent" {
            self.restore_removed_keywords &= !canonical.bit();
        } else if self.removed_keywords & canonical.bit() != 0 {
            self.restore_removed_keywords |= canonical.bit();
        }
        self.removed_keywords &= !canonical.bit();
        self.temporary_keyword_removals.retain(|m| m.keyword != canonical);
        if duration == "permanent" {
            self.permanent_keywords |= canonical.bit();
        } else {
            self.temporary_keywords.push(KeywordModifier { keyword: canonical, duration, expires_for_player });
        }
        match canonical {
            Rt::Barrier => self.barrier_charges += 1,
            Rt::Ambush => self.ambush_active = true,
            Rt::Storm if self.attacks_remaining > 0 => {
                self.can_attack = true;
                self.rush_only = false;
            }
            Rt::Rush if self.attacks_remaining > 0 => {
                // Rush only lifts summoning sickness for follower attacks; a unit that could
                // already attack the leader (e.g. on board since an earlier turn) keeps it.
                let could_attack_leader = self.can_attack && !self.rush_only;
                self.can_attack = true;
                self.rush_only = !could_attack_leader && !self.has_rt(Rt::Storm);
            }
            _ => {}
        }
    }

    pub fn remove_keyword(&mut self, canonical: Rt, duration: &'static str, expires_for_player: Option<i64>) {
        if duration == "permanent" {
            self.permanent_keywords &= !canonical.bit();
            self.temporary_keywords.retain(|m| m.keyword != canonical);
            self.removed_keywords |= canonical.bit();
        } else {
            let e = expires_for_player.expect("Temporary keyword removal requires expires_for_player");
            let rb = canonical == Rt::Barrier && self.barrier_charges > 0;
            let ra = canonical == Rt::Ambush && self.ambush_active;
            self.temporary_keyword_removals.push(KeywordRemovalModifier {
                keyword: canonical,
                duration,
                expires_for_player: e,
                restore_barrier_charge: rb,
                restore_ambush: ra,
            });
        }
        self.synchronize_keyword_state();
    }

    pub fn expire_keywords(&mut self, duration: &'static str, player_index: i64) {
        let matches_kw = |m: &KeywordModifier| &*m.duration == duration && m.expires_for_player == Some(player_index);
        let expired_barriers =
            self.temporary_keywords.iter().filter(|m| matches_kw(m) && m.keyword == Rt::Barrier).count() as i64;
        self.temporary_keywords.retain(|m| !matches_kw(m));
        self.barrier_charges = (self.barrier_charges - expired_barriers).max(0);
        let matches_rm = |m: &KeywordRemovalModifier| &*m.duration == duration && m.expires_for_player == player_index;
        let expired: Vec<KeywordRemovalModifier> =
            self.temporary_keyword_removals.iter().filter(|m| matches_rm(m)).cloned().collect();
        // `modifier not in expired_removals` uses dataclass equality.
        self.temporary_keyword_removals.retain(|m| !expired.contains(m));
        let lapsed = self.restore_removed_keywords & !self.permanent_keywords & !self.temp_mask();
        self.removed_keywords |= lapsed;
        self.restore_removed_keywords &= !lapsed;
        self.synchronize_keyword_state();
        if self.has_rt(Rt::Barrier) && expired.iter().any(|m| m.restore_barrier_charge) {
            self.barrier_charges += 1;
        }
        if self.has_rt(Rt::Ambush) && expired.iter().any(|m| m.restore_ambush) {
            self.ambush_active = true;
        }
    }

    pub fn synchronize_keyword_state(&mut self) {
        if !self.has_rt(Rt::Barrier) {
            self.barrier_charges = 0;
        }
        if !self.has_rt(Rt::Ambush) {
            self.ambush_active = false;
        }
        if self.summoned_this_turn {
            if self.has_rt(Rt::Storm) {
                self.can_attack = self.attacks_remaining > 0;
                self.rush_only = false;
            } else if self.has_rt(Rt::Rush) || self.evolved || self.super_evolved {
                self.can_attack = self.attacks_remaining > 0;
                self.rush_only = true;
            } else {
                self.can_attack = false;
                self.rush_only = false;
            }
        }
    }

    pub fn recompute_max(&mut self) {
        self.max_health = self.base_health + self.stat_modifiers.iter().map(|m| m.health_delta).sum::<i64>();
        if self.max_health < 1 {
            self.max_health = 1;
        }
    }
    pub fn recompute_attack(&mut self) {
        self.attack = self.base_attack + self.stat_modifiers.iter().map(|m| m.attack_delta).sum::<i64>();
        if self.attack < 0 {
            self.attack = 0;
        }
    }

    pub fn set_stats(&mut self, attack: Option<i64>, health: Option<i64>) {
        if attack.is_none() && health.is_none() {
            return;
        }
        let mut remaining = Vec::with_capacity(self.stat_modifiers.len());
        for m in &self.stat_modifiers {
            let mut adj = m.clone();
            if attack.is_some() {
                adj.attack_delta = 0;
            }
            if health.is_some() {
                adj.health_delta = 0;
            }
            if adj.attack_delta != 0 || adj.health_delta != 0 {
                remaining.push(adj);
            }
        }
        self.stat_modifiers = remaining;
        if let Some(a) = attack {
            self.base_attack = a.max(0);
        }
        if let Some(h) = health {
            self.base_health = h.max(1);
        }
        self.recompute_attack();
        self.recompute_max();
        if health.is_some() {
            self.health = self.max_health;
        }
    }

    pub fn add_stat_modifier(&mut self, m: StatModifier) {
        self.health += m.health_delta;
        self.stat_modifiers.push(m);
        self.recompute_attack();
        self.recompute_max();
    }

    pub fn expire_stat_modifiers(&mut self, duration: &'static str, player_index: i64) {
        let mut remaining = Vec::with_capacity(self.stat_modifiers.len());
        for m in std::mem::take(&mut self.stat_modifiers) {
            if &*m.duration == duration && m.expires_for_player == Some(player_index) {
                self.health -= m.health_delta;
            } else {
                remaining.push(m);
            }
        }
        self.stat_modifiers = remaining;
        self.recompute_attack();
        self.recompute_max();
        if self.health > self.max_health {
            self.health = self.max_health;
        }
    }

    pub fn has_guard(&self) -> bool {
        self.has_rt(Rt::Ward)
    }
    pub fn has_intimidate(&self) -> bool {
        self.has_rt(Rt::Intimidate)
    }
    pub fn has_aura(&self) -> bool {
        self.has_rt(Rt::Aura)
    }
    /// Undead tribe (亡者, tribe_id = 6) granted by Reanimate in addition to printed tribe.
    #[inline]
    pub fn has_tribe_id(&self, tribe_id: i64) -> bool {
        self.definition.tribe_id == tribe_id || (self.origin == CardOrigin::Reanimated && tribe_id == 6)
    }
    #[inline]
    pub fn has_tribe_name(&self, tribe_name: &str) -> bool {
        &*self.definition.tribe_name == tribe_name || (self.origin == CardOrigin::Reanimated && tribe_name == "亡者")
    }
    pub fn can_attack_leader(&self) -> bool {
        if self.attack_restrictions.iter().any(|r| {
            matches!(r.restriction, AttackRestriction::CannotAttack | AttackRestriction::CannotAttackLeader)
        }) {
            return false;
        }
        self.can_attack && !self.rush_only
    }
    pub fn can_attack_units(&self) -> bool {
        if !self.can_attack {
            return false;
        }
        !self.attack_restrictions.iter().any(|r| {
            matches!(r.restriction, AttackRestriction::CannotAttack | AttackRestriction::CannotAttackUnits)
        })
    }
    pub fn cannot_be_enemy_targeted(&self) -> bool {
        self.has_aura()
            || self
                .targeting_restrictions
                .iter()
                .any(|r| r.restriction == TargetingRestriction::CannotBeTargetedByEnemyEffects)
    }
    pub fn forces_enemy_ability_target(&self) -> bool {
        self.targeting_restrictions.iter().any(|r| r.restriction == TargetingRestriction::ForcesEnemyAbilityTarget)
    }
    pub fn add_attack_restriction(&mut self, r: AttackRestriction, duration: &'static str, expires_for_player: Option<i64>) {
        self.attack_restrictions.push(AttackRestrictionModifier { restriction: r, duration, expires_for_player });
    }
    pub fn remove_attack_restriction(&mut self, r: AttackRestriction) {
        self.attack_restrictions.retain(|x| x.restriction != r);
    }
    pub fn expire_attack_restrictions(&mut self, duration: &'static str, player_index: i64) {
        self.attack_restrictions
            .retain(|r| !(&*r.duration == duration && r.expires_for_player == Some(player_index)));
    }
    pub fn add_targeting_restriction(&mut self, r: TargetingRestriction, duration: &'static str, expires_for_player: Option<i64>) {
        self.targeting_restrictions.push(TargetingRestrictionModifier { restriction: r, duration, expires_for_player });
    }
    pub fn remove_targeting_restriction(&mut self, r: TargetingRestriction) {
        self.targeting_restrictions.retain(|x| x.restriction != r);
    }
    pub fn expire_targeting_restrictions(&mut self, duration: &'static str, player_index: i64) {
        self.targeting_restrictions
            .retain(|r| !(&*r.duration == duration && r.expires_for_player == Some(player_index)));
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Amulet {
    /// Python object identity (not part of the fingerprint).
    pub oid: u64,
    pub definition: Card,
    pub entity_id: i64,
    pub origin: CardOrigin,
    pub source_origin: Option<CardOrigin>,
    pub fused_material_ids: Vec<i64>,
    pub countdown: Option<i64>,
    pub play_mode_id: Option<Str>,
    pub earth_sigil_count: i64,
    pub clue_count: i64,
    pub entered_turn: i64,
    pub activated_turn: Option<i64>,
    pub pending_destroy: bool,
}

impl Amulet {
    pub fn with_oid(mut self, oid: u64) -> Self {
        self.oid = oid;
        self
    }
    pub fn new(definition: Card, entity_id: i64, origin: CardOrigin) -> Amulet {
        Amulet {
            oid: 0,
            definition,
            entity_id,
            origin,
            source_origin: None,
            fused_material_ids: vec![],
            countdown: None,
            play_mode_id: None,
            earth_sigil_count: 0,
            clue_count: 0,
            entered_turn: 0,
            activated_turn: None,
            pending_destroy: false,
        }
    }
    pub fn effective_base_cost(&self) -> i64 {
        if let Some(mid) = &self.play_mode_id {
            if let Some(m) = crate::bundle::bundle()
                .modes_for(self.definition.card_id)
                .iter()
                .find(|m| m.mode_id == *mid)
            {
                return m.cost;
            }
        }
        self.definition.cost
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum BoardCard {
    Unit(Unit),
    Amulet(Amulet),
}


impl BoardCard {
    #[inline]
    pub fn oid(&self) -> u64 {
        match self {
            BoardCard::Unit(u) => u.oid,
            BoardCard::Amulet(a) => a.oid,
        }
    }
    #[inline]
    pub fn entity_id(&self) -> i64 {
        match self {
            BoardCard::Unit(u) => u.entity_id,
            BoardCard::Amulet(a) => a.entity_id,
        }
    }
    #[inline]
    pub fn definition(&self) -> Card {
        match self {
            BoardCard::Unit(u) => u.definition,
            BoardCard::Amulet(a) => a.definition,
        }
    }
    #[inline]
    pub fn effective_card_type(&self) -> &'static str {
        match self {
            BoardCard::Unit(_) => "随从",
            BoardCard::Amulet(_) => "护符",
        }
    }
    #[inline]
    pub fn effective_base_cost(&self) -> i64 {
        match self {
            BoardCard::Unit(u) => u.definition.cost,
            BoardCard::Amulet(a) => a.effective_base_cost(),
        }
    }
    pub fn origin(&self) -> CardOrigin {
        match self {
            BoardCard::Unit(u) => u.origin,
            BoardCard::Amulet(a) => a.origin,
        }
    }
    pub fn source_origin(&self) -> Option<CardOrigin> {
        match self {
            BoardCard::Unit(u) => u.source_origin,
            BoardCard::Amulet(a) => a.source_origin,
        }
    }
    pub fn fused_material_ids(&self) -> &Vec<i64> {
        match self {
            BoardCard::Unit(u) => &u.fused_material_ids,
            BoardCard::Amulet(a) => &a.fused_material_ids,
        }
    }
    pub fn fused_material_ids_mut(&mut self) -> &mut Vec<i64> {
        match self {
            BoardCard::Unit(u) => &mut u.fused_material_ids,
            BoardCard::Amulet(a) => &mut a.fused_material_ids,
        }
    }
    #[inline]
    pub fn is_unit(&self) -> bool {
        matches!(self, BoardCard::Unit(_))
    }
    #[inline]
    pub fn as_unit(&self) -> Option<&Unit> {
        match self {
            BoardCard::Unit(u) => Some(u),
            _ => None,
        }
    }
    #[inline]
    pub fn as_unit_mut(&mut self) -> Option<&mut Unit> {
        match self {
            BoardCard::Unit(u) => Some(u),
            _ => None,
        }
    }
    #[inline]
    pub fn as_amulet(&self) -> Option<&Amulet> {
        match self {
            BoardCard::Amulet(a) => Some(a),
            _ => None,
        }
    }
    #[inline]
    pub fn as_amulet_mut(&mut self) -> Option<&mut Amulet> {
        match self {
            BoardCard::Amulet(a) => Some(a),
            _ => None,
        }
    }
    /// `getattr(entity, "has_keyword")` semantics (amulets lack it).
    pub fn has_keyword(&self, kw: &str) -> Option<bool> {
        self.as_unit().map(|u| u.has_keyword(kw))
    }
}

// ---------------------------------------------------------------- emblems / faith

#[derive(Clone, Debug)]
pub struct EmblemInstance {
    pub emblem_id: Str,
    pub definition: &'static EmblemDefinition,
    pub entity_id: i64,
    pub controller: i64,
    pub created_sequence: i64,
    pub countdown: Option<i64>,
    pub countdown_before: Option<i64>,
    /// dict[int, int] in insertion order.
    pub activation_counts: Vec<(i64, i64)>,
    pub random_choice_history: Vec<(Str, Vec<i64>)>,
    pub once_per_turn_used: Vec<i64>,
}

impl EmblemInstance {
    pub fn is_permanent(&self) -> bool {
        self.countdown.is_none() && self.definition.countdown.is_none()
    }
    pub fn source_card_id(&self) -> i64 {
        self.definition.source_card_id
    }
    /// `activation_counts.get(trigger_index, 0)`.
    pub fn activation_count(&self, trigger_index: usize) -> i64 {
        self.activation_counts.iter().find(|(k, _)| *k == trigger_index as i64).map_or(0, |(_, v)| *v)
    }
    pub fn can_activate(&self, trigger_index: usize) -> bool {
        let tr = &self.definition.triggers[trigger_index];
        if tr.once_per_turn && self.once_per_turn_used.contains(&(trigger_index as i64)) {
            return false;
        }
        if let Some(maxa) = tr.max_activations {
            let cur = self.activation_counts.iter().find(|(k, _)| *k == trigger_index as i64).map_or(0, |(_, v)| *v);
            if cur >= maxa {
                return false;
            }
        }
        true
    }
    pub fn record_activation(&mut self, trigger_index: usize) {
        let ti = trigger_index as i64;
        if let Some(e) = self.activation_counts.iter_mut().find(|(k, _)| *k == ti) {
            e.1 += 1;
        } else {
            self.activation_counts.push((ti, 1));
        }
        if self.definition.triggers[trigger_index].once_per_turn && !self.once_per_turn_used.contains(&ti) {
            self.once_per_turn_used.push(ti);
        }
    }
    pub fn undo_activation(&mut self, trigger_index: usize) {
        let ti = trigger_index as i64;
        if let Some(pos) = self.activation_counts.iter().position(|(k, _)| *k == ti) {
            if self.activation_counts[pos].1 > 1 {
                self.activation_counts[pos].1 -= 1;
            } else {
                self.activation_counts.remove(pos);
            }
        }
        if self.definition.triggers[trigger_index].once_per_turn {
            self.once_per_turn_used.retain(|&x| x != ti);
        }
    }
    pub fn reset_turn_limits(&mut self) {
        self.once_per_turn_used.clear();
    }
}

#[derive(Clone, Debug)]
pub struct FaithGrantedAbility {
    pub ability_id: Str,
    pub trigger: FaithTrigger,
    pub operations: Ops,
    pub granted_sequence: i64,
}

#[derive(Clone, Debug)]
pub struct FaithInstance {
    pub definition: &'static FaithDefinition,
    pub entity_id: i64,
    pub controller: i64,
    pub created_sequence: i64,
    pub value: i64,
    pub granted_abilities: Vec<FaithGrantedAbility>,
    pub next_granted_ability_sequence: i64,
    pub mode_selection_bonus: i64,
}

impl FaithInstance {
    pub fn faith_id(&self) -> &Str {
        &self.definition.faith_id
    }
    pub fn source_card_id(&self) -> i64 {
        self.definition.source_card_id
    }
}

// ---------------------------------------------------------------- players / game

/// Copy-on-write list for append-mostly match history: cloning a state shares
/// it; the first mutation after a clone copies it once.
pub type Hist<T> = std::sync::Arc<Vec<T>>;

/// One publicly visible card event (observation history only; never part of
/// the fingerprint and never touches the RNG).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PubCard {
    pub owner: u8,
    /// 1 played, 2 discarded, 3 token added to hand, 4 returned to hand,
    /// 5 banished from the board.
    pub kind: u8,
    pub turn: u8,
    /// Dense bundle index + 1.
    pub card: u16,
}

#[inline]
pub fn hist_mut<T: Clone>(h: &mut Hist<T>) -> &mut Vec<T> {
    std::sync::Arc::make_mut(h)
}

#[derive(Clone, Debug)]
pub struct PlayerState {
    pub deck: Vec<DeckEntry>,
    pub class_id: i64,
    pub class_name: Str,
    pub hand: Vec<HandCard>,
    pub hand_entity_ids: Vec<i64>,
    pub board: Vec<BoardCard>,
    pub graveyard: Hist<GraveyardCard>,
    pub banished: Vec<Card>,
    pub emblems: Vec<EmblemInstance>,
    pub faiths: Vec<FaithInstance>,
    pub fusion_materials: Vec<FusionMaterial>,
    pub health: i64,
    pub max_health: i64,
    pub max_mana: i64,
    pub mana: i64,
    pub extra_pp_available: bool,
    pub extra_pp_uses: i64,
    pub extra_pp_refresh_done: bool,
    pub extra_pp_active_turn: Option<i64>,
    pub extra_pp_pending: bool,
    pub fatigue: i64,
    pub empty_deck_outcome: EmptyDeckOutcome,
    pub evolution_points: i64,
    pub super_evolution_points: i64,
    pub turns_started: i64,
    pub evolved_this_turn: bool,
    pub super_evolved_this_turn: bool,
    pub followers_evolved_this_match: i64,
    pub cards_played_this_turn: i64,
    pub follower_attacks_this_turn: i64,
    pub followers_destroyed_this_turn: i64,
    pub cards_used_this_turn: Vec<Card>,
    pub attackers_this_turn: Vec<Card>,
    pub amulets_activated_this_turn: Vec<Card>,
    pub follower_leader_attacks_this_turn: i64,
    pub follower_leader_attacks_last_turn: i64,
    /// Cards played this match (not fingerprinted upstream).
    pub played_cards: Hist<Card>,
    /// Effective base cost of each played card (e.g. Accelerate/Crystallize mode cost), parallel to `played_cards`.
    pub played_card_base_costs: Hist<i64>,
    pub cooperation: i64,
    pub shadows: i64,
    pub leader_barrier_charges: i64,
    pub leader_damage_modifiers: Vec<LeaderDamageModifier>,
    pub next_graveyard_sequence: i64,
    pub next_emblem_sequence: i64,
    pub next_faith_sequence: i64,
    pub next_fusion_sequence: i64,
}

pub fn reached_name_limit(history: &[Card], card: Card) -> bool {
    history.len() >= 20 && history.iter().filter(|c| c.name == card.name).take(20).count() == 20
}

impl PlayerState {
    pub fn new(deck: Vec<DeckEntry>, class_id: i64, class_name: Str) -> Self {
        PlayerState {
            deck,
            class_id,
            class_name,
            hand: vec![],
            hand_entity_ids: vec![],
            board: vec![],
            graveyard: Default::default(),
            banished: vec![],
            emblems: vec![],
            faiths: vec![],
            fusion_materials: vec![],
            health: 20,
            max_health: 20,
            max_mana: 0,
            mana: 0,
            extra_pp_available: false,
            extra_pp_uses: 0,
            extra_pp_refresh_done: false,
            extra_pp_active_turn: None,
            extra_pp_pending: false,
            fatigue: 0,
            empty_deck_outcome: EmptyDeckOutcome::Defeat,
            evolution_points: 2,
            super_evolution_points: 2,
            turns_started: 0,
            evolved_this_turn: false,
            super_evolved_this_turn: false,
            followers_evolved_this_match: 0,
            cards_played_this_turn: 0,
            follower_attacks_this_turn: 0,
            followers_destroyed_this_turn: 0,
            cards_used_this_turn: vec![],
            attackers_this_turn: vec![],
            amulets_activated_this_turn: vec![],
            follower_leader_attacks_this_turn: 0,
            follower_leader_attacks_last_turn: 0,
            played_cards: Default::default(),
            played_card_base_costs: Default::default(),
            cooperation: 0,
            shadows: 0,
            leader_barrier_charges: 0,
            leader_damage_modifiers: vec![],
            next_graveyard_sequence: 1,
            next_emblem_sequence: 1,
            next_faith_sequence: 1,
            next_fusion_sequence: 1,
        }
    }
    pub fn add_shadows(&mut self, amount: i64) {
        assert!(amount >= 0, "shadows increase must be non-negative");
        self.shadows += amount;
    }
    pub fn consume_shadows(&mut self, amount: i64) -> bool {
        assert!(amount >= 0);
        if self.shadows < amount {
            return false;
        }
        self.shadows -= amount;
        true
    }
    pub fn add_cooperation(&mut self, amount: i64) {
        assert!(amount >= 0);
        self.cooperation += amount;
    }
    pub fn add_combo(&mut self, amount: i64) {
        assert!(amount >= 0);
        self.cards_played_this_turn += amount;
    }
    pub fn expire_leader_damage_modifiers(&mut self, duration: &'static str, player_index: i64) {
        self.leader_damage_modifiers
            .retain(|m| !(&*m.duration == duration && m.expires_for_player == Some(player_index)));
    }
    pub fn earth_sigils(&self) -> i64 {
        self.board.iter().filter_map(|e| e.as_amulet()).map(|a| a.earth_sigil_count).sum()
    }
    pub fn clues(&self) -> i64 {
        self.board.iter().filter_map(|e| e.as_amulet()).map(|a| a.clue_count).sum()
    }
}

// ---------------------------------------------------------------- commands / choices / events

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Command {
    EndTurn { player_index: i64 },
    PlayCard { player_index: i64, hand_index: i64, mode_id: Str },
    Attack { player_index: i64, attacker_id: i64, target_id: Option<i64> },
    Evolve { player_index: i64, unit_id: i64 },
    SuperEvolve { player_index: i64, unit_id: i64 },
    Choose { player_index: i64, option_id: Str },
    BeginFusion { player_index: i64, fusion_entity_id: i64 },
    ActivateAmulet { player_index: i64, amulet_id: i64 },
    UseExtraPP { player_index: i64 },
}

impl Command {
    pub fn player_index(&self) -> i64 {
        match self {
            Command::EndTurn { player_index }
            | Command::PlayCard { player_index, .. }
            | Command::Attack { player_index, .. }
            | Command::Evolve { player_index, .. }
            | Command::SuperEvolve { player_index, .. }
            | Command::Choose { player_index, .. }
            | Command::BeginFusion { player_index, .. }
            | Command::ActivateAmulet { player_index, .. }
            | Command::UseExtraPP { player_index } => *player_index,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ChoiceOption {
    pub option_id: Str,
    pub label: Str,
    pub entity_id: Option<i64>,
    pub leader_player_index: Option<i64>,
}

impl ChoiceOption {
    pub fn simple(option_id: impl Into<Str>, label: impl Into<Str>) -> Self {
        ChoiceOption { option_id: option_id.into(), label: label.into(), entity_id: None, leader_player_index: None }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ChoiceRequest {
    pub player_index: i64,
    pub prompt: Str,
    pub options: Vec<ChoiceOption>,
    pub continuation_id: Str,
    pub choice_kind: ChoiceKind,
    pub request_id: i64,
    pub target_count: i64,
    pub allow_duplicate_targets: bool,
    pub selected_options: Vec<ChoiceOption>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct GameEvent {
    pub etype: EventType,
    pub player_index: i64,
    pub source_id: Option<i64>,
    pub target_id: Option<i64>,
    pub amount: i64,
    pub metadata: crate::val::Dict,
    pub listener_sources: Option<Vec<(i64, Str, i64, i64)>>,
    pub emblem_sources: Option<Vec<(i64, i64)>>,
}

impl GameEvent {
    pub fn new(etype: EventType, player_index: i64) -> Self {
        GameEvent {
            etype,
            player_index,
            source_id: None,
            target_id: None,
            amount: 0,
            metadata: crate::val::Dict::new(),
            listener_sources: None,
            emblem_sources: None,
        }
    }
}

// ---------------------------------------------------------------- effect frames

#[derive(Clone, Debug, PartialEq)]
pub struct BoundTargetSnapshot {
    pub entity_id: i64,
    pub controller: i64,
    pub zone: Str,
    pub card_id: i64,
    pub card_type: Str,
    pub card_name: Str,
    pub cost: i64,
    pub definition: Card,
    pub attack: Option<i64>,
}

impl PartialEq for crate::bundle::CardDef {
    fn eq(&self, other: &Self) -> bool {
        std::ptr::eq(self, other)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct SourceStateSnapshot {
    pub entity_id: i64,
    pub controller: i64,
    pub card_id: i64,
    pub card_type: Str,
    pub attack: Option<i64>,
    pub health: Option<i64>,
    pub evolved: bool,
    pub super_evolved: bool,
    pub effective_keywords: Vec<&'static str>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct EffectFrame {
    /// Stable handle (not part of upstream state / fingerprint).
    pub fid: u64,
    pub controller: i64,
    pub source_card_id: i64,
    pub source_name: Str,
    pub source_entity_id: Option<i64>,
    pub source_card: Card,
    pub operations: Ops,
    pub source_snapshot: Option<SourceStateSnapshot>,
    pub source_spellboost_count: i64,
    pub source_cost: i64,
    pub distributed_value: i64,
    pub fusion_materials: Vec<FusionMaterial>,
    pub label: Str,
    pub next_index: i64,
    pub pending_target_id: Option<i64>,
    pub pending_target_ids: Vec<i64>,
    pub move_source_to_graveyard: bool,
    pub all_target_ids: Vec<i64>,
    pub all_target_index: i64,
    pub defer_stabilize: bool,
    pub auto_resolve_choices: bool,
    pub hand_source_entity_id: Option<i64>,
    pub hand_source_origin: Option<CardOrigin>,
    pub hand_source_origin_parent: Option<CardOrigin>,
    /// dict[str, tuple[int, ...]] in insertion order.
    pub target_bindings: Vec<(Str, Vec<i64>)>,
    pub target_binding_operations: Vec<(Str, OpRef)>,
    pub target_binding_snapshots: Vec<(Str, Vec<BoundTargetSnapshot>)>,
    pub decision_meta: crate::val::Dict,
    pub emblem_batch_id: Option<i64>,
    pub emblem_activation_owner: Option<i64>,
    pub emblem_activation_entity_id: Option<i64>,
    pub emblem_activation_trigger_index: Option<i64>,
    pub listener_batch_id: Option<i64>,
    pub listener_activation_owner: Option<i64>,
    pub listener_activation_zone: Option<Str>,
    pub listener_activation_entity_id: Option<i64>,
    pub listener_activation_card_id: Option<i64>,
    pub listener_activation_definition_index: Option<i64>,
    pub listener_activation_count: i64,
    pub event_source_entity_id: Option<i64>,
    pub event_source_base_cost: Option<i64>,
    pub attack_target_entity_id: Option<i64>,
    /// `event_source_object`: the listener event's `source` object (live or
    /// departed board object), set on listener frames only.
    pub event_source_object: Option<crate::val::ObjRef>,
    pub emblem_expiration_batch_id: Option<i64>,
    pub expiring_emblem_owner: Option<i64>,
    pub expiring_emblem_entity_id: Option<i64>,
    pub amulet_activation: bool,
    /// Events held back until this frame finishes (a played follower's
    /// CardPlayed / FollowerSummoned wait for its fanfare: fanfare resolves first).
    pub deferred_events: Vec<GameEvent>,
    /// Set on the fanfare frame of a follower played from hand (inherited by
    /// its sub-frames): real-client verified (V07a/V07b) that Rally checks in a
    /// played follower's fanfare evaluate against the pre-play Rally count,
    /// excluding both the follower itself and copies summoned during its fanfare.
    pub rally_override: Option<i64>,
}

impl EffectFrame {
    pub fn new(controller: i64, source_card: Card, source_entity_id: Option<i64>, operations: Ops) -> Self {
        EffectFrame {
            fid: 0,
            controller,
            source_card_id: source_card.card_id,
            source_name: source_card.name.clone(),
            source_entity_id,
            source_card,
            operations,
            source_snapshot: None,
            source_spellboost_count: 0,
            source_cost: 0,
            distributed_value: 0,
            fusion_materials: vec![],
            label: "效果".into(),
            next_index: 0,
            pending_target_id: None,
            pending_target_ids: vec![],
            move_source_to_graveyard: false,
            all_target_ids: vec![],
            all_target_index: 0,
            defer_stabilize: false,
            auto_resolve_choices: false,
            hand_source_entity_id: None,
            hand_source_origin: None,
            hand_source_origin_parent: None,
            target_bindings: vec![],
            target_binding_operations: vec![],
            target_binding_snapshots: vec![],
            decision_meta: crate::val::Dict::new(),
            emblem_batch_id: None,
            emblem_activation_owner: None,
            emblem_activation_entity_id: None,
            emblem_activation_trigger_index: None,
            listener_batch_id: None,
            listener_activation_owner: None,
            listener_activation_zone: None,
            listener_activation_entity_id: None,
            listener_activation_card_id: None,
            listener_activation_definition_index: None,
            listener_activation_count: 0,
            event_source_entity_id: None,
            event_source_base_cost: None,
            attack_target_entity_id: None,
            event_source_object: None,
            emblem_expiration_batch_id: None,
            expiring_emblem_owner: None,
            expiring_emblem_entity_id: None,
            amulet_activation: false,
            deferred_events: vec![],
            rally_override: None,
        }
    }
    pub fn binding_snapshots(&self, key: &str) -> Option<&Vec<BoundTargetSnapshot>> {
        self.target_binding_snapshots.iter().find(|(k, _)| &**k == key).map(|(_, v)| v)
    }
    pub fn binding_ids(&self, key: &str) -> Option<&Vec<i64>> {
        self.target_bindings.iter().find(|(k, _)| &**k == key).map(|(_, v)| v)
    }
}

#[derive(Clone, Debug)]
pub struct GameState {
    pub players: [PlayerState; 2],
    pub active_player: i64,
    pub first_player: i64,
    pub mulligan_completed: [bool; 2],
    pub turn: i64,
    pub phase: Phase,
    pub winner: Option<i64>,
    pub event_queue: VecDeque<GameEvent>,
    pub pending_choice: Option<ChoiceRequest>,
    pub effect_stack: Vec<EffectFrame>,
    pub death_queue: Hist<DeathBatch>,
    pub resolution_steps: i64,
    pub next_entity_id: i64,
    pub destroyed_followers: Hist<DestroyedFollowerRecord>,
    pub destroyed_amulets: Hist<DestroyedAmuletRecord>,
    pub follower_entries: Hist<FollowerEntryRecord>,
    /// dict[(int,int,int), int] in insertion order.
    pub listener_activation_counts: Vec<((i64, i64, i64), i64)>,
    pub listener_once_per_turn_used: Vec<(i64, i64, i64)>,
    pub next_death_sequence: i64,
    pub next_follower_entry_sequence: i64,
}

impl GameState {
    pub fn empty() -> Self {
        GameState {
            players: [PlayerState::new(vec![], 0, "".into()), PlayerState::new(vec![], 0, "".into())],
            active_player: 0,
            first_player: 0,
            mulligan_completed: [false, false],
            turn: 1,
            phase: Phase::Main,
            winner: None,
            event_queue: VecDeque::new(),
            pending_choice: None,
            effect_stack: vec![],
            death_queue: Default::default(),
            resolution_steps: 0,
            next_entity_id: 1,
            destroyed_followers: Default::default(),
            destroyed_amulets: Default::default(),
            follower_entries: Default::default(),
            listener_activation_counts: vec![],
            listener_once_per_turn_used: vec![],
            next_death_sequence: 1,
            next_follower_entry_sequence: 1,
        }
    }
    pub fn terminated(&self) -> bool {
        self.phase == Phase::Finished
    }
    pub fn allocate_entity_id(&mut self) -> i64 {
        let id = self.next_entity_id;
        self.next_entity_id += 1;
        id
    }
}
