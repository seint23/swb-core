//! Loads the rule bundle (`data/bundle.json`): card definitions plus structured rule trees.

use std::collections::HashMap as StdHashMap;
use std::hash::{BuildHasherDefault, Hasher};

/// Multiply-shift hasher for small integer keys (card ids, triggers, emblem ids).
#[derive(Default, Clone, Copy)]
pub struct IdHasher(u64);

impl Hasher for IdHasher {
    #[inline]
    fn finish(&self) -> u64 {
        self.0
    }
    #[inline]
    fn write(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.0 = (self.0.rotate_left(5) ^ b as u64).wrapping_mul(0x51_7c_c1_b7_27_22_0a_95);
        }
    }
    #[inline]
    fn write_u8(&mut self, i: u8) {
        self.write_u64(i as u64)
    }
    #[inline]
    fn write_u32(&mut self, i: u32) {
        self.write_u64(i as u64)
    }
    #[inline]
    fn write_u64(&mut self, i: u64) {
        self.0 = (self.0.rotate_left(5) ^ i).wrapping_mul(0x51_7c_c1_b7_27_22_0a_95);
    }
    #[inline]
    fn write_i64(&mut self, i: i64) {
        self.write_u64(i as u64)
    }
    #[inline]
    fn write_usize(&mut self, i: usize) {
        self.write_u64(i as u64)
    }
    #[inline]
    fn write_isize(&mut self, i: isize) {
        self.write_u64(i as u64)
    }
}

pub type HashMap<K, V> = StdHashMap<K, V, BuildHasherDefault<IdHasher>>;
use std::sync::OnceLock;

use serde::Deserialize;

use crate::kw::{self, AbilityKeyword, Rt, RtMask};
use crate::types::*;

/// `CardDefinition` plus precomputed lookups.
#[derive(Debug)]
pub struct CardDef {
    pub card_id: i64,
    pub card_set_id: i64,
    pub class_id: i64,
    pub class_name: Str,
    pub name: Str,
    pub cost: i64,
    pub card_type: Str,
    pub attack: Option<i64>,
    pub life: Option<i64>,
    /// Raw printed keywords, sorted (as in the fingerprint).
    pub keywords: Vec<Str>,
    pub support_level: Str,
    pub is_collectible: bool,
    pub fanfare_effects: Vec<(Str, i64, i64)>,
    pub ability_keywords: Vec<Str>,
    pub tribe_id: i64,
    pub tribe_name: Str,
    // ---- derived
    /// `card.abilities` as a bitmask of `AbilityKeyword`.
    pub abilities: u64,
    /// `original_keywords` (normalized printed keywords), sorted, deduped.
    pub orig_kw: Vec<&'static str>,
    pub orig_rt: RtMask,
    pub is_follower: bool,
    pub is_amulet: bool,
    pub is_spell: bool,
    /// Dense index in `Bundle::cards`.
    pub index: u32,
    pub has_listeners: bool,
    listener_event_words: [u64; LISTENER_EVENT_WORDS],
    pub sb_reduction: i64,
    pub cannot_play: bool,
}

const LISTENER_EVENT_WORDS: usize = EventType::ALL.len().div_ceil(64);

pub type Card = &'static CardDef;

impl CardDef {
    #[inline]
    pub(crate) fn listens_to(&self, event: EventType) -> bool {
        let i = event as usize;
        (self.listener_event_words[i / 64] >> (i % 64)) & 1 != 0
    }
    #[inline]
    pub fn has_ability(&self, k: AbilityKeyword) -> bool {
        self.abilities & k.bit() != 0
    }
    /// `normalize_keyword_name(kw) in original_keywords`
    pub fn orig_has(&self, normalized: &str) -> bool {
        if let Some(rt) = Rt::from_str_opt(normalized) {
            return self.orig_rt & rt.bit() != 0;
        }
        self.orig_kw.binary_search(&normalized).is_ok()
    }
    pub fn is_token(&self) -> bool {
        self.card_set_id == 90000
    }
}

#[derive(Deserialize)]
struct RawCard {
    card_id: i64,
    card_set_id: i64,
    class_id: i64,
    class_name: Str,
    name: Str,
    cost: i64,
    card_type: Str,
    attack: Option<i64>,
    life: Option<i64>,
    keywords: Vec<Str>,
    support_level: Str,
    is_collectible: bool,
    fanfare_effects: Vec<(Str, i64, i64)>,
    ability_keywords: Vec<Str>,
    abilities: Vec<Str>,
    tribe_id: i64,
    tribe_name: Str,
}

