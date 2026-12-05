//! Deterministic face, card and Commander preset ledgers for a pinned Oracle corpus.
use std::{
    collections::{BTreeMap, BTreeSet},
    env, io,
    path::Path,
    process::ExitCode,
    time::Instant,
};

use mtg_gto::{
    card::sample,
    oracle::{
        compile_face,
        corpus::{pinned_provenance, Corpus, CorpusFace, DEFAULT_PATH},
        Capability, Diagnostic, SourceField, COMPILER_VERSION, PROFILE,
    },
    session::{commander_preset_roster, DECK_OPTIONS},
};
use serde::Serialize;

#[path = "oracle_coverage/evidence.rs"]
mod evidence;
use evidence::Scenario;

#[derive(Clone, Copy, Default, Serialize)]
struct Status {
    expressible: bool,
    compiled: bool,
    behavior_tested: bool,
}

#[derive(Default, Serialize)]
struct Counts {
    total: usize,
    expressible: usize,
    compiled: usize,
    behavior_tested: usize,
}

impl Counts {
    fn add(&mut self, status: Status, quantity: usize) {
        self.total += quantity;
        self.expressible += usize::from(status.expressible) * quantity;
        self.compiled += usize::from(status.compiled) * quantity;
        self.behavior_tested += usize::from(status.behavior_tested) * quantity;
    }
}

#[derive(Serialize)]
struct FaceLedger<'a> {
    face_index: usize,
    name: &'a str,
    status: Status,
    expressibility_evidence: Option<&'static str>,
    diagnostics: Vec<Diagnostic>,
    scenarios: Vec<Scenario>,
}

#[derive(Serialize)]
struct CardLedger<'a> {
    oracle_id: &'a str,
    printing_id: &'a str,
    name: &'a str,
    layout: &'a str,
    layout_supported: bool,
    status: Status,
    faces: Vec<FaceLedger<'a>>,
}

#[derive(Serialize)]
struct DeckEntry<'a> {
    name: String,
    oracle_id: Option<&'a str>,
    quantity: usize,
    commander: bool,
    status: Status,
    unresolved_reason: Option<String>,
}

#[derive(Serialize)]
struct DeckLedger<'a> {
    preset: &'static str,
    title: &'static str,
    unique_cards: Counts,
    copies: Counts,
    missing_oracle_cards: usize,
    missing_oracle_copies: usize,
    entries: Vec<DeckEntry<'a>>,
}

#[derive(Default, Serialize)]
struct Impact {
    capability: String,
    affected_cards: usize,
    affected_presets: BTreeSet<&'static str>,
}

#[derive(Serialize)]
struct Report<'a> {
    schema_version: u32,
    profile: &'static str,
    compiler_version: &'static str,
    corpus_version: &'a str,
    provenance: serde_json::Value,
    faces: Counts,
    unique_cards: Counts,
    roster_names: usize,
    unresolved_roster_names: Vec<String>,
    scenarios_failed: usize,
    scenarios_blocked: usize,
    capability_gaps: Vec<Impact>,
    diagnostic_mechanic_signals: Vec<Impact>,
    effect_mechanic_signals: Vec<Impact>,
    cards: Vec<CardLedger<'a>>,
    presets: Vec<DeckLedger<'a>>,
}

struct Preset {
    key: &'static str,
    label: &'static str,
    commander: String,
    deck: BTreeMap<String, usize>,
}

fn presets() -> Result<Vec<Preset>, String> {
    let db = sample::build_sample_db();
    DECK_OPTIONS
        .iter()
        .map(|option| {
            let (roster, commander_id) = commander_preset_roster(option.key)
                .ok_or_else(|| format!("Missing roster for {}", option.key))?;
            let name = |id| {
                db.get(id)
                    .map(|card| card.name.clone())
                    .ok_or_else(|| format!("Missing card {id} in {}", option.key))
            };
            let commander = name(commander_id)?;
            let mut deck = BTreeMap::new();
            for id in roster {
                *deck.entry(name(id)?).or_insert(0) += 1;
            }
            Ok(Preset {
                key: option.key,
                label: option.label,
                commander,
                deck,
            })
        })
        .collect()
}

