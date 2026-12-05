use std::sync::Arc;

use crate::card::effects::PredefinedToken;
use crate::card::{
    ActivatedAbility, CardDef, CardId, CardType, Effect, ManaAbility, ObjectId, SacrificeCost,
    Subtype, TokenDef, TriggerCondition, ZoneType,
};
use crate::game::{GameState, PlayerIndex};
use crate::mana::{Color, ManaCost};

const FOOD_TOKEN: CardId = u64::MAX - 1;
const TREASURE_TOKEN: CardId = u64::MAX;

pub fn predefined_artifact_definition(id: CardId) -> Option<CardDef> {
    match id {
        FOOD_TOKEN => Some(food_definition()),
        TREASURE_TOKEN => Some(treasure_definition()),
        _ => None,
    }
}

fn food_definition() -> CardDef {
    let description = "{2}, {T}, Sacrifice this token: You gain 3 life.";
    CardDef {
        id: FOOD_TOKEN,
        name: "Food".into(),
        card_types: vec![CardType::Artifact],
        subtypes: vec![Subtype("Food".into())],
        activated_abilities: vec![ActivatedAbility {
            cost: ManaCost::new(2, 0, 0, 0, 0, 0),
            requires_tap: true,
            sacrifice_cost: Some(SacrificeCost::SelfSacrifice),
            life_cost: 0,
            effect: Effect::GainLife { amount: 3 },
            description: description.into(),
        }],
        oracle_text: description.into(),
        ..Default::default()
    }
}

fn treasure_definition() -> CardDef {
    CardDef {
        id: TREASURE_TOKEN,
        name: "Treasure".into(),
        card_types: vec![CardType::Artifact],
        subtypes: vec![Subtype("Treasure".into())],
        mana_abilities: Color::ALL.into_iter().map(ManaAbility::TapSacrificeForColor).collect(),
        oracle_text: "{T}, Sacrifice this token: Add one mana of any color.".into(),
        ..Default::default()
    }
}

/// Compute a stable CardId for a token type based on its properties.
/// Uses the high bit to avoid collisions with regular card IDs.
/// Uses FNV-1a hash for stability across Rust versions (DefaultHasher is not
/// guaranteed to be stable).
fn token_card_id(token_def: &TokenDef) -> u64 {
    // FNV-1a 64-bit constants
    const FNV_OFFSET: u64 = 0xcbf29ce484222325;
    const FNV_PRIME: u64 = 0x100000001b3;

    let mut hash = FNV_OFFSET;
    for byte in token_def.name.as_bytes() {
        hash ^= *byte as u64;
        hash = hash.wrapping_mul(FNV_PRIME);
    }
    for byte in token_def.power.to_le_bytes() {
        hash ^= byte as u64;
        hash = hash.wrapping_mul(FNV_PRIME);
    }
    for byte in token_def.toughness.to_le_bytes() {
        hash ^= byte as u64;
        hash = hash.wrapping_mul(FNV_PRIME);
    }
    for color in &token_def.colors {
        let disc = *color as u8;
        hash ^= disc as u64;
        hash = hash.wrapping_mul(FNV_PRIME);
    }
    for kw in &token_def.keywords {
        let disc = *kw as u8;
        hash ^= disc as u64;
        hash = hash.wrapping_mul(FNV_PRIME);
    }
    hash | (1u64 << 63)
}

/// Convert a TokenDef into a CardDef suitable for the card database.
fn token_to_card_def(token_def: &TokenDef, card_id: u64) -> CardDef {
    CardDef {
        id: card_id,
        name: token_def.name.clone(),
        card_types: vec![CardType::Creature],
        subtypes: token_def.subtypes.clone(),
        keywords: token_def.keywords.clone(),
        power: Some(token_def.power as i32),
        toughness: Some(token_def.toughness as i32),
        oracle_text: format!("{}/{} {} Token", token_def.power, token_def.toughness, token_def.name),
        ..Default::default()
    }
}

/// Build a DynamicContext for the given controller, used when evaluating
/// DynamicValue variants that need hand/graveyard information.
pub(super) fn build_dynamic_context(state: &GameState, controller: PlayerIndex) -> crate::card::DynamicContext {
    let hand_size = state.players.get(controller)
        .map(|p| p.hand.len())
        .unwrap_or(0);
    let db = state.card_db();
    let mut graveyard_card_types = Vec::new();
    let mut creatures_in_graveyard = 0usize;
    if let Some(player) = state.players.get(controller) {
        for &gid in &player.graveyard {
            if let Some(gi) = state.objects.get(&gid) {
                if let Some(gdef) = db.get(gi.card_def_id) {
                    graveyard_card_types.push(gdef.card_types.clone());
                    if gdef.is_creature() {
                        creatures_in_graveyard += 1;
                    }
                }
            }
        }
    }
    crate::card::DynamicContext {
        hand_size,
        graveyard_card_types,
        creatures_in_graveyard,
    }
}

/// Create a token on the battlefield (CR 111.1).
///
/// Registers the token's CardDef in the card database (via Arc::make_mut,
/// which clones only if needed) and creates a CardInstance marked as a token.
/// Fires ETB triggers for the token.
pub(super) fn create_token(state: &mut GameState, token_def: &TokenDef, controller: PlayerIndex) {
    let card_id = token_card_id(token_def);
    register_definition(state, card_id, || token_to_card_def(token_def, card_id));
    let obj_id = place_token(state, card_id, controller);
    finish_token_entry(state, obj_id);
}

pub(super) fn create_predefined_token(
    state: &mut GameState,
    token_type: &PredefinedToken,
    controller: PlayerIndex,
) {
    let (card_id, definition): (CardId, fn() -> CardDef) = match token_type {
        PredefinedToken::Food => (FOOD_TOKEN, food_definition),
        PredefinedToken::Treasure => (TREASURE_TOKEN, treasure_definition),
        _ => return create_token(state, &token_type.to_token_def(), controller),
    };
    register_definition(state, card_id, definition);
    let obj_id = place_token(state, card_id, controller);
    finish_token_entry(state, obj_id);
}

fn register_definition(state: &mut GameState, card_id: CardId, definition: impl FnOnce() -> CardDef) {
    if state.card_db().get(card_id).is_none() {
        let db = Arc::make_mut(state.card_db.as_mut().expect("card database required"));
        db.insert(definition());
    }
}

fn place_token(state: &mut GameState, card_id: CardId, controller: PlayerIndex) -> ObjectId {
    let obj_id = state.create_card_in_zone(card_id, controller, ZoneType::Battlefield);
    let inst = state.objects.get_mut(&obj_id).expect("created token");
    inst.is_token = true;
    inst.summoning_sick = true;
    obj_id
}

fn finish_token_entry(state: &mut GameState, obj_id: ObjectId) {
    state.refresh_continuous_effects();

    super::triggers::check_triggers(state, TriggerCondition::EntersBattlefield, Some(obj_id));
    if state.is_creature(obj_id) {
        super::triggers::check_triggers(state, TriggerCondition::ACreatureEnters, None);
    }
    let _ = super::triggers::flush_triggers(state);
}

/// Create a token on the battlefield from a combo macro-action.
///
/// Lightweight variant of `create_token` that skips ETB triggers and
/// continuous effect refresh — suitable for batch token creation where
/// firing triggers per-token would be prohibitively expensive.
pub(crate) fn create_token_from_combo(
    state: &mut GameState,
    token_def: &TokenDef,
    controller: PlayerIndex,
) {
    let card_id = token_card_id(token_def);
    register_definition(state, card_id, || token_to_card_def(token_def, card_id));
    place_token(state, card_id, controller);
}
