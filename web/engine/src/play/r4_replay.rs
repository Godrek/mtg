use super::{saves, ActionView, WebSession};
use mtg_gto::{
    card::{sample, CardId, ObjectId, ZoneType},
    events::RulesEventKind,
    game::{GameState, Phase},
    oracle::{compile_face, OracleFace},
    rules::decision::Execution,
    session::App,
};
use serde_json::{json, Value};
use std::{collections::BTreeMap, sync::Arc};

const EXPLORE: CardId = (1 << 63) + 100;
const REANIMATOR: CardId = EXPLORE + 1;
const CREATURE: CardId = EXPLORE + 2;

fn fixture() -> WebSession {
    let mut db = sample::build_sample_db();
    for (id, face) in [
        (
            EXPLORE,
            OracleFace {
                name: "Replay Explore",
                mana_cost: Some("{1}{G}"),
                type_line: "Sorcery",
                oracle_text: "You may play an additional land this turn.\nDraw a card.",
                ..Default::default()
            },
        ),
        (
            REANIMATOR,
            OracleFace {
                name: "Replay Reanimator",
                type_line: "Artifact",
                mana_cost: Some("{2}"),
                oracle_text: "{G}, {T}: Return target creature card from your graveyard to the battlefield tapped.",
                ..Default::default()
            },
        ),
        (
            CREATURE,
            OracleFace {
                name: "Replay Creature",
                type_line: "Creature — Elf",
                mana_cost: Some("{1}{G}"),
                power: Some("2"),
                toughness: Some("2"),
                oracle_text: "When this creature enters, create a Food token or a Treasure token.",
                ..Default::default()
            },
        ),
    ] {
        let name = face.name;
        let report = compile_face(face);
        let compiled = report.compiled.unwrap_or_else(|| panic!("fixture did not compile: {name}: {:?}", report.diagnostics));
        db.insert(compiled.to_card_def(id));
    }

    let mut state = GameState::new_commander(2);
    state.card_db = Some(Arc::new(db.clone()));
    state.phase = Phase::PreCombatMain;
    state.rules_v2 = Some(Execution::default());
    state.rules_rng = 431;
    state.players[0].mana_pool.green = 3;
    state.create_card_in_zone(EXPLORE, 0, ZoneType::Hand);
    state.create_card_in_zone(sample::ids::PLAINS, 0, ZoneType::Hand);
    state.create_card_in_zone(sample::ids::FOREST, 0, ZoneType::Library);
    state.create_card_in_zone(sample::ids::FOREST, 0, ZoneType::Battlefield);
    state.create_card_in_zone(REANIMATOR, 0, ZoneType::Battlefield);
    state.create_card_in_zone(CREATURE, 0, ZoneType::Graveyard);
    state.create_card_in_zone(sample::ids::FOREST, 0, ZoneType::Graveyard);
    state.create_card_in_zone(CREATURE, 1, ZoneType::Graveyard);
    WebSession {
        app: App::new(state, db),
        revision: 0,
    }
}

fn apply(game: &mut WebSession, kind: &str, objects: &[ObjectId]) {
    let ActionView { id, .. } = game
        .game_view()
        .actions
        .into_iter()
        .find(|action| action.kind == kind && action.objects == objects)
        .unwrap_or_else(|| panic!("missing {kind} action for {objects:?}"));
    game.apply_checked(game.revision, id).unwrap();
}

fn checkpoint(game: &WebSession, trace: &mut BTreeMap<&str, Value>, name: &'static str) -> String {
    let raw = saves::encode(game).unwrap();
    trace.insert(
        name,
        json!({
            "save": serde_json::from_str::<Value>(&raw).unwrap(),
            "view": game.game_view(),
        }),
    );
    raw
}

