//! Custom deck coverage and import; use the existing engine's card database.
use super::WebSession;
use mtg_gto::{
    card::{sample, catalog::{analyze_deck_coverage, CoverageLevel}, CardId},
    deck_import::{parse_deck_rows, import_deck_from_text, DeckSection},
    game::{CardDatabase, GameState},
    rules, session::App,
};
use serde::Serialize;
use std::sync::Arc;
use wasm_bindgen::prelude::*;

const MAX_TEXT: usize = 128 * 1024;
#[derive(Debug, Serialize)]
struct Entry {
    line: usize,
    name: String,
    quantity: u32,
    section: String,
    coverage: &'static str,
}
#[derive(Debug, Serialize)]
struct Report {
    entries: Vec<Entry>,
    mainboard: u64,
    commanders: u64,
    modeled: u64,
    partial: u64,
    missing: u64,
    errors: Vec<String>,
    warnings: Vec<String>,
    playable: bool,
}
struct Prepared {
    db: CardDatabase,
    deck: Vec<CardId>,
    commander: CardId,
    partner: Option<CardId>,
    tutors: Vec<CardId>,
}
fn analyze(name: &str, contents: &str) -> (Report, Option<Prepared>) {
    let db = sample::build_sample_db();
    let mut report = Report {
        entries: Vec::new(), mainboard: 0, commanders: 0, modeled: 0, partial: 0, missing: 0,
        errors: Vec::new(), warnings: Vec::new(), playable: false,
    };
    if name.trim().is_empty() || name.len() > 200 {
        report.errors.push("Provide a deck name (1–200 bytes).".into());
    }
    if contents.len() > MAX_TEXT {
        report.errors.push("Deck text exceeds 128 KiB.".into());
        return (report, None);
    }
    for row in parse_deck_rows(contents) {
        let row = match row {
            Ok(row) => row,
            Err(error) => { report.errors.push(error.to_string()); continue; }
        };
        let (section, copies) = match row.section {
            DeckSection::Mainboard => { report.mainboard += u64::from(row.quantity); ("Mainboard", u64::from(row.quantity)) }
            DeckSection::Commanders => { report.commanders += u64::from(row.quantity); ("Commander", u64::from(row.quantity)) }
            DeckSection::TutorTargets => ("Tutor target", 0),
        };
        let coverage = if db.find_by_name(&row.name).is_none() {
            report.missing += copies;
            report.errors.push(format!("Line {}: '{}' is not in the bundled card database.",row.line_number,row.name));
            "missing"
        } else {
            let coverage = analyze_deck_coverage(&[row.name.as_str()], &db);
            if coverage.cards[0].level == CoverageLevel::FullyImplemented {
                report.modeled += copies; "modeled"
            } else {
                report.partial += copies; "partial"
            }
        };
        report.entries.push(Entry { line:row.line_number, name:row.name, quantity:row.quantity, section:section.into(), coverage });
    }
    if !(1..=2).contains(&report.commanders) {
        report.errors.push("Use a Commander section with one commander or two Partner commanders.".into());
    }
    if report.mainboard + report.commanders != 100 {
        report.errors.push(format!("Expected 100 total cards including commanders, found {}.",report.mainboard+report.commanders));
    }
    if report.partial > 0 {
        report.warnings.push("Some bundled cards are partial or stubbed; their behavior may be incomplete.".into());
    }
    if !report.errors.is_empty() { return (report,None); }
    let list = match import_deck_from_text(name,contents,&db) {
        Ok(list) => list,
        Err(error) => { report.errors.push(error.to_string()); return (report,None); }
    };
    if list.commanders.iter().any(|e|e.quantity != 1) {
        report.errors.push("Each commander must appear once.".into()); return (report,None);
    }
    let commander = list.commanders[0].card_id;
    let partner = list.commanders.get(1).map(|e|e.card_id);
    let mut deck = list.expand();
    deck.extend(list.commanders.iter().map(|e|e.card_id));
    if let Err(error) = rules::validate_commander_deck_with_partner(&db,&deck,commander,partner) {
        report.errors.push(error);
    }
    for target in &list.tutor_targets {
        if !list.cards.iter().any(|e|e.card_id == *target) {
            report.errors.push(format!("Tutor target '{}' must be in the mainboard.",db.get(*target).map(|d|d.name.as_str()).unwrap_or("?")));
        }
    }
    if !report.errors.is_empty() { return (report,None); }
    report.playable = true;
    (report,Some(Prepared { db,deck,commander,partner,tutors:list.tutor_targets }))
}

