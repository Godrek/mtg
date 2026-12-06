//! Opt-in Commander gameplay using only fully compiled definitions.
//! The public state view is read-only. Importing legacy state or a mutable
//! CardDatabase cannot manufacture a certified session.
use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use crate::action::{legal_actions, Action};
use crate::card::{CardDatabase, CardDef, CardId, KeywordAbility, ManaAbility, TriggerCondition};
use crate::game::{GameState, PlayerIndex};
use crate::layers::StaticAbility;
use crate::oracle::CompiledFace;
use crate::rules::{self, decision};

#[derive(Debug, PartialEq, Eq)]
pub enum StrictError {
    UnknownPreset(String),
    MissingCertificate(CardId),
    ReservedTokenId(CardId),
    ConflictingName(String),
    UnsupportedDefinition(CardId),
    InvalidDeck { player: PlayerIndex, reason: String },
    Unauthorized,
    IllegalAction,
    StaleRevision,
    UnsupportedStackEntry(u64),
    UnsupportedZoneTransition(rules::movement::MoveError),
    Decision(decision::Error),
}

pub struct StrictSession {
    state: GameState,
    revision: u64,
}

impl StrictSession {
    /// Both 100-card deck lists include their designated commander. IDs bind
    /// the supplied compiler output locally. This checks execution support for
    /// the submitted face data. Use `from_preset` to also verify the source of
    /// the card characteristics and Oracle text against the corpus pin.
    pub fn new(
        catalog: &BTreeMap<CardId, CompiledFace>,
        decks: [&[CardId]; 2],
        commanders: [CardId; 2],
        seed: u32,
    ) -> Result<Self, StrictError> {
        let mut db = CardDatabase::new();
        let mut names = HashMap::new();
        for &id in decks.iter().flat_map(|deck| deck.iter()).chain(&commanders) {
            if db.get(id).is_some() {
                continue;
            }
            if rules::predefined_artifact_definition(id).is_some() {
                return Err(StrictError::ReservedTokenId(id));
            }
            let face = catalog
                .get(&id)
                .ok_or(StrictError::MissingCertificate(id))?;
            let def = face.to_card_def(id);
            if names.insert(def.name.to_lowercase(), id).is_some() {
                return Err(StrictError::ConflictingName(def.name));
            }
            if !supported_definition(&def) {
                return Err(StrictError::UnsupportedDefinition(id));
            }
            db.insert(def);
        }
        for (player, &deck) in decks.iter().enumerate() {
            rules::validate_commander_deck(&db, deck, commanders[player])
                .map_err(|reason| StrictError::InvalidDeck { player, reason })?;
        }
        let mut state = GameState::new_commander(2);
        state.card_db = Some(Arc::new(db));
        state.rules_v2 = Some(decision::Execution::certified());
        state.rules_rng = u64::from(seed);
        rules::setup_commander_game(&mut state, decks[0], decks[1], commanders[0], commanders[1]);
        Ok(Self { state, revision: 0 })
    }

    /// Compile the pinned Oracle record for every card in both copies of the
    /// named preset. Names from the legacy deck list are used only for lookup.
    pub fn from_preset(
        corpus: &crate::oracle::corpus::Corpus,
        preset: &str,
        seed: u32,
    ) -> Result<Self, StrictError> {
        let (deck, commander) = super::commander_preset_roster(preset)
            .ok_or_else(|| StrictError::UnknownPreset(preset.into()))?;
        let labels = crate::card::sample::build_sample_db();
        let mut catalog = BTreeMap::new();
        for &id in &deck {
            if catalog.contains_key(&id) {
                continue;
            }
            let record = labels
                .get(id)
                .and_then(|def| corpus.card(&def.name))
                .ok_or(StrictError::MissingCertificate(id))?;
            if !record.supports_layout() {
                return Err(StrictError::UnsupportedDefinition(id));
            }
            let compiled = crate::oracle::compile_face(record.faces[0].input())
                .compiled
                .ok_or(StrictError::UnsupportedDefinition(id))?;
            catalog.insert(id, compiled);
        }
        Self::new(&catalog, [&deck, &deck], [commander; 2], seed)
    }

    pub fn state(&self) -> &GameState {
        &self.state
    }

    pub fn revision(&self) -> u64 {
        self.revision
    }

