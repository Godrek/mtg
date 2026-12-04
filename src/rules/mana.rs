use crate::card::{CardType, ManaAbility, ObjectId};
use crate::game::{GameState, PlayerIndex};
use crate::mana::Color;

/// Return the set of colors among legendary creatures and planeswalkers
/// controlled by `player`. Used for Mox Amber.
pub fn legendary_colors(state: &GameState, player: PlayerIndex) -> Vec<Color> {
    let db = state.card_db();
    let mut colors = std::collections::HashSet::new();
    for &obj_id in &state.battlefield {
        let inst = &state.objects[&obj_id];
        if inst.controller != player {
            continue;
        }
        let def = match db.get(inst.card_def_id) {
            Some(d) => d,
            None => continue,
        };
        let is_legendary = def.supertypes.contains(&crate::card::Supertype::Legendary);
        let is_creature = def.card_types.contains(&CardType::Creature);
        let is_planeswalker = def.card_types.contains(&crate::card::CardType::Planeswalker);
        if is_legendary && (is_creature || is_planeswalker) {
            if let Some(ref cost) = def.mana_cost {
                for c in cost.colors() {
                    colors.insert(c);
                }
            }
        }
    }
    let mut result: Vec<Color> = colors.into_iter().collect();
    result.sort_by_key(|c| *c as u8);
    result
}

/// Compute the total generic cost reduction for a spell being cast by `player`.
/// Checks all permanents the player controls for `CostReduction` abilities,
/// plus keyword-based cost reductions (Affinity for Artifacts).
pub fn total_cost_reduction(state: &GameState, player: PlayerIndex, is_creature: bool) -> u32 {
    use crate::card::CostReductionTarget;
    let db = state.card_db();
    let mut total = 0u32;
    for &obj_id in &state.battlefield {
        let inst = &state.objects[&obj_id];
        if inst.controller != player {
            continue;
        }
        let def = match db.get(inst.card_def_id) {
            Some(d) => d,
            None => continue,
        };
        if let Some(ref reduction) = def.cost_reduction {
            let applies = match reduction.applies_to {
                CostReductionTarget::AllSpells => true,
                CostReductionTarget::CreatureSpells => is_creature,
            };
            if applies {
                total += reduction.generic_reduction;
            }
        }
    }
    total
}

/// Compute the total generic cost increase (tax) for a spell being cast by `player`.
/// Checks all permanents on the battlefield for `CostIncrease` abilities.
pub fn total_cost_increase(state: &GameState, player: PlayerIndex, is_creature: bool) -> u32 {
    use crate::card::CostIncreaseTarget;
    let db = state.card_db();
    let mut total = 0u32;
    for &obj_id in &state.battlefield {
        let inst = &state.objects[&obj_id];
        let def = match db.get(inst.card_def_id) {
            Some(d) => d,
            None => continue,
        };
        if let Some(ref increase) = def.cost_increase {
            // Check if this tax applies to the caster
            let is_opponents_permanent = inst.controller != player;
            let applies_to_caster = if increase.affects_controller {
                inst.controller == player
            } else {
                is_opponents_permanent
            };
            if !applies_to_caster {
                continue;
            }
            let spell_matches = match increase.applies_to {
                CostIncreaseTarget::AllSpells => true,
                CostIncreaseTarget::NoncreatureSpells => !is_creature,
                CostIncreaseTarget::CreatureSpells => is_creature,
            };
            if spell_matches {
                total += increase.generic_increase;
            }
        }
    }
    total
}

