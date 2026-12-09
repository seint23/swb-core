//! Immutable rule data, mirroring upstream dataclasses field-for-field
//! (`effects.py`, `card_rules.py`, `emblem.py`, `faith.py`, `listeners.py`,
//! `play_modes.py`, `union_burst.py`).

use serde::Deserialize;

use crate::str_enum;

pub use crate::refs::{OpRef, Ops, Str};

pub fn empty_ops() -> Ops {
    Ops::S(&[])
}

str_enum!(ConditionType {
    Always = "always",
    All = "all",
    Any = "any",
    Not = "not",
    ControllerHealthAtMost = "controller_health_at_most",
    ControllerHealthAtLeast = "controller_health_at_least",
    ControllerHealthGreaterThanOpponent = "controller_health_greater_than_opponent",
    OpponentHealthAtMost = "opponent_health_at_most",
    OpponentHealthAtLeast = "opponent_health_at_least",
    ControllerBoardCountAtLeast = "controller_board_count_at_least",
    OpponentBoardCountAtLeast = "opponent_board_count_at_least",
    ControllerBoardHas = "controller_board_has",
    OpponentBoardHas = "opponent_board_has",
    ControllerHandCountAtLeast = "controller_hand_count_at_least",
    ControllerHandTopBaseCostSumGreaterThanOpponent = "controller_hand_top_base_cost_sum_greater_than_opponent",
    ControllerHandSameCurrentCostCountAtLeast = "controller_hand_same_current_cost_count_at_least",
    ControllerMaxManaAtLeast = "controller_max_mana_at_least",
    OpponentMaxManaAtLeast = "opponent_max_mana_at_least",
    ControllerDeckHasNoDuplicates = "controller_deck_has_no_duplicates",
    TargetAttackAtMost = "target_attack_at_most",
    TargetAttackAtLeast = "target_attack_at_least",
    TargetHealthAtMost = "target_health_at_most",
    TargetHealthAtLeast = "target_health_at_least",
    SourceEvolved = "source_evolved",
    SourceSuperEvolved = "source_super_evolved",
    SourceHealthAtMost = "source_health_at_most",
    SourceHealthAtLeast = "source_health_at_least",
    SourceHasKeyword = "source_has_keyword",
    SourceCardTypeIs = "source_card_type_is",
    TargetHasKeyword = "target_has_keyword",
    TargetIsOwn = "target_is_own",
    TargetCardTypeIs = "target_card_type_is",
    ControllerShadowsAtLeast = "controller_shadows_at_least",
    OpponentShadowsAtLeast = "opponent_shadows_at_least",
    ControllerCooperationAtLeast = "controller_cooperation_at_least",
    OpponentCooperationAtLeast = "opponent_cooperation_at_least",
    ControllerOverflow = "controller_overflow",
    OpponentOverflow = "opponent_overflow",
    ControllerComboAtLeast = "controller_combo_at_least",
    OpponentComboAtLeast = "opponent_combo_at_least",
    ControllerFollowerAttacksThisTurnAtMost = "controller_follower_attacks_this_turn_at_most",
    ControllerEarthSigilsAtLeast = "controller_earth_sigils_at_least",
    OpponentEarthSigilsAtLeast = "opponent_earth_sigils_at_least",
    ControllerEvolutionsThisMatchAtLeast = "controller_evolutions_this_match_at_least",
    OpponentEvolutionsThisMatchAtLeast = "opponent_evolutions_this_match_at_least",
    ControllerSuperEvolutionUnlocked = "controller_super_evolution_unlocked",
    OpponentSuperEvolutionUnlocked = "opponent_super_evolution_unlocked",
    SourceFusionCountAtLeast = "source_fusion_count_at_least",
    SourceSpellboostCountAtLeast = "source_spellboost_count_at_least",
    SourceCostEquals = "source_cost_equals",
    AttackTargetExists = "attack_target_exists",
    ControllerEnteredFollowerDistinctCountAtLeast = "controller_entered_follower_distinct_count_at_least",
    ControllerEnteredFollowerCountAtLeast = "controller_entered_follower_count_at_least",
    BoardHasOtherCardWithEventSourceBaseCost = "board_has_other_card_with_event_source_base_cost",
    ListenerActivationCountEquals = "listener_activation_count_equals",
    Compare = "compare",
    TargetHasLastWords = "target_has_last_words",
});

