//! Coverage evidence executed against compiled corpus definitions.
use std::sync::Arc;

use mtg_gto::{
    action::{legal_actions, Action},
    card::{sample::ids, CardDef, CardType, Subtype, Supertype, ZoneType},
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
