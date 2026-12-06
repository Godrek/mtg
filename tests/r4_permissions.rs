use std::sync::Arc;

use mtg_gto::{
    action::{legal_actions, Action},
    card::{sample, CardDef, CardType, Effect, ObjectId, ZoneType},
    game::{GameState, Phase},
    mana::{Color, ManaCost},
    rules::{self, decision::Instruction},
};

fn apply(game: &mut GameState, action: Action) {
    assert!(legal_actions(game).contains(&action), "{action:?}");
    rules::apply_action(game, &action);
}

fn resolve(game: &mut GameState) {
    apply(game, Action::PassPriority);
    apply(game, Action::PassPriority);
    assert!(game.stack.is_empty());
    assert!(game.resolving_entry.is_none());
}

fn cast(game: &mut GameState, object_id: ObjectId) {
    apply(
        game,
        Action::CastSpell {
            object_id,
            targets: vec![],
        },
    );
}

#[test]
fn resolving_explore_stacks_with_battlefield_permission_and_expires_after_restore() {
    let mut game = GameState::new_commander(2);
    game.card_db = Some(Arc::new(sample::build_sample_db()));
    game.rules_v2 = Some(Default::default());
    game.phase = Phase::PreCombatMain;
    game.players[0].mana_pool.add_color(Color::Green, 4);
    let source = game.create_card_in_zone(sample::ids::EXPLORATION, 0, ZoneType::Battlefield);
    let explores = [(); 2]
        .map(|_| game.create_card_in_zone(sample::ids::EXPLORE_CARD, 0, ZoneType::Hand));
    let lands =
        [(); 4].map(|_| game.create_card_in_zone(sample::ids::FOREST, 0, ZoneType::Library));
    let first = game.create_card_in_zone(sample::ids::FOREST, 0, ZoneType::Hand);
    apply(&mut game, Action::PlayLand { object_id: first });
    assert_eq!(game.land_plays_available(0), 1);

    for (index, spell) in explores.into_iter().enumerate() {
        cast(&mut game, spell);
        assert_eq!(game.land_plays_available(0), 1 + index as u32);
        assert!(!game.players[0].hand.contains(&lands[index]));
        resolve(&mut game);
        assert_eq!(game.rules_v2.as_ref().unwrap().revision(), 1 + index as u32);
        assert_eq!(game.land_plays_available(0), 2 + index as u32);
        assert!(game.players[0].hand.contains(&lands[index]));
        assert!(game.players[0].graveyard.contains(&spell));
        assert_eq!(game.land_plays_available(1), 1);
    }
    game.move_object(source, ZoneType::Battlefield, ZoneType::Graveyard);
    assert_eq!(game.land_plays_available(0), 2);
    apply(&mut game, Action::PlayLand { object_id: lands[0] });
    assert_eq!(game.land_plays_available(0), 1);

    game.phase = Phase::EndStep;
    let checkpoint = game.snapshot();
    let mut restored: GameState =
        serde_json::from_value(serde_json::to_value(&game).unwrap()).unwrap();
    restored.card_db = game.card_db.clone();
    for branch in [&mut game, &mut restored] {
        assert_eq!(branch.land_plays_available(0), 1);
        apply(branch, Action::PassPriority);
        apply(branch, Action::PassPriority);
        assert_eq!(branch.active_player, 1);
        assert_eq!(branch.land_plays_available(0), 0);
        assert_eq!(branch.land_play_balance(0), -1);
        assert_eq!(branch.land_plays_available(1), 1);
    }
    game.restore(checkpoint);
    assert_eq!(game.active_player, 0);
    assert_eq!(game.land_plays_available(0), 1);
    apply(&mut game, Action::PassPriority);
    apply(&mut game, Action::PassPriority);
    assert_eq!(game.land_play_balance(0), -1);
}

#[test]
fn counted_draw_uses_the_stack_program_and_draws_cards_in_order() {
    let mut db = sample::build_sample_db();
    let id = 90_010;
    let effect = Effect::DrawCards { count: 2 };
    assert_eq!(
        rules::lower_decision_program(1, &effect).unwrap().body,
        [Instruction::DrawCards(2)]
    );
    assert_eq!(
        serde_json::from_str::<Instruction>(r#""Draw""#).unwrap(),
        Instruction::Draw
    );
    db.insert(CardDef {
        id,
        name: "Two-card draw fixture".into(),
        card_types: vec![CardType::Sorcery],
        mana_cost: Some(ManaCost::zero()),
        spell_effect: Some(effect),
        ..Default::default()
    });
    let db = Arc::new(db);
    for library_size in [1, 3] {
        let mut game = GameState::new(2);
        game.card_db = Some(db.clone());
        game.rules_v2 = Some(Default::default());
        game.phase = Phase::PreCombatMain;
        let spell = game.create_card_in_zone(id, 0, ZoneType::Hand);
        let cards: Vec<_> = (0..library_size)
            .map(|_| game.create_card_in_zone(sample::ids::FOREST, 0, ZoneType::Library))
            .collect();
        cast(&mut game, spell);
        assert_eq!(game.players[0].library, cards);
        resolve(&mut game);
        let drawn = library_size.min(2);
        assert_eq!(game.players[0].hand, cards[..drawn]);
        assert_eq!(game.players[0].library, cards[drawn..]);
        assert_eq!(game.players[0].graveyard, [spell]);
        assert_eq!(game.players[0].has_lost, library_size < 2);
    }
}