    pub fn apply_action(
        &mut self,
        revision: u64,
        actor: PlayerIndex,
        action: &Action,
    ) -> Result<(), StrictError> {
        let next = self.next_revision(revision)?;
        if actor != self.state.priority_player {
            return Err(StrictError::Unauthorized);
        }
        if self.state.game_over || !legal_actions(&self.state).contains(action) {
            return Err(StrictError::IllegalAction);
        }

        // Keep a rejected stack program atomic, including the priority passes
        // and any preceding mutations in the same command.
        let mut candidate = self.state.clone();
        rules::apply_action(&mut candidate, action);
        let execution = candidate.rules_v2.as_ref().expect("certified session");
        if let Some(id) = execution.rejected_stack_entry {
            return Err(StrictError::UnsupportedStackEntry(id));
        }
        if !execution.is_pending() {
            rules::check_state_based_actions(&mut candidate);
        }
        if let Some(reason) = candidate.rules_v2.as_ref().and_then(|e| e.rejected_move) {
            return Err(StrictError::UnsupportedZoneTransition(reason));
        }
        self.state = candidate;
        self.revision = next;
        Ok(())
    }

    pub fn respond_decision(
        &mut self,
        revision: u64,
        decision_revision: u32,
        actor: PlayerIndex,
        answer: decision::Answer,
    ) -> Result<(), StrictError> {
        let next = self.next_revision(revision)?;
        let mut candidate = self.state.clone();
        rules::respond_decision(&mut candidate, decision_revision, actor, answer)
            .map_err(StrictError::Decision)?;
        if let Some(reason) = candidate.rules_v2.as_ref().and_then(|e| e.rejected_move) { return Err(StrictError::UnsupportedZoneTransition(reason)); }
        self.state = candidate;
        self.revision = next;
        Ok(())
    }

    fn next_revision(&self, revision: u64) -> Result<u64, StrictError> {
        if revision != self.revision {
            return Err(StrictError::StaleRevision);
        }
        revision.checked_add(1).ok_or(StrictError::StaleRevision)
    }
}

