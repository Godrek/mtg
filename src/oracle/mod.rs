//! Offline compiler for the admitted R3 Oracle profile.
pub mod corpus;
pub(crate) mod shared;
mod text;

use crate::card::{
    ActivatedAbility, CardDef, CardId, CardType, Effect, KeywordAbility, ManaAbility, Supertype,
    TriggerCondition, TriggeredAbility,
};
use crate::layers::StaticAbility;
use crate::mana::{Color, ManaCost};
use crate::rules::{decision::Program, lower_decision_program};
use serde::Serialize;
use shared::{parse_type_line, split_type_line, type_word};
use text::{compile_text, Text};

pub const COMPILER_VERSION: &str = "2";
pub const PROFILE: &str = "commander-goldfish-v2-r3";
const MAX_FIELD_BYTES: usize = 16_384;

#[derive(Clone, Copy, Debug, Default)]
pub struct OracleFace<'a> {
    pub name: &'a str,
    pub type_line: &'a str,
    pub oracle_text: &'a str,
    pub mana_cost: Option<&'a str>,
    pub power: Option<&'a str>,
    pub toughness: Option<&'a str>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct SourceSpan {
    pub start: usize,
    pub end: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SourceField {
    Name,
    TypeLine,
    OracleText,
    ManaCost,
    Power,
    Toughness,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Capability {
    Characteristics,
    ManaCost,
    ManaAbility,
    Keyword,
    Trigger,
    Activation,
    Static,
    Replacement,
    Sequence,
    Conditional,
    ModeChoice,
    OptionalChoice,
    Draw,
    Discard,
    TokenCreation,
    Search,
    Targeting,
    Effect,
    Reminder,
    ResourceLimit,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DiagnosticKind {
    Unsupported,
    Ambiguous,
    Invalid,
    ResourceLimit,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Diagnostic {
    pub source: SourceField,
    /// Half-open UTF-8 byte offsets within the named source field.
    pub span: SourceSpan,
    pub capability: Capability,
    pub kind: DiagnosticKind,
    pub message: String,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub enum Ability {
    Intrinsic(KeywordAbility),
    Mana(ManaAbility),
    Spell {
        effect: Effect,
        program: Program,
    },
    Triggered {
        predicates: Vec<TriggerCondition>,
        effect: Effect,
        program: Program,
    },
    Activated {
        ability: ActivatedAbility,
        program: Program,
    },
    Static(StaticAbility),
    EntersTapped,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct CompiledAbility {
    pub source: SourceField,
    pub span: SourceSpan,
    pub ability: Ability,
}

#[derive(Clone, Debug, Serialize)]
pub struct CompiledFace {
    definition: CardDef,
    abilities: Vec<CompiledAbility>,
}

impl CompiledFace {
    pub fn name(&self) -> &str {
        &self.definition.name
    }

    pub fn abilities(&self) -> &[CompiledAbility] {
        &self.abilities
    }

    pub fn to_card_def(&self, id: CardId) -> CardDef {
        let mut definition = self.definition.clone();
        definition.id = id;
        definition
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct CompileResult {
    pub compiled: Option<CompiledFace>,
    pub diagnostics: Vec<Diagnostic>,
}

pub fn compile_face(face: OracleFace<'_>) -> CompileResult {
    let mut compiler = Compiler {
        face,
        definition: CardDef {
            name: face.name.to_owned(),
            oracle_text: face.oracle_text.to_owned(),
            ..Default::default()
        },
        abilities: Vec::new(),
        diagnostics: Vec::new(),
    };
    for (source, raw) in [
        (SourceField::Name, face.name),
        (SourceField::TypeLine, face.type_line),
        (SourceField::OracleText, face.oracle_text),
        (SourceField::ManaCost, face.mana_cost.unwrap_or("")),
        (SourceField::Power, face.power.unwrap_or("")),
        (SourceField::Toughness, face.toughness.unwrap_or("")),
    ] {
        if raw.len() > MAX_FIELD_BYTES {
            compiler.field_error(
                source,
                raw,
                Capability::ResourceLimit,
                DiagnosticKind::ResourceLimit,
                "Source field exceeds the R3 size limit",
            );
        }
    }
    if compiler.diagnostics.is_empty() {
        compiler.compile_characteristics();
        if compiler.definition.card_types.contains(&CardType::Land) {
            let (_, subtype_text) = split_type_line(face.type_line);
            for (name, color) in BASIC_MANA {
                if let Some(start) = subtype_text.and_then(|subtypes| {
                    subtypes.match_indices(name).find_map(|(index, _)| {
                        let before = &subtypes[..index];
                        let after = &subtypes[index + name.len()..];
                        let whole_word = (before.is_empty()
                            || before.ends_with(char::is_whitespace))
                            && (after.is_empty() || after.starts_with(char::is_whitespace));
                        whole_word.then_some(face.type_line.len() - subtypes.len() + index)
                    })
                }) {
                    compiler.push(
                        SourceField::TypeLine,
                        SourceSpan {
                            start,
                            end: start + name.len(),
                        },
                        Ability::Mana(ManaAbility::TapForColor(color)),
                    );
                }
            }
        }
        compile_text(&mut compiler);
    }
    CompileResult {
        compiled: compiler.diagnostics.is_empty().then_some(CompiledFace {
            definition: compiler.definition,
            abilities: compiler.abilities,
        }),
        diagnostics: compiler.diagnostics,
    }
}

const BASIC_MANA: [(&str, Color); 5] = [
    ("Plains", Color::White),
    ("Island", Color::Blue),
    ("Swamp", Color::Black),
    ("Mountain", Color::Red),
    ("Forest", Color::Green),
];

struct Compiler<'a> {
    face: OracleFace<'a>,
    definition: CardDef,
    abilities: Vec<CompiledAbility>,
    diagnostics: Vec<Diagnostic>,
}

impl Compiler<'_> {
    fn field_error(
        &mut self,
        source: SourceField,
        value: &str,
        capability: Capability,
        kind: DiagnosticKind,
        message: &str,
    ) {
        self.diagnostics.push(Diagnostic {
            source,
            span: SourceSpan {
                start: 0,
                end: value.len(),
            },
            capability,
            kind,
            message: message.to_owned(),
        });
    }

    fn error(
        &mut self,
        text: Text<'_>,
        capability: Capability,
        kind: DiagnosticKind,
        message: &str,
    ) {
        self.diagnostics.push(Diagnostic {
            source: SourceField::OracleText,
            span: text.trim().span(),
            capability,
            kind,
            message: message.to_owned(),
        });
    }

    fn compile_characteristics(&mut self) {
        let face = self.face;
        if face.name.trim().is_empty() {
            self.field_error(
                SourceField::Name,
                face.name,
                Capability::Characteristics,
                DiagnosticKind::Invalid,
                "A face must have a name",
            );
        }
        let (supertypes, card_types, subtypes) = parse_type_line(face.type_line);
        let (main, subtype_text) = split_type_line(face.type_line);
        let has_duplicate_types = card_types
            .iter()
            .enumerate()
            .any(|(i, ty)| card_types[..i].contains(ty));
        let has_duplicate_supertypes = supertypes
            .iter()
            .enumerate()
            .any(|(i, ty)| supertypes[..i].contains(ty));
        let land = card_types.contains(&CardType::Land);
        let creature = card_types.contains(&CardType::Creature);
        let spell =
            card_types.contains(&CardType::Instant) || card_types.contains(&CardType::Sorcery);
        if card_types.is_empty()
            || has_duplicate_types
            || has_duplicate_supertypes
            || main
                .split_whitespace()
                .any(|word| type_word(word).is_none())
            || (spell && card_types.len() != 1)
            || (land && card_types.len() != 1)
            || card_types.contains(&CardType::Planeswalker)
            || supertypes.contains(&Supertype::Snow)
            || (supertypes.contains(&Supertype::Basic) && !land)
            || subtype_text.is_some_and(|s| {
                s.trim().is_empty()
                    || s.split_whitespace().any(|word| {
                        !word
                            .chars()
                            .all(|ch| ch.is_alphabetic() || ch == '-' || ch == '\'')
                    })
            })
            || subtypes.iter().any(|ty| {
                matches!(
                    ty.0.as_str(),
                    "Aura"
                        | "Equipment"
                        | "Fortification"
                        | "Vehicle"
                        | "Saga"
                        | "Case"
                        | "Class"
                        | "Room"
                        | "Adventure"
                )
            })
        {
            self.field_error(
                SourceField::TypeLine,
                face.type_line,
                Capability::Characteristics,
                DiagnosticKind::Unsupported,
                "Type line requires characteristics or rules outside the R3 profile",
            );
        }

        self.definition.card_types = card_types;
        self.definition.supertypes = supertypes;
        self.definition.subtypes = subtypes;
        let raw_cost = face.mana_cost.unwrap_or("");
        if land && raw_cost.is_empty() {
            self.definition.mana_cost = None;
        } else if !land {
            self.definition.mana_cost = parse_mana_cost(raw_cost);
        }
        if (land && !raw_cost.is_empty()) || (!land && self.definition.mana_cost.is_none()) {
            self.field_error(
                SourceField::ManaCost,
                raw_cost,
                Capability::ManaCost,
                DiagnosticKind::Unsupported,
                "Expected a fixed generic and colored mana cost for a nonland face",
            );
        }

        for (source, raw) in [
            (SourceField::Power, face.power),
            (SourceField::Toughness, face.toughness),
        ] {
            let value = raw
                .and_then(|value| value.parse::<i32>().ok())
                .filter(|n| (-99..=99).contains(n));
            if (creature && value.is_none()) || (!creature && raw.is_some()) {
                self.field_error(
                    source,
                    raw.unwrap_or(""),
                    Capability::Characteristics,
                    DiagnosticKind::Unsupported,
                    "Expected fixed power and toughness for a creature face",
                );
            }
            match source {
                SourceField::Power => self.definition.power = value,
                SourceField::Toughness => self.definition.toughness = value,
                _ => unreachable!(),
            }
        }
    }

    fn push(&mut self, source: SourceField, span: SourceSpan, ability: Ability) {
        match &ability {
            Ability::Intrinsic(keyword) => self.definition.keywords.push(*keyword),
            Ability::Mana(mana) => self.definition.mana_abilities.push(mana.clone()),
            Ability::Spell { effect, .. } => {
                let effect = match self.definition.spell_effect.take() {
                    Some(Effect::Multiple(mut effects)) => {
                        effects.push(effect.clone());
                        Effect::Multiple(effects)
                    }
                    Some(previous) => Effect::Multiple(vec![previous, effect.clone()]),
                    None => effect.clone(),
                };
                self.definition.spell_effect = Some(effect);
            }
            Ability::Triggered {
                predicates, effect, ..
            } => {
                let description = self.face.oracle_text[span.start..span.end].to_owned();
                self.definition
                    .triggered_abilities
                    .extend(predicates.iter().map(|trigger| TriggeredAbility {
                        trigger: trigger.clone(),
                        effect: effect.clone(),
                        description: description.clone(),
                    }));
            }
            Ability::Activated { ability, .. } => {
                self.definition.activated_abilities.push(ability.clone())
            }
            Ability::Static(ability) => self.definition.static_abilities.push(ability.clone()),
            Ability::EntersTapped => self.definition.enters_tapped = true,
        }
        self.abilities.push(CompiledAbility {
            source,
            span,
            ability,
        });
    }

    fn oracle_ability(&mut self, text: Text<'_>, ability: Ability) {
        self.push(SourceField::OracleText, text.trim().span(), ability);
    }

    fn lower(&mut self, text: Text<'_>, effect: &Effect) -> Option<Program> {
        let id = self.abilities.len() as u32 + 1;
        match lower_decision_program(id, effect) {
            Ok(program) => Some(program),
            Err(_) => {
                self.error(
                    text,
                    Capability::ResourceLimit,
                    DiagnosticKind::ResourceLimit,
                    "Resolution program exceeds the supported control-flow limits",
                );
                None
            }
        }
    }
}

/// Validate the complete cost before calling the legacy parser, which ignores unknown symbols.
fn parse_mana_cost(cost: &str) -> Option<ManaCost> {
    let mut remaining = cost;
    let mut symbols = 0;
    let mut seen_generic = false;
    while !remaining.is_empty() {
        let (symbol, tail) = remaining.strip_prefix('{')?.split_once('}')?;
        if !matches!(symbol, "W" | "U" | "B" | "R" | "G") {
            let amount = symbol.parse::<u32>().ok()?;
            if seen_generic || amount > 99 || !symbol.bytes().all(|c| c.is_ascii_digit()) {
                return None;
            }
            seen_generic = true;
        }
        symbols += 1;
        if symbols > 32 {
            return None;
        }
        remaining = tail;
    }
    (symbols > 0).then(|| ManaCost::parse(cost)).flatten()
}

fn supported_keyword(oracle: &str) -> Option<KeywordAbility> {
    // Oracle lists multiple keywords in sentence case, while Scryfall's keyword
    // metadata capitalizes the first letter of each entry.
    let mut capitalized = oracle.to_ascii_lowercase();
    capitalized.get_mut(..1)?.make_ascii_uppercase();
    let keyword = shared::keyword_ability(&capitalized)?;
    matches!(
        keyword,
        KeywordAbility::Flying
            | KeywordAbility::Reach
            | KeywordAbility::Haste
            | KeywordAbility::Vigilance
            | KeywordAbility::Defender
            | KeywordAbility::Flash
    )
    .then_some(keyword)
}

#[cfg(test)]
mod tests;
