use crate::card::{CardDef, DeckEntry, Decklist};
use crate::game::CardDatabase;
use std::collections::HashMap;
use std::error::Error;
use std::fmt;
use std::fs;
use std::path::Path;

#[derive(Debug)]
pub enum DeckImportError {
    Io(std::io::Error),
    MissingDeckName,
    InvalidLine {
        line_number: usize,
        line: String,
        message: String,
    },
    UnknownCard {
        line_number: usize,
        name: String,
    },
}

impl fmt::Display for DeckImportError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            DeckImportError::Io(err) => write!(f, "failed to read deck file: {err}"),
            DeckImportError::MissingDeckName => write!(f, "deck filename is missing"),
            DeckImportError::InvalidLine {
                line_number,
                line,
                message,
            } => write!(
                f,
                "invalid line {line_number}: {message} (got: '{line}')"
            ),
            DeckImportError::UnknownCard { line_number, name } => {
                write!(f, "unknown card on line {line_number}: '{name}'")
            }
        }
    }
}

impl Error for DeckImportError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            DeckImportError::Io(err) => Some(err),
            _ => None,
        }
    }
}

impl From<std::io::Error> for DeckImportError {
    fn from(err: std::io::Error) -> Self {
        DeckImportError::Io(err)
    }
}

/// Which section of a deck file we're currently parsing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeckSection {
    /// Default section (or ~~Mainboard~~) — cards go into the main deck.
    Mainboard,
    /// ~~Commanders~~ section — cards go into the commanders list.
    Commanders,
    /// ~~Tutor Targets~~ section — cards that tutors can search for.
    /// Restricts the search space so MCCFR can choose among a bounded
    /// set of targets rather than the entire library.
    TutorTargets,
}

/// A syntactically valid entry, before resolving its card name.
#[derive(Debug, Clone)]
pub struct DeckTextRow {
    pub line_number: usize,
    pub section: DeckSection,
    pub name: String,
    pub quantity: u32,
}

/// Parse the repository's text format, also accepting plain Commander/Mainboard
/// headings used by some deck exports. Return every row/error for coverage reports.
pub fn parse_deck_rows(contents: &str) -> Vec<Result<DeckTextRow, DeckImportError>> {
    let mut section = DeckSection::Mainboard;
    let mut rows = Vec::new();
    for (index, raw_line) in contents.lines().enumerate() {
        let line_number = index + 1;
        let trimmed = raw_line.trim();
        if trimmed.is_empty() { continue; }
        let wrapped = trimmed.starts_with("~~") && trimmed.ends_with("~~") && trimmed.len() > 4;
        let heading = if wrapped { &trimmed[2..trimmed.len()-2] } else { trimmed.trim_end_matches(':') };
        let known_section = match heading.to_ascii_lowercase().as_str() {
            "commanders" | "commander" => Some(DeckSection::Commanders),
            "mainboard" | "main" | "maindeck" => Some(DeckSection::Mainboard),
            "tutor targets" | "tutortargets" | "tutor_targets" | "targets" => Some(DeckSection::TutorTargets),
            _ => None,
        };
        if let Some(next) = known_section { section = next; continue; }
        if wrapped { section = DeckSection::Mainboard; continue; }
        let invalid = |message: &str| DeckImportError::InvalidLine {
            line_number, line: raw_line.to_string(), message: message.to_string(),
        };
        let parsed = (|| {
            let (qty, name) = trimmed.split_once(char::is_whitespace)
                .ok_or_else(|| invalid("missing card name after quantity"))?;
            let quantity: u32 = qty.parse().map_err(|_| invalid("quantity is not a number"))?;
            if quantity == 0 { return Err(invalid("quantity must be greater than zero")); }
            let name = name.trim();
            if name.is_empty() { return Err(invalid("card name is empty")); }
            Ok(DeckTextRow { line_number, section, name: name.to_string(), quantity })
        })();
        rows.push(parsed);
    }
    rows
}

/// Insert or accumulate a card entry in the given list.
fn insert_entry(entries: &mut Vec<DeckEntry>, indices: &mut HashMap<u64, usize>, card_id: u64, quantity: u32, line_number: usize) -> Result<(), DeckImportError> {
    if let Some(index) = indices.get(&card_id).copied() {
        entries[index].quantity = entries[index].quantity.checked_add(quantity)
            .ok_or_else(|| DeckImportError::InvalidLine {
                line_number, line: String::new(), message: "combined quantity exceeds limit".into(),
            })?;
    } else {
        indices.insert(card_id, entries.len());
        entries.push(DeckEntry { card_id, quantity });
    }
    Ok(())
}

pub fn import_deck_from_file<P: AsRef<Path>>(
    path: P,
    card_db: &CardDatabase,
) -> Result<Decklist, DeckImportError> {
    let path = path.as_ref();
    let deck_name = path
        .file_stem()
        .and_then(|stem| stem.to_str())
        .filter(|name| !name.trim().is_empty())
        .ok_or(DeckImportError::MissingDeckName)?
        .to_string();

    let contents = fs::read_to_string(path)?;
    import_deck_from_text(&deck_name, &contents, card_db)
}

/// Shared in-memory parser for native and browser imports.
pub fn import_deck_from_text(
    deck_name: &str, contents: &str, card_db: &CardDatabase,
) -> Result<Decklist, DeckImportError> {
    if deck_name.trim().is_empty() { return Err(DeckImportError::MissingDeckName); }
    let mut main_entries: Vec<DeckEntry> = Vec::new();
    let mut main_indices: HashMap<u64, usize> = HashMap::new();
    let mut commander_entries: Vec<DeckEntry> = Vec::new();
    let mut commander_indices: HashMap<u64, usize> = HashMap::new();
    let mut tutor_target_ids: Vec<u64> = Vec::new();
    let mut tutor_target_seen: std::collections::HashSet<u64> = std::collections::HashSet::new();

    for row in parse_deck_rows(contents) {
        let row = row?;
        let card_id = card_db.find_by_name(&row.name).ok_or_else(|| DeckImportError::UnknownCard {
            line_number: row.line_number, name: row.name.clone(),
        })?;
        match row.section {
            DeckSection::Commanders => insert_entry(&mut commander_entries, &mut commander_indices, card_id, row.quantity, row.line_number)?,
            DeckSection::Mainboard => insert_entry(&mut main_entries, &mut main_indices, card_id, row.quantity, row.line_number)?,
            DeckSection::TutorTargets => {
                if tutor_target_seen.insert(card_id) { tutor_target_ids.push(card_id); }
            }
        }
    }

    Ok(Decklist {
        name: deck_name.to_string(),
        cards: main_entries,
        commanders: commander_entries,
        tutor_targets: tutor_target_ids,
    })
}

/// Load extra `CardDef`s saved by the Moxfield importer's `.cards.json` sidecar.
///
/// Returns an empty vec if the file doesn't exist (all cards were in the sample DB)
/// or if deserialization fails.
pub fn load_extra_card_defs(json_path: &Path) -> Vec<CardDef> {
    match fs::read_to_string(json_path) {
        Ok(data) => serde_json::from_str::<Vec<CardDef>>(&data).unwrap_or_default(),
        Err(_) => Vec::new(),
    }
}
