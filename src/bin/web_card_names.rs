//! Output the exact bundled card names for the optional artwork build step.
fn main() {
    let db = mtg_gto::card::sample::build_sample_db();
    let mut names: Vec<&str> = db.cards.values().map(|c| c.name.as_str()).collect();
    names.sort_unstable();
    names.dedup();
    println!("{}", serde_json::to_string(&names).expect("serialize card names"));
}
