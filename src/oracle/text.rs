use super::{
    parse_mana_cost, supported_keyword, Ability, Capability, Compiler, DiagnosticKind, SourceSpan,
};
use crate::card::{
    effects::{Condition, PredefinedToken},
    ActivatedAbility, CardType, Effect, ManaAbility, TargetSpec, TriggerCondition,
};
use crate::layers::StaticAbility;
use crate::mana::{Color, ManaCost};

#[derive(Clone, Copy)]
pub(super) struct Text<'a> {
    raw: &'a str,
    start: usize,
}

impl<'a> Text<'a> {
    pub(super) fn span(self) -> SourceSpan {
        SourceSpan {
            start: self.start,
            end: self.start + self.raw.len(),
        }
    }

    pub(super) fn trim(self) -> Self {
        let left = self.raw.trim_start();
        Self {
            start: self.start + (self.raw.len() - left.len()),
            raw: left.trim_end(),
        }
    }

    fn head(self, end: usize) -> Self {
        Self {
            raw: &self.raw[..end],
            ..self
        }
    }

    fn tail(self, skip: usize) -> Self {
        Self {
            raw: &self.raw[skip..],
            start: self.start + skip,
        }
    }

    fn strip_prefix(self, prefix: &str) -> Option<Self> {
        self.raw
            .get(..prefix.len())
            .filter(|part| part.eq_ignore_ascii_case(prefix))
            .map(|_| self.tail(prefix.len()))
    }

    fn split(self, delimiter: &str) -> Option<(Self, Self)> {
        let index = self.raw.to_ascii_lowercase().find(delimiter)?;
        Some((self.head(index), self.tail(index + delimiter.len())))
    }

    fn sentence(self) -> (Self, Option<Self>) {
        let Some(end) = self.raw.match_indices('.').find_map(|(index, _)| {
            self.raw[index + 1..]
                .starts_with(char::is_whitespace)
                .then_some(index + 1)
        }) else {
            return (self, None);
        };
        (self.head(end), Some(self.tail(end).trim()))
    }

    fn without_period(self) -> &'a str {
        self.raw.strip_suffix('.').unwrap_or(self.raw)
    }

    fn is_empty(self) -> bool {
        self.raw.is_empty()
    }

    fn is(self, phrase: &str) -> bool {
        self.without_period().eq_ignore_ascii_case(phrase)
    }
}

pub(super) fn compile_text(compiler: &mut Compiler<'_>) {
    let source = compiler.face.oracle_text;
    let masked = mask_reminders(compiler, source);
    let text = Text {
        raw: &masked,
        start: 0,
    }
    .trim();
    let spell = compiler
        .definition
        .card_types
        .iter()
        .any(|ty| matches!(ty, CardType::Instant | CardType::Sorcery));
    if spell {
        if text.is_empty() {
            compiler.error(
                text,
                Capability::Effect,
                DiagnosticKind::Invalid,
                "A spell needs a resolution clause",
            );
        } else if let Some(effect) = parse_body(compiler, text, "casting") {
            if let Some(program) = compiler.lower(text, &effect) {
                compiler.oracle_ability(text, Ability::Spell { effect, program });
            }
        }
        return;
    }

    let mut offset = 0;
    let mut lines = text.raw.split_inclusive('\n').peekable();
    while let Some(line) = lines.next() {
        let start = offset;
        offset += line.len();
        while let Some(mode) = lines.next_if(|next| next.trim_start().starts_with('•')) {
            offset += mode.len();
        }
        let clause = text.tail(start).head(offset - start).trim();
        if !clause.is_empty() {
            compile_permanent_ability(compiler, clause);
        }
    }
}