#[derive(Deserialize)]
struct RawRule {
    card_id: i64,
    trigger: Trigger,
    operations: Ops,
}

#[derive(Deserialize)]
struct RawBundle {
    format: String,
    upstream_commit: String,
    rules_sha256: String,
    cards: Vec<RawCard>,
    rules: Vec<RawRule>,
    countdowns: Vec<(i64, i64)>,
    passives: Vec<(i64, Vec<CardPassive>)>,
    play_modes: Vec<(i64, Vec<PlayModeDefinition>)>,
    emblem_defs: Vec<(String, EmblemDefinition)>,
    fusion_defs: Vec<(i64, FusionDefinition)>,
    invocation_defs: Vec<(i64, InvocationDefinition)>,
    activation_defs: Vec<(i64, ActivationDefinition)>,
    faith_defs: Vec<(i64, FaithDefinition)>,
    union_burst_defs: Vec<(i64, Vec<UnionBurstDefinition>)>,
    listener_defs: Vec<(i64, Vec<CardListenerDefinition>)>,
    intrinsic_keyword_defs: Vec<(i64, Vec<String>)>,
    vanilla_card_ids: Vec<i64>,
}

pub struct Bundle {
    pub format: String,
    pub upstream_commit: String,
    pub rules_sha256: String,
    pub cards: Vec<CardDef>,
    pub card_index: HashMap<i64, u32>,
    /// `RuleBook._rules`, in insertion order per (card, trigger).
    pub rules: HashMap<(i64, Trigger), Ops>,
    pub countdowns: HashMap<i64, i64>,
    pub passives: HashMap<i64, Vec<CardPassive>>,
    pub play_modes: HashMap<i64, Vec<PlayModeDefinition>>,
    pub emblem_defs: HashMap<Str, &'static EmblemDefinition>,
    /// emblem ids sorted (for `_v2_emblem_index`) and in insertion order.
    pub emblem_order: Vec<Str>,
    pub fusion_defs: HashMap<i64, FusionDefinition>,
    pub invocation_defs: HashMap<i64, InvocationDefinition>,
    pub activation_defs: HashMap<i64, ActivationDefinition>,
    pub faith_defs: HashMap<i64, &'static FaithDefinition>,
    pub union_burst_defs: HashMap<i64, Vec<UnionBurstDefinition>>,
    pub listener_defs: HashMap<i64, Vec<&'static CardListenerDefinition>>,
    listener_events: [bool; EventType::ALL.len()],
    pub intrinsic_keyword_defs: HashMap<i64, Vec<Str>>,
    pub vanilla_card_ids: Vec<i64>,
    empty: Ops,
}

static BUNDLE: OnceLock<Bundle> = OnceLock::new();

pub fn bundle() -> &'static Bundle {
    BUNDLE.get().expect("swb-core bundle not loaded; call load_bundle(path) first")
}

pub fn is_loaded() -> bool {
    BUNDLE.get().is_some()
}

pub fn load_bundle(path: &str) -> Result<&'static Bundle, String> {
    if let Some(b) = BUNDLE.get() {
        return Ok(b);
    }
    let text = std::fs::read_to_string(path).map_err(|e| format!("read {path}: {e}"))?;
    let raw: RawBundle = serde_json::from_str(&text).map_err(|e| format!("parse {path}: {e}"))?;
    let b = build(raw)?;
    let _ = BUNDLE.set(b);
    Ok(bundle())
}