/// Compute cost reduction for a specific spell, including spell-intrinsic keywords
/// like Affinity for Artifacts, Convoke, and Delve.
pub fn spell_cost_reduction(state: &GameState, player: PlayerIndex, card_def_id: crate::card::CardId) -> u32 {
    use crate::card::KeywordAbility;
    let db = state.card_db();
    let def = match db.get(card_def_id) {
        Some(d) => d,
        None => return 0,
    };

    let mut extra = 0u32;

    // Affinity for Artifacts: reduce by 1 for each artifact you control
    if def.keywords.contains(&KeywordAbility::AffinityForArtifacts) {
        let artifact_count = state
            .battlefield
            .iter()
            .filter(|&&id| {
                state
                    .objects
                    .get(&id)
                    .map_or(false, |inst| {
                        inst.controller == player
                            && db
                                .get(inst.card_def_id)
                                .map_or(false, |d| d.is_artifact())
                    })
            })
            .count() as u32;
        extra += artifact_count;
    }

    // Convoke: simplified — reduce by number of untapped creatures you could tap
    // (auto-convoke: tap as many as needed, up to generic cost)
    if def.keywords.contains(&KeywordAbility::Convoke) {
        let untapped_creatures = state
            .battlefield
            .iter()
            .filter(|&&id| {
                state.objects.get(&id).map_or(false, |inst| {
                    inst.controller == player
                        && !inst.tapped
                        && !inst.summoning_sick
                        && db.get(inst.card_def_id).map_or(false, |d| d.is_creature())
                })
            })
            .count() as u32;
        extra += untapped_creatures;
    }

    // Delve: simplified — reduce by number of cards in graveyard
    // (auto-delve: exile as many as needed, up to generic cost)
    if def.keywords.contains(&KeywordAbility::Delve) {
        let graveyard_count = state.players[player].graveyard.len() as u32;
        extra += graveyard_count;
    }

    extra
}

/// Apply cost reduction to a ManaCost, returning the reduced cost.
pub fn apply_cost_reduction(cost: &crate::mana::ManaCost, reduction: u32) -> crate::mana::ManaCost {
    let mut reduced = cost.clone();
    reduced.generic = reduced.generic.saturating_sub(reduction);
    reduced
}

/// A single source can be tapped only once, choosing one of its modeled outputs.
#[derive(Clone)]
struct Source {
    id: ObjectId,
    outputs: Vec<crate::mana::ManaPool>,
    sacrifice: bool,
}

struct PaymentPlan {
    pool: crate::mana::ManaPool,
    tapped: Vec<ObjectId>,
}

/// Treasure's tap and sacrifice are one mana ability, not a stack action.
pub(super) fn is_treasure_source(state: &GameState, id: ObjectId) -> bool {
    state.objects.get(&id).is_some_and(|inst| inst.is_token
        && state.card_db().get(inst.card_def_id).is_some_and(|def|
            def.is_artifact() && def.subtypes.iter().any(|s| s.0 == "Treasure")))
}

pub(super) fn consume_mana_source(state: &mut GameState, id: ObjectId) {
    let sacrifice = is_treasure_source(state, id);
    if let Some(inst) = state.objects.get_mut(&id) { inst.tapped = true; }
    if sacrifice {
        state.move_object(id, crate::card::ZoneType::Battlefield, crate::card::ZoneType::Graveyard);
        state.refresh_continuous_effects();
        state.refresh_replacement_effects();
    }
    state.invalidate_characteristics_cache();
}

fn source_options(state: &GameState, player: PlayerIndex, excluded: Option<ObjectId>) -> Vec<Source> {
    use crate::card::KeywordAbility;
    use crate::mana::ManaPool;
    let db = state.card_db();
    let legendary = legendary_colors(state, player);
    let nonland_bonus = super::triggers::mana_from_nonland_bonus_count(state, player);
    let swamp_bonus = super::triggers::mana_from_swamp_bonus_count(state, player);
    let mut sources = Vec::new();
    for id in state.untapped_mana_sources(player) {
        if Some(id) == excluded { continue; }
        let inst = &state.objects[&id];
        let Some(def) = db.get(inst.card_def_id) else { continue; };
        if def.is_creature() && inst.summoning_sick && !state.has_keyword(id, KeywordAbility::Haste) {
            continue;
        }
        let mut outputs = Vec::new();
        for ability in &def.mana_abilities {
            let colors: &[Color] = match ability {
                ManaAbility::TapForColor(c) => std::slice::from_ref(c),
                ManaAbility::TapForChoice(cs) => cs,
                ManaAbility::TapForAny => &Color::ALL,
                ManaAbility::TapForLegendaryColors => &legendary,
                ManaAbility::TapForColorless | ManaAbility::TapForColorlessAmount(_) => &[],
            };
            if matches!(ability, ManaAbility::TapForColorless | ManaAbility::TapForColorlessAmount(_)) {
                let mut pool = ManaPool::empty();
                pool.colorless = match ability { ManaAbility::TapForColorlessAmount(n) => *n, _ => 1 };
                outputs.push(pool);
            } else {
                for &color in colors {
                    let mut pool = ManaPool::empty();
                    pool.add_color(color, 1);
                    outputs.push(pool);
                }
            }
        }
        for output in &mut outputs {
            if !def.is_land() { output.colorless += nonland_bonus; }
            if def.subtypes.iter().any(|s| s.0 == "Swamp") { output.black += swamp_bonus; }
        }
        outputs.retain(|p|p.total()>0);
        let mut distinct = Vec::new();
        for output in outputs { if !distinct.contains(&output) { distinct.push(output); } }
        if !distinct.is_empty() { sources.push(Source { id, outputs:distinct, sacrifice:is_treasure_source(state,id) }); }
    }
    // Preserve flexible sources when possible, deterministically.
    sources.sort_by_key(|s|(s.sacrifice,s.outputs.len(),s.id));
    sources
}

