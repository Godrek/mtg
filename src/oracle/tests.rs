use super::{
    compile_face, Ability, Capability, CompiledFace, DiagnosticKind, OracleFace, SourceField,
};
use crate::action::Action;
use crate::card::{
    CardDatabase, CardType, KeywordAbility, ManaAbility, TriggerCondition, ZoneType,
};
use crate::game::{GameState, Phase};
use crate::mana::Color;
use crate::rules::{
    self,
    decision::{Answer, Instruction},
};
use std::sync::Arc;

fn compile(input: OracleFace<'_>) -> CompiledFace {
    let result = compile_face(input);
    assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
    result.compiled.unwrap()
}

fn permanent<'a>(name: &'a str, oracle_text: &'a str) -> OracleFace<'a> {
    OracleFace {
        name,
        type_line: "Creature — Human",
        oracle_text,
        mana_cost: Some("{1}{G}"),
        power: Some("2"),
        toughness: Some("1"),
    }
}

fn sorcery(oracle_text: &str) -> OracleFace<'_> {
    OracleFace {
        name: "Rites of the North",
        type_line: "Sorcery",
        oracle_text,
        mana_cost: Some("{1}"),
        ..Default::default()
    }
}

fn basic_forest() -> CompiledFace {
    compile(OracleFace {
        name: "Forest",
        type_line: "Basic Land — Forest",
        oracle_text: "({T}: Add {G}.)",
        ..Default::default()
    })
}

#[test]
fn expands_basic_subtype_and_intrinsic_keywords() {
    let forest = basic_forest();
    assert_eq!(forest.abilities().len(), 1);
    assert_eq!(forest.abilities()[0].source, SourceField::TypeLine);
    assert_eq!(
        forest.to_card_def(1).mana_abilities,
        [ManaAbility::TapForColor(Color::Green)]
    );
    let flying = compile(permanent(
        "Sky Warden",
        "Flying (This creature can't be blocked except by creatures with flying or reach.), vigilance",
    ));
    assert_eq!(
        flying.to_card_def(1).keywords,
        [KeywordAbility::Flying, KeywordAbility::Vigilance]
    );
}

#[test]
fn lowers_one_trigger_clause_with_two_event_predicates() {
    let face = compile(permanent(
        "Flubs, the Fool",
        "You may play an additional land on each of your turns.\nWhenever you play a land or cast a spell, draw a card if you have no cards in hand. Otherwise, discard a card.",
    ));
    let definition = face.to_card_def(1);
    assert_eq!(definition.static_abilities.len(), 1);
    assert_eq!(
        definition
            .triggered_abilities
            .iter()
            .map(|t| t.trigger.clone())
            .collect::<Vec<_>>(),
        [
            TriggerCondition::YouPlayALand,
            TriggerCondition::YouCastSpell
        ]
    );
    assert!(matches!(
        &face.abilities()[1].ability,
        Ability::Triggered { program, .. }
            if matches!(program.body.as_slice(), [Instruction::IfHandEmpty { .. }])
    ));
}

#[test]
fn composes_resolution_conditionals_and_sequences() {
    use crate::rules::decision::Artifact;
    let face = compile(sorcery("If you have no cards in hand, draw a card, then create a Food token. Otherwise, discard a card."));
    let Ability::Spell { program, .. } = &face.abilities()[0].ability else {
        panic!("expected spell");
    };
    let [Instruction::IfHandEmpty { empty, otherwise }] = program.body.as_slice() else {
        panic!("expected conditional");
    };
    assert!(matches!(empty.as_slice(), [Instruction::Sequence(effects)]
        if effects == &[Instruction::Draw, Instruction::Create(Artifact::Food)]));
    assert!(matches!(
        otherwise.as_slice(),
        [Instruction::ChooseHandCard { .. }]
    ));
}

#[test]
fn rejects_modes_before_resolution() {
    let modes = "Choose one —\n• Draw a card.\n• Create a Treasure token.";
    let activation = format!("{{T}}: {modes}");
    let trigger = format!("Whenever you discard a card, {modes}");
    for (input, timing) in [
        (sorcery(modes), "casting"),
        (permanent("Guide", &activation), "activation"),
        (permanent("Guide", &trigger), "trigger stack placement"),
    ] {
        let result = compile_face(input);
        assert!(result.compiled.is_none());
        assert!(result
            .diagnostics
            .iter()
            .any(|diagnostic| diagnostic.capability == Capability::ModeChoice
                && diagnostic.message.contains(timing)));
    }
}