fn build(raw: RawBundle) -> Result<Bundle, String> {
    if raw.format != "swb-core-bundle/1" {
        return Err(format!("unsupported bundle format {}", raw.format));
    }
    let mut cards = Vec::with_capacity(raw.cards.len());
    let mut card_index = HashMap::default();
    for (i, c) in raw.cards.into_iter().enumerate() {
        let mut abilities = 0u64;
        for a in &c.abilities {
            let k = AbilityKeyword::from_str_opt(a).ok_or_else(|| format!("unknown ability {a}"))?;
            abilities |= k.bit();
        }
        let mut orig: Vec<&'static str> = c
            .keywords
            .iter()
            .map(|k| -> &'static str {
                let n = kw::normalize_name(k);
                Box::leak(n.to_string().into_boxed_str())
            })
            .collect();
        orig.sort();
        orig.dedup();
        let mut orig_rt: RtMask = 0;
        for k in &orig {
            if let Some(rt) = Rt::from_str_opt(k) {
                orig_rt |= rt.bit();
            }
        }
        card_index.insert(c.card_id, i as u32);
        cards.push(CardDef {
            is_follower: &*c.card_type == "随从",
            is_amulet: &*c.card_type == "护符",
            is_spell: &*c.card_type == "法术",
            card_id: c.card_id,
            card_set_id: c.card_set_id,
            class_id: c.class_id,
            class_name: c.class_name,
            name: c.name,
            cost: c.cost,
            card_type: c.card_type,
            attack: c.attack,
            life: c.life,
            keywords: c.keywords,
            support_level: c.support_level,
            is_collectible: c.is_collectible,
            fanfare_effects: c.fanfare_effects,
            ability_keywords: c.ability_keywords,
            tribe_id: c.tribe_id,
            tribe_name: c.tribe_name,
            abilities,
            orig_kw: orig,
            orig_rt,
            index: i as u32,
            has_listeners: false,
            listener_event_words: [0; LISTENER_EVENT_WORDS],
            sb_reduction: 0,
            cannot_play: false,
        });
    }
    let mut rules = HashMap::default();
    for r in raw.rules {
        rules.insert((r.card_id, r.trigger), r.operations);
    }
    let mut emblem_defs = HashMap::default();
    let mut emblem_order = Vec::new();
    for (k, v) in raw.emblem_defs {
        let key: Str = Str::leak(&k);
        emblem_order.push(key.clone());
        emblem_defs.insert(key, &*Box::leak(Box::new(v)));
    }
    let mut b = Bundle {
        format: raw.format,
        upstream_commit: raw.upstream_commit,
        rules_sha256: raw.rules_sha256,
        cards,
        card_index,
        rules,
        countdowns: raw.countdowns.into_iter().collect(),
        passives: raw.passives.into_iter().collect(),
        play_modes: raw.play_modes.into_iter().collect(),
        emblem_defs,
        emblem_order,
        fusion_defs: raw.fusion_defs.into_iter().collect(),
        invocation_defs: raw.invocation_defs.into_iter().collect(),
        activation_defs: raw.activation_defs.into_iter().collect(),
        faith_defs: raw.faith_defs.into_iter().map(|(k, v)| (k, &*Box::leak(Box::new(v)))).collect(),
        union_burst_defs: raw.union_burst_defs.into_iter().collect(),
        listener_defs: raw
            .listener_defs
            .into_iter()
            .map(|(k, v)| (k, v.into_iter().map(|d| &*Box::leak(Box::new(d))).collect()))
            .collect(),
        listener_events: [false; EventType::ALL.len()],
        intrinsic_keyword_defs: raw
            .intrinsic_keyword_defs
            .into_iter()
            .map(|(k, v)| (k, v.into_iter().map(|s| Str::leak(&s)).collect()))
            .collect(),
        vanilla_card_ids: raw.vanilla_card_ids,
        empty: crate::types::empty_ops(),
    };
    for d in b.listener_defs.values().flatten() {
        b.listener_events[d.event as usize] = true;
    }
    for i in 0..b.cards.len() {
        let cid = b.cards[i].card_id;
        let mut listener_event_words = [0; LISTENER_EVENT_WORDS];
        for d in b.listeners_for(cid) {
            let event = d.event as usize;
            listener_event_words[event / 64] |= 1 << (event % 64);
        }
        let sb = b.spellboost_cost_reduction(cid);
        let cp = b.cannot_be_played(cid);
        let c = &mut b.cards[i];
        c.has_listeners = listener_event_words.iter().any(|&word| word != 0);
        c.listener_event_words = listener_event_words;
        c.sb_reduction = sb;
        c.cannot_play = cp;
    }
    Ok(b)
}