str_enum!(ExprType {
    Constant = "constant",
    Add = "add",
    Subtract = "subtract",
    Negate = "negate",
    Multiply = "multiply",
    Min = "min",
    Max = "max",
    ControllerBoardCount = "controller_board_count",
    OpponentBoardCount = "opponent_board_count",
    ControllerHandCount = "controller_hand_count",
    ControllerEmblemCount = "controller_emblem_count",
    SourceFusionDistinctNameCount = "source_fusion_distinct_name_count",
    SourceSpellboostCount = "source_spellboost_count",
    SourceCost = "source_cost",
    BoundCardCost = "bound_card_cost",
    BoundCardAttack = "bound_card_attack",
    BoundTargetHealth = "bound_target_health",
    BoundTargetCount = "bound_target_count",
    SourceAttack = "source_attack",
    SourceHealth = "source_health",
    SourceMissingHealth = "source_missing_health",
    TargetAttack = "target_attack",
    TargetHealth = "target_health",
    ControllerShadows = "controller_shadows",
    OpponentShadows = "opponent_shadows",
    ControllerCooperation = "controller_cooperation",
    OpponentCooperation = "opponent_cooperation",
    ControllerOverflow = "controller_overflow",
    OpponentOverflow = "opponent_overflow",
    ControllerCombo = "controller_combo",
    OpponentCombo = "opponent_combo",
    ControllerEarthSigils = "controller_earth_sigils",
    OpponentEarthSigils = "opponent_earth_sigils",
    ControllerClues = "controller_clues",
    OpponentClues = "opponent_clues",
    ControllerAmuletsActivatedThisTurn = "controller_amulets_activated_this_turn",
    ControllerFollowerLeaderAttacksLastTurn = "controller_follower_leader_attacks_last_turn",
    ControllerPlayedDistinctBaseCostCount = "controller_played_distinct_base_cost_count",
    OpponentLeaderMissingHealth = "opponent_leader_missing_health",
    ControllerDestroyedFollowerBaseAttackSumThisTurn = "controller_destroyed_follower_base_attack_sum_this_turn",
    ControllerDestroyedFollowerBaseHealthSumThisTurn = "controller_destroyed_follower_base_health_sum_this_turn",
    ControllerEnteredFollowerDistinctCount = "controller_entered_follower_distinct_count",
    ControllerEnteredFollowerCount = "controller_entered_follower_count",
    DistributedValue = "distributed_value",
});

str_enum!(EffectKind {
    SelectTargets = "select_targets",
    Draw = "draw",
    DrawFiltered = "draw_filtered",
    HealLeader = "heal_leader",
    HealUnit = "heal_unit",
    HealUnitAndLeader = "heal_unit_and_leader",
    DamageLeader = "damage_leader",
    DamageUnit = "damage_unit",
    DistributeDamage = "distribute_damage",
    RestoreMana = "restore_mana",
    RestoreEvolutionPoints = "restore_evolution_points",
    RestoreSuperEvolutionPoints = "restore_super_evolution_points",
    ChangeMaxMana = "change_max_mana",
    BuffUnit = "buff_unit",
    BuffHandCard = "buff_hand_card",
    SwapStats = "swap_stats",
    BuffDeckCards = "buff_deck_cards",
    AddUnionBurstGauge = "add_union_burst_gauge",
    Summon = "summon",
    SummonCopy = "summon_copy",
    SummonSourceCard = "summon_source_card",
    SummonEventSourceCopy = "summon_event_source_copy",
    SummonDestroyedFollowers = "summon_destroyed_followers",
    CopyDestroyedFollowersToDeck = "copy_destroyed_followers_to_deck",
    SummonExactCopy = "summon_exact_copy",
    SummonHandCopy = "summon_hand_copy",
    SummonFromHand = "summon_from_hand",
    SummonFromDeck = "summon_from_deck",
    SummonDestroyedAmulets = "summon_destroyed_amulets",
    Destroy = "destroy",
    Banish = "banish",
    BanishSameName = "banish_same_name",
    DestroySameName = "destroy_same_name",
    BanishHand = "banish_hand",
    BanishDeckFiltered = "banish_deck_filtered",
    AddCard = "add_card",
    AddCardToDeck = "add_card_to_deck",
    CopyToHand = "copy_to_hand",
    CopyDestroyedFollowersToHand = "copy_destroyed_followers_to_hand",
    AddKeyword = "add_keyword",
    AddRandomKeywords = "add_random_keywords",
    GrantLastWords = "grant_last_words",
    GrantEffectDestroyImmunity = "grant_effect_destroy_immunity",
    RemoveKeyword = "remove_keyword",
    RemoveAllAbilities = "remove_all_abilities",
    RemoveLastWords = "remove_last_words",
    GrantAttacksPerTurn = "grant_attacks_per_turn",
    GrantTurnEndAbility = "grant_turn_end_ability",
    GrantTurnEndDestroy = "grant_turn_end_destroy",
    GrantTurnEndBanish = "grant_turn_end_banish",
    AddLeaderBarrier = "add_leader_barrier",
    AddLeaderDamageModifier = "add_leader_damage_modifier",
    ChangeCost = "change_cost",
    ChangeDeckCost = "change_deck_cost",
    BanishDeckDuplicates = "banish_deck_duplicates",
    ReplaceDeck = "replace_deck",
    SetEmptyDeckOutcome = "set_empty_deck_outcome",
    SetLeaderMaxHealth = "set_leader_max_health",
    ChangeLeaderMaxHealth = "change_leader_max_health",
    Transform = "transform",
    TransformBoardFromRandomOwnDeck = "transform_board_from_random_own_deck",
    TransformDeckCards = "transform_deck_cards",
    TransformHandFromRandomEnemyDeck = "transform_hand_from_random_enemy_deck",
    CopyRandomEnemyDeckToHand = "copy_random_enemy_deck_to_hand",
    CopyLeftmostHandToHand = "copy_leftmost_hand_to_hand",
    GainEmblem = "gain_emblem",
    AddEmblem = "add_emblem",
    RemoveEmblem = "remove_emblem",
    RemoveAllEmblems = "remove_all_emblems",
    ReturnToHand = "return_to_hand",
    ReturnToDeck = "return_to_deck",
    RedrawHand = "redraw_hand",
    ReduceCountdown = "reduce_countdown",
    IncreaseCountdown = "increase_countdown",
    Discard = "discard",
    SetStats = "set_stats",
    EvolveUnit = "evolve_unit",
    SuperEvolveUnit = "super_evolve_unit",
    AddAttackRestriction = "add_attack_restriction",
    RemoveAttackRestriction = "remove_attack_restriction",
    AddTargetingRestriction = "add_targeting_restriction",
    RemoveTargetingRestriction = "remove_targeting_restriction",
    SpellboostHand = "spellboost_hand",
    AddCombo = "add_combo",
    AddShadows = "add_shadows",
    AddEarthSigils = "add_earth_sigils",
    ConsumeClues = "consume_clues",
    SpendMana = "spend_mana",
    EarthRite = "earth_rite",
    ConsumeFaith = "consume_faith",
    GrantFaithAbility = "grant_faith_ability",
    GrantFaithModeSelectionBonus = "grant_faith_mode_selection_bonus",
    Necromancy = "necromancy",
    Reanimate = "reanimate",
    ReturnFromGraveyardToHand = "return_from_graveyard_to_hand",
    SummonFromGraveyard = "summon_from_graveyard",
    BanishFromGraveyard = "banish_from_graveyard",
    Conditional = "conditional",
    ChooseOne = "choose_one",
    Optional = "optional",
    TargetExists = "target_exists",
    Repeat = "repeat",
    RandomChoice = "random_choice",
    RandomDistribute = "random_distribute",
    ReplaySourceFanfare = "replay_source_fanfare",
});