fn start(name: &str, contents: &str) -> Result<WebSession,String> {
    let (report, prepared) = analyze(name, contents);
    let Prepared {db,deck,commander,partner,tutors} = prepared.ok_or_else(||report.errors.join("\n"))?;
    let mut state = GameState::new_commander(2);
    state.card_db=Some(Arc::new(db.clone()));
    rules::setup_commander_game_with_partners(&mut state,&deck,&deck,commander,partner,commander,partner);
    rules::set_tutor_targets(&mut state,0,&tutors);
    rules::set_tutor_targets(&mut state,1,&tutors);
    let mut app=App::new(state,db);
    app.auto_advance();
    Ok(WebSession {app,revision:0})
}

#[wasm_bindgen]
impl WebSession {
    #[wasm_bindgen(js_name = inspectDeck)]
    pub fn inspect_deck(name: &str, contents: &str) -> Result<String,JsValue> {
        let (report,_) = analyze(name,contents);
        serde_json::to_string(&report).map_err(|e|JsValue::from_str(&e.to_string()))
    }
    #[wasm_bindgen(js_name = fromDeck)]
    pub fn from_deck(name: &str, contents: &str) -> Result<WebSession,JsValue> {
        start(name,contents).map_err(|e|JsValue::from_str(&e))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const VALID:&str="~~Commanders~~\n1 Thrun, the Last Troll\n~~Mainboard~~\n99 Forest";
    #[test]
    fn import_and_start_valid_deck() {
        let db=sample::build_sample_db();
        let commander=db.get(sample::ids::THRUN_LAST_TROLL).unwrap().name.clone();
        let contents=format!("Commander\n1 {}\nMainboard\n99 Forest",commander);
        let (report,_) = analyze("Test",&contents);
        assert!(report.playable,"{:?}",report.errors);
        assert_eq!(report.modeled+report.partial,100);
        let game=start("Test",&contents).unwrap();
        assert_eq!(game.app.state.players[0].hand.len(),7);
        assert_eq!(game.app.state.players[0].library.len(),92);
        assert_eq!(game.app.state.players[0].command_zone.len(),1);
    }
    #[test]
    fn reports_all_missing_and_malformed_entries() {
        let (r,_) = analyze("Broken","Commander\n1 Unknown commander\nMainboard\n98 Unknown land\n1 Other missing\nmalformed");
        assert!(!r.playable);
        assert_eq!(r.missing,100);
        assert!(r.errors.iter().any(|e|e.contains("Unknown commander")));
        assert!(r.errors.iter().any(|e|e.contains("Unknown land")));
        assert!(r.errors.iter().any(|e|e.contains("Other missing")));
        assert!(r.errors.iter().any(|e|e.contains("invalid line")));
    }
    #[test]
    fn rejects_oversize_and_wrong_identity_before_expanding() {
        let db=sample::build_sample_db();
        let commander=&db.get(sample::ids::THRUN_LAST_TROLL).unwrap().name;
        let (r,_) = analyze("Huge",&format!("Commander\n1 {}\nMainboard\n4294967295 Forest",commander));
        assert!(!r.playable);
        let (r,_) = analyze("Wrong color",&format!("Commander\n1 {}\nMainboard\n99 Island",commander));
        assert!(!r.playable);
        assert!(r.errors.iter().any(|e|e.contains("color")));
        let _=VALID;
    }
}