#[test]
fn provisioner_compiled_oracle_resolves_landfall() {
    let provisioner = compile(OracleFace {
        name: "Tireless Provisioner",
        type_line: "Creature — Elf Scout",
        oracle_text: concat!(
            "Landfall — Whenever a land you control enters, create a Food token or a Treasure token. ",
            "(Food is an artifact with \"{2}, {T}, Sacrifice this token: You gain 3 life.\" ",
            "Treasure is an artifact with \"{T}, Sacrifice this token: Add one mana of any color.\")",
        ),
        mana_cost: Some("{2}{G}"),
        power: Some("3"),
        toughness: Some("2"),
    });
    let mut db = CardDatabase::new();
    db.insert(provisioner.to_card_def(1));
    db.insert(basic_forest().to_card_def(2));
    let mut game = GameState::new(2);
    game.card_db = Some(Arc::new(db));
    game.rules_v2 = Some(Default::default());
    game.phase = Phase::PreCombatMain;
    game.create_card_in_zone(1, 0, ZoneType::Battlefield);
    let land = game.create_card_in_zone(2, 0, ZoneType::Hand);
    rules::apply_action(&mut game, &Action::PlayLand { object_id: land });
    rules::apply_action(&mut game, &Action::PassPriority);
    rules::apply_action(&mut game, &Action::PassPriority);
    let request = game.rules_v2.as_ref().unwrap().view(&game, 0).unwrap();
    assert_eq!(request.labels, ["Food", "Treasure"]);
    assert!(game.rules_v2.as_ref().unwrap().view(&game, 1).is_none());
    rules::respond_decision(&mut game, request.revision, 0, Answer::Mode(1)).unwrap();
    let token = game
        .battlefield
        .iter()
        .find(|id| game.objects[id].is_token)
        .unwrap();
    let token = game.card_db().get(game.objects[token].card_def_id).unwrap();
    assert_eq!(token.name, "Treasure");
    assert_eq!(token.card_types, [CardType::Artifact]);
    assert!(game.stack.is_empty());
}

#[test]
fn rejects_unknown_tail_with_original_utf8_spans() {
    let text = "Landfall — Whenever a land you control enters, draw a card. Destroy target artifact. Search your library.";
    let result = compile_face(permanent("Oak Keeper", text));
    assert!(result.compiled.is_none());
    let diagnostics = result
        .diagnostics
        .iter()
        .map(|diagnostic| {
            assert_eq!(diagnostic.source, SourceField::OracleText);
            (
                diagnostic.capability,
                &text[diagnostic.span.start..diagnostic.span.end],
            )
        })
        .collect::<Vec<_>>();
    assert_eq!(
        diagnostics,
        [
            (Capability::Targeting, "Destroy target artifact."),
            (Capability::Search, "Search your library."),
        ]
    );
}

#[test]
fn rejects_malformed_costs_keywords_and_conditional_separators() {
    let unsupported = [
        ("Ward {2}\nFlying", Capability::Keyword),
        (
            "Whenever you cast a spell, if you have no cards in hand, draw a card.",
            Capability::Trigger,
        ),
        (
            "{T}: Draw a card. Add one mana of any color.",
            Capability::ManaAbility,
        ),
        ("{1}, {Q}: Draw a card.", Capability::Activation),
        (
            "Whenever you play a land, draw a card, then ",
            Capability::Sequence,
        ),
    ];
    for (text, expected) in unsupported {
        let result = compile_face(permanent("Oak Keeper", text));
        assert!(result.compiled.is_none(), "{text}");
        assert!(
            result
                .diagnostics
                .iter()
                .any(|diagnostic| diagnostic.capability == expected),
            "{:?}",
            result.diagnostics
        );
    }
    let result = compile_face(sorcery("Draw a card. Otherwise, discard a card."));
    assert!(result.compiled.is_none());
    assert_eq!(result.diagnostics[0].kind, DiagnosticKind::Ambiguous);

    let result = compile_face(OracleFace {
        mana_cost: Some("{2}{C}garbage"),
        ..sorcery("Draw a card.")
    });
    assert!(result.compiled.is_none());
    assert_eq!(result.diagnostics[0].source, SourceField::ManaCost);
}

#[test]
fn diagnoses_clauses_in_an_unsupported_activated_ability() {
    let result = compile_face(permanent(
        "Oak Keeper",
        "{T}, Pay 4 life: Destroy target creature.",
    ));
    assert!(result.compiled.is_none());
    assert_eq!(
        result
            .diagnostics
            .iter()
            .map(|d| d.capability)
            .collect::<Vec<_>>(),
        [Capability::Activation, Capability::Targeting]
    );
}