str_enum!(CandidateExtreme {
    Leftmost = "leftmost",
    HighestAttack = "highest_attack",
    LowestAttack = "lowest_attack",
    HighestHealth = "highest_health",
    LowestHealth = "lowest_health",
    LowestCost = "lowest_cost",
});

str_enum!(EmptyDeckOutcome { Defeat = "defeat", Victory = "victory" });

str_enum!(TargetKind {
    SelfTarget = "self",
    EmblemSelf = "emblem_self",
    EventSource = "event_source",
    AttackTarget = "attack_target",
    OwnLeader = "own_leader",
    EnemyLeader = "enemy_leader",
    OwnUnit = "own_unit",
    EnemyUnit = "enemy_unit",
    OwnUnitOrLeader = "own_unit_or_leader",
    EnemyUnitOrLeader = "enemy_unit_or_leader",
    AnyUnitOrLeader = "any_unit_or_leader",
    OwnBoard = "own_board",
    EnemyBoard = "enemy_board",
    AnyUnit = "any_unit",
    OwnAmulet = "own_amulet",
    EnemyAmulet = "enemy_amulet",
    AnyAmulet = "any_amulet",
    AnyBoard = "any_board",
    RandomOwnUnit = "random_own_unit",
    RandomEnemyUnit = "random_enemy_unit",
    RandomAnyUnit = "random_any_unit",
    RandomEnemyUnitOrLeader = "random_enemy_unit_or_leader",
    RandomAnyUnitOrLeader = "random_any_unit_or_leader",
    RandomOwnBoard = "random_own_board",
    RandomEnemyBoard = "random_enemy_board",
    AllOwnUnits = "all_own_units",
    AllEnemyUnits = "all_enemy_units",
    AllEnemyUnitsAndLeader = "all_enemy_units_and_leader",
    AllUnits = "all_units",
    AllOwnBoard = "all_own_board",
    AllEnemyBoard = "all_enemy_board",
    AllBoard = "all_board",
    AllOwnAmulets = "all_own_amulets",
    AllEnemyAmulets = "all_enemy_amulets",
    AllOwnEmblems = "all_own_emblems",
    AllLeaders = "all_leaders",
    OwnHand = "own_hand",
    RandomOwnHand = "random_own_hand",
    RandomEnemyHand = "random_enemy_hand",
    AllOwnHand = "all_own_hand",
    AllEnemyHand = "all_enemy_hand",
    PreviousTarget = "previous_target",
    OwnGraveyardCard = "own_graveyard_card",
    RandomOwnGraveyardCard = "random_own_graveyard_card",
    AllOwnGraveyardCards = "all_own_graveyard_cards",
});

str_enum!(ModifierDuration {
    Permanent = "permanent",
    UntilEndOfTurn = "until_end_of_turn",
    UntilStartOfNextTurn = "until_start_of_next_turn",
    UntilEndOfControllerTurn = "until_end_of_controller_turn",
    UntilEndOfOpponentTurn = "until_end_of_opponent_turn",
    UntilStartOfControllerNextTurn = "until_start_of_controller_next_turn",
    WhileSourceInPlay = "while_source_in_play",
});

str_enum!(LeaderDamageMode { Additive = "additive", SetZeroIfPositive = "set_zero_if_positive" });