/// Mask balanced parenthetical reminder text without changing any byte offsets.
fn mask_reminders(compiler: &mut Compiler<'_>, source: &str) -> String {
    let mut output = source.as_bytes().to_vec();
    let text = Text {
        raw: source,
        start: 0,
    };
    let mut opening = None;
    let mut depth = 0;
    let mut line_start = 0;
    let mut quoted = false;
    for (index, ch) in source.char_indices() {
        match ch {
            '"' | '“' | '”' if depth == 0 => quoted = !quoted,
            '(' if !quoted => {
                if depth == 0 {
                    opening = Some(index);
                }
                depth += 1;
            }
            ')' if !quoted => {
                if let Some(start) = opening {
                    depth -= 1;
                    if depth != 0 {
                        continue;
                    }
                    let before = &output[line_start..start];
                    let inside = Text {
                        raw: &source[(start + 1)..index],
                        start: start + 1,
                    }
                    .trim();
                    if before.iter().all(|b| b.is_ascii_whitespace()) {
                        let implicit_mana = tap_mana(inside).is_some_and(|ability| {
                            compiler.definition.mana_abilities.contains(&ability)
                        });
                        if !implicit_mana {
                            compiler.error(
                                text.tail(start).head(index + 1 - start),
                                Capability::Reminder,
                                DiagnosticKind::Unsupported,
                                "Standalone reminder has no supported implicit ability",
                            );
                        }
                    }
                    output[start..=index].fill(b' ');
                    opening = None;
                } else {
                    compiler.error(
                        text.tail(index).head(1),
                        Capability::Reminder,
                        DiagnosticKind::Invalid,
                        "Unmatched closing parenthesis",
                    );
                }
            }
            '\n' if depth == 0 => line_start = index + 1,
            _ => {}
        }
    }
    if let Some(start) = opening {
        compiler.error(
            text.tail(start),
            Capability::Reminder,
            DiagnosticKind::Invalid,
            "Unclosed parenthetical reminder",
        );
    }
    String::from_utf8(output).expect("reminders are removed at character boundaries")
}

fn compile_permanent_ability(compiler: &mut Compiler<'_>, mut text: Text<'_>) {
    let name = compiler.face.name;
    while !text.is_empty() {
        let (first, remaining) = text.sentence();
        let extra_plays = if first.is("You may play an additional land on each of your turns") {
            Some(1)
        } else if first.is("You may play two additional lands on each of your turns") {
            Some(2)
        } else {
            None
        };
        if let Some(count) = extra_plays {
            compiler.oracle_ability(
                first,
                Ability::Static(StaticAbility::ExtraLandDrops { count }),
            );
        } else if is_self_tapped(first, name, &compiler.definition.card_types) {
            compiler.oracle_ability(first, Ability::EntersTapped);
        } else {
            compile_single_ability(compiler, text);
            return;
        }
        let Some(rest) = remaining else { return };
        text = rest;
    }
}

fn self_names<'a>(name: &'a str, types: &[CardType]) -> Vec<&'a str> {
    let mut names = vec![name, "This permanent"];
    for (ty, reference) in [
        (CardType::Creature, "This creature"),
        (CardType::Artifact, "This artifact"),
        (CardType::Enchantment, "This enchantment"),
        (CardType::Land, "This land"),
    ] {
        if types.contains(&ty) {
            names.push(reference);
        }
    }
    names
}

fn is_self_tapped(text: Text<'_>, name: &str, types: &[CardType]) -> bool {
    self_names(name, types).iter().any(|source| {
        text.strip_prefix(source).is_some_and(|rest| {
            rest.is(" enters tapped") || rest.is(" enters the battlefield tapped")
        })
    })
}

fn basic_land_grant(text: Text<'_>) -> Option<StaticAbility> {
    let (controller_only, body) = if let Some(body) = text.strip_prefix("Lands you control are ") {
        (true, body)
    } else {
        (false, text.strip_prefix("Each land is ")?)
    };
    let colors = if controller_only && body.is("every basic land type in addition to their other types") {
        Color::ALL.to_vec()
    } else {
        let (kind, ending) = body.split(" in addition to ")?;
        if !ending.is(if controller_only { "their other land types" } else { "its other land types" }) {
            return None;
        }
        let (_, color) = crate::mana::BASIC_MANA.into_iter().find(|(name, _)| {
            kind.strip_prefix("a ").or_else(|| kind.strip_prefix("an ")).is_some_and(|ty| ty.is(name))
        })?;
        vec![color]
    };
    Some(StaticAbility::AddBasicLandTypes { controller_only, colors })
}