fn diagnostic_signals(face: &CorpusFace, diagnostic: &Diagnostic) -> Vec<&'static str> {
    if diagnostic.source != SourceField::OracleText {
        return Vec::new();
    }
    let span = diagnostic.span.start..diagnostic.span.end;
    let Some(clause) = face.oracle_text.get(span) else {
        return Vec::new();
    };
    let clause = clause.to_ascii_lowercase();
    [
        (
            "library_search",
            &[
                "search your library",
                "search their library",
                "search target",
            ][..],
        ),
        (
            "library_top",
            &["top card", "cards of your library", "top of your library"][..],
        ),
        (
            "graveyard_access",
            &["your graveyard", "a graveyard", "their graveyard"][..],
        ),
        ("exile", &["exile"][..]),
        (
            "return_to_hand",
            &["owner's hand", "owners' hands", "to your hand"][..],
        ),
        (
            "zone_entry",
            &["onto the battlefield", "enters the battlefield", " enters"][..],
        ),
        ("counter_objects", &[" counter on", " counters on"][..]),
        (
            "counter_spells",
            &["counter target", "can't be countered"][..],
        ),
        ("sacrifice", &["sacrifice"][..]),
        ("damage", &[" damage"][..]),
        (
            "conditional_cost",
            &["additional cost", "costs less", "rather than pay"][..],
        ),
        (
            "token_creation",
            &["create a", "create two", "create x"][..],
        ),
        ("opponent_scope", &["opponent"][..]),
        ("choice", &["you may", "choose "][..]),
    ]
    .into_iter()
    .filter_map(|(signal, phrases)| {
        phrases
            .iter()
            .any(|phrase| clause.contains(phrase))
            .then_some(signal)
    })
    .collect()
}

fn rank(gaps: BTreeMap<String, Impact>) -> Vec<Impact> {
    let mut ranked: Vec<_> = gaps.into_values().collect();
    ranked.sort_by(|a, b| {
        b.affected_cards
            .cmp(&a.affected_cards)
            .then_with(|| b.affected_presets.len().cmp(&a.affected_presets.len()))
            .then_with(|| a.capability.cmp(&b.capability))
    });
    ranked
}

fn add_impact(
    impacts: &mut BTreeMap<String, Impact>,
    key: &str,
    presets: impl IntoIterator<Item = &'static str>,
) {
    let impact = impacts.entry(key.to_owned()).or_insert_with(|| Impact {
        capability: key.to_owned(),
        ..Default::default()
    });
    impact.affected_cards += 1;
    impact.affected_presets.extend(presets);
}

