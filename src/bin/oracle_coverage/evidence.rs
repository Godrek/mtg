//! Coverage evidence executed against compiled corpus definitions.
use std::sync::Arc;

use mtg_gto::{
    action::{legal_actions, Action},
    card::{sample::ids, CardDef, CardType, ObjectId, Subtype, Supertype, ZoneType},
    game::{CardDatabase, GameState, Phase, StackSource},
    layers::StaticAbility,
    mana::ManaCost,
    oracle::{
        compile_face,
        corpus::{CorpusCard, CorpusFace},
        CompiledFace, OracleFace,
    },
    rules,
};
use serde::Serialize;
use sha2::{Digest, Sha256};

const PROVISIONER: &str = "ab8d5f5c-1976-4f77-8ed2-8d28ee666741";
const EXPLORE: &str = "b8f566ea-8283-4afa-9ac8-737e26419283";
const AZUSA: &str = "6c2c8bf3-9bf8-4a86-89d3-3bb36260dc51";
const AZUSA_FACE_SHA256: &str = "06cce43b5f7807177ea15dda777c2452bc11f8ef33f10e0ff8701c83f195a218";

#[derive(Serialize)]
pub struct Scenario {
    pub name: &'static str,
    pub status: &'static str,
    pub detail: Option<&'static str>,
}

pub fn manual_witness(card: &CorpusCard, face: &CorpusFace) -> Option<&'static str> {
    if card.oracle_id != AZUSA || !card.supports_layout() {
        return None;
    }
    let fields = [
        face.name.as_str(),
        face.type_line.as_str(),
        face.oracle_text.as_str(),
        face.mana_cost.as_deref().unwrap_or_default(),
        face.power.as_deref().unwrap_or_default(),
        face.toughness.as_deref().unwrap_or_default(),
    ];
    if format!("{:x}", Sha256::digest(fields.join("\0"))) != AZUSA_FACE_SHA256 {
        return None;
    }
    let definition = CardDef {
        id: ids::MIKU_LOST_BUT_SINGING,
        name: face.name.clone(),
        card_types: vec![CardType::Creature],
        supertypes: vec![Supertype::Legendary],
        subtypes: vec![Subtype("Human".into()), Subtype("Monk".into())],
        mana_cost: Some(ManaCost::new(2, 0, 0, 0, 0, 1)),
        power: Some(1),
        toughness: Some(2),
        static_abilities: vec![StaticAbility::ExtraLandDrops { count: 2 }],
        ..Default::default()
    };
    azusa(definition)
        .ok()
        .map(|()| "manual_ir_witness_azusa_extra_land_plays")
}

fn azusa(definition: CardDef) -> Result<(), &'static str> {
    let id = definition.id;
    let mut game = scenario_game(definition, 0)?;
    game.reset_land_plays(0);
    let source = game.create_card_in_zone(id, 0, ZoneType::Battlefield);
    if game.land_plays_available(0) != 3 || game.land_plays_available(1) != 1 {
        return Err("Static permission failed to grant two additional plays to its controller");
    }
    for _ in 0..2 {
        let land = game.create_card_in_zone(ids::FOREST, 0, ZoneType::Hand);
        apply(&mut game, Action::PlayLand { object_id: land })?;
    }
    game.move_object(source, ZoneType::Battlefield, ZoneType::Graveyard);
    if game.land_plays_available(0) != 0 {
        return Err("Removing the source left extra land plays available");
    }
    game.create_card_in_zone(id, 0, ZoneType::Battlefield);
    (game.land_plays_available(0) == 1)
        .then_some(())
        .ok_or("Restoring the source failed to preserve the spent land plays")
}

