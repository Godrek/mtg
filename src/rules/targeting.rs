//! Single-target activations. The stack carries the chosen object's zone and
//! incarnation and the original controller through the response window.
use super::movement::{self, Destination, ZoneRef};
use crate::card::{Effect, KeywordAbility, ObjectId, TargetSpec, ZoneType};
use crate::game::{GameState, PlayerIndex, StackEntry, StackSource, Target};
use serde::{Deserialize, Deserializer, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BattlefieldRef {
    pub id: ObjectId,
    pub generation: u32,
}

impl BattlefieldRef {
    fn capture(state: &GameState, id: ObjectId) -> Self {
        Self {
            id,
            generation: state.objects[&id].zone_change_count,
        }
    }

    fn current(self, state: &GameState) -> bool {
        self.zone_ref().current(state)
    }

    fn zone_ref(self) -> ZoneRef {
        ZoneRef {
            id: self.id,
            generation: self.generation,
            zone: ZoneType::Battlefield,
        }
    }
}

pub(crate) fn deserialize_activation_target<'de, D>(deserializer: D) -> Result<ZoneRef, D::Error>
where
    D: Deserializer<'de>,
{
    fn battlefield() -> ZoneType {
        ZoneType::Battlefield
    }

    // Earlier snapshots stored only the ID and generation for battlefield targets.
    #[derive(Deserialize)]
    struct SavedTarget {
        id: ObjectId,
        generation: u32,
        #[serde(default = "battlefield")]
        zone: ZoneType,
    }

    let SavedTarget {
        id,
        generation,
        zone,
    } = SavedTarget::deserialize(deserializer)?;
    Ok(ZoneRef {
        id,
        generation,
        zone,
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum TargetedOperation {
    AttachEquipment,
    UntapCreature,
    ReturnSource,
    ReturnCreature,
    ReturnPermanent,
    ReanimateCreature { tapped: bool },
}

pub fn can_target_permanent(state: &GameState, id: ObjectId, actor: PlayerIndex) -> bool {
    state.battlefield.contains(&id)
        && !state.has_keyword(id, KeywordAbility::Shroud)
        && (state.permanent_controller(id) == actor
            || !state.has_keyword(id, KeywordAbility::Hexproof))
}

impl TargetedOperation {
    pub fn for_activation(state: &GameState, effect: &Effect) -> Option<Self> {
        if state.rules_v2.is_none() && matches!(effect, Effect::BounceTo { .. }) {
            return None;
        }
        Self::from_effect(effect)
    }

    pub fn from_effect(effect: &Effect) -> Option<Self> {
        match effect {
            Effect::BounceTo {
                zone: ZoneType::Hand,
                target,
            } => match target {
                TargetSpec::NoTarget => Some(Self::ReturnSource),
                TargetSpec::AnyCreature => Some(Self::ReturnCreature),
                TargetSpec::AnyPermanent => Some(Self::ReturnPermanent),
                _ => None,
            },
            Effect::UntapTarget {
                target: TargetSpec::AnyCreature,
            } => Some(Self::UntapCreature),
            Effect::ReturnFromGraveyardToBattlefield {
                target: TargetSpec::CreatureCardInOwnGraveyard,
                tapped,
            } => Some(Self::ReanimateCreature { tapped: *tapped }),
            _ => None,
        }
    }

    /// Zone the chosen object must occupy when the ability is put on the stack and resolves.
    pub fn target_zone(self) -> ZoneType {
        match self {
            Self::ReanimateCreature { .. } => ZoneType::Graveyard,
            _ => ZoneType::Battlefield,
        }
    }

    pub(crate) fn target_candidates(self, state: &GameState, actor: PlayerIndex) -> &[ObjectId] {
        match self.target_zone() {
            ZoneType::Graveyard => &state.players[actor].graveyard,
            _ => &state.battlefield,
        }
    }

    pub fn legal_target(self, state: &GameState, actor: PlayerIndex, id: ObjectId) -> bool {
        if matches!(self, Self::ReanimateCreature { .. }) {
            return state.players[actor].graveyard.contains(&id)
                && state.objects.get(&id).is_some_and(|card| {
                    card.owner == actor
                        && !card.is_token
                        && state
                            .card_db()
                            .get(card.card_def_id)
                            .is_some_and(|def| def.is_creature())
                });
        }
        can_target_permanent(state, id, actor)
            && self != Self::ReturnSource
            && (self == Self::ReturnPermanent || state.is_creature(id))
            && (self != Self::AttachEquipment || state.permanent_controller(id) == actor)
    }

    pub(crate) fn place(
        self,
        state: &mut GameState,
        actor: PlayerIndex,
        source: BattlefieldRef,
        target: ZoneRef,
    ) {
        let id = state.new_stack_id();
        state.stack.push(StackEntry {
            id,
            controller: actor,
            targets: if self == Self::ReturnSource {
                vec![]
            } else {
                vec![Target::Object(target.id)]
            },
            source: StackSource::TargetedActivation {
                source,
                target,
                operation: self,
            },
        });
        state.consecutive_passes = 0;
    }

    pub(crate) fn select(
        self,
        state: &GameState,
        actor: PlayerIndex,
        source: ObjectId,
        targets: &[Target],
    ) -> Option<(BattlefieldRef, ZoneRef)> {
        if self == Self::ReturnSource {
            return (targets.is_empty() && state.battlefield.contains(&source)).then(|| {
                let source = BattlefieldRef::capture(state, source);
                (source, source.zone_ref())
            });
        }
        let [Target::Object(id)] = targets else {
            return None;
        };
        self.legal_target(state, actor, *id).then(|| {
            (
                BattlefieldRef::capture(state, source),
                ZoneRef {
                    id: *id,
                    generation: state.objects[id].zone_change_count,
                    zone: self.target_zone(),
                },
            )
        })
    }

    pub(crate) fn resolve(
        self,
        state: &mut GameState,
        actor: PlayerIndex,
        source: BattlefieldRef,
        target: ZoneRef,
    ) {
        if target.zone != self.target_zone() || !target.current(state) {
            return;
        }
        let valid_target = match self {
            Self::ReturnSource => target == source.zone_ref(),
            _ => self.legal_target(state, actor, target.id),
        };
        if !valid_target {
            return;
        }
        let destination = match self {
            Self::AttachEquipment => {
                if source.current(state) && state.can_equip_creature(source.id, target.id) {
                    state.attach(source.id, target.id);
                }
                return;
            }
            Self::ReturnSource | Self::ReturnCreature | Self::ReturnPermanent => {
                Destination::OwnersHand
            }
            Self::ReanimateCreature { tapped } => Destination::Battlefield {
                controller: actor,
                tapped,
            },
            Self::UntapCreature => {
                state.objects.get_mut(&target.id).unwrap().tapped = false;
                return;
            }
        };
        if let Err(reason) = movement::transition(state, actor, target, destination) {
            if let Some(exec) = &mut state.rules_v2 {
                exec.rejected_move = Some(reason);
            }
        }
    }
}