fn compile_single_ability(compiler: &mut Compiler<'_>, text: Text<'_>) {
    if let Some(cost) = text.strip_prefix("Equip ") {
        if let Some(cost) = parse_mana_cost(cost.without_period()).filter(|_| compiler.definition.is_equipment() && compiler.definition.equip_cost.is_none()) {
            compiler.oracle_ability(text, Ability::Equip(cost));
        } else {
            compiler.error(text, Capability::Activation, DiagnosticKind::Unsupported, "Expected a single fixed equip cost");
        }
    } else if let Some(grant) = text.strip_prefix("Equipped creature has ") {
        for word in grant.without_period().split(" and ") {
            let keyword = match word.to_ascii_lowercase().as_str() {
                "haste" => crate::card::KeywordAbility::Haste,
                "shroud" => crate::card::KeywordAbility::Shroud,
                "hexproof" => crate::card::KeywordAbility::Hexproof,
                _ => {
                    compiler.error(grant, Capability::Keyword, DiagnosticKind::Unsupported, "Unsupported equipped keyword grant");
                    return;
                }
            };
            compiler.oracle_ability(text, Ability::Static(StaticAbility::GrantKeyword { keyword, affected: crate::layers::AffectedObjects::AttachedTo }));
        }
    } else if let Some(grant) = basic_land_grant(text) {
        compiler.oracle_ability(text, Ability::Static(grant));
    } else if text.is("{T}: Add one mana of any color in your commander's color identity") {
        for choice in Color::ALL.into_iter().map(Some).chain([None]) {
            compiler.oracle_ability(
                text,
                Ability::Mana(ManaAbility::TapForCommanderColor(choice)),
            );
        }
    } else if let Some(ability) = tap_mana(text) {
        compiler.oracle_ability(text, Ability::Mana(ability));
    } else if let Some(body) = text.strip_prefix("Landfall — ") {
        // Landfall is an ability word. Only expand it when the event it labels matches.
        compile_trigger(compiler, text, body, true);
    } else if ["when ", "whenever ", "at "]
        .iter()
        .any(|word| text.strip_prefix(word).is_some())
    {
        compile_trigger(compiler, text, text, false);
    } else if let Some((cost, body)) = text.split(":") {
        compile_activation(compiler, text, cost.trim(), body.trim());
    } else if text
        .raw
        .split(',')
        .next()
        .and_then(|kw| supported_keyword(kw.trim()))
        .is_some()
        || supported_keyword(text.without_period()).is_some()
    {
        compile_keywords(compiler, text);
    } else {
        let capability = if ["as ", "if ", "instead", "enters"]
            .iter()
            .any(|word| text.split(word).is_some())
        {
            Capability::Replacement
        } else if text.raw.split_whitespace().count() <= 2 || text.split(" — ").is_some() {
            Capability::Keyword
        } else {
            Capability::Static
        };
        compiler.error(
            text,
            capability,
            DiagnosticKind::Unsupported,
            "Unrecognized or unsupported permanent ability",
        );
    }
}

fn compile_keywords(compiler: &mut Compiler<'_>, mut text: Text<'_>) {
    loop {
        let (one, rest) = text
            .split(",")
            .map_or((text, None), |(one, rest)| (one, Some(rest)));
        let one = one.trim();
        if let Some(keyword) = supported_keyword(one.without_period()) {
            compiler.oracle_ability(one, Ability::Intrinsic(keyword));
        } else {
            compiler.error(
                one,
                Capability::Keyword,
                DiagnosticKind::Unsupported,
                "Keyword lacks an audited R3 implementation",
            );
        }
        let Some(next) = rest else { return };
        text = next.trim();
    }
}

