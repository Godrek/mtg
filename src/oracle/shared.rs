use crate::card::{CardType, KeywordAbility, Subtype, Supertype};

pub(super) enum TypeWord {
    Supertype(Supertype),
    CardType(CardType),
}

pub(super) fn type_word(word: &str) -> Option<TypeWord> {
    Some(match word {
        "Legendary" => TypeWord::Supertype(Supertype::Legendary),
        "Basic" => TypeWord::Supertype(Supertype::Basic),
        "Snow" => TypeWord::Supertype(Supertype::Snow),
        "Creature" => TypeWord::CardType(CardType::Creature),
        "Instant" => TypeWord::CardType(CardType::Instant),
        "Sorcery" => TypeWord::CardType(CardType::Sorcery),
        "Enchantment" => TypeWord::CardType(CardType::Enchantment),
        "Artifact" => TypeWord::CardType(CardType::Artifact),
        "Planeswalker" => TypeWord::CardType(CardType::Planeswalker),
        "Land" => TypeWord::CardType(CardType::Land),
        _ => return None,
    })
}

pub(super) fn split_type_line(type_line: &str) -> (&str, Option<&str>) {
    type_line
        .split_once(" — ")
        .or_else(|| type_line.split_once(" - "))
        .map_or((type_line, None), |(main, sub)| (main, Some(sub)))
}

/// Parse a Scryfall type line like "Legendary Creature — Human Soldier"
/// into (supertypes, card_types, subtypes).
pub(crate) fn parse_type_line(type_line: &str) -> (Vec<Supertype>, Vec<CardType>, Vec<Subtype>) {
    let mut supertypes = Vec::new();
    let mut card_types = Vec::new();
    let mut subtypes = Vec::new();

    // Split on " — " (em dash) or " - " (hyphen) using split_once
    // for robustness (avoids manual byte-offset arithmetic for the
    // multi-byte em dash character).
    let (main_part, sub_part) = split_type_line(type_line);

    // Parse main types
    for word in main_part.split_whitespace() {
        match type_word(word) {
            Some(TypeWord::Supertype(supertyp)) => supertypes.push(supertyp),
            Some(TypeWord::CardType(card_type)) => card_types.push(card_type),
            None => {}
        }
    }

    if let Some(subs) = sub_part {
        subtypes.extend(subs.split_whitespace().map(|sub| Subtype(sub.to_owned())));
    }

    (supertypes, card_types, subtypes)
}

pub(crate) fn keyword_ability(keyword: &str) -> Option<KeywordAbility> {
    match keyword {
        "Flying" => Some(KeywordAbility::Flying),
        "First strike" => Some(KeywordAbility::FirstStrike),
        "Double strike" => Some(KeywordAbility::DoubleStrike),
        "Deathtouch" => Some(KeywordAbility::Deathtouch),
        "Haste" => Some(KeywordAbility::Haste),
        "Hexproof" => Some(KeywordAbility::Hexproof),
        "Indestructible" => Some(KeywordAbility::Indestructible),
        "Lifelink" => Some(KeywordAbility::Lifelink),
        "Menace" => Some(KeywordAbility::Menace),
        "Reach" => Some(KeywordAbility::Reach),
        "Trample" => Some(KeywordAbility::Trample),
        "Vigilance" => Some(KeywordAbility::Vigilance),
        "Defender" => Some(KeywordAbility::Defender),
        "Flash" => Some(KeywordAbility::Flash),
        "Fear" => Some(KeywordAbility::Fear),
        "Intimidate" => Some(KeywordAbility::Intimidate),
        "Shroud" => Some(KeywordAbility::Shroud),
        "Protection" => Some(KeywordAbility::Protection),
        "Shadow" => Some(KeywordAbility::Shadow),
        "Horsemanship" => Some(KeywordAbility::Horsemanship),
        "Skulk" => Some(KeywordAbility::Skulk),
        "Wither" => Some(KeywordAbility::Wither),
        "Infect" => Some(KeywordAbility::Infect),
        "Toxic" => Some(KeywordAbility::Toxic),
        "Undying" => Some(KeywordAbility::Undying),
        "Persist" => Some(KeywordAbility::Persist),
        "Prowess" => Some(KeywordAbility::Prowess),
        "Changeling" => Some(KeywordAbility::Changeling),
        "Flanking" => Some(KeywordAbility::Flanking),
        "Ward" => Some(KeywordAbility::Ward),
        _ => None,
    }
}