pub fn scenarios(
    card: &CorpusCard,
    face_index: usize,
    compiled: Option<&CompiledFace>,
) -> Vec<Scenario> {
    if card.oracle_id == EXPLORE && face_index == 0 {
        return [true, false]
            .into_iter()
            .map(|use_extra| resource_evidence(compiled, ResourceScenario::Explore { use_extra }))
            .collect();
    }
    let scenario = match card.oracle_id.as_str() {
        "ca204b66-8d0c-431a-8d34-282f7c2d17da" => {
            Some(ResourceScenario::Equipment { shroud: true })
        }
        "c8b143ad-43ec-4e0d-a440-e348daa31391" => {
            Some(ResourceScenario::Equipment { shroud: false })
        }
        "645fb11b-d684-4bec-8532-8fa97e8f7b28" => Some(ResourceScenario::ReturnLand),
        AZUSA => Some(ResourceScenario::ExtraLand),
        "0895c9b7-ae7d-4bb3-af17-3b75deb50a25" | "0bc7f093-bef0-4f1a-852c-4b75ebf54838" => {
            Some(ResourceScenario::CommanderMana)
        }
        "8dd5f5af-d2d8-4356-8617-8381081b930c" => Some(ResourceScenario::GlobalForest),
        "bdbde5d0-f5e4-44da-b27c-b4ad6f374cc9" | "d90882ae-6572-4214-8d9c-0bdfb75f9be2" => {
            Some(ResourceScenario::ControllerLandTypes)
        }
        _ => None,
    };
    if let Some(scenario) = scenario.filter(|_| face_index == 0) {
        return vec![resource_evidence(compiled, scenario)];
    }
    if card.oracle_id != PROVISIONER || face_index != 0 {
        return Vec::new();
    }
    [
        ("controller_land_creates_food", 0, Some("Food")),
        ("controller_land_creates_treasure", 0, Some("Treasure")),
        ("opponent_land_does_not_trigger", 1, None),
    ]
    .into_iter()
    .map(|(name, actor, token)| {
        let Some(compiled) = compiled else {
            return Scenario {
                name,
                status: "blocked",
                detail: Some("Pinned face did not compile"),
            };
        };
        match provisioner(compiled, actor, token) {
            Ok(()) => Scenario {
                name,
                status: "passed",
                detail: None,
            },
            Err(detail) => Scenario {
                name,
                status: "failed",
                detail: Some(detail),
            },
        }
    })
    .collect()
}

fn resource_evidence(compiled: Option<&CompiledFace>, scenario: ResourceScenario) -> Scenario {
    let result = compiled.map(|face| strict_resource_scenario(face, scenario));
    Scenario {
        name: match scenario {
            ResourceScenario::Equipment { .. } => "strict_equip_with_targeted_response",
            ResourceScenario::ReturnLand => "strict_return_land_to_owner_hand",
            ResourceScenario::ExtraLand => "strict_extra_land_limit",
            ResourceScenario::CommanderMana => "strict_commander_color_choice",
            ResourceScenario::GlobalForest => "strict_land_grants_itself_green",
            ResourceScenario::ControllerLandTypes => "strict_cast_using_derived_blue",
            ResourceScenario::Explore { use_extra: true } => "strict_explore_extra_land_and_draw",
            ResourceScenario::Explore { use_extra: false } => {
                "strict_explore_unused_allowance_expires"
            }
        },
        status: match result {
            None => "blocked",
            Some(Err(_)) => "failed",
            Some(Ok(())) => "passed",
        },
        detail: result.and_then(Result::err),
    }
}

fn provisioner(
    compiled: &CompiledFace,
    actor: usize,
    expected_token: Option<&str>,
) -> Result<(), &'static str> {
    let mut game = scenario_game(compiled.to_card_def(ids::TIRELESS_PROVISIONER), actor)?;
    let provisioner = game.create_card_in_zone(ids::TIRELESS_PROVISIONER, 0, ZoneType::Battlefield);
    let land = game.create_card_in_zone(ids::FOREST, actor, ZoneType::Hand);
    apply(&mut game, Action::PlayLand { object_id: land })?;
    let Some(expected_token) = expected_token else {
        return game
            .stack
            .is_empty()
            .then_some(())
            .ok_or("Opponent's land produced a trigger");
    };

    match game.stack.as_slice() {
        [entry] if matches!(entry.source, StackSource::TriggeredAbility { source_id, .. } if source_id == provisioner) =>
            {}
        _ => {
            return Err(
                "Playing the controller's land did not put exactly one source trigger on the stack",
            )
        }
    }
    apply(&mut game, Action::PassPriority)?;
    apply(&mut game, Action::PassPriority)?;
    let request = game
        .rules_v2
        .as_ref()
        .and_then(|state| state.view(&game, 0))
        .ok_or("Resolving the trigger did not request a token choice")?;
    if request.labels.len() != 2 || !legal_actions(&game).is_empty() {
        return Err("Decision boundary did not suspend with two choices");
    }
    let chosen = request
        .labels
        .iter()
        .position(|label| label == expected_token)
        .ok_or("Expected token was absent from the decision")?;
    rules::respond_decision(
        &mut game,
        request.revision,
        0,
        request.options[chosen].clone(),
    )
    .map_err(|_| "Game rejected the legal token choice")?;
    let tokens: Vec<_> = game
        .battlefield
        .iter()
        .map(|id| &game.objects[id])
        .filter(|object| object.is_token)
        .collect();
    match tokens.as_slice() {
        [token]
            if token.controller == 0
                && game.card_db().get(token.card_def_id).is_some_and(|def| {
                    def.name == expected_token && def.card_types == [CardType::Artifact]
                })
                && game.resolving_entry.is_none() =>
        {
            Ok(())
        }
        _ => Err("Resolution did not complete with exactly the chosen artifact token"),
    }
}