fn fixed_mana(effect: Text<'_>) -> Option<ManaAbility> {
    use ManaAbility::*;
    if let Some(symbol) = effect.strip_prefix("add ") {
        if symbol.is("{c}") {
            return Some(TapForColorless);
        }
        if symbol.is("{c}{c}") {
            return Some(TapForColorlessAmount(2));
        }
        if symbol.is("{c}{c}{c}") {
            return Some(TapForColorlessAmount(3));
        }
        for (letter, color) in [
            ("w", Color::White),
            ("u", Color::Blue),
            ("b", Color::Black),
            ("r", Color::Red),
            ("g", Color::Green),
        ] {
            if symbol.is(&format!("{{{letter}}}")) {
                return Some(TapForColor(color));
            }
        }
    }
    None
}

fn tap_mana(text: Text<'_>) -> Option<ManaAbility> {
    fixed_mana(text.strip_prefix("{t}:")?.trim())
}

fn compile_activation(compiler: &mut Compiler<'_>, text: Text<'_>, cost: Text<'_>, body: Text<'_>) {
    let graveyard_return = body
        .strip_prefix("Return target creature card from your graveyard to the battlefield")
        .and_then(|suffix| {
            if suffix.is("") {
                Some(false)
            } else if suffix.is(" tapped") {
                Some(true)
            } else {
                None
            }
        });
    let (mana, tap) = if cost.raw.eq_ignore_ascii_case("{t}") {
        (Some(ManaCost::zero()), true)
    } else if let Some((amount, tap)) = cost.split(",") {
        (
            parse_mana_cost(amount.trim().raw),
            tap.trim().raw.eq_ignore_ascii_case("{t}"),
        )
    } else {
        (parse_mana_cost(cost.raw), false)
    };
    let valid_cost_shape = cost.split(",").is_none() || tap;
    let mana = mana.filter(|mana| {
        valid_cost_shape
            && (graveyard_return.is_some() || mana.colors().is_empty())
            && (tap || mana.cmc() > 0)
    });
    if mana.is_none() {
        let message = if graveyard_return.is_some() {
            "Activation requires a tap or fixed mana cost with an optional tap"
        } else {
            "Activation requires a tap or fixed generic mana cost with an optional tap"
        };
        compiler.error(
            cost,
            Capability::Activation,
            DiagnosticKind::Unsupported,
            message,
        );
    }
    let bounce = |target| Effect::BounceTo { zone: crate::card::ZoneType::Hand, target };
    let effect = if let Some(tapped) = graveyard_return {
        Some(Effect::ReturnFromGraveyardToBattlefield {
            target: TargetSpec::CreatureCardInOwnGraveyard,
            tapped,
        })
    } else if body.is("Untap target creature") {
        Some(Effect::UntapTarget { target: TargetSpec::AnyCreature })
    } else if body.is("Return target creature to its owner's hand") {
        Some(bounce(TargetSpec::AnyCreature))
    } else if body.is("Return target permanent to its owner's hand") {
        Some(bounce(TargetSpec::AnyPermanent))
    } else {
        let mut names = self_names(compiler.face.name, &compiler.definition.card_types);
        if compiler.definition.supertypes.contains(&crate::card::Supertype::Legendary) {
            if let Some((short, _)) = compiler.face.name.split_once(',') { names.push(short); }
        }
        names.into_iter().any(|name| body.strip_prefix("Return ").and_then(|s| s.strip_prefix(name))
            .is_some_and(|s| s.is(" to its owner's hand"))).then(|| bounce(TargetSpec::NoTarget))
    };
    if let Some(effect) = effect {
        if let Some(cost) = mana {
            compiler.oracle_ability(text, Ability::TargetedActivated(ActivatedAbility {
                cost, requires_tap: tap, sacrifice_cost: None, life_cost: 0,
                effect,
                description: compiler.face.oracle_text[text.span().start..text.span().end].to_owned(),
            }));
        }
        return;
    }
    let effect = parse_body(compiler, body, "activation");
    if let (Some(cost_value), Some(effect)) = (mana, effect) {
        if produces_mana(&effect) {
            compiler.error(
                body,
                Capability::ManaAbility,
                DiagnosticKind::Unsupported,
                "An activated ability that produces mana cannot use stack resolution",
            );
            return;
        }
        if let Some(program) = compiler.lower(body, &effect) {
            let ability = ActivatedAbility {
                cost: cost_value,
                requires_tap: tap,
                sacrifice_cost: None,
                life_cost: 0,
                effect,
                description: compiler.face.oracle_text[text.span().start..text.span().end]
                    .to_owned(),
            };
            compiler.oracle_ability(text, Ability::Activated { ability, program });
        }
    }
}

