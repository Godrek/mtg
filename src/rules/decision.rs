//! Serializable programs and continuations for opt-in stack resolution.
use crate::card::{effects::PredefinedToken, ObjectId};
use crate::game::{GameState, PlayerIndex};
use crate::mana::Color;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum Artifact {
    Food,
    Treasure,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Instruction {
    Sequence(Vec<Instruction>),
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
    GainLife(u32),
    DrawCards(u32),
    GrantLandPlay,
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
        use crate::card::{effects::Condition, Effect, TargetSpec};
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
    // Strict certification belongs to the live session, never to an imported save.
    #[serde(skip)]
    pub(super) strict: bool,
    #[serde(skip)]
    pub(crate) rejected_stack_entry: Option<u64>,
    #[serde(skip)]
    pub(crate) rejected_move: Option<super::movement::MoveError>,
    revision: u32,
    program: u32,
    chooser: PlayerIndex,
    // Reverse order so the next instruction is always the last element.
    remaining: Vec<Instruction>,
}

impl Execution {
    pub(crate) fn is_certified(&self) -> bool { self.strict }

    pub(crate) fn certified() -> Self {
        Self { strict: true, ..Self::default() }
    }

    /// Verify that a serialized continuation is a reachable decision point in this program.
    pub(crate) fn matches_program(&self, program: &Program) -> bool {
        fn search(
            body: &[Instruction],
            tail: &mut Vec<Instruction>,
            saved: &[Instruction],
        ) -> bool {
            let base = tail.len();
            for op in body.iter().rev() {
                match op {
                    Instruction::Sequence(inner) if search(inner, tail, saved) => return true,
                    Instruction::IfHandEmpty { empty, otherwise }
                        if search(empty, tail, saved) || search(otherwise, tail, saved) =>
                    {
                        return true
                    }
                    Instruction::ChooseMode(modes)
                        if modes.iter().any(|m| search(&m.body, tail, saved)) =>
                    {
                        return true
                    }
                    _ => {}
                }
                tail.push(op.clone());
                if tail == saved {
                    return true;
                }
            }
            tail.truncate(base);
            false
        }
        self.program == program.id && search(&program.body, &mut Vec::new(), &self.remaining)
    }

    pub fn revision(&self) -> u32 {
        self.revision
    }

    pub fn is_pending(&self) -> bool {
        !self.remaining.is_empty()
    }

    pub fn chooser(&self) -> PlayerIndex {
        self.chooser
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
        if self.is_pending() {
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
                        Instruction::GainLife(amount) => *amount == 3,
                        Instruction::Sequence(body) => valid(body, depth + 1, nodes),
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
            ) => super::discard_chosen(game, actor, card.object),
            _ => unreachable!("validated option"),
        }
        self.advance(game);
        Ok(())
    }

    fn advance(&mut self, game: &mut GameState) {
        while let Some(op) = self.remaining.pop() {
            match op {
                Instruction::Sequence(body) => self.remaining.extend(body.into_iter().rev()),
                Instruction::IfHandEmpty { empty, otherwise } => {
                    let body = if game.players[self.chooser].hand.is_empty() {
                        empty
                    } else {
                        otherwise
                    };
                    self.remaining.extend(body.into_iter().rev());
                }
                Instruction::GainLife(amount) => super::gain_life(game, self.chooser, amount),
                Instruction::Draw => super::draw_cards(game, self.chooser, 1),
                Instruction::DrawCards(count) => {
                    super::draw_cards(game, self.chooser, count as usize);
                }
                Instruction::GrantLandPlay => game.grant_land_play(self.chooser),
                Instruction::Create(artifact) => {
                    let token = match artifact {
                        Artifact::Food => PredefinedToken::Food,
                        Artifact::Treasure => PredefinedToken::Treasure,
                    };
                    super::tokens::create_predefined_token(game, &token, self.chooser);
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