/// Find a complete payment, without mutating the game. For colored shortfalls
/// search the most constrained color first, backtracking if flexible sources
/// conflict. Once colors are covered, spend the existing pool and choose the
/// largest useful generic outputs (colorless first). Bound pathological searches;
/// manual mana activation remains available if the planner cannot find a plan.
fn payment_plan(
    state: &GameState, player: PlayerIndex, cost: &crate::mana::ManaCost, excluded: Option<ObjectId>,
) -> Option<PaymentPlan> {
    use crate::mana::ManaPool;
    let initial = state.players[player].mana_pool.clone();
    if initial.can_pay(cost) { return Some(PaymentPlan {pool:initial,tapped:vec![]}); }
    let sources = source_options(state, player, excluded);
    let mut used = vec![false; sources.len()];
    let mut chosen = Vec::new();
    let mut budget = 4096usize;

    fn search(
        sources:&[Source], used:&mut [bool], chosen:&mut Vec<ObjectId>,
        pool:&ManaPool, cost:&crate::mana::ManaCost, budget:&mut usize,
    ) -> Option<PaymentPlan> {
        if pool.can_pay(cost) { return Some(PaymentPlan {pool:pool.clone(),tapped:chosen.clone()}); }
        if *budget==0 { return None; }
        *budget-=1;
        let total_needed = cost.generic.saturating_add(Color::ALL.iter().map(|&c|cost.color_amount(c)).sum());
        let max_total = sources.iter().enumerate().filter(|(i,_)|!used[*i])
            .map(|(_,s)|s.outputs.iter().map(|p|p.total()).max().unwrap_or(0))
            .fold(pool.total(),u32::saturating_add);
        if max_total < total_needed { return None; }

        let mut constrained:Option<(Color,u32)> = None;
        for color in Color::ALL {
            let deficit=cost.color_amount(color).saturating_sub(pool.get(color));
            if deficit==0 {continue;}
            let capacity=sources.iter().enumerate().filter(|(i,_)|!used[*i])
                .map(|(_,s)|s.outputs.iter().map(|p|p.get(color)).max().unwrap_or(0))
                .fold(0u32,u32::saturating_add);
            if capacity<deficit {return None;}
            let slack=capacity-deficit;
            if constrained.map_or(true,|(_,best)|slack<best) {constrained=Some((color,slack));}
        }
        if let Some((color,_))=constrained {
            for (i,source) in sources.iter().enumerate() {
                if used[i] {continue;}
                for output in source.outputs.iter().filter(|p|p.get(color)>0) {
                    used[i]=true;
                    chosen.push(source.id);
                    let next=pool.clone()+output.clone();
                    let result=search(sources,used,chosen,&next,cost,budget);
                    chosen.pop();
                    used[i]=false;
                    if result.is_some() {return result;}
                    if *budget==0 {return None;}
                }
            }
            None
        } else {
            // Colors already satisfied; only total mana matters now.
            let mut remaining:Vec<_>=sources.iter().enumerate().filter(|(i,_)|!used[*i])
                .filter_map(|(_,s)|s.outputs.iter().max_by_key(|p|(p.total(),p.colorless)).map(|p|(s.id,p,s.sacrifice)))
                .collect();
            remaining.sort_by_key(|(id,p,sacrifice)|(*sacrifice,p.colorless!=p.total(),std::cmp::Reverse(p.total()),std::cmp::Reverse(p.colorless),*id));
            let mut next=pool.clone();
            let mut tapped=chosen.clone();
            for (id,output,_) in remaining {
                if next.can_pay(cost) {break;}
                next+=output.clone();
                tapped.push(id);
            }
            if next.can_pay(cost) {Some(PaymentPlan {pool:next,tapped})} else {None}
        }
    }
    search(&sources,&mut used,&mut chosen,&initial,cost,&mut budget)
}