fn produces_mana(effect: &Effect) -> bool {
    match effect {
        Effect::AddManaOfAnyColor { .. } => true,
        Effect::Multiple(effects)
        | Effect::Modal {
            choices: effects, ..
        } => effects.iter().any(produces_mana),
        Effect::Conditional {
            if_true, if_false, ..
        } => produces_mana(if_true) || if_false.as_deref().is_some_and(produces_mana),
        _ => false,
    }
}

fn compile_trigger(compiler: &mut Compiler<'_>, text: Text<'_>, trigger: Text<'_>, landfall: bool) {
    use TriggerCondition::*;
    let matched = [
        (
            "Whenever a land you control enters",
            vec![ALandYouControlEnters],
        ),
        (
            "Whenever a land you control enters the battlefield",
            vec![ALandYouControlEnters],
        ),
        (
            "Whenever a land enters under your control",
            vec![ALandYouControlEnters],
        ),
        (
            "Whenever a land enters the battlefield under your control",
            vec![ALandYouControlEnters],
        ),
        (
            "Whenever you play a land or cast a spell",
            vec![YouPlayALand, YouCastSpell],
        ),
        (
            "Whenever you cast a spell or play a land",
            vec![YouCastSpell, YouPlayALand],
        ),
        ("Whenever you play a land", vec![YouPlayALand]),
        ("Whenever you cast a spell", vec![YouCastSpell]),
        (
            "Whenever you cast a creature spell",
            vec![YouCastCreatureSpell],
        ),
        (
            "Whenever an opponent casts a spell",
            vec![OpponentCastsSpell],
        ),
        (
            "Whenever an opponent casts a noncreature spell",
            vec![OpponentCastsNoncreatureSpell],
        ),
        ("Whenever you discard a card", vec![YouDiscardACard]),
    ]
    .into_iter()
    .find_map(|(header, predicates)| {
        trigger
            .strip_prefix(header)
            .and_then(|rest| rest.strip_prefix(","))
            .map(|rest| (predicates, rest.trim()))
    })
    .or_else(|| {
        self_names(compiler.face.name, &compiler.definition.card_types)
            .into_iter()
            .find_map(|source| {
                let rest = trigger.strip_prefix("When ")?.strip_prefix(source)?;
                let body = rest
                    .strip_prefix(" enters,")
                    .or_else(|| rest.strip_prefix(" enters the battlefield,"))?;
                Some((vec![EntersBattlefield], body.trim()))
            })
    });

    let Some((predicates, body)) =
        matched.filter(|(predicates, _)| !landfall || predicates == &[ALandYouControlEnters])
    else {
        let split = trigger.split(",");
        let header = split.map_or(trigger, |(head, _)| head);
        compiler.error(
            header,
            Capability::Trigger,
            DiagnosticKind::Unsupported,
            "Unrecognized event predicate or mismatched ability word",
        );
        if let Some((_, effect)) = split {
            parse_trigger_effect(compiler, effect.trim());
        }
        return;
    };
    if let Some(effect) = parse_trigger_effect(compiler, body) {
        if let Some(program) = compiler.lower(body, &effect) {
            compiler.oracle_ability(
                text,
                Ability::Triggered {
                    predicates,
                    effect,
                    program,
                },
            );
        }
    }
}

