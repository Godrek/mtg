//! Zone changes validate the old incarnation and destination before committing.
use crate::card::{CardInstance, ObjectId, ZoneType};
use crate::events::{GameEvent, RulesEventKind};
use crate::game::{GameState, PlayerIndex, StackSource};
use crate::layers::AffectedObjects;
use serde::{Deserialize, Serialize};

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
        let owner = &state.players[object.owner];
        match self.zone {
            ZoneType::Battlefield => state.battlefield.contains(&self.id),
            ZoneType::Stack => state
                .stack
                .iter()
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
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MoveError {
    StaleSource,
    UnsupportedSourceZone,
    CommanderChoice,
    LinkedExile,
    GenerationExhausted,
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
    if !source.current(state) {
        return Err(MoveError::StaleSource);
    }
    if source.zone != ZoneType::Battlefield {
        return Err(MoveError::UnsupportedSourceZone);
    }
    let id = source.id;
    let object = &state.objects[&id];
    let owner = object.owner;
    let (to, recipient) = match destination {
        Destination::OwnersHand => (ZoneType::Hand, owner),
    };
    if let Some(reason) = special_zone_rule(state, id, source.zone, to) {
        return Err(reason);
    }
    let generation = source
        .generation
        .checked_add(1)
        .ok_or(MoveError::GenerationExhausted)?;
    let before = ZoneState {
        object: source,
        owner,
        controller: state.permanent_controller(id),
        tapped: object.tapped,
        token: object.is_token,
    };
    let after = ZoneState {
        object: ZoneRef {
            id,
            generation,
            zone: to,
        },
        controller: owner,
        tapped: false,
        ..before
    };
    reset_departing_permanent(state, id, generation);
    state.battlefield.retain(|&object| object != id);
    state.players[recipient].hand.push(id);
    state.refresh_continuous_effects();
    state.refresh_replacement_effects();
    state.emit_event(GameEvent::ZoneChange {
        object: id,
        from: source.zone.into(),
        to: to.into(),
    });
    super::record_event(
        state,
        RulesEventKind::ZoneTransition { before, after },
        actor,
        id,
        source.zone,
        to,
        None,
    );
    Ok(())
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