fn scenario_game(definition: CardDef, actor: usize) -> Result<GameState, &'static str> {
    // The only supporting permanent is a basic land with its intrinsic mana ability.
    let forest = compile_face(OracleFace {
        name: "Forest",
        type_line: "Basic Land — Forest",
        mana_cost: Some(""),
        ..Default::default()
    })
    .compiled
    .ok_or("Supporting basic land failed to compile")?;
    let mut db = CardDatabase::new();
    db.insert(forest.to_card_def(ids::FOREST));
    db.insert(definition);
    let mut game = GameState::new_commander(2);
    game.card_db = Some(Arc::new(db));
    game.rules_v2 = Some(Default::default());
    game.phase = Phase::PreCombatMain;
    game.active_player = actor;
    game.priority_player = actor;
    Ok(game)
}

fn apply(game: &mut GameState, action: Action) -> Result<(), &'static str> {
    if !legal_actions(game).contains(&action) {
        return Err("Expected scenario action was not legal");
    }
    rules::apply_action(game, &action);
    Ok(())
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ResourceScenario {
    ReturnLand,
    Equipment { shroud: bool },
    ExtraLand,
    CommanderMana,
    GlobalForest,
    ControllerLandTypes,
    Explore { use_extra: bool },
}

/// Deterministic scenario decks isolate the pinned subject and never count as preset admission.
fn strict_resource_scenario(
    face: &CompiledFace,
    scenario: ResourceScenario,
) -> Result<(), &'static str> {
    use mtg_gto::session::{StrictError, StrictSession};
    let forest = compile_face(OracleFace {
        name: "Forest",
        type_line: "Basic Land — Forest",
        ..Default::default()
    })
    .compiled
    .ok_or("Forest did not compile")?;
    let equipment = matches!(scenario, ResourceScenario::Equipment { .. });
    let commander = compile_face(OracleFace {
        name: "Scenario Commander",
        type_line: "Legendary Creature — Elf",
        mana_cost: Some(if equipment { "{G}" } else { "{G}{U}" }),
        oracle_text: if equipment {
            "{1}: Untap target creature."
        } else {
            ""
        },
        power: Some("1"),
        toughness: Some("1"),
        ..Default::default()
    })
    .compiled
    .ok_or("Supporting commander did not compile")?;
    let land_permission = scenario == ResourceScenario::ExtraLand;
    let mut deck = vec![2; 100];
    deck[0] = 1;
    let mut catalog = std::collections::BTreeMap::from([(1, commander), (2, forest)]);
    let subject = if land_permission {
        1
    } else {
        deck[1] = 3;
        3
    };
    catalog.insert(subject, face.clone());
    let mut session = (1..=128)
        .find_map(|seed| {
            let game = StrictSession::new(&catalog, [&deck; 2], [1; 2], seed).ok()?;
            (land_permission
                || game.state().players[0]
                    .hand
                    .iter()
                    .any(|id| game.state().objects[id].card_def_id == subject))
            .then_some(game)
        })
        .ok_or("Failed to admit seeded scenario with subject available")?;
    let mut land_turn = 0;
    let mut plays = 0;
    for _ in 0..600 {
        let state = session.state();
        let actor = state.priority_player;
        let actions = legal_actions(state);
        let main = actor == 0 && state.active_player == 0 && state.phase == Phase::PreCombatMain;
        if let ResourceScenario::Explore { use_extra } = scenario {
            if main && state.land_plays_available(0) == 0 {
                if let Some(Action::CastSpell { object_id, .. }) = actions.iter().find(|action| {
                    matches!(action, Action::CastSpell { object_id, targets }
                        if state.objects[object_id].card_def_id == subject && targets.is_empty())
                }) {
                    return strict_explore(&mut session, *object_id, use_extra);
                }
            }
        }
        let source = state
            .battlefield
            .iter()
            .copied()
            .find(|id| state.objects[id].card_def_id == subject);
        if let Some(id) = source.filter(|_| main && state.stack.is_empty()) {
            if let ResourceScenario::Equipment { shroud } = scenario {
                let host = state.players[0].commander_object_id.unwrap();
                let opponent = state.players[1].commander_object_id.unwrap();
                let equip = Action::Equip {
                    equipment_id: id,
                    target_id: host,
                };
                if actions.contains(&equip)
                    && state.battlefield.contains(&opponent)
                    && rules::can_auto_pay(state, 1, &ManaCost::new(1, 0, 0, 0, 0, 0), None)
                {
                    return strict_equip(&mut session, id, host, opponent, shroud);
                }
            }
            if scenario == ResourceScenario::ReturnLand {
                let generation = state.objects[&id].zone_change_count;
                let action = Action::ActivateAbility {
                    object_id: id,
                    ability_index: 0,
                    targets: vec![],
                };
                let fabricated = Action::ActivateAbility {
                    object_id: id,
                    ability_index: 0,
                    targets: vec![mtg_gto::game::Target::Object(id)],
                };
                let revision = session.revision();
                if session.apply_action(revision, actor, &fabricated)
                    != Err(StrictError::IllegalAction)
                {
                    return Err("A self return accepted a target");
                }
                session
                    .apply_action(revision, actor, &action)
                    .map_err(|_| "Return activation failed")?;
                if session.state().stack.len() != 1 || !session.state().battlefield.contains(&id) {
                    return Err("Land moved before both players passed");
                }
                for _ in 0..2 {
                    let actor = session.state().priority_player;
                    session
                        .apply_action(session.revision(), actor, &Action::PassPriority)
                        .map_err(|_| "Pass failed")?;
                }
                let after = session.state();
                return (after.players[0].hand.contains(&id) && !after.battlefield.contains(&id)
                    && matches!(after.rules_events.last().map(|e| e.kind),
                        Some(mtg_gto::events::RulesEventKind::ZoneTransition { before, after })
                        if before.object.generation == generation && after.object.generation == generation + 1
                            && before.object.id == id && after.owner == 0 && !after.tapped))
                    .then_some(()).ok_or("Incorrect return destination or transition fact");
            }
            if scenario == ResourceScenario::GlobalForest {
                let tap = Action::ActivateManaAbility {
                    object_id: id,
                    ability_index: 4,
                };
                session
                    .apply_action(session.revision(), actor, &tap)
                    .map_err(|_| "Missing intrinsic Forest ability")?;
                return (session.state().players[actor].mana_pool.green == 1
                    && session.state().objects[&id].tapped)
                    .then_some(())
                    .ok_or("Global Forest ability produced incorrect mana");
            }
            if scenario == ResourceScenario::ControllerLandTypes {
                if let Some(cast) = actions
                    .iter()
                    .find(|a| matches!(a, Action::CastCommander { .. }))
                {
                    let before = state.rules_events.len();
                    session
                        .apply_action(session.revision(), actor, cast)
                        .map_err(|_| "Derived blue payment failed")?;
                    let after = session.state();
                    let paid = after.rules_events[before..]
                        .iter()
                        .filter(|e| e.kind == mtg_gto::events::RulesEventKind::TappedForMana)
                        .count();
                    return (paid == 2 && after.stack.len() == 1)
                        .then_some(())
                        .ok_or("Expected two distinct sources to pay for commander");
                }
            }
            if scenario == ResourceScenario::CommanderMana {
                let activate = |index| Action::ActivateManaAbility {
                    object_id: id,
                    ability_index: index,
                };
                let revision = session.revision();
                if session.apply_action(revision, actor, &activate(0))
                    != Err(StrictError::IllegalAction)
                    || session.revision() != revision
                {
                    return Err("Off-identity activation was accepted or mutated revision");
                }
                for index in 0..6 {
                    if actions.contains(&activate(index)) != matches!(index, 1 | 4) {
                        return Err("Incorrect commander color choices");
                    }
                }
                session
                    .apply_action(revision, actor, &activate(1))
                    .map_err(|_| "Blue activation failed")?;
                return (session.state().players[0].mana_pool.blue == 1
                    && session.state().rules_events.last().is_some_and(|event| {
                        event.kind == mtg_gto::events::RulesEventKind::TappedForMana
                            && event.object == id
                            && event.actor == actor
                    })
                    && session.state().objects[&id].tapped
                    && session.state().stack.is_empty())
                .then_some(())
                .ok_or("Incorrect mana output");
            }
            if land_permission && state.land_plays_available(0) == 0 {
                let hand = &state.players[0].hand;
                let land = hand.first().ok_or("Missing fourth land for rejection")?;
                let extra = Action::PlayLand { object_id: *land };
                if plays != 3 {
                    return Err("Incorrect number of permitted land plays");
                }
                return (session.apply_action(session.revision(), actor, &extra)
                    == Err(StrictError::IllegalAction))
                .then_some(())
                .ok_or("Fourth land was accepted");
            }
        }
        let priority = |a: &Action| match a {
            Action::MulliganKeep => 0,
            Action::CastCommander { .. } if (main && land_permission) || equipment => 1,
            Action::PlayLand { .. } if equipment && actor == 1 => 2,
            Action::CastSpell { object_id, .. } | Action::PlayLand { object_id }
                if main
                    && !matches!(scenario, ResourceScenario::Explore { .. })
                    && state.objects[object_id].card_def_id == subject =>
            {
                1
            }
            Action::PlayLand { .. } if main => 2,
            Action::DeclareAttackers { attackers } if attackers.is_empty() => 3,
            Action::DeclareBlockers { blocks } if blocks.is_empty() => 3,
            Action::PassPriority | Action::Discard { .. } => 4,
            _ => 9,
        };
        let action = actions
            .iter()
            .min_by_key(|a| priority(a))
            .filter(|a| priority(a) < 9)
            .ok_or("Scenario could not advance")?;
        if actor == 0 && matches!(action, Action::PlayLand { .. }) {
            if land_turn != state.turn_number {
                plays = 0;
                land_turn = state.turn_number;
            }
            plays += 1;
        }
        session
            .apply_action(session.revision(), actor, action)
            .map_err(|_| "Scenario command failed")?;
    }
    Err("Strict scenario exceeded action bound")
}