fn report<'a>(corpus: &'a Corpus, presets: &[Preset], provenance: serde_json::Value) -> Report<'a> {
    let mut report = Report {
        schema_version: 1,
        profile: PROFILE,
        compiler_version: COMPILER_VERSION,
        corpus_version: corpus.version(),
        provenance,
        faces: Counts::default(),
        unique_cards: Counts::default(),
        roster_names: 0,
        unresolved_roster_names: Vec::new(),
        scenarios_failed: 0,
        scenarios_blocked: 0,
        capability_gaps: Vec::new(),
        diagnostic_mechanic_signals: Vec::new(),
        effect_mechanic_signals: Vec::new(),
        cards: Vec::new(),
        presets: Vec::new(),
    };
    let mut gaps = BTreeMap::new();
    let mut mechanics = BTreeMap::new();
    let mut effect_mechanics = BTreeMap::new();
    for card in corpus.cards() {
        let mut card_gaps = BTreeSet::new();
        let mut card_signals = BTreeSet::new();
        let mut card_effect_signals = BTreeSet::new();
        let mut ledger = CardLedger {
            oracle_id: &card.oracle_id,
            printing_id: &card.printing_id,
            name: &card.name,
            layout: &card.layout,
            layout_supported: card.supports_layout(),
            status: Status::default(),
            faces: Vec::new(),
        };
        if !ledger.layout_supported {
            card_gaps.insert("card_layout".to_owned());
        }
        for (face_index, face) in card.faces.iter().enumerate() {
            let result = compile_face(face.input());
            let compiled = result.compiled.is_some();
            let expressibility_evidence = if compiled {
                Some("validated_compiler_ir")
            } else {
                evidence::manual_witness(card, face)
            };
            let scenarios = evidence::scenarios(card, face_index, result.compiled.as_ref());
            report.scenarios_failed += scenarios
                .iter()
                .filter(|scenario| scenario.status == "failed")
                .count();
            report.scenarios_blocked += scenarios
                .iter()
                .filter(|scenario| scenario.status == "blocked")
                .count();
            let status = Status {
                expressible: expressibility_evidence.is_some(),
                compiled,
                behavior_tested: !scenarios.is_empty()
                    && scenarios.iter().all(|scenario| scenario.status == "passed"),
            };
            for diagnostic in &result.diagnostics {
                let capability = serde_json::to_value(diagnostic.capability).expect("capability");
                card_gaps.insert(capability.as_str().expect("named capability").to_owned());
                let signals = diagnostic_signals(face, diagnostic);
                card_signals.extend(signals.iter().copied());
                if diagnostic.capability == Capability::Effect {
                    card_effect_signals.extend(signals);
                }
            }
            report.faces.add(status, 1);
            ledger.faces.push(FaceLedger {
                face_index,
                name: &face.name,
                status,
                expressibility_evidence,
                diagnostics: result.diagnostics,
                scenarios,
            });
        }
        if ledger.layout_supported {
            ledger.status = Status {
                expressible: ledger.faces.iter().all(|face| face.status.expressible),
                compiled: ledger.faces.iter().all(|face| face.status.compiled),
                behavior_tested: ledger.faces.iter().all(|face| face.status.behavior_tested),
            };
        }
        let affected = presets
            .iter()
            .filter(|preset| {
                card.legacy_names
                    .iter()
                    .any(|name| preset.deck.contains_key(name))
            })
            .map(|preset| preset.key)
            .collect::<Vec<_>>();
        for gap in &card_gaps {
            add_impact(&mut gaps, gap, affected.iter().copied());
        }
        for signal in card_signals {
            add_impact(&mut mechanics, signal, affected.iter().copied());
        }
        for signal in card_effect_signals {
            add_impact(&mut effect_mechanics, signal, affected.iter().copied());
        }
        report.unique_cards.add(ledger.status, 1);
        report.cards.push(ledger);
    }

    let by_oracle_id: BTreeMap<_, _> = report
        .cards
        .iter()
        .map(|card| (card.oracle_id, card.status))
        .collect();
    let mut unresolved = BTreeMap::<String, BTreeSet<&str>>::new();
    let mut names = BTreeSet::new();
    for preset in presets {
        let mut deck = DeckLedger {
            preset: preset.key,
            title: preset.label,
            unique_cards: Counts::default(),
            copies: Counts::default(),
            missing_oracle_cards: 0,
            missing_oracle_copies: 0,
            entries: Vec::new(),
        };
        let mut seen_identities = BTreeSet::new();
        for (name, &quantity) in &preset.deck {
            names.insert(name);
            let oracle_id = corpus.card(name).map(|card| card.oracle_id.as_str());
            let status = oracle_id.map(|id| by_oracle_id[id]).unwrap_or_default();
            if seen_identities.insert((oracle_id, if oracle_id.is_some() { "" } else { name })) {
                deck.unique_cards.add(status, 1);
            }
            deck.copies.add(status, quantity);
            let unresolved_reason = oracle_id.is_none().then(|| {
                deck.missing_oracle_cards += 1;
                deck.missing_oracle_copies += quantity;
                unresolved
                    .entry(name.clone())
                    .or_default()
                    .insert(preset.key);
                report.provenance["without_oracle_record"][name]
                    .as_str()
                    .unwrap_or("Preset name is absent from the pinned corpus")
                    .to_owned()
            });
            deck.entries.push(DeckEntry {
                name: name.clone(),
                oracle_id,
                quantity,
                commander: name == &preset.commander,
                status,
                unresolved_reason,
            });
        }
        report.presets.push(deck);
    }
    for (name, affected) in unresolved {
        add_impact(&mut gaps, "missing_oracle_record", affected);
        report.unresolved_roster_names.push(name);
    }
    report.roster_names = names.len();
    report.capability_gaps = rank(gaps);
    report.diagnostic_mechanic_signals = rank(mechanics);
    report.effect_mechanic_signals = rank(effect_mechanics);
    report
}

