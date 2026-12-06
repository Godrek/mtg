//! Zone changes validate the old incarnation and destination before committing.
use crate::card::{CardInstance, CardType, ObjectId, ZoneType};
use crate::events::{GameEvent, RulesEventKind};
use crate::game::{GameState, PlayerIndex, StackSource};
use crate::layers::AffectedObjects;
use crate::replacement::{ReplacementAction, ReplacementEventKind};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ZoneRef {
    pub id: ObjectId,
    pub generation: u32,
    pub zone: ZoneType,
}

impl ZoneRef {
    pub fn current(self, state: &GameState) -> bool {
        let Some(object) = state.objects.get(&self.id) else {
            return false;
        };
        if object.zone_change_count != self.generation {
            return false;
        }
        let Some(owner) = state.players.get(object.owner) else {
            return false;
        };
        match self.zone {
            ZoneType::Battlefield => state.battlefield.contains(&self.id),
            ZoneType::Stack => state
                .stack
                .iter()
                .chain(state.resolving_entry.iter())
                .any(|e| matches!(e.source, StackSource::Spell(id) if id == self.id)),
            ZoneType::Hand => owner.hand.contains(&self.id),
            ZoneType::Graveyard => owner.graveyard.contains(&self.id),
            ZoneType::Library => owner.library.contains(&self.id),
            ZoneType::Exile => owner.exile.contains(&self.id),
            ZoneType::Command => owner.command_zone.contains(&self.id),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Destination {
    OwnersHand,
    Battlefield {
        controller: PlayerIndex,
        tapped: bool,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MoveError {
    StaleSource,
    UnsupportedSourceZone,
    CommanderChoice,
    LinkedExile,
    GenerationExhausted,
    DuplicateSource,
    InvalidPlayer,
    IneligiblePermanent,
    AttachmentChoice,
    IllegalLandPlay,
    UnsupportedEntryReplacement,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ZoneState {
    pub object: ZoneRef,
    pub owner: PlayerIndex,
    pub controller: PlayerIndex,
    pub tapped: bool,
    pub token: bool,
}

pub(crate) fn special_zone_rule(
    state: &GameState,
    id: ObjectId,
    from: ZoneType,
    to: ZoneType,
) -> Option<MoveError> {
    if matches!(
        to,
        ZoneType::Hand | ZoneType::Library | ZoneType::Exile | ZoneType::Graveyard
    ) && state.is_commander(id)
    {
        return Some(MoveError::CommanderChoice);
    }
    if state
        .objects
        .get(&id)
        .is_some_and(|o| o.exiled_by.is_some())
        || (from == ZoneType::Battlefield
            && state.objects.values().any(|o| o.exiled_by == Some(id)))
    {
        return Some(MoveError::LinkedExile);
    }
    None
}

pub fn transition(
    state: &mut GameState,
    actor: PlayerIndex,
    source: ZoneRef,
    destination: Destination,
) -> Result<(), MoveError> {
    if let Destination::Battlefield { controller, tapped } = destination {
        return enter_batch(state, actor, &[(source, controller, tapped)]);
    }
    let before = check_source(state, actor, source, ZoneType::Battlefield, ZoneType::Hand)?;
    let after = fresh_zone(before, ZoneType::Hand, before.owner, false)?;
    let id = source.id;
    reset_departing_permanent(state, id, after.object.generation);
    state.battlefield.retain(|&object| object != id);
    state.players[before.owner].hand.push(id);
    state.refresh_continuous_effects();
    state.refresh_replacement_effects();
    record_move(state, actor, before, after, None);
    Ok(())
}

fn check_source(
    state: &GameState,
    actor: PlayerIndex,
    source: ZoneRef,
    from: ZoneType,
    to: ZoneType,
) -> Result<ZoneState, MoveError> {
    if actor >= state.players.len() {
        return Err(MoveError::InvalidPlayer);
    }
    if !source.current(state) {
        return Err(MoveError::StaleSource);
    }
    if source.zone != from {
        return Err(MoveError::UnsupportedSourceZone);
    }
    if let Some(reason) = special_zone_rule(state, source.id, from, to) {
        return Err(reason);
    }
    let object = &state.objects[&source.id];
    Ok(ZoneState {
        object: source,
        owner: object.owner,
        controller: match from {
            ZoneType::Battlefield => state.permanent_controller(source.id),
            ZoneType::Stack => state.resolving_entry.as_ref().unwrap().controller,
            _ => object.owner,
        },
        tapped: object.tapped,
        token: object.is_token,
    })
}

fn fresh_zone(
    before: ZoneState,
    zone: ZoneType,
    controller: PlayerIndex,
    tapped: bool,
) -> Result<ZoneState, MoveError> {
    let generation = before
        .object
        .generation
        .checked_add(1)
        .ok_or(MoveError::GenerationExhausted)?;
    Ok(ZoneState {
        object: ZoneRef {
            id: before.object.id,
            generation,
            zone,
        },
        controller,
        tapped,
        ..before
    })
}

fn record_move(
    state: &mut GameState,
    actor: PlayerIndex,
    before: ZoneState,
    after: ZoneState,
    batch: Option<u64>,
) -> u64 {
    let from = before.object.zone;
    let to = after.object.zone;
    state.emit_event(GameEvent::ZoneChange {
        object: before.object.id,
        from: from.into(),
        to: to.into(),
    });
    super::record_event(
        state,
        RulesEventKind::ZoneTransition { before, after },
        actor,
        before.object.id,
        from,
        to,
        batch,
    )
}

struct Entry {
    before: ZoneState,
    after: ZoneState,
    plus_counters: i32,
    loyalty: u32,
}

fn prepare_entry(
    state: &GameState,
    actor: PlayerIndex,
    source: ZoneRef,
    controller: PlayerIndex,
    tapped: bool,
) -> Result<Entry, MoveError> {
    match source.zone {
        ZoneType::Graveyard | ZoneType::Hand | ZoneType::Library => {}
        ZoneType::Stack
            if state.resolving_v2
                && state.resolving_entry.as_ref().is_some_and(
                    |e| matches!(e.source, StackSource::Spell(id) if id == source.id),
                ) => {}
        _ => return Err(MoveError::UnsupportedSourceZone),
    }
    let before = check_source(state, actor, source, source.zone, ZoneType::Battlefield)?;
    if controller >= state.players.len() {
        return Err(MoveError::InvalidPlayer);
    }
    let def = state
        .card_db()
        .get(state.objects[&source.id].card_def_id)
        .ok_or(MoveError::IneligiblePermanent)?;
    if before.token
        || !def.card_types.iter().any(|ty| {
            matches!(
                ty,
                CardType::Creature
                    | CardType::Artifact
                    | CardType::Enchantment
                    | CardType::Planeswalker
                    | CardType::Land
            )
        })
    {
        return Err(MoveError::IneligiblePermanent);
    }
    if def.is_aura() {
        return Err(MoveError::AttachmentChoice);
    }

    let mut tapped = tapped || def.enters_tapped;
    let mut plus_counters = 0i32;
    let loyalty = def.starting_loyalty.unwrap_or(0);
    for replacement in &state.replacement_effects {
        if replacement.applies_to != ReplacementEventKind::EntersBattlefield {
            continue;
        }
        // A self modification belongs only to its own incoming permanent.
        if replacement.is_self_replacement && replacement.source_id == source.id {
            match replacement.action {
                ReplacementAction::EntersModified {
                    enters_tapped,
                    extra_counters,
                } if extra_counters >= 0 => {
                    tapped |= enters_tapped;
                    plus_counters = plus_counters
                        .checked_add(extra_counters)
                        .ok_or(MoveError::UnsupportedEntryReplacement)?;
                }
                _ => return Err(MoveError::UnsupportedEntryReplacement),
            }
        } else if !replacement.is_self_replacement
            && state.battlefield.contains(&replacement.source_id)
        {
            // The legacy registry has no event-specific predicate or resolution continuation.
            return Err(MoveError::UnsupportedEntryReplacement);
        }
    }
    if (plus_counters > 0 || loyalty > 0)
        && state.replacement_effects.iter().any(|effect| {
            effect.applies_to == ReplacementEventKind::CounterPlacement
                && (if effect.is_self_replacement {
                    effect.source_id == source.id
                } else {
                    state.battlefield.contains(&effect.source_id)
                })
        })
    {
        return Err(MoveError::UnsupportedEntryReplacement);
    }

    Ok(Entry {
        before,
        after: fresh_zone(before, ZoneType::Battlefield, controller, tapped)?,
        plus_counters,
        loyalty,
    })
}

/// Put cards onto the battlefield simultaneously. All sources and replacements
/// are checked against the pre-event state. Trigger placement belongs to the priority boundary.
pub fn enter_batch(
    state: &mut GameState,
    actor: PlayerIndex,
    entries: &[(ZoneRef, PlayerIndex, bool)],
) -> Result<(), MoveError> {
    commit_entries(state, actor, entries, false)
}

/// Commit a land play whose timing, permission and allowance were checked by the action handler.
pub fn play_land(
    state: &mut GameState,
    actor: PlayerIndex,
    source: ZoneRef,
) -> Result<(), MoveError> {
    if !matches!(source.zone, ZoneType::Hand | ZoneType::Graveyard) {
        return Err(MoveError::UnsupportedSourceZone);
    }
    if !source.current(state) {
        return Err(MoveError::StaleSource);
    }
    if state.objects[&source.id].owner != actor || !super::is_land_card(state, source.id) {
        return Err(MoveError::IllegalLandPlay);
    }
    commit_entries(state, actor, &[(source, actor, false)], true)
}

fn commit_entries(
    state: &mut GameState,
    actor: PlayerIndex,
    entries: &[(ZoneRef, PlayerIndex, bool)],
    played: bool,
) -> Result<(), MoveError> {
    if entries.is_empty() {
        return Ok(());
    }
    let mut seen = HashSet::new();
    let mut prepared = Vec::with_capacity(entries.len());
    for &(source, controller, tapped) in entries {
        if !seen.insert(source.id) {
            return Err(MoveError::DuplicateSource);
        }
        prepared.push(prepare_entry(state, actor, source, controller, tapped)?);
    }

    for entry in &prepared {
        let id = entry.before.object.id;
        let owner = entry.before.owner;
        match entry.before.object.zone {
            ZoneType::Hand => state.players[owner].hand.retain(|&card| card != id),
            ZoneType::Library => state.players[owner].library.retain(|&card| card != id),
            ZoneType::Graveyard => state.players[owner].graveyard.retain(|&card| card != id),
            ZoneType::Stack => {
                state.resolving_entry.take();
            }
            _ => unreachable!("validated entry source"),
        }
        reset_departing_permanent(state, id, entry.after.object.generation);
        let fresh = state.objects.get_mut(&id).unwrap();
        fresh.controller = entry.after.controller;
        fresh.tapped = entry.after.tapped;
        fresh.summoning_sick = true;
        fresh.plus_counters = entry.plus_counters;
        fresh.loyalty_counters = entry.loyalty;
        state.battlefield.push(id);
    }
    state.refresh_continuous_effects();
    state.refresh_replacement_effects();
    let mut batch = None;
    for entry in prepared {
        let after = ZoneState {
            controller: state.permanent_controller(entry.after.object.id),
            ..entry.after
        };
        let id = record_move(state, actor, entry.before, after, batch);
        let batch_id = *batch.get_or_insert(id);
        let from = entry.before.object.zone;
        let object = after.object.id;
        if played {
            super::record_event(
                state,
                RulesEventKind::LandPlayed,
                actor,
                object,
                from,
                ZoneType::Battlefield,
                Some(batch_id),
            );
        }
        if is_battlefield_land(state, object) {
            super::record_event(
                state,
                RulesEventKind::LandEntered,
                actor,
                object,
                from,
                ZoneType::Battlefield,
                Some(batch_id),
            );
        }
    }
    Ok(())
}

pub(super) fn is_battlefield_land(state: &GameState, id: ObjectId) -> bool {
    state
        .get_characteristics(id)
        .is_some_and(|chars| chars.card_types.contains(&CardType::Land))
}

/// Break links to the old incarnation without cancelling abilities already on the stack.
pub(crate) fn reset_departing_permanent(state: &mut GameState, id: ObjectId, generation: u32) {
    let object = &state.objects[&id];
    let mut fresh = CardInstance::new(id, object.card_def_id, object.owner);
    fresh.zone_change_count = generation;
    fresh.summoning_sick = false;
    fresh.is_token = object.is_token;
    let attachments = object.attachments.clone();
    for attached in attachments {
        state.detach(attached);
    }
    state.detach(id);
    state.combat.attackers.retain(|&a| a != id);
    state.combat.blockers.retain(|&b, a| b != id && *a != id);
    state.combat.attacker_blockers.remove(&id);
    for blockers in state.combat.attacker_blockers.values_mut() {
        blockers.retain(|&b| b != id);
    }
    state.combat.damage_assignment.remove(&id);
    for assignments in state.combat.damage_assignment.values_mut() {
        assignments.retain(|&(b, _)| b != id);
    }
    state.continuous_effects.retain(|e| {
        e.affected != AffectedObjects::Specific(id)
            && !(e.source_id == id && e.affected == AffectedObjects::Source)
    });
    state.objects.insert(id, fresh);
}