str_enum!(TurnEndDestroyTiming { OwnerTurn = "owner_turn", OpponentTurn = "opponent_turn" });

str_enum!(CostChangeMode { Set = "set", Add = "add", Subtract = "subtract", HalveRoundUp = "halve_round_up" });

str_enum!(Trigger {
    Play = "play",
    Fanfare = "fanfare",
    LastWords = "last_words",
    Evolve = "evolve",
    SuperEvolve = "super_evolve",
    SelfEvolved = "self_evolved",
    SelfSuperEvolved = "self_super_evolved",
    Attack = "attack",
    Clash = "clash",
    TurnStart = "turn_start",
    TurnEnd = "turn_end",
    CountdownExpired = "countdown_expired",
    Invoke = "invoke",
    Activate = "activate",
    Discarded = "discarded",
    Banished = "banished",
});

str_enum!(EmblemStacking { Allow = "allow", Replace = "replace", Ignore = "ignore" });
str_enum!(TurnScope { OwnerTurn = "owner_turn", OpponentTurn = "opponent_turn", AnyTurn = "any_turn" });
str_enum!(EventScope { OwnerEvent = "owner_event", OpponentEvent = "opponent_event", AnyEvent = "any_event" });
str_enum!(EmblemPassive {
    SuppressFollowerFanfare = "suppress_follower_fanfare",
    SuppressFollowerEnhance = "suppress_follower_enhance",
    AutoEvolvePlayedFollowers = "auto_evolve_played_followers",
});
str_enum!(FaithTrigger {
    FollowerEvolved = "follower_evolved",
    FollowerSummoned = "follower_summoned",
    AmuletDestroyed = "amulet_destroyed",
    CardEnhanced = "card_enhanced",
    ModeSelected = "mode_selected",
});
str_enum!(ListenerZone { Board = "board", Hand = "hand", LeaderArea = "leader_area" });
str_enum!(SourceRelation { SelfRel = "self", Other = "other", Any = "any" });
str_enum!(UnionBurstKind { UnionBurst = "union_burst", SuperSkyboundArt = "super_skybound_art" });

str_enum!(EventType {
    TurnStarted = "turn_started",
    TurnEnded = "turn_ended",
    CardDrawn = "card_drawn",
    CardPlayed = "card_played",
    FollowerSummoned = "follower_summoned",
    AmuletEntered = "amulet_entered",
    SpellResolved = "spell_resolved",
    FollowerEvolved = "follower_evolved",
    FollowerSuperEvolved = "follower_super_evolved",
    SuperEvolutionAttackBonus = "super_evolution_attack_bonus",
    AttackDeclared = "attack_declared",
    CombatStarted = "combat_started",
    DamageDealt = "damage_dealt",
    DamageApplied = "damage_applied",
    FollowerDestroyed = "follower_destroyed",
    AmuletDestroyed = "amulet_destroyed",
    GameEnded = "game_ended",
    CardBanished = "card_banished",
    CardAddedToHand = "card_added_to_hand",
    CardAddedToDeck = "card_added_to_deck",
    CardReturnedToHand = "card_returned_to_hand",
    CardReturnedToDeck = "card_returned_to_deck",
    CardDiscarded = "card_discarded",
    DeathDetected = "death_detected",
    EntityLeftPlay = "entity_left_play",
    DeathBatchStart = "death_batch_start",
    DeathBatchEnd = "death_batch_end",
    LastWordsStart = "last_words_start",
    LastWordsComplete = "last_words_complete",
    DamagePrevented = "damage_prevented",
    BarrierConsumed = "barrier_consumed",
    BaneTriggered = "bane_triggered",
    DrainHealed = "drain_healed",
    LeaderHealed = "leader_healed",
    AmbushLost = "ambush_lost",
    Spellboosted = "spellboosted",
    GraveyardEntered = "graveyard_entered",
    ShadowsChanged = "shadows_changed",
    NecromancyActivated = "necromancy_activated",
    ReanimateResolved = "reanimate_resolved",
    GraveyardCardReturned = "graveyard_card_returned",
    GraveyardCardSummoned = "graveyard_card_summoned",
    GraveyardCardBanished = "graveyard_card_banished",
    CooperationChanged = "cooperation_changed",
    ComboChanged = "combo_changed",
    EarthSigilsChanged = "earth_sigils_changed",
    EarthSigilsMerged = "earth_sigils_merged",
    EarthRiteActivated = "earth_rite_activated",
    EarthSigilDestroyPrevented = "earth_sigil_destroy_prevented",
    EffectDestroyPrevented = "effect_destroy_prevented",
    CardFused = "card_fused",
    HandCardTransformed = "hand_card_transformed",
    HandCardSummoned = "hand_card_summoned",
    CardAbilityGranted = "card_ability_granted",
    DeckCardCostChanged = "deck_card_cost_changed",
    DeckCardTransformed = "deck_card_transformed",
    DeckDuplicatesBanished = "deck_duplicates_banished",
    DeckReplaced = "deck_replaced",
    EmptyDeckOutcomeChanged = "empty_deck_outcome_changed",
    EmptyDeckDrawResolved = "empty_deck_draw_resolved",
    LeaderMaxHealthChanged = "leader_max_health_changed",
    BoardCardTransformed = "board_card_transformed",
    CardInvoked = "card_invoked",
    AmuletActivated = "amulet_activated",
    FaithPlaced = "faith_placed",
    FaithValueChanged = "faith_value_changed",
    FaithConsumed = "faith_consumed",
    FaithConsumeFailed = "faith_consume_failed",
    FaithAbilityGranted = "faith_ability_granted",
    FaithAbilityTriggered = "faith_ability_triggered",
    RandomDistributionResolved = "random_distribution_resolved",
    RandomChoicesSelected = "random_choices_selected",
    MaxManaChanged = "max_mana_changed",
    ExtraPpActivated = "extra_pp_activated",
    ExtraPpUsed = "extra_pp_used",
    ExtraPpRefunded = "extra_pp_refunded",
    ExtraPpRefreshed = "extra_pp_refreshed",
    EvolutionPointsRestored = "evolution_points_restored",
    SuperEvolutionPointsRestored = "super_evolution_points_restored",
    UnionBurstActivated = "union_burst_activated",
    FollowerHealed = "follower_healed",
    FollowerStatsIncreased = "follower_stats_increased",
    FollowerStatsDecreased = "follower_stats_decreased",
    FollowerDamagedSurvived = "follower_damaged_survived",
    AmuletCountdownChanged = "amulet_countdown_changed",
    FollowerAbilitiesRemoved = "follower_abilities_removed",
    FollowerLastWordsRemoved = "follower_last_words_removed",
    LeaderBarrierGranted = "leader_barrier_granted",
    LeaderDamageModifierAdded = "leader_damage_modifier_added",
    EmblemGained = "emblem_gained",
    EmblemRemoved = "emblem_removed",
    EmblemTriggered = "emblem_triggered",
    CardListenerTriggered = "card_listener_triggered",
    EmblemCountdownChanged = "emblem_countdown_changed",
    EmblemExpired = "emblem_expired",
    FollowerAttackCapacityGranted = "follower_attack_capacity_granted",
    HandFollowerStatsIncreased = "hand_follower_stats_increased",
    UnionBurstGaugeChanged = "union_burst_gauge_changed",
    FollowerTurnEndDestroyGranted = "follower_turn_end_destroy_granted",
    FollowerTurnEndBanishGranted = "follower_turn_end_banish_granted",
    FollowerTurnEndAbilityGranted = "follower_turn_end_ability_granted",
    FaithModeSelectionBonusGranted = "faith_mode_selection_bonus_granted",
    ModeSelected = "mode_selected",
    DeckFollowersBuffed = "deck_followers_buffed",
});

