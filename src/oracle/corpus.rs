//! Local Oracle input with a checked-in provenance pin.
use std::{collections::BTreeMap, fs, path::Path};

use serde::Deserialize;
use sha2::{Digest, Sha256};

use super::OracleFace;

const PINS: &str = include_str!("../../data/rules-v2/pins.json");
const FIXTURE: &str = include_str!("../../data/rules-v2/compiler-fixture.json");

pub const DEFAULT_PATH: &str = "data/rules-v2/preset-oracle.json";

#[derive(Debug, Deserialize)]
pub struct CorpusFace {
    pub name: String,
    pub type_line: String,
    pub oracle_text: String,
    pub mana_cost: Option<String>,
    pub power: Option<String>,
    pub toughness: Option<String>,
}

impl CorpusFace {
    pub fn input(&self) -> OracleFace<'_> {
        OracleFace {
            name: &self.name,
            type_line: &self.type_line,
            oracle_text: &self.oracle_text,
            mana_cost: self.mana_cost.as_deref(),
            power: self.power.as_deref(),
            toughness: self.toughness.as_deref(),
        }
    }
}

#[derive(Debug, Deserialize)]
pub struct CorpusCard {
    pub oracle_id: String,
    pub printing_id: String,
    pub name: String,
    pub layout: String,
    pub legacy_names: Vec<String>,
    pub faces: Vec<CorpusFace>,
}

impl CorpusCard {
    pub fn supports_layout(&self) -> bool {
        self.layout == "normal" && self.faces.len() == 1
    }
}

#[derive(Debug, Deserialize)]
struct Projection {
    schema_version: u32,
    corpus_version: String,
    cards: Vec<CorpusCard>,
}

#[derive(Debug)]
pub struct Corpus {
    corpus_version: String,
    cards: Vec<CorpusCard>,
    by_legacy_name: BTreeMap<String, usize>,
}

impl Corpus {
    pub fn load_pinned(path: impl AsRef<Path>) -> Result<Self, String> {
        let path = path.as_ref();
        let bytes = fs::read(path).map_err(|error| format!("{}: {error}", path.display()))?;
        let pin = pinned_provenance();
        let observed = format!("{:x}", Sha256::digest(&bytes));
        let expected = pin["projection"]["sha256"]
            .as_str()
            .expect("projection hash pin");
        if observed != expected {
            return Err(format!(
                "{}: SHA-256 {observed} differs from the corpus pin {expected}",
                path.display()
            ));
        }
        let corpus = Self::parse(&bytes)?;
        if Some(corpus.version()) != pin["corpus_version"].as_str() {
            return Err("Oracle corpus version differs from the checked-in pin".into());
        }
        Ok(corpus)
    }

    /// Original examples shipped for offline analyzer smoke tests.
    pub fn compiler_fixture() -> Self {
        Self::parse(FIXTURE.as_bytes()).expect("valid checked-in compiler fixture")
    }

    pub fn version(&self) -> &str {
        &self.corpus_version
    }

    pub fn cards(&self) -> &[CorpusCard] {
        &self.cards
    }

    pub fn card(&self, legacy_name: &str) -> Option<&CorpusCard> {
        self.by_legacy_name
            .get(legacy_name)
            .map(|&index| &self.cards[index])
    }

    fn parse(bytes: &[u8]) -> Result<Self, String> {
        let projection: Projection =
            serde_json::from_slice(bytes).map_err(|error| error.to_string())?;
        if projection.schema_version != 1
            || projection.corpus_version.is_empty()
            || projection.cards.is_empty()
        {
            return Err("Invalid Oracle corpus schema, version, or empty card set".into());
        }
        let mut by_legacy_name = BTreeMap::new();
        let mut oracle_ids = std::collections::BTreeSet::new();
        for (index, card) in projection.cards.iter().enumerate() {
            if card.oracle_id.is_empty() || card.printing_id.is_empty() || card.faces.is_empty() {
                return Err(format!("{}: missing card identity or faces", card.name));
            }
            if !oracle_ids.insert(&card.oracle_id) {
                return Err(format!("Duplicate Oracle identity {}", card.oracle_id));
            }
            for name in &card.legacy_names {
                if by_legacy_name.insert(name.clone(), index).is_some() {
                    return Err(format!("Duplicate preset name {name}"));
                }
            }
        }
        Ok(Self {
            corpus_version: projection.corpus_version,
            cards: projection.cards,
            by_legacy_name,
        })
    }
}

pub fn pinned_provenance() -> serde_json::Value {
    serde_json::from_str(PINS).expect("valid checked-in Oracle provenance")
}