impl Bundle {
    pub fn card(&'static self, card_id: i64) -> Option<Card> {
        self.card_index.get(&card_id).map(|&i| &self.cards[i as usize])
    }
    pub fn operations_for(&self, card_id: i64, trigger: Trigger) -> &Ops {
        self.rules.get(&(card_id, trigger)).unwrap_or(&self.empty)
    }
    pub fn has_rule(&self, card_id: i64, trigger: Trigger) -> bool {
        self.rules.get(&(card_id, trigger)).map_or(false, |o| !o.is_empty())
    }
    pub fn countdown_for(&self, card_id: i64) -> Option<i64> {
        self.countdowns.get(&card_id).copied()
    }
    pub fn modes_for(&self, card_id: i64) -> &[PlayModeDefinition] {
        self.play_modes.get(&card_id).map_or(&[], |v| v.as_slice())
    }
    pub fn emblem_def(&self, id: &str) -> Option<&&'static EmblemDefinition> {
        self.emblem_defs.get(id)
    }
    pub fn fusion_for(&self, card_id: i64) -> Option<&FusionDefinition> {
        self.fusion_defs.get(&card_id)
    }
    pub fn invocation_for(&self, card_id: i64) -> Option<&InvocationDefinition> {
        self.invocation_defs.get(&card_id)
    }
    pub fn activation_for(&self, card_id: i64) -> Option<&ActivationDefinition> {
        self.activation_defs.get(&card_id)
    }
    pub fn faith_for(&self, card_id: i64) -> Option<&&'static FaithDefinition> {
        self.faith_defs.get(&card_id)
    }
    pub fn union_bursts_for(&self, card_id: i64) -> &[UnionBurstDefinition] {
        self.union_burst_defs.get(&card_id).map_or(&[], |v| v.as_slice())
    }
    pub(crate) fn has_listener_event(&self, event: EventType) -> bool {
        self.listener_events[event as usize]
    }
    pub fn listeners_for(&self, card_id: i64) -> &[&'static CardListenerDefinition] {
        self.listener_defs.get(&card_id).map_or(&[], |v| v.as_slice())
    }
    pub fn intrinsic_keywords_for(&self, card_id: i64) -> &[Str] {
        self.intrinsic_keyword_defs.get(&card_id).map_or(&[], |v| v.as_slice())
    }
    fn passives_for(&self, card_id: i64) -> &[CardPassive] {
        self.passives.get(&card_id).map_or(&[], |v| v.as_slice())
    }
    pub fn spellboost_cost_reduction(&self, card_id: i64) -> i64 {
        self.passives_for(card_id)
            .iter()
            .find(|p| &*p.kind == "spellboost_cost_reduction")
            .map_or(0, |p| p.amount)
    }
    pub fn attacks_per_turn(&self, card_id: i64) -> i64 {
        self.passives_for(card_id)
            .iter()
            .filter(|p| &*p.kind == "attacks_per_turn")
            .map(|p| p.amount)
            .max()
            .unwrap_or(1)
    }
    fn has_passive(&self, card_id: i64, kind: &str) -> bool {
        self.passives_for(card_id).iter().any(|p| &*p.kind == kind)
    }
    pub fn cannot_be_played(&self, card_id: i64) -> bool {
        self.has_passive(card_id, "cannot_be_played")
    }
    pub fn banish_on_leave(&self, card_id: i64) -> bool {
        self.has_passive(card_id, "banish_on_leave")
    }
    pub fn cannot_be_destroyed_by_effects(&self, card_id: i64) -> bool {
        self.has_passive(card_id, "cannot_be_destroyed_by_effects")
    }
    pub fn incoming_damage_replacement(&self, card_id: i64) -> Option<(i64, i64)> {
        self.passives_for(card_id)
            .iter()
            .find(|p| &*p.kind == "incoming_damage_replacement")
            .map(|p| (p.threshold.expect("incoming_damage_replacement passive lacks threshold"), p.amount))
    }
    pub fn forces_enemy_ability_target(&self, card_id: i64) -> bool {
        self.has_passive(card_id, "forces_enemy_ability_target")
    }
    pub fn ignores_ward(&self, card_id: i64) -> bool {
        self.has_passive(card_id, "ignores_ward")
    }
    /// `non_intrinsic_keywords` as runtime mask (values are runtime keywords).
    pub fn non_intrinsic_keywords(&self, card_id: i64) -> Vec<Str> {
        let mut v: Vec<Str> = self
            .passives_for(card_id)
            .iter()
            .filter(|p| &*p.kind == "non_intrinsic_keyword")
            .filter_map(|p| p.keyword.clone())
            .collect();
        v.sort();
        v.dedup();
        v
    }
}