// ---------------------------------------------------------------- filters

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(default)]
pub struct DeckFilter {
    pub card_type: Option<Str>,
    pub class_id: Option<i64>,
    pub class_name: Option<Str>,
    pub cost_min: Option<i64>,
    pub cost_max: Option<i64>,
    pub costs: Vec<i64>,
    pub card_id: Option<i64>,
    pub card_ids: Vec<i64>,
    pub card_name: Option<Str>,
    pub tribe_id: Option<i64>,
    pub tribe_name: Option<Str>,
    pub life_min: Option<i64>,
    pub life_max: Option<i64>,
    pub keyword: Option<Str>,
    pub base_cost: bool,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(default)]
pub struct HandFilter {
    pub card_type: Option<Str>,
    pub class_id: Option<i64>,
    pub class_name: Option<Str>,
    pub cost_min: Option<i64>,
    pub cost_max: Option<i64>,
    pub card_id: Option<i64>,
    pub exclude_card_ids: Vec<i64>,
    pub card_name: Option<Str>,
    pub tribe_id: Option<i64>,
    pub tribe_name: Option<Str>,
    pub keyword: Option<Str>,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(default)]
pub struct BoardFilter {
    pub card_type: Option<Str>,
    pub class_id: Option<i64>,
    pub class_name: Option<Str>,
    pub cost_min: Option<i64>,
    pub cost_max: Option<i64>,
    pub card_id: Option<i64>,
    pub card_name: Option<Str>,
    pub tribe_id: Option<i64>,
    pub tribe_name: Option<Str>,
    pub exclude_tribe_name: Option<Str>,
    pub evolved: Option<bool>,
    pub super_evolved: Option<bool>,
    pub damaged: Option<bool>,
    pub attacked_this_turn: Option<bool>,
    pub keyword: Option<Str>,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(default)]
pub struct EventCardFilter {
    pub card_type: Option<Str>,
    pub class_id: Option<i64>,
    pub class_name: Option<Str>,
    pub tribe_id: Option<i64>,
    pub tribe_name: Option<Str>,
    pub cost_min: Option<i64>,
    pub cost_max: Option<i64>,
    pub current_costs: Vec<i64>,
    pub card_id: Option<i64>,
    pub card_name: Option<Str>,
    pub keyword: Option<Str>,
    pub enhanced: Option<bool>,
    pub cost_changed: Option<bool>,
    pub leave_cause: Option<Str>,
    #[serde(default)]
    pub health_decreased: Option<bool>,
}

// ---------------------------------------------------------------- conditions / expressions