fn strict_explore(
    session: &mut mtg_gto::session::StrictSession,
    spell: ObjectId,
    use_extra: bool,
) -> Result<(), &'static str> {
    use mtg_gto::session::StrictError;

    let state = session.state();
    let before = &state.players[0];
    let top = *before
        .library
        .first()
        .ok_or("Explore needs a card to draw")?;
    let library_size = before.library.len();
    let hand_size = before.hand.len();
    let turn = state.turn_number;
    let opponent_allowance = state.land_plays_available(1);
    let cast = Action::CastSpell {
        object_id: spell,
        targets: vec![],
    };
    session
        .apply_action(session.revision(), 0, &cast)
        .map_err(|_| "Explore cast failed")?;
    let state = session.state();
    if !matches!(state.stack.as_slice(), [entry] if matches!(entry.source, StackSource::Spell(id) if id == spell))
        || state.land_plays_available(0) != 0
        || state.players[0].library.len() != library_size
    {
        return Err("Explore did not wait on the stack after casting");
    }
    session
        .apply_action(session.revision(), 0, &Action::PassPriority)
        .map_err(|_| "Explore did not offer a response window")?;
    let state = session.state();
    if state.stack.len() != 1
        || state.land_plays_available(0) != 0
        || state.players[0].library.len() != library_size
    {
        return Err("Explore changed state before the second player passed");
    }
    session
        .apply_action(session.revision(), 1, &Action::PassPriority)
        .map_err(|_| "Explore failed to resolve")?;
    let state = session.state();
    let player = &state.players[0];
    if !state.stack.is_empty()
        || !player.graveyard.contains(&spell)
        || player.library.len() != library_size - 1
        || player.hand.len() != hand_size
        || !player.hand.contains(&top)
        || state.land_plays_available(0) != 1
        || state.land_plays_available(1) != opponent_allowance
    {
        return Err("Explore did not draw one card and grant one land play to its controller");
    }
    if use_extra {
        session
            .apply_action(session.revision(), 0, &Action::PlayLand { object_id: top })
            .map_err(|_| "Explore did not allow playing the drawn land")?;
        let state = session.state();
        let extra = Action::PlayLand {
            object_id: *state.players[0].hand.first().ok_or("Missing third land")?,
        };
        let revision = session.revision();
        return (state.battlefield.contains(&top)
            && state.land_plays_available(0) == 0
            && session.apply_action(revision, 0, &extra) == Err(StrictError::IllegalAction)
            && session.revision() == revision)
            .then_some(())
            .ok_or("Explore permitted more than one additional land play");
    }

    for _ in 0..100 {
        let state = session.state();
        if state.turn_number != turn {
            return (state.active_player == 1 && state.land_plays_available(0) == 0)
                .then_some(())
                .ok_or("An unused Explore allowance survived into the next turn");
        }
        let action = legal_actions(state)
            .into_iter()
            .find(|action| match action {
                Action::DeclareAttackers { attackers } => attackers.is_empty(),
                Action::DeclareBlockers { blocks } => blocks.is_empty(),
                Action::Discard { .. } | Action::PassPriority => true,
                _ => false,
            })
            .ok_or("Explore expiry scenario could not advance")?;
        session
            .apply_action(session.revision(), state.priority_player, &action)
            .map_err(|_| "Explore expiry command failed")?;
    }
    Err("Explore expiry scenario exceeded action bound")
}

