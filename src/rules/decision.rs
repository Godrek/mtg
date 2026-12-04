//! Opt-in resolution fixtures. The caller owns the game exclusively until resolution completes.
use crate::card::{CardDef, CardType, ObjectId, Subtype, ZoneType};
use crate::game::{GameState, PlayerIndex};
use crate::mana::Color;
use serde::{Deserialize, Serialize};
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum Artifact {
    Food,
    Treasure,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Instruction {
    ChooseMode(Vec<Mode>),
    IfHandEmpty {
        empty: Vec<Instruction>,
        otherwise: Vec<Instruction>,
    },
    Create(Artifact),
    Draw,
    ChooseHandCard {
        then: CardOperation,
    },
    ChooseColor {
        then: ColorOperation,
    },
}

// The continuation operand is bound to the validated answer by its variant.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum CardOperation {
    Discard,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum ColorOperation {
    AddMana { amount: u32 },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Mode {
    pub label: String,
    pub body: Vec<Instruction>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Program {
    pub id: u32,
    pub body: Vec<Instruction>,
}

impl Program {
    pub fn fixture(id: u32) -> Option<Self> {
        use crate::card::{
            effects::{Condition, PredefinedToken},
            Effect, TargetSpec,
        };
        let effect = match id {
            1 => Effect::Modal {
                choices: [PredefinedToken::Food, PredefinedToken::Treasure]
                    .into_iter()
                    .map(|token_type| Effect::CreatePredefinedToken {
                        token_type,
                        count: 1,
                    })
                    .collect(),
                choose_count: 1,
            },
            2 => Effect::Conditional {
                condition: Condition::HandIsEmpty,
                if_true: Box::new(Effect::DrawCards { count: 1 }),
                if_false: Some(Box::new(Effect::DiscardCards {
                    count: 1,
                    target: TargetSpec::Controller,
                })),
            },
            3 => Effect::AddManaOfAnyColor { amount: 1 },
            _ => return None,
        };
        super::resolution::lower_decision_program(id, &effect).ok()
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CardRef {
    pub object: ObjectId,
    pub generation: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Answer {
    Mode(u32),
    Discard(CardRef),
    Mana(Color),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Request {
    pub revision: u32,
    pub program: u32,
    pub chooser: PlayerIndex,
    /// The chooser submits exactly one option. The revision uniquely identifies this request within its branch.
    pub options: Vec<Answer>,
    pub labels: Vec<String>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    Stale,
    Busy,
    Unauthorized,
    Illegal,
    InvalidProgram,
    NoDecision,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Execution {
    revision: u32,
    program: u32,
    chooser: PlayerIndex,
    // Reverse order so the next instruction is always the last element.
    remaining: Vec<Instruction>,
}

impl Execution {
    pub fn revision(&self) -> u32 {
        self.revision
    }

    pub fn start(
        &mut self,
        game: &mut GameState,
        revision: u32,
        chooser: PlayerIndex,
        program: Program,
    ) -> Result<(), Error> {
        if revision != self.revision {
            return Err(Error::Stale);
        }
        if !self.remaining.is_empty() {
            return Err(Error::Busy);
        }
        if chooser >= game.players.len() || game.game_over || game.card_db.is_none() {
            return Err(Error::Illegal);
        }
        let mut nodes = 0;
        fn valid(body: &[Instruction], depth: usize, nodes: &mut usize) -> bool {
            if depth > 16 {
                return false;
            }
            body.iter().all(|op| {
                *nodes += 1;
                *nodes <= 256
                    && match op {
                        Instruction::ChooseMode(modes) => {
                            (1..=32).contains(&modes.len())
                                && modes.iter().all(|m| {
                                    !m.label.is_empty() && valid(&m.body, depth + 1, nodes)
                                })
                        }
                        Instruction::IfHandEmpty { empty, otherwise } => {
                            valid(empty, depth + 1, nodes) && valid(otherwise, depth + 1, nodes)
                        }
                        _ => true,
                    }
            })
        }
        if !valid(&program.body, 0, &mut nodes) {
            return Err(Error::InvalidProgram);
        }
        self.revision = revision.checked_add(1).ok_or(Error::Stale)?;
        self.chooser = chooser;
        self.program = program.id;
        self.remaining.extend(program.body.into_iter().rev());
        self.advance(game);
        Ok(())
    }

    pub fn view(&self, game: &GameState, viewer: PlayerIndex) -> Option<Request> {
        if viewer != self.chooser {
            return None;
        }
        let mut labels = Vec::new();
        let options = match self.remaining.last()? {
            Instruction::ChooseMode(modes) => {
                labels.extend(modes.iter().map(|m| m.label.clone()));
                (0..modes.len() as u32).map(Answer::Mode).collect()
            }
            Instruction::ChooseHandCard { .. } => game.players[viewer]
                .hand
                .iter()
                .map(|id| {
                    let object = &game.objects[id];
                    labels.push(
                        game.card_db()
                            .get(object.card_def_id)
                            .map(|d| d.name.clone())
                            .unwrap_or_default(),
                    );
                    Answer::Discard(CardRef {
                        object: *id,
                        generation: game.objects[id].zone_change_count,
                    })
                })
                .collect(),
            Instruction::ChooseColor { .. } => Color::ALL
                .into_iter()
                .map(|color| {
                    labels.push(color.to_string());
                    Answer::Mana(color)
                })
                .collect(),
            _ => return None,
        };
        Some(Request {
            revision: self.revision,
            program: self.program,
            chooser: viewer,
            options,
            labels,
        })
    }

    pub fn respond(
        &mut self,
        game: &mut GameState,
        revision: u32,
        actor: PlayerIndex,
        answer: Answer,
    ) -> Result<(), Error> {
        if revision != self.revision {
            return Err(Error::Stale);
        }
        if actor != self.chooser {
            return Err(Error::Unauthorized);
        }
        let request = self.view(game, actor).ok_or(Error::NoDecision)?;
        if !request.options.contains(&answer) {
            return Err(Error::Illegal);
        }
        self.revision = revision.checked_add(1).ok_or(Error::Stale)?;
        let instruction = self.remaining.pop();
        match (answer, instruction) {
            (Answer::Mode(index), Some(Instruction::ChooseMode(mut modes))) => self
                .remaining
                .extend(modes.swap_remove(index as usize).body.into_iter().rev()),
            (
                Answer::Mana(color),
                Some(Instruction::ChooseColor {
                    then: ColorOperation::AddMana { amount },
                }),
            ) => game.players[actor].mana_pool.add_color(color, amount),
            (
                Answer::Discard(card),
                Some(Instruction::ChooseHandCard {
                    then: CardOperation::Discard,
                }),
            ) => game.move_object(card.object, ZoneType::Hand, ZoneType::Graveyard),
            _ => unreachable!("validated option"),
        }
        self.advance(game);
        Ok(())
    }

    fn advance(&mut self, game: &mut GameState) {
        while let Some(op) = self.remaining.pop() {
            match op {
                Instruction::IfHandEmpty { empty, otherwise } => {
                    let body = if game.players[self.chooser].hand.is_empty() {
                        empty
                    } else {
                        otherwise
                    };
                    self.remaining.extend(body.into_iter().rev());
                }
                Instruction::Draw => super::draw_cards(game, self.chooser, 1),
                Instruction::Create(artifact) => {
                    let name = format!("{artifact:?}");
                    let id = match artifact {
                        Artifact::Food => u64::MAX - 1,
                        Artifact::Treasure => u64::MAX,
                    };
                    let db = Arc::make_mut(game.card_db.as_mut().expect("validated database"));
                    if db.get(id).is_none() {
                        db.insert(CardDef {
                            id,
                            name: name.clone(),
                            card_types: vec![CardType::Artifact],
                            subtypes: vec![Subtype(name)],
                            ..Default::default()
                        });
                    }
                    let object = game.create_card_in_zone(id, self.chooser, ZoneType::Battlefield);
                    game.objects.get_mut(&object).unwrap().is_token = true;
                }
                Instruction::ChooseHandCard { .. }
                    if game.players[self.chooser].hand.is_empty() => {}
                choice => {
                    self.remaining.push(choice);
                    break;
                }
            }
        }
    }
}

impl Execution {
    /// Browser branches accept only the three built-in, single-choice fixtures.
    pub fn is_fixture_boundary(&self, pilot: PlayerIndex) -> bool {
        if self.chooser != pilot {
            return false;
        }
        if self.remaining.is_empty() {
            return self.program <= 3;
        }
        let expected = match self.program {
            2 => vec![Instruction::ChooseHandCard {
                then: CardOperation::Discard,
            }],
            id => match Program::fixture(id) {
                Some(p) => p.body,
                None => return false,
            },
        };
        self.remaining == expected
    }

    pub fn restore_checkpoint(&mut self, revision: u32, mut checkpoint: Self) -> Result<(), Error> {
        if revision != self.revision {
            return Err(Error::Stale);
        }
        checkpoint.revision = revision.checked_add(1).ok_or(Error::Stale)?;
        *self = checkpoint;
        Ok(())
    }
}
