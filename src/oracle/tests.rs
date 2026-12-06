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
fn compiles_explore_in_oracle_order_and_reuses_fixed_draw() {
    use crate::card::Effect;

    let text = "You may play an additional land this turn.\nDraw a card.";
    let explore = compile(OracleFace {
        name: "Explore",
        mana_cost: Some("{1}{G}"),
        ..sorcery(text)
    });
    let [compiled] = explore.abilities() else {
        panic!("Expected one spell ability");
    };
    let Ability::Spell { effect, program } = &compiled.ability else {
        panic!("Expected a spell");
    };
    assert_eq!(&text[compiled.span.start..compiled.span.end], text);
    assert_eq!(
        effect,
        &Effect::Multiple(vec![Effect::ExtraLandDrop, Effect::DrawCards { count: 1 }])
    );
    assert_eq!(
        program.body,
        [Instruction::Sequence(vec![
            Instruction::GrantLandPlay,
            Instruction::Draw,
        ])]
    );

    let spell = compile(sorcery("Draw two cards, then you draw 7 cards."));
    let Ability::Spell { program, .. } = &spell.abilities()[0].ability else {
        panic!("Expected a spell");
    };
    assert_eq!(
        program.body,
        [Instruction::Sequence(vec![
            Instruction::DrawCards(2),
            Instruction::DrawCards(7),
        ])]
    );
}

#[test]
fn compiles_fixed_cost_graveyard_return_activations() {
    use crate::card::{Effect, TargetSpec};
    use crate::mana::ManaCost;

    for (text, cost, requires_tap, tapped) in [
        (
            "{1}: Return target creature card from your graveyard to the battlefield.",
            ManaCost::new(1, 0, 0, 0, 0, 0),
            false,
            false,
        ),
        (
            "{2}{B}, {T}: Return target creature card from your graveyard to the battlefield tapped.",
            ManaCost::new(2, 0, 0, 1, 0, 0),
            true,
            true,
        ),
    ] {
        let face = compile(permanent("Grave Keeper", text));
        let [compiled] = face.abilities() else {
            panic!("Expected one activation");
        };
        let Ability::TargetedActivated(ability) = &compiled.ability else {
            panic!("Expected a targeted activation");
        };
        assert_eq!(ability.description, text);
        assert_eq!(ability.cost, cost);
        assert_eq!(ability.requires_tap, requires_tap);
        assert_eq!(
            ability.effect,
            Effect::ReturnFromGraveyardToBattlefield {
                target: TargetSpec::CreatureCardInOwnGraveyard,
                tapped,
            },
        );
    }
}