fn strict_equip(
    game: &mut mtg_gto::session::StrictSession,
    gear: u64,
    host: u64,
    opponent: u64,
    shroud: bool,
) -> Result<(), &'static str> {
    use mtg_gto::{
        card::KeywordAbility, game::Target, rules::targeting::can_target_permanent,
        session::StrictError,
    };
    let equip = |target_id| Action::Equip {
        equipment_id: gear,
        target_id,
    };
    let revision = game.revision();
    if game.apply_action(revision, 0, &equip(opponent)) != Err(StrictError::IllegalAction)
        || revision != game.revision()
    {
        return Err("Equip accepted opponent's creature or changed revision");
    }
    let before = game.state().rules_events.len();
    game.apply_action(revision, 0, &equip(host))
        .map_err(|_| "Equip activation rejected")?;
    let pending = game.state();
    if pending.stack.len() != 1
        || pending.objects[&gear].attached_to.is_some()
        || pending.rules_events[before..]
            .iter()
            .filter(|e| e.kind == mtg_gto::events::RulesEventKind::TappedForMana)
            .count()
            != usize::from(!shroud)
    {
        return Err("Equipment cost, stack or pre-resolution attachment incorrect");
    }
    game.apply_action(game.revision(), 0, &Action::PassPriority)
        .map_err(|_| "Response window missing")?;
    let response = Action::ActivateAbility {
        object_id: opponent,
        ability_index: 0,
        targets: vec![Target::Object(host)],
    };
    game.apply_action(game.revision(), 1, &response)
        .map_err(|_| "Opponent could not respond to equip")?;
    if game.state().stack.len() != 2 {
        return Err("Response did not go above equip");
    }
    for _ in 0..4 {
        game.apply_action(
            game.revision(),
            game.state().priority_player,
            &Action::PassPriority,
        )
        .map_err(|_| "Cannot pass priority to resolve equipment scenario")?;
    }
    let state = game.state();
    if !state.stack.is_empty()
        || state.objects[&gear].attached_to != Some(host)
        || !state.has_keyword(host, KeywordAbility::Haste)
        || !state.has_keyword(
            host,
            if shroud {
                KeywordAbility::Shroud
            } else {
                KeywordAbility::Hexproof
            },
        )
        || can_target_permanent(state, host, 1)
        || can_target_permanent(state, host, 0) == shroud
    {
        return Err("Resolved attachment has incorrect keywords or targeting");
    }
    Ok(())
}