#[test]
fn r4_gameplay_checkpoint_and_replay() {
    let mut game = fixture();
    let mut trace = BTreeMap::new();
    let initial = checkpoint(&game, &mut trace, "initial");
    let state = &game.app.state;
    let explore = state.players[0].hand[0];
    let starting_land = state.players[0].hand[1];
    let drawn_land = state.players[0].library[0];
    let reanimator = state.battlefield[1];
    let target = state.players[0].graveyard[0];
    let generation = state.objects[&target].zone_change_count;

    // WASM restores the initial boundary as well.
    game = saves::decode(&initial).unwrap();
    apply(&mut game, "land", &[starting_land]);
    assert_eq!(game.game_view().land_plays, 0);
    apply(&mut game, "cast", &[explore]);
    apply(&mut game, "pass", &[]);
    assert_eq!(game.game_view().land_plays, 1);
    assert_eq!(game.app.state.players[0].hand, [drawn_land]);
    assert!(game.app.state.players[0].graveyard.contains(&explore));
    checkpoint(&game, &mut trace, "explore");
    apply(&mut game, "land", &[drawn_land]);
    assert_eq!(game.game_view().land_plays, 0);

    let targets: Vec<_> = game
        .game_view()
        .actions
        .into_iter()
        .filter(|action| action.kind == "ability" && action.objects.first() == Some(&reanimator))
        .map(|action| action.objects)
        .collect();
    assert_eq!(targets, [vec![reanimator, target]]);
    apply(&mut game, "ability", &[reanimator, target]);
    let targeted = checkpoint(&game, &mut trace, "targeted");
    assert_eq!(game.app.state.stack.len(), 1);
    assert_eq!(game.app.state.players[0].mana_pool.green, 0);
    assert!(game.app.state.objects[&reanimator].tapped);
    let mut tampered: Value = serde_json::from_str(&targeted).unwrap();
    let saved_target = &mut tampered["state"]["stack"][0]["source"]["TargetedActivation"]["target"];
    assert_eq!(saved_target["zone"], "Graveyard");
    saved_target["zone"] = "Battlefield".into();
    assert!(saves::decode(&tampered.to_string()).is_err());

    let mut game = saves::decode(&targeted).unwrap();
    checkpoint(&game, &mut trace, "target_restored");
    apply(&mut game, "pass", &[]);
    assert_eq!(game.game_view().decision_chooser, None);
    assert_eq!(game.app.state.stack.len(), 1);
    assert!(game.app.state.battlefield.contains(&target));
    assert!(!game.app.state.players[0].graveyard.contains(&target));
    assert_eq!(
        game.app.state.objects[&target].zone_change_count,
        generation + 1
    );
    assert!(game.app.state.objects[&target].tapped);
    let events = &game.app.state.rules_events;
    let transition = events
        .iter()
        .position(|event| {
            event.object == target
                && event.from == ZoneType::Graveyard
                && event.to == ZoneType::Battlefield
        })
        .unwrap();
    assert!(
        matches!(events[transition].kind, RulesEventKind::ZoneTransition { after, .. }
        if after.controller == 0 && after.tapped && !after.token)
    );
    checkpoint(&game, &mut trace, "entered");

    apply(&mut game, "pass", &[]);
    assert_eq!(game.game_view().decision_chooser, Some(0));
    let pending = checkpoint(&game, &mut trace, "pending");
    for (side, field, value) in [
        ("after", "controller", json!(2)),
        ("after", "token", json!(true)),
        ("before", "token", json!(true)),
    ] {
        let mut tampered: Value = serde_json::from_str(&pending).unwrap();
        tampered["state"]["rules_events"][transition]["kind"]["ZoneTransition"][side][field] =
            value;
        assert!(
            saves::decode(&tampered.to_string()).is_err(),
            "accepted invalid {side}.{field}"
        );
    }

    let mut game = saves::decode(&pending).unwrap();
    let before_invalid = checkpoint(&game, &mut trace, "restored");
    assert_eq!(game.decision_request(1).unwrap(), "null");
    let request = request(&game);
    let treasure = request
        .labels
        .iter()
        .position(|label| label == "Treasure")
        .unwrap();
    let revision = game.revision;
    assert!(game.apply_checked(revision, 0).is_err());
    assert!(game
        .answer_checked(revision, request.revision, 1, treasure)
        .is_err());
    assert!(game
        .answer_checked(revision, request.revision, 0, request.options.len())
        .is_err());
    assert_eq!(saves::encode(&game).unwrap(), before_invalid);

    game.answer_checked(revision, request.revision, 0, treasure)
        .unwrap();
    assert!(game
        .game_view()
        .battlefield
        .iter()
        .any(|card| card.name == "Treasure"));
    checkpoint(&game, &mut trace, "answered");
    game.undo_checked(game.revision).unwrap();
    checkpoint(&game, &mut trace, "undone");
    let replay = self::request(&game);
    assert_eq!(replay.options, request.options);
    assert!(replay.revision > request.revision);
    assert!(game
        .answer_checked(game.revision, request.revision, 0, treasure)
        .is_err());
    game.answer_checked(game.revision, replay.revision, 0, treasure)
        .unwrap();
    let completed = checkpoint(&game, &mut trace, "replayed");
    let game = saves::decode(&completed).unwrap();
    checkpoint(&game, &mut trace, "complete_restored");

    if let Some(dir) = std::env::var_os("MTG_R4_PARITY_DIR") {
        let dir = std::path::PathBuf::from(dir);
        std::fs::write(dir.join("initial.json"), initial).unwrap();
        std::fs::write(
            dir.join("native.json"),
            serde_json::to_string(&trace).unwrap(),
        )
        .unwrap();
    }
}

fn request(game: &WebSession) -> mtg_gto::rules::decision::Request {
    serde_json::from_str(&game.decision_request(0).unwrap()).unwrap()
}