#[test]
fn rejects_unsupported_draw_permission_and_graveyard_clauses() {
    for (text, expected) in [
        ("Draw X cards.", Capability::Draw),
        ("Draw two card.", Capability::Draw),
        ("Draw 4294967296 cards.", Capability::Draw),
        (
            "You may play an additional land from your graveyard this turn.\nDraw a card.",
            Capability::OptionalChoice,
        ),
        (
            "You may play an additional land this turn if you have no cards in hand.",
            Capability::Conditional,
        ),
        (
            "You may play an additional land this turn. Draw a card. Search your library.",
            Capability::Search,
        ),
        (
            "Return target creature card from your graveyard to the battlefield tapped.",
            Capability::Targeting,
        ),
    ] {
        let result = compile_face(sorcery(text));
        assert!(result.compiled.is_none(), "{text}");
        assert_eq!(result.diagnostics[0].capability, expected, "{text}");
    }

    for (text, expected) in [
        (
            "{X}: Return target creature card from your graveyard to the battlefield.",
            Capability::Activation,
        ),
        (
            "{1}, Sacrifice a creature: Return target creature card from your graveyard to the battlefield.",
            Capability::Activation,
        ),
        (
            "{1}: Return target creature card from a graveyard to the battlefield.",
            Capability::Targeting,
        ),
        (
            "{1}: Return target Rat creature card from your graveyard to the battlefield.",
            Capability::Targeting,
        ),
        (
            "{1}: Return target creature card from your graveyard to the battlefield tapped. Activate only as a sorcery.",
            Capability::Targeting,
        ),
    ] {
        let result = compile_face(permanent("Grave Keeper", text));
        assert!(result.compiled.is_none(), "{text}");
        assert_eq!(result.diagnostics[0].capability, expected, "{text}");
    }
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

#[test]
fn additive_land_types_follow_live_sources_and_preserve_action_ids() {
    use crate::action::legal_actions;
    use crate::mana::ManaCost;
    use ZoneType::{Battlefield, Graveyard, Hand};

    let mut db = CardDatabase::new();
    for (id, name, type_line, oracle_text) in [
        (
            1,
            "Grove",
            "Land",
            "Each land is a Forest in addition to its other land types.",
        ),
        (
            2,
            "Canopy",
            "Enchantment",
            "Lands you control are every basic land type in addition to their other types.",
        ),
        (3, "Gateway", "Land — Gate", "{T}: Add {C}."),
        (4, "Empty", "Land", ""),
    ] {
        db.insert(
            compile(OracleFace {
                name,
                type_line,
                oracle_text,
                mana_cost: (type_line == "Enchantment").then_some("{G}"),
                ..Default::default()
            })
            .to_card_def(id),
        );
    }
    let mut game = GameState::new(2);
    game.card_db = Some(Arc::new(db));
    game.rules_v2 = Some(Default::default());
    game.phase = Phase::PreCombatMain;
    let land = game.create_card_in_zone(3, 0, Battlefield);
    let opposing = game.create_card_in_zone(4, 1, Battlefield);
    let tap = |index| Action::ActivateManaAbility {
        object_id: land,
        ability_index: index,
    };
    let green = tap(5); // one printed slot, followed by fixed WUBRG slots
    let blue = tap(2);
    assert_eq!(
        game.effective_mana_abilities(land),
        [(0, ManaAbility::TapForColorless)]
    );
    let grove = game.create_card_in_zone(1, 1, Battlefield);
    assert!(legal_actions(&game).contains(&green));
    assert!(game.has_subtype(opposing, "Forest"));
    let canopy = game.create_card_in_zone(2, 0, Battlefield);
    assert!(game.has_subtype(land, "Gate"));
    assert!(game.has_subtype(land, "Island"));
    assert!(!game.has_subtype(opposing, "Island"));
    for color in Color::ALL {
        assert_eq!(
            game.effective_mana_abilities(land)
                .iter()
                .filter(|(_, a)| *a == ManaAbility::TapForColor(color))
                .count(),
            1
        );
    }
    let fresh = game.create_card_in_zone(4, 0, Hand);
    assert!(!game.has_subtype(fresh, "Forest"));
    rules::apply_action(&mut game, &Action::PlayLand { object_id: fresh });
    assert_eq!(game.effective_mana_abilities(fresh).len(), 5);
    let snapshot = game.snapshot();
    game.set_permanent_controller(canopy, 1);
    assert!(!game.has_subtype(land, "Island"));
    assert!(game.has_subtype(opposing, "Island"));
    assert!(!legal_actions(&game).contains(&blue));
    assert!(legal_actions(&game).contains(&green));
    rules::apply_action(&mut game, &blue);
    assert!(!game.objects[&land].tapped);
    game.set_permanent_controller(land, 1);
    assert!(game.has_subtype(land, "Island"));
    game.move_object(canopy, Battlefield, Graveyard);
    assert!(!game.has_subtype(land, "Island"));
    game.move_object(grove, Battlefield, Graveyard);
    assert!(game.effective_mana_abilities(opposing).is_empty());
    game.move_object(grove, Graveyard, Battlefield);
    assert_eq!(
        game.effective_mana_abilities(opposing),
        [(4, ManaAbility::TapForColor(Color::Green))]
    );
    game.restore(snapshot);
    assert!(legal_actions(&game).contains(&blue));
    assert!(!game.has_subtype(opposing, "Island"));
    let cost = ManaCost::new(0, 0, 2, 0, 0, 0);
    assert!(rules::can_auto_pay(&game, 0, &cost, None));
    assert!(!rules::can_auto_pay(&game, 0, &cost, Some(fresh)));
    rules::apply_action(&mut game, &blue);
    assert!(game.objects[&land].tapped);
    assert_eq!(game.players[0].mana_pool.blue, 1);
    assert!(game.has_subtype(land, "Gate"));
}

#[test]
fn targeted_activation_rechecks_incarnations_and_live_legality() {
    use crate::{action::legal_actions, game::Target};
    use ZoneType::{Battlefield, Exile};
    let mut db = CardDatabase::new();
    let equipment = compile(OracleFace {
        name: "Equipment fixture",
        type_line: "Artifact — Equipment",
        mana_cost: Some("{1}"),
        oracle_text: "Equipped creature has haste and shroud.\nEquip {1}",
        ..Default::default()
    });
    db.insert(equipment.to_card_def(1));
    db.insert(compile(permanent("Invoker", "{T}: Untap target creature.")).to_card_def(2));
    let mut game = GameState::new(2);
    game.card_db = Some(Arc::new(db));
    game.rules_v2 = Some(Default::default());
    game.phase = Phase::PreCombatMain;
    let gear = game.create_card_in_zone(1, 0, Battlefield);
    let old = game.create_card_in_zone(2, 0, Battlefield);
    let new = game.create_card_in_zone(2, 0, Battlefield);
    let foe = game.create_card_in_zone(2, 1, Battlefield);
    game.refresh_continuous_effects();
    let equip = |target_id| Action::Equip {
        equipment_id: gear,
        target_id,
    };
    let resolve = |game: &mut GameState| {
        rules::apply_action(game, &Action::PassPriority);
        rules::apply_action(game, &Action::PassPriority);
    };
    assert!(!legal_actions(&game).contains(&equip(old))); // insufficient mana
    game.players[0].mana_pool.colorless = 5;
    game.phase = Phase::Upkeep;
    assert!(!legal_actions(&game).contains(&equip(old)));
    game.phase = Phase::PreCombatMain;
    assert!(!legal_actions(&game).contains(&equip(foe)));
    rules::apply_action(&mut game, &equip(old));
    assert_eq!(game.players[0].mana_pool.colorless, 4);
    assert_eq!(game.stack.len(), 1);
    assert!(!legal_actions(&game).contains(&equip(new)));
    assert_eq!(game.objects[&gear].attached_to, None);
    resolve(&mut game);
    assert_eq!(game.objects[&old].attachments, [gear]);
    assert!(game.has_keyword(old, KeywordAbility::Haste));
    assert!(!legal_actions(&game).contains(&equip(old)));

    rules::apply_action(&mut game, &equip(new));
    let pending = game.snapshot();
    game.move_object(new, Battlefield, Exile);
    game.move_object(new, Exile, Battlefield);
    resolve(&mut game);
    assert_eq!(game.objects[&gear].attached_to, Some(old));
    assert_eq!(game.players[0].mana_pool.colorless, 3);

    game.restore(pending.clone());
    game.set_permanent_controller(new, 1);
    resolve(&mut game);
    assert_eq!(game.objects[&gear].attached_to, Some(old));

    game.restore(pending.clone());
    game.objects
        .get_mut(&new)
        .unwrap()
        .temp_keywords
        .push(KeywordAbility::Shroud);
    game.invalidate_characteristics_cache();
    resolve(&mut game);
    assert_eq!(game.objects[&gear].attached_to, Some(old));

    game.restore(pending.clone());
    game.move_object(gear, Battlefield, Exile);
    game.move_object(gear, Exile, Battlefield);
    resolve(&mut game);
    assert_eq!(game.objects[&gear].attached_to, None);
    assert!(game.objects[&old].attachments.is_empty());
    assert!(!game.has_keyword(old, KeywordAbility::Haste));

    game.restore(pending);
    resolve(&mut game);
    assert_eq!(game.objects[&new].attachments, [gear]);
    assert!(game.objects[&old].attachments.is_empty());
    game.move_object(new, Battlefield, Exile);
    assert_eq!(game.objects[&gear].attached_to, None);
    assert!(game.objects[&new].attachments.is_empty());

    // The independent untap ability survives loss of its source. An invalid
    // declaration pays no tap cost, and a returned target is a new object.
    let untap = Action::ActivateAbility {
        object_id: old,
        ability_index: 0,
        targets: vec![Target::Object(foe)],
    };
    game.objects.get_mut(&old).unwrap().summoning_sick = false;
    game.objects.get_mut(&foe).unwrap().tapped = true;
    rules::apply_action(
        &mut game,
        &Action::ActivateAbility {
            object_id: old,
            ability_index: 0,
            targets: vec![],
        },
    );
    assert!(!game.objects[&old].tapped);
    rules::apply_action(&mut game, &untap);
    assert!(game.objects[&old].tapped);
    let pending = game.snapshot();
    game.move_object(old, Battlefield, Exile);
    resolve(&mut game);
    assert!(!game.objects[&foe].tapped);
    game.restore(pending);
    game.move_object(foe, Battlefield, Exile);
    game.move_object(foe, Exile, Battlefield);
    game.objects.get_mut(&foe).unwrap().tapped = true;
    resolve(&mut game);
    assert!(game.objects[&foe].tapped);
}

#[test]
fn return_activation_uses_owner_and_revalidates_current_incarnation() {
    use crate::{action::legal_actions, events::RulesEventKind, game::Target};
    use ZoneType::{Battlefield, Exile, Hand};
    let mut db = CardDatabase::new();
    db.insert(
        compile(permanent(
            "Mage",
            "{1}: Return target creature to its owner's hand.",
        ))
        .to_card_def(1),
    );
    db.insert(basic_forest().to_card_def(2));
    db.insert(
        compile(OracleFace {
            name: "Equipment fixture",
            type_line: "Artifact — Equipment",
            mana_cost: Some("{1}"),
            oracle_text: "Equipped creature has haste and hexproof.\nEquip {1}",
            ..Default::default()
        })
        .to_card_def(3),
    );
    let mut game = GameState::new(2);
    game.card_db = Some(Arc::new(db));
    game.rules_v2 = Some(Default::default());
    game.phase = Phase::PreCombatMain;
    let mage = game.create_card_in_zone(1, 0, Battlefield);
    let target = game.create_card_in_zone(1, 1, Battlefield);
    let forest = game.create_card_in_zone(2, 0, Battlefield);
    let gear = game.create_card_in_zone(3, 0, Battlefield);
    game.set_permanent_controller(target, 0);
    game.attach(gear, target);
    game.refresh_continuous_effects();
    game.objects.get_mut(&target).unwrap().plus_counters = 2;
    game.objects.get_mut(&target).unwrap().tapped = true;
    game.players[0].mana_pool.colorless = 1;
    let activate = |id| Action::ActivateAbility {
        object_id: mage,
        ability_index: 0,
        targets: vec![Target::Object(id)],
    };
    assert!(!legal_actions(&game).contains(&activate(forest)));
    assert!(legal_actions(&game).contains(&activate(target)));
    rules::apply_action(&mut game, &activate(target));
    let pending = game.snapshot();
    let resolve = |g: &mut GameState| {
        rules::apply_action(g, &Action::PassPriority);
        rules::apply_action(g, &Action::PassPriority);
    };
    game.move_object(mage, Battlefield, Exile);
    resolve(&mut game);
    assert!(game.players[1].hand.contains(&target));
    assert!(!game.players[0].hand.contains(&target));
    assert_eq!(game.objects[&gear].attached_to, None);
    assert!(game.objects[&target].attachments.is_empty());
    let new = &game.objects[&target];
    assert_eq!(
        (new.controller, new.plus_counters, new.tapped),
        (1, 0, false)
    );
    assert!(
        matches!(game.rules_events.last().unwrap().kind, RulesEventKind::ZoneTransition { before, after }
        if before.tapped && before.controller == 0 && after.controller == 1 && after.object.zone == Hand &&
            after.object.generation == before.object.generation + 1)
    );
    game.restore(pending.clone());
    game.move_object(target, Battlefield, Exile);
    game.move_object(target, Exile, Battlefield);
    resolve(&mut game);
    assert!(game.battlefield.contains(&target));
    game.restore(pending.clone());
    game.objects
        .get_mut(&target)
        .unwrap()
        .temp_keywords
        .push(KeywordAbility::Shroud);
    game.invalidate_characteristics_cache();
    resolve(&mut game);
    assert!(game.battlefield.contains(&target));
    game.restore(pending);
    game.objects.get_mut(&target).unwrap().is_token = true;
    resolve(&mut game);
    assert!(!game.objects.contains_key(&target));
    assert!(!game.players[1].hand.contains(&target));
    assert!(
        matches!(game.rules_events.last().unwrap().kind, RulesEventKind::ZoneTransition { after, .. } if after.token && after.object.zone == Hand)
    );
}

#[test]
fn return_preflight_rejects_special_rules_without_writes() {
    use crate::rules::movement::{transition, Destination, MoveError, ZoneRef};
    let mut db = CardDatabase::new();
    db.insert(basic_forest().to_card_def(1));
    let mut game = GameState::new_commander(2);
    game.card_db = Some(Arc::new(db));
    let id = game.create_card_in_zone(1, 0, ZoneType::Battlefield);
    let reference = ZoneRef {
        id,
        generation: game.objects[&id].zone_change_count,
        zone: ZoneType::Battlefield,
    };
    let attempt = |g: &mut GameState, r| transition(g, 1, r, Destination::OwnersHand);
    assert_eq!(
        attempt(
            &mut game,
            ZoneRef {
                zone: ZoneType::Hand,
                ..reference
            }
        ),
        Err(MoveError::StaleSource)
    );
    game.players[0].commander_object_id = Some(id);
    assert_eq!(
        attempt(&mut game, reference),
        Err(MoveError::CommanderChoice)
    );
    game.players[0].commander_object_id = None;
    let linked = game.create_card_in_zone(1, 1, ZoneType::Exile);
    game.objects.get_mut(&linked).unwrap().exiled_by = Some(id);
    assert_eq!(attempt(&mut game, reference), Err(MoveError::LinkedExile));
    assert!(game.players[1].exile.contains(&linked));
    assert_eq!(game.objects[&id].zone_change_count, reference.generation);
    assert!(game.rules_events.is_empty());
    assert!(game.battlefield.contains(&id));
}