// A complete translation is necessary but insufficient for admission. Check
// that each emitted ability has an execution path in this rules profile.
fn supported_definition(def: &CardDef) -> bool {
    let lowerable = |effect| rules::lower_decision_program(0, effect).is_ok();
    def.spell_effect.is_some() == (def.is_instant() || def.is_sorcery())
        && def.spell_effect.iter().all(lowerable)
        && def
            .activated_abilities
            .iter()
            .all(|a| a.sacrifice_cost.is_none() && a.life_cost == 0 && (lowerable(&a.effect) || rules::targeting::TargetedOperation::from_effect(&a.effect).is_some()))
        && def.triggered_abilities.iter().all(|a| {
            matches!(
                a.trigger,
                TriggerCondition::ALandYouControlEnters
                    | TriggerCondition::YouPlayALand
                    | TriggerCondition::YouCastSpell
                    | TriggerCondition::YouCastCreatureSpell
                    | TriggerCondition::OpponentCastsSpell
                    | TriggerCondition::OpponentCastsNoncreatureSpell
                    | TriggerCondition::YouDiscardACard
                    | TriggerCondition::EntersBattlefield
            ) && lowerable(&a.effect)
        })
        && def.mana_abilities.iter().all(|a| {
            matches!(
                a,
                ManaAbility::TapForCommanderColor(_) | ManaAbility::TapForColor(_)
                    | ManaAbility::TapForColorless
                    | ManaAbility::TapForColorlessAmount(_)
            )
        })
        && def
            .static_abilities
            .iter()
            .all(|a| matches!(a, StaticAbility::ExtraLandDrops { .. } | StaticAbility::AddBasicLandTypes { .. }
                | StaticAbility::GrantKeyword { affected: crate::layers::AffectedObjects::AttachedTo,
                    keyword: KeywordAbility::Haste | KeywordAbility::Shroud | KeywordAbility::Hexproof }))
        && (def.equip_cost.is_none() || def.is_equipment())
        && def.keywords.iter().all(|keyword| {
            matches!(
                keyword,
                KeywordAbility::Flying
                    | KeywordAbility::Reach
                    | KeywordAbility::Haste
                    | KeywordAbility::Vigilance
                    | KeywordAbility::Defender
                    | KeywordAbility::Flash
            )
        })
        && def.loyalty_abilities.is_empty()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::card::Effect;
    use crate::game::{Phase, StackEntry, StackSource};
    use crate::oracle::{compile_face, OracleFace};

    fn catalog() -> BTreeMap<CardId, CompiledFace> {
        let forest = OracleFace {
            name: "Forest",
            type_line: "Basic Land — Forest",
            ..Default::default()
        };
        let commander = OracleFace {
            name: "Test Commander",
            oracle_text: "When this creature enters, create a Food token or a Treasure token.",
            type_line: "Legendary Creature — Elf",
            mana_cost: Some("{G}"),
            power: Some("1"),
            toughness: Some("1"),
            ..Default::default()
        };
        [(1, commander), (2, forest)]
            .into_iter()
            .map(|(id, face)| (id, compile_face(face).compiled.unwrap()))
            .collect()
    }

    fn deck() -> Vec<CardId> {
        let mut deck = vec![2; 100];
        deck[0] = 1;
        deck
    }

    fn start() -> StrictSession {
        let deck = deck();
        StrictSession::new(&catalog(), [&deck; 2], [1; 2], 77).unwrap()
    }

    fn act(session: &mut StrictSession, action: &Action) {
        session
            .apply_action(session.revision(), session.state().priority_player, action)
            .unwrap();
    }

    fn first_main(session: &mut StrictSession) {
        for _ in 0..2 {
            act(session, &Action::MulliganKeep);
        }
        for _ in 0..8 {
            if session.state().phase == Phase::PreCombatMain {
                return;
            }
            act(session, &Action::PassPriority);
        }
        panic!("did not reach first main phase");
    }

    #[test]
    fn requires_certificates_for_both_decks_and_commanders() {
        let catalog = catalog();
        let original = deck();
        let mut opponent = original.clone();
        opponent[1] = 47;
        assert!(matches!(
            StrictSession::new(&catalog, [&original, &opponent], [1; 2], 0),
            Err(StrictError::MissingCertificate(47))
        ));
        assert!(matches!(
            StrictSession::new(&catalog, [&original; 2], [1, 78], 0),
            Err(StrictError::MissingCertificate(78))
        ));
        opponent[1] = u64::MAX;
        assert!(matches!(
            StrictSession::new(&catalog, [&original, &opponent], [1; 2], 0),
            Err(StrictError::ReservedTokenId(u64::MAX))
        ));
        opponent[1] = 1;
        assert!(matches!(
            StrictSession::new(&catalog, [&original, &opponent], [1; 2], 0),
            Err(StrictError::InvalidDeck { player: 1, .. })
        ));
    }

    #[test]
    fn certified_deck_plays_and_casts_through_normal_commands() {
        let mut game = start();
        assert_eq!(
            game.state().players[0].hand,
            start().state().players[0].hand
        );
        assert_eq!(
            game.apply_action(0, 1, &Action::MulliganKeep),
            Err(StrictError::Unauthorized)
        );
        first_main(&mut game);
        assert_eq!(
            game.apply_action(0, 0, &Action::PassPriority),
            Err(StrictError::StaleRevision)
        );
        let land = game.state().players[0].hand[0];
        let commander = game.state().players[0].commander_object_id.unwrap();
        act(&mut game, &Action::PlayLand { object_id: land });
        act(
            &mut game,
            &Action::CastCommander {
                object_id: commander,
                targets: Vec::new(),
            },
        );
        act(&mut game, &Action::PassPriority);
        act(&mut game, &Action::PassPriority);
        assert!(game.state().battlefield.contains(&commander));
        assert!(game.state().objects[&land].tapped);
        let entries: Vec<_> = game.state().rules_events.iter().filter_map(|event| {
            match event.kind {
                crate::events::RulesEventKind::ZoneTransition { before, after } => {
                    Some((before.object.id, before.object.zone, after.object.zone))
                }
                _ => None,
            }
        }).collect();
        use crate::card::ZoneType::{Battlefield, Hand, Stack};
        assert_eq!(entries, [(land, Hand, Battlefield), (commander, Stack, Battlefield)]);
        assert!(game.state().resolving_entry.is_none());
        // Resolve the commander's compiled ETB, then sacrifice its generated
        // Treasure for an explicit color without using the stack.
        act(&mut game, &Action::PassPriority);
        act(&mut game, &Action::PassPriority);
        let request = game
            .state()
            .rules_v2
            .as_ref()
            .unwrap()
            .view(game.state(), 0)
            .unwrap();
        assert_eq!(
            request.options,
            [decision::Answer::Mode(0), decision::Answer::Mode(1)]
        );
        assert_eq!(
            game.apply_action(game.revision(), 0, &Action::PassPriority),
            Err(StrictError::IllegalAction)
        );
        game.respond_decision(
            game.revision(),
            request.revision,
            0,
            decision::Answer::Mode(1),
        )
        .unwrap();
        let treasure = *game
            .state()
            .battlefield
            .iter()
            .find(|id| game.state().objects[id].is_token)
            .unwrap();
        act(
            &mut game,
            &Action::ActivateManaAbility {
                object_id: treasure,
                ability_index: 4,
            },
        );
        assert_eq!(game.state().players[0].mana_pool.green, 1);
        assert!(game.state().stack.is_empty());
    }

    #[test]
    fn targeted_return_resolves_or_rejects_commander_choice_atomically() {
        let mut catalog = catalog();
        let commander = compile_face(OracleFace {
            name: "Return fixture", type_line: "Legendary Creature — Elf",
            mana_cost: Some("{G}"), power: Some("1"), toughness: Some("1"),
            oracle_text: "Haste.
{T}: Return target permanent to its owner's hand.",
        }).compiled.unwrap();
        catalog.insert(1, commander);
        let deck = deck();
        for commander_target in [false, true] {
            let mut game = StrictSession::new(&catalog, [&deck; 2], [1; 2], 77).unwrap();
            first_main(&mut game);
            let land = game.state().players[0].hand[0];
            let source = game.state().players[0].commander_object_id.unwrap();
            act(&mut game, &Action::PlayLand { object_id: land });
            act(&mut game, &Action::CastCommander { object_id: source, targets: vec![] });
            act(&mut game, &Action::PassPriority);
            act(&mut game, &Action::PassPriority);
            let target = if commander_target { source } else { land };
            act(&mut game, &Action::ActivateAbility { object_id: source, ability_index: 0,
                targets: vec![crate::game::Target::Object(target)] });
            act(&mut game, &Action::PassPriority);
            let revision = game.revision();
            let before = serde_json::to_value(game.state()).unwrap();
            let result = game.apply_action(revision, game.state().priority_player, &Action::PassPriority);
            if commander_target {
                assert_eq!(result, Err(StrictError::UnsupportedZoneTransition(rules::movement::MoveError::CommanderChoice)));
                assert_eq!(game.revision(), revision);
                assert_eq!(serde_json::to_value(game.state()).unwrap(), before);
            } else {
                result.unwrap();
                assert!(game.state().players[0].hand.contains(&land));
                assert!(!game.state().objects[&land].tapped);
            }
        }
    }

    #[test]
    fn an_unlowerable_stack_entry_fails_without_falling_back_or_mutating_state() {
        let mut game = start();
        first_main(&mut game);
        // Inject an engine defect behind the sealed API. The compatibility
        // resolver could execute this effect and change life totals.
        let id = game.state.new_stack_id();
        let source_id = game.state.players[0].commander_object_id.unwrap();
        game.state
            .stack_effects
            .insert(id, Effect::GainLife { amount: 97 });
        game.state.stack.push(StackEntry {
            id,
            source: StackSource::ActivatedAbility {
                source_id,
                ability_index: 0,
            },
            controller: 0,
            targets: vec![],
        });
        act(&mut game, &Action::PassPriority);
        let revision = game.revision();
        let before = serde_json::to_value(game.state()).unwrap();
        assert_eq!(
            game.apply_action(revision, 1, &Action::PassPriority),
            Err(StrictError::UnsupportedStackEntry(id))
        );
        assert_eq!(game.revision(), revision);
        assert_eq!(serde_json::to_value(game.state()).unwrap(), before);
    }

    #[test]
    fn preset_requires_every_certificate_before_it_can_start() {
        let corpus = crate::oracle::corpus::Corpus::compiler_fixture();
        assert!(matches!(
            StrictSession::from_preset(&corpus, "kinnan", 0),
            Err(StrictError::MissingCertificate(_))
        ));
        assert!(matches!(
            StrictSession::from_preset(&corpus, "unknown", 0),
            Err(StrictError::UnknownPreset(_))
        ));
    }

    #[test]
    #[ignore = "requires locally materialized, SHA-256-pinned Oracle projection"]
    fn unsupported_preset_cannot_enter_through_the_compatibility_loader() {
        let corpus = crate::oracle::corpus::Corpus::load_pinned(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/data/rules-v2/preset-oracle.json"
        ))
        .unwrap();
        for option in super::super::DECK_OPTIONS {
            assert!(matches!(
                StrictSession::from_preset(&corpus, option.key, 17),
                Err(StrictError::UnsupportedDefinition(_) | StrictError::MissingCertificate(_))
            ));
        }
        assert!(matches!(
            StrictSession::from_preset(&corpus, "unknown", 0),
            Err(StrictError::UnknownPreset(_))
        ));
    }
}