#[derive(Clone, Debug, Deserialize, PartialEq)]
pub struct Condition {
    #[serde(rename = "type")]
    pub ctype: ConditionType,
    #[serde(default)]
    pub value: i64,
    #[serde(default)]
    pub keyword: Option<Str>,
    #[serde(default)]
    pub card_type: Option<Str>,
    #[serde(default)]
    pub board_filter: Option<BoardFilter>,
    #[serde(default)]
    pub card_filter: Option<HandFilter>,
    #[serde(default)]
    pub conditions: Vec<Condition>,
    #[serde(default)]
    pub left: Option<Box<ValueExpression>>,
    #[serde(default)]
    pub right: Option<Box<ValueExpression>>,
    #[serde(default)]
    pub operator: Option<Str>,
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
pub struct ValueExpression {
    #[serde(rename = "type")]
    pub etype: ExprType,
    #[serde(default)]
    pub value: i64,
    #[serde(default)]
    pub values: Vec<ValueExpression>,
    #[serde(default)]
    pub card_filter: Option<HandFilter>,
    #[serde(default)]
    pub board_filter: Option<BoardFilter>,
    #[serde(default)]
    pub binding_key: Option<Str>,
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
pub struct ChooseOneOption {
    pub option_id: Str,
    pub label: Str,
    #[serde(default)]
    pub conditions: Vec<Condition>,
    #[serde(default, deserialize_with = "de_ops")]
    pub operations: Ops,
}

fn de_ops<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Ops, D::Error> {
    Ops::deserialize(d)
}

fn de_ops_list<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Vec<Ops>, D::Error> {
    Vec::<Ops>::deserialize(d)
}

impl Default for ChooseOneOption {
    fn default() -> Self {
        ChooseOneOption { option_id: "".into(), label: "".into(), conditions: vec![], operations: empty_ops() }
    }
}

fn default_true() -> bool {
    true
}
fn default_one() -> i64 {
    1
}
fn default_unique() -> Str {
    "unique".into()
}
fn default_first() -> Str {
    "first".into()
}
fn default_perm() -> ModifierDuration {
    ModifierDuration::Permanent
}
fn default_additive() -> LeaderDamageMode {
    LeaderDamageMode::Additive
}

/// `EffectOperation`.
#[derive(Clone, Debug, Deserialize, PartialEq)]
pub struct Op {
    pub kind: EffectKind,
    pub target: TargetKind,
    #[serde(default)]
    pub amount: i64,
    #[serde(default)]
    pub secondary_amount: i64,
    #[serde(default)]
    pub card_id: Option<i64>,
    #[serde(default)]
    pub card_ids: Vec<i64>,
    #[serde(default = "default_true")]
    pub shuffle: bool,
    #[serde(default)]
    pub empty_deck_outcome: Option<EmptyDeckOutcome>,
    #[serde(default)]
    pub emblem_id: Option<Str>,
    #[serde(default)]
    pub keyword: Option<Str>,
    #[serde(default)]
    pub keywords: Vec<Str>,
    #[serde(default)]
    pub restriction: Option<Str>,
    #[serde(default)]
    pub conditions: Vec<Condition>,
    #[serde(default)]
    pub amount_expr: Option<ValueExpression>,
    #[serde(default)]
    pub secondary_expr: Option<ValueExpression>,
    #[serde(default)]
    pub mode: Option<CostChangeMode>,
    #[serde(default = "default_perm")]
    pub duration: ModifierDuration,
    #[serde(default)]
    pub set_attack: bool,
    #[serde(default)]
    pub set_health: bool,
    #[serde(default)]
    pub target_key: Option<Str>,
    #[serde(default)]
    pub bind_successful_targets: bool,
    #[serde(default)]
    pub condition_target_key: Option<Str>,
    #[serde(default, deserialize_with = "de_ops")]
    pub earth_rite_operations: Ops,
    #[serde(default, deserialize_with = "de_ops")]
    pub necromancy_operations: Ops,
    #[serde(default)]
    pub faith_id: Option<Str>,
    #[serde(default)]
    pub faith_ability_id: Option<Str>,
    #[serde(default)]
    pub faith_trigger: Option<Str>,
    #[serde(default = "default_unique")]
    pub faith_stacking: Str,
    #[serde(default, deserialize_with = "de_ops")]
    pub faith_operations: Ops,
    #[serde(default)]
    pub graveyard_cost_max: Option<i64>,
    #[serde(default)]
    pub graveyard_cost_min: Option<i64>,
    #[serde(default)]
    pub graveyard_follower_only: bool,
    #[serde(default)]
    pub graveyard_card_type: Option<Str>,
    #[serde(default)]
    pub deck_filter: Option<DeckFilter>,
    #[serde(default)]
    pub deck_filter_cost_expr: Option<ValueExpression>,
    #[serde(default)]
    pub board_filter: Option<BoardFilter>,
    #[serde(default)]
    pub candidate_extreme: Option<CandidateExtreme>,
    #[serde(default, deserialize_with = "de_ops")]
    pub then_operations: Ops,
    #[serde(default, deserialize_with = "de_ops")]
    pub else_operations: Ops,
    #[serde(default)]
    pub choose_one_options: Vec<ChooseOneOption>,
    #[serde(default = "default_one")]
    pub choose_count: i64,
    #[serde(default)]
    pub optional_prompt: Option<Str>,
    #[serde(default, deserialize_with = "de_ops")]
    pub optional_operations: Ops,
    #[serde(default, deserialize_with = "de_ops")]
    pub repeat_operations: Ops,
    #[serde(default, deserialize_with = "de_ops")]
    pub granted_operations: Ops,
    #[serde(default)]
    pub random_choice_options: Vec<ChooseOneOption>,
    #[serde(default, deserialize_with = "de_ops_list")]
    pub random_distribution_operations: Vec<Ops>,
    #[serde(default = "default_first")]
    pub emblem_remove_mode: Str,
    #[serde(default)]
    pub requires_target: bool,
    #[serde(default)]
    pub requires_full_target_count: bool,
    #[serde(default = "default_one")]
    pub target_count: i64,
    #[serde(default)]
    pub target_count_expr: Option<ValueExpression>,
    #[serde(default)]
    pub allow_duplicate_targets: bool,
    #[serde(default)]
    pub exclude_source: bool,
    #[serde(default)]
    pub exclude_attack_target: bool,
    #[serde(default)]
    pub exclude_target_key: Option<Str>,
    #[serde(default)]
    pub hand_filter: Option<HandFilter>,
    #[serde(default)]
    pub history_filter: Option<HandFilter>,
    #[serde(default)]
    pub distinct_card_names: bool,
    #[serde(default)]
    pub highest_base_cost_only: bool,
    #[serde(default)]
    pub include_leader: bool,
    #[serde(default)]
    pub turn_end_destroy_timing: Option<TurnEndDestroyTiming>,
    #[serde(default)]
    pub turn_end_banish_timing: Option<TurnEndDestroyTiming>,
    #[serde(default = "default_additive")]
    pub leader_damage_mode: LeaderDamageMode,
    #[serde(default)]
    pub random_choice_history_key: Option<Str>,
    #[serde(default)]
    pub turn_end_ability_timing: Option<TurnEndDestroyTiming>,
}

impl Op {
    /// A bare operation with every field at its dataclass default.
    pub fn new(kind: EffectKind, target: TargetKind) -> Op {
        Op {
            kind,
            target,
            amount: 0,
            secondary_amount: 0,
            card_id: None,
            card_ids: vec![],
            shuffle: true,
            empty_deck_outcome: None,
            emblem_id: None,
            keyword: None,
            keywords: vec![],
            restriction: None,
            conditions: vec![],
            amount_expr: None,
            secondary_expr: None,
            mode: None,
            duration: ModifierDuration::Permanent,
            set_attack: false,
            set_health: false,
            target_key: None,
            bind_successful_targets: false,
            condition_target_key: None,
            earth_rite_operations: empty_ops(),
            necromancy_operations: empty_ops(),
            faith_id: None,
            faith_ability_id: None,
            faith_trigger: None,
            faith_stacking: "unique".into(),
            faith_operations: empty_ops(),
            graveyard_cost_max: None,
            graveyard_cost_min: None,
            graveyard_follower_only: false,
            graveyard_card_type: None,
            deck_filter: None,
            deck_filter_cost_expr: None,
            board_filter: None,
            candidate_extreme: None,
            then_operations: empty_ops(),
            else_operations: empty_ops(),
            choose_one_options: vec![],
            choose_count: 1,
            optional_prompt: None,
            optional_operations: empty_ops(),
            repeat_operations: empty_ops(),
            granted_operations: empty_ops(),
            random_choice_options: vec![],
            random_distribution_operations: vec![],
            emblem_remove_mode: "first".into(),
            requires_target: false,
            requires_full_target_count: false,
            target_count: 1,
            target_count_expr: None,
            allow_duplicate_targets: false,
            exclude_source: false,
            exclude_attack_target: false,
            exclude_target_key: None,
            hand_filter: None,
            history_filter: None,
            distinct_card_names: false,
            highest_base_cost_only: false,
            include_leader: false,
            turn_end_destroy_timing: None,
            turn_end_banish_timing: None,
            leader_damage_mode: LeaderDamageMode::Additive,
            random_choice_history_key: None,
            turn_end_ability_timing: None,
        }
    }
}

// ---------------------------------------------------------------- card-level definitions

#[derive(Clone, Debug, Deserialize)]
pub struct CardPassive {
    pub card_id: i64,
    pub kind: Str,
    pub amount: i64,
    #[serde(default)]
    pub keyword: Option<Str>,
    #[serde(default)]
    pub threshold: Option<i64>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct PlayModeDefinition {
    pub mode_id: Str,
    pub mode_type: Str,
    pub cost: i64,
    #[serde(default)]
    pub resulting_card_type: Option<Str>,
    #[serde(default, deserialize_with = "de_ops")]
    pub operations: Ops,
    #[serde(default)]
    pub countdown: Option<i64>,
    #[serde(default)]
    pub conditions: Vec<Condition>,
    #[serde(default)]
    pub replace_base_operations: bool,
}

impl PlayModeDefinition {
    pub fn is_enhance(&self) -> bool {
        &*self.mode_type == "enhance"
    }
    pub fn is_accelerate(&self) -> bool {
        &*self.mode_type == "accelerate"
    }
    pub fn is_crystallize(&self) -> bool {
        &*self.mode_type == "crystallize"
    }
}

#[derive(Clone, Debug, Deserialize)]
pub struct EmblemTriggerRule {
    pub trigger: Str,
    #[serde(default, deserialize_with = "de_ops")]
    pub operations: Ops,
    #[serde(default)]
    pub conditions: Vec<Condition>,
    #[serde(default)]
    pub turn_scope: Option<TurnScope>,
    #[serde(default)]
    pub event_scope: Option<EventScope>,
    #[serde(default)]
    pub once_per_turn: bool,
    #[serde(default)]
    pub max_activations: Option<i64>,
    #[serde(default)]
    pub event_filter: Option<EventCardFilter>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct EmblemDefinition {
    pub emblem_id: Str,
    pub source_card_id: i64,
    #[serde(default = "default_allow")]
    pub stacking: EmblemStacking,
    #[serde(default)]
    pub countdown: Option<i64>,
    #[serde(default)]
    pub triggers: Vec<EmblemTriggerRule>,
    #[serde(default, deserialize_with = "de_ops")]
    pub on_expire: Ops,
    #[serde(default, deserialize_with = "de_ops")]
    pub last_words: Ops,
    #[serde(default, deserialize_with = "de_ops")]
    pub on_gain: Ops,
    #[serde(default)]
    pub passives: Vec<EmblemPassive>,
}

fn default_allow() -> EmblemStacking {
    EmblemStacking::Allow
}

#[derive(Clone, Debug, Deserialize)]
pub struct FaithTriggerRule {
    pub trigger: FaithTrigger,
    #[serde(default = "default_one")]
    pub amount: i64,
    #[serde(default)]
    pub event_filter: Option<EventCardFilter>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct FaithDefinition {
    pub faith_id: Str,
    pub source_card_id: i64,
    #[serde(default)]
    pub initial_value: i64,
    #[serde(default)]
    pub triggers: Vec<FaithTriggerRule>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct FusionTransformResult {
    pub card_id: i64,
    #[serde(default)]
    pub min_total_materials: Option<i64>,
    #[serde(default)]
    pub max_total_materials: Option<i64>,
    #[serde(default)]
    pub min_total_material_cost: Option<i64>,
    #[serde(default)]
    pub max_total_material_cost: Option<i64>,
    #[serde(default)]
    pub min_distinct_material_cards: Option<i64>,
    #[serde(default)]
    pub material_filter: Option<DeckFilter>,
    #[serde(default = "default_all")]
    pub material_match: Str,
    #[serde(default = "default_true")]
    pub preserve_fused_materials: bool,
}

fn default_all() -> Str {
    "all".into()
}

#[derive(Clone, Debug, Deserialize)]
pub struct FusionDefinition {
    pub card_id: i64,
    pub material_filter: DeckFilter,
    #[serde(default = "default_one")]
    pub min_materials: i64,
    #[serde(default)]
    pub max_materials: Option<i64>,
    #[serde(default)]
    pub transform_results: Vec<FusionTransformResult>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct InvocationDefinition {
    pub card_id: i64,
    pub trigger: Trigger,
    #[serde(default)]
    pub conditions: Vec<Condition>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct ActivationDefinition {
    pub card_id: i64,
    #[serde(default)]
    pub cost: i64,
}

#[derive(Clone, Debug, Deserialize)]
pub struct UnionBurstDefinition {
    pub card_id: i64,
    pub kind: UnionBurstKind,
    #[serde(deserialize_with = "de_ops")]
    pub operations: Ops,
    #[serde(default)]
    pub replace_base_operations: bool,
    #[serde(default)]
    pub replace_lower_bursts: bool,
}

impl UnionBurstDefinition {
    pub fn threshold(&self) -> i64 {
        match self.kind {
            UnionBurstKind::UnionBurst => 10,
            UnionBurstKind::SuperSkyboundArt => 15,
        }
    }
}

#[derive(Clone, Debug, Deserialize)]
pub struct CardListenerDefinition {
    pub card_id: i64,
    pub zone: ListenerZone,
    pub event: EventType,
    #[serde(deserialize_with = "de_ops")]
    pub operations: Ops,
    #[serde(default)]
    pub conditions: Vec<Condition>,
    #[serde(default)]
    pub event_filter: Option<EventCardFilter>,
    #[serde(default = "default_any_event")]
    pub event_scope: EventScope,
    #[serde(default = "default_any_turn")]
    pub turn_scope: TurnScope,
    #[serde(default = "default_any_rel")]
    pub source_relation: SourceRelation,
    #[serde(default)]
    pub once_per_turn: bool,
    #[serde(default)]
    pub max_activations: Option<i64>,
}

fn default_any_event() -> EventScope {
    EventScope::AnyEvent
}
fn default_any_turn() -> TurnScope {
    TurnScope::AnyTurn
}
fn default_any_rel() -> SourceRelation {
    SourceRelation::Any
}