fn parse_trigger_effect(compiler: &mut Compiler<'_>, body: Text<'_>) -> Option<Effect> {
    if body.strip_prefix("if ").is_some() {
        let split = body.split(",");
        let condition = split.map_or(body, |(condition, _)| condition);
        compiler.error(
            condition,
            Capability::Trigger,
            DiagnosticKind::Unsupported,
            "Intervening-if triggers require predicate evaluation at trigger time and resolution",
        );
        if let Some((_, effect)) = split {
            parse_effect(compiler, effect, 0);
        }
        None
    } else {
        parse_body(compiler, body, "trigger stack placement")
    }
}

fn parse_body(compiler: &mut Compiler<'_>, body: Text<'_>, timing: &str) -> Option<Effect> {
    if body.strip_prefix("choose ").is_some() && body.split(" —").is_some() {
        compiler.error(
            body,
            Capability::ModeChoice,
            DiagnosticKind::Unsupported,
            &format!("Mode selection during {timing} is unsupported"),
        );
        return None;
    }
    parse_effect(compiler, body, 0)
}

fn parse_effect(compiler: &mut Compiler<'_>, text: Text<'_>, depth: usize) -> Option<Effect> {
    use Capability::{
        Conditional, Discard, Draw, ManaAbility, ModeChoice, OptionalChoice, ResourceLimit, Search,
        Sequence, Targeting, TokenCreation,
    };
    let text = text.trim();
    if depth > 16 {
        compiler.error(
            text,
            ResourceLimit,
            DiagnosticKind::ResourceLimit,
            "Clause nesting exceeds the R3 limit",
        );
        return None;
    }

    let nested = depth + 1;

    let (first, following) = text.sentence();
    let first = first.trim();
    let condition = first
        .strip_prefix("if you have no cards in hand, ")
        .or_else(|| {
            let (effect, suffix) = first.split(" if ")?;
            // A condition on using a land play would need to be checked when it is used.
            (suffix.is("you have no cards in hand")
                && effect.split(",").is_none()
                && effect.strip_prefix("you may play ").is_none())
                .then_some(effect)
        });

    if let Some(if_empty) = condition {
        let (alternative, after) = match following {
            Some(next) => match next.strip_prefix("otherwise, ") {
                Some(rest) => {
                    let (other, after) = rest.sentence();
                    (Some(other), after)
                }
                None => (None, Some(next)),
            },
            None => (None, None),
        };
        let yes = parse_effect(compiler, if_empty, nested);
        let no = alternative.map(|other| parse_effect(compiler, other, nested));
        let after = after.map(|tail| parse_effect(compiler, tail, nested));
        let (if_true, if_false, after) = match (yes, no, after) {
            (Some(if_true), if_false @ (None | Some(Some(_))), after @ (None | Some(Some(_)))) => {
                (if_true, if_false.flatten(), after.flatten())
            }
            _ => return None,
        };
        let branch = Effect::Conditional {
            condition: Condition::HandIsEmpty,
            if_true: Box::new(if_true),
            if_false: if_false.map(Box::new),
        };
        return Some(match after {
            Some(after) => sequence(branch, after),
            None => branch,
        });
    }

    // Each sentence after a conditional is still parsed, even when a previous one fails.
    if let Some(rest) = following {
        return compile_sequence(compiler, first, rest, nested);
    }
    if text.raw.to_ascii_lowercase().ends_with(", then") {
        compiler.error(
            text,
            Sequence,
            DiagnosticKind::Invalid,
            "Expected an instruction after the sequence separator",
        );
        return None;
    }
    if let Some((first, rest)) = text.split(", then ") {
        return compile_sequence(compiler, first, rest, nested);
    }

    let draw = text
        .strip_prefix("draw ")
        .or_else(|| text.strip_prefix("you draw "));
    if let Some(count) = draw.and_then(draw_count) {
        Some(Effect::DrawCards { count })
    } else if text.is("you may play an additional land this turn") {
        Some(Effect::ExtraLandDrop)
    } else if text.is("discard a card") || text.is("discard one card") {
        Some(Effect::DiscardCards {
            count: 1,
            target: TargetSpec::Controller,
        })
    } else if text.is("create a food token or a treasure token")
        || text.is("create a treasure token or a food token")
    {
        let food_first = text.strip_prefix("create a food").is_some();
        let tokens = if food_first {
            [PredefinedToken::Food, PredefinedToken::Treasure]
        } else {
            [PredefinedToken::Treasure, PredefinedToken::Food]
        };
        Some(Effect::Modal {
            choices: tokens.into_iter().map(token).collect(),
            choose_count: 1,
        })
    } else if text.is("create a food token") {
        Some(token(PredefinedToken::Food))
    } else if text.is("create a treasure token") {
        Some(token(PredefinedToken::Treasure))
    } else if text.is("add one mana of any color") {
        Some(Effect::AddManaOfAnyColor { amount: 1 })
    } else {
        let (capability, kind) = if text.strip_prefix("otherwise").is_some() {
            (Conditional, DiagnosticKind::Ambiguous)
        } else if text.strip_prefix("if ").is_some() || text.split(" if ").is_some() {
            (Conditional, DiagnosticKind::Unsupported)
        } else if text.strip_prefix("choose ").is_some() {
            (ModeChoice, DiagnosticKind::Unsupported)
        } else if text.strip_prefix("you may ").is_some() {
            (OptionalChoice, DiagnosticKind::Unsupported)
        } else if draw.is_some() {
            (Draw, DiagnosticKind::Unsupported)
        } else if text.strip_prefix("discard ").is_some() {
            (Discard, DiagnosticKind::Unsupported)
        } else if text.strip_prefix("create ").is_some() {
            (TokenCreation, DiagnosticKind::Unsupported)
        } else if text.strip_prefix("add ").is_some() {
            (ManaAbility, DiagnosticKind::Unsupported)
        } else if text.strip_prefix("search ").is_some() {
            (Search, DiagnosticKind::Unsupported)
        } else if text.split("target").is_some() {
            (Targeting, DiagnosticKind::Unsupported)
        } else {
            (Capability::Effect, DiagnosticKind::Unsupported)
        };
        compiler.error(
            text,
            capability,
            kind,
            "Resolution clause has no supported translation",
        );
        None
    }
}

