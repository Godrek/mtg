//! Single-target battlefield activations. The stack carries the chosen object's
//! incarnation and the original controller through the response window.
use super::movement::{self, Destination, ZoneRef};
use crate::card::{Effect, KeywordAbility, ObjectId, TargetSpec, ZoneType};
use crate::game::{GameState, PlayerIndex, StackEntry, StackSource, Target};
use serde::{Deserialize, Serialize};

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

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum TargetedOperation {
    AttachEquipment,
    UntapCreature,
    ReturnSource,
    ReturnCreature,
    ReturnPermanent,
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
            _ => None,
        }
    }

    pub fn legal_target(self, state: &GameState, actor: PlayerIndex, id: ObjectId) -> bool {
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
        target: BattlefieldRef,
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
    ) -> Option<(BattlefieldRef, BattlefieldRef)> {
        if self == Self::ReturnSource {
            return (targets.is_empty() && state.battlefield.contains(&source)).then(|| {
                let source = BattlefieldRef::capture(state, source);
                (source, source)
            });
        }
        let [Target::Object(id)] = targets else {
            return None;
        };
        self.legal_target(state, actor, *id).then(|| {
            (
                BattlefieldRef::capture(state, source),
                BattlefieldRef::capture(state, *id),
            )
        })
    }

    pub(crate) fn resolve(
        self,
        state: &mut GameState,
        actor: PlayerIndex,
        source: BattlefieldRef,
        target: BattlefieldRef,
    ) {
        if !target.current(state)
            || (self != Self::ReturnSource && !self.legal_target(state, actor, target.id))
        {
            return;
        }
        match self {
            Self::AttachEquipment => {
                if source.current(state) && state.can_equip_creature(source.id, target.id) {
                    state.attach(source.id, target.id);
                }
            }
            Self::ReturnSource | Self::ReturnCreature | Self::ReturnPermanent => {
                if let Err(reason) =
                    movement::transition(state, actor, target.zone_ref(), Destination::OwnersHand)
                {
                    if let Some(exec) = &mut state.rules_v2 {
                        exec.rejected_move = Some(reason);
                    }
                }
            }
            Self::UntapCreature => state.objects.get_mut(&target.id).unwrap().tapped = false,
        }
    }
}