/// The exact same planner is used for action enumeration and payment.
pub fn can_auto_pay(state:&GameState,player:PlayerIndex,cost:&crate::mana::ManaCost,excluded:Option<ObjectId>)->bool {
    payment_plan(state,player,cost,excluded).is_some()
}

fn apply_plan(state:&mut GameState,player:PlayerIndex,plan:PaymentPlan) {
    state.players[player].mana_pool=plan.pool;
    for id in plan.tapped {
        consume_mana_source(state, id);
    }
    state.invalidate_characteristics_cache();
}

/// Compatibility helper for callers that generate mana before paying.
pub fn auto_tap_lands(state:&mut GameState,player:PlayerIndex,cost:&crate::mana::ManaCost) {
    if let Some(plan)=payment_plan(state,player,cost,None) {apply_plan(state,player,plan);}
}

/// Pay atomically: if no complete plan exists, leave all mana and sources unchanged.
pub(super) fn pay_with_auto_tap(
    state:&mut GameState,player:PlayerIndex,cost:&crate::mana::ManaCost,excluded:Option<ObjectId>,
)->bool {
    let Some(mut plan)=payment_plan(state,player,cost,excluded) else {return false;};
    if !plan.pool.pay(cost) {return false;}
    apply_plan(state,player,plan);
    true
}

/// Adjust a spell cost consistently for enumeration and execution.
pub fn spell_payment_cost(state:&GameState,player:PlayerIndex,object_id:ObjectId,commander:bool)->Option<crate::mana::ManaCost> {
    let inst=state.objects.get(&object_id)?;
    let def=state.card_db().get(inst.card_def_id)?;
    let mut cost=def.mana_cost.clone()?;
    if commander {
        let p=&state.players[player];
        let tax=if p.partner_commander_object_id==Some(object_id) {p.partner_commander_tax} else {p.commander_tax};
        cost.generic=cost.generic.saturating_add(tax.saturating_mul(2));
    }
    let reduction=total_cost_reduction(state,player,def.is_creature())+spell_cost_reduction(state,player,inst.card_def_id);
    cost=apply_cost_reduction(&cost,reduction);
    cost.generic=cost.generic.saturating_add(total_cost_increase(state,player,def.is_creature()));
    Some(cost)
}

/// Effective cost of an enumerated action, for the browser's auto-pay label.
pub fn action_payment_cost(state:&GameState,action:&crate::action::Action)->Option<crate::mana::ManaCost> {
    use crate::action::Action;
    let player=state.priority_player;
    let definition=|id:&ObjectId|state.objects.get(id).and_then(|i|state.card_db().get(i.card_def_id));
    match action {
        Action::CastSpell {object_id,..}=>spell_payment_cost(state,player,*object_id,false),
        Action::CastCommander {object_id,..}=>spell_payment_cost(state,player,*object_id,true),
        Action::CastFromGraveyard {object_id,..}=>{
            let def=definition(object_id)?;
            let cost=def.flashback_cost.as_ref().or(def.mana_cost.as_ref())?;
            Some(apply_cost_reduction(cost,total_cost_reduction(state,player,def.is_creature())))
        }
        Action::ActivateAbility {object_id,ability_index,..}=>Some(definition(object_id)?.activated_abilities.get(*ability_index)?.cost.clone()),
        Action::Equip {equipment_id,..}=>definition(equipment_id)?.equip_cost.clone(),
        _=>None,
    }
}