fn print_json(value: &impl Serialize) -> Result<(), String> {
    use io::Write;
    let mut stdout = io::stdout().lock();
    serde_json::to_writer_pretty(&mut stdout, value).map_err(|error| error.to_string())?;
    writeln!(&mut stdout).map_err(|error| error.to_string())
}

fn run() -> Result<(), String> {
    let args: Vec<_> = env::args().skip(1).collect();
    if args == ["--preset-names"] {
        let names: BTreeSet<_> = presets()?
            .into_iter()
            .flat_map(|preset| preset.deck.into_keys())
            .collect();
        return print_json(&names);
    }
    if args == ["--help"] {
        println!("Usage: oracle_coverage [--benchmark] [--fixture | PATH]\n       oracle_coverage --preset-names");
        return Ok(());
    }
    let benchmark = args.first().is_some_and(|arg| arg == "--benchmark");
    let inputs = &args[usize::from(benchmark)..];
    let started = Instant::now();
    let (corpus, presets, provenance) = match inputs {
        [flag] if flag == "--fixture" => (
            Corpus::compiler_fixture(),
            Vec::new(),
            serde_json::json!({"card_source": "original compiler fixtures"}),
        ),
        [] | [_] => {
            let path = inputs.first().map_or(DEFAULT_PATH, String::as_str);
            if path.starts_with('-') {
                return Err(format!("Unknown option {path}. See --help."));
            }
            (
                Corpus::load_pinned(Path::new(path))?,
                presets()?,
                pinned_provenance(),
            )
        }
        _ => return Err("Expected at most one corpus input. See --help.".into()),
    };
    let loaded = started.elapsed();
    let result = report(&corpus, &presets, provenance);
    if benchmark {
        eprintln!(
            "load and validate {:.3} ms, compile and analyze {} faces {:.3} ms",
            loaded.as_secs_f64() * 1_000.0,
            result.faces.total,
            (started.elapsed() - loaded).as_secs_f64() * 1_000.0
        );
    }
    print_json(&result)
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fixture_keeps_face_and_card_status_distinct() {
        let corpus = Corpus::compiler_fixture();
        let fixture_report = || report(&corpus, &[], serde_json::Value::Null);
        let first = fixture_report();
        assert_eq!(first.faces.total, 5);
        assert_eq!(first.unique_cards.total, 4);
        let multiface = first
            .cards
            .iter()
            .find(|card| card.faces.len() == 2)
            .unwrap();
        assert!(multiface.faces.iter().all(|face| face.status.compiled));
        assert!(!multiface.status.compiled);
        assert!(!multiface.status.behavior_tested);
        assert_eq!(
            serde_json::to_vec(&first).unwrap(),
            serde_json::to_vec(&fixture_report()).unwrap(),
        );
    }

    #[test]
    fn analyzes_the_live_preset_rosters_including_commanders() {
        let corpus = Corpus::compiler_fixture();
        let presets = presets().unwrap();
        let report = report(&corpus, &presets, serde_json::Value::Null);
        assert_eq!(report.presets.len(), DECK_OPTIONS.len());
        for deck in &report.presets {
            assert_eq!(deck.copies.total, 100, "{}", deck.preset);
            assert_eq!(deck.missing_oracle_copies, 100, "{}", deck.preset);
            assert_eq!(
                deck.entries.iter().filter(|entry| entry.commander).count(),
                1
            );
        }
    }
}