fn draw_count(text: Text<'_>) -> Option<u32> {
    let (amount, cards) = text.split(" ")?;
    let count = match amount.raw.to_ascii_lowercase().as_str() {
        "a" | "one" => 1,
        "two" => 2,
        "three" => 3,
        "four" => 4,
        "five" => 5,
        "six" => 6,
        "seven" => 7,
        "eight" => 8,
        "nine" => 9,
        "ten" => 10,
        numeral if numeral.bytes().all(|byte| byte.is_ascii_digit()) => numeral.parse().ok()?,
        _ => return None,
    };
    (count > 0 && cards.is(if count == 1 { "card" } else { "cards" })).then_some(count)
}

fn compile_sequence(
    compiler: &mut Compiler<'_>,
    first: Text<'_>,
    rest: Text<'_>,
    depth: usize,
) -> Option<Effect> {
    let a = parse_effect(compiler, first, depth);
    let b = parse_effect(compiler, rest, depth);
    Some(sequence(a?, b?))
}

fn sequence(first: Effect, rest: Effect) -> Effect {
    let mut effects = match first {
        Effect::Multiple(ops) => ops,
        op => vec![op],
    };
    match rest {
        Effect::Multiple(ops) => effects.extend(ops),
        op => effects.push(op),
    }
    Effect::Multiple(effects)
}

fn token(token_type: PredefinedToken) -> Effect {
    Effect::CreatePredefinedToken {
        token_type,
        count: 1,
    }
}
