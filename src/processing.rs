//! Per-machine processing logic for IC2 processing machines.

use crate::fluid;
use crate::machine::*;
use crate::machine_blocks::*;
use crate::machine_recipes::{self, Ing, Out, Recipe as MachineRecipe, RECIPES};
use mod_api::*;

fn input_ok(host: &dyn ServerHost, stack: Option<&ItemStack>, ing: &Ing) -> bool {
    let Some(stack) = stack else { return false };
    if stack.count() < ing.count as u32 {
        return false;
    }
    if ing.tag {
        let Some(tk) = tag_key(host, ing.id) else { return false };
        host.tags().is_in_tag(stack.item(), tk).unwrap_or(false)
    } else {
        key_for(host, ing.id).is_some_and(|k| k == stack.item())
    }
}

fn recipe_matches<'a>(
    host: &dyn ServerHost,
    items: &[Option<ItemStack>],
    category: u8,
) -> Option<&'a MachineRecipe> {
    let slot = |i: usize| items.get(i).and_then(|s| s.as_ref());
    RECIPES.iter().find(|r| {
        r.category == category
            && r.inputs.iter().enumerate().all(|(i, ing)| input_ok(host, slot(i), ing))
    })
}

fn single_matches<'a>(
    host: &dyn ServerHost,
    item: Option<&ItemStack>,
    category: u8,
) -> Option<&'a MachineRecipe> {
    RECIPES
        .iter()
        .find(|r| r.category == category && r.inputs.len() == 1 && input_ok(host, item, &r.inputs[0]))
}

fn category_for(bare: &str, mode: u8) -> Option<u8> {
    if bare.contains("macerator") {
        Some(machine_recipes::CAT_MACERATOR)
    } else if bare.contains("compressor") {
        Some(machine_recipes::CAT_COMPRESSOR)
    } else if bare.contains("extractor") {
        Some(machine_recipes::CAT_EXTRACTOR)
    } else if bare.contains("centrifuge") {
        Some(machine_recipes::CAT_CENTRIFUGE)
    } else if bare.contains("block_cutter") {
        Some(machine_recipes::CAT_BLOCK_CUTTER)
    } else if bare.contains("metal_former") {
        Some(match mode {
            0 => machine_recipes::CAT_ROLLING,
            1 => machine_recipes::CAT_EXTRUDING,
            _ => machine_recipes::CAT_CUTTING,
        })
    } else if bare.contains("ore_washing") {
        Some(machine_recipes::CAT_ORE_WASHER)
    } else if bare.contains("blast_furnace") {
        Some(machine_recipes::CAT_BLAST_FURNACE)
    } else if bare.contains("canner") {
        Some(machine_recipes::CAT_CANNER)
    } else if bare.contains("furnace") {
        Some(machine_recipes::CAT_FURNACE)
    } else {
        None
    }
}

fn chosen_outputs(r: &MachineRecipe, seed: u32) -> Vec<&'static Out> {
    if !r.weighted || r.outputs.len() <= 1 {
        return r.outputs.iter().collect();
    }
    let total: u32 = r.outputs.iter().map(|o| o.weight.max(1) as u32).sum();
    let mut roll = seed % total.max(1);
    for out in r.outputs {
        let w = out.weight.max(1) as u32;
        if roll < w {
            return vec![out];
        }
        roll -= w;
    }
    vec![&r.outputs[0]]
}

fn add_outputs(host: &dyn ServerHost, items: &mut Vec<Option<ItemStack>>, outs: &[&Out]) -> bool {
    if items.len() < 5 {
        return false;
    }
    for out in outs {
        let Some(key) = key_for(host, out.id) else { return false };
        if insert_item(host, items, 2, key, out.count as u32) < out.count as u32 {
            return false;
        }
    }
    true
}

fn consume_inputs(items: &mut [Option<ItemStack>], inputs: &[Ing]) {
    for (i, ing) in inputs.iter().enumerate() {
        take_from_slot(items, i, ing.count as u32);
    }
}

fn commit(
    host: &mut dyn ServerHost,
    event: &mut BlockEntityTickEvent<'_>,
    pos: [i32; 3],
    bare: &str,
    spec: &BlockSpec,
    was_active: bool,
    progress: u32,
    energy: u32,
    mode: u8,
    active: bool,
    changed: &mut bool,
) {
    *changed |= write_energy(&mut event.entity.nbt, energy);
    let gui_nbt = event.entity.nbt.clone();
    *changed |= write_gui(
        &mut event.entity.data,
        &gui_nbt,
        bare,
        spec,
        progress,
        energy,
        mode,
        active,
    );
    sync_active_property(host, pos, was_active, active);
}

pub fn tick(
    host: &mut dyn ServerHost,
    event: &mut BlockEntityTickEvent<'_>,
    level: LevelRef,
    pos: [i32; 3],
    bare: &str,
    spec: &BlockSpec,
) -> bool {
    match bare {
        "electric_furnace" | "induction_furnace" | "iron_furnace" => {
            tick_furnace(host, event, level, pos, bare, spec)
        }
        "recycler" => tick_recycler(host, event, level, pos, bare, spec),
        "matter_fabricator" | "mass_fabricator" | "classic_mass_fabricator" => {
            tick_matter(host, event, pos, bare, spec)
        }
        "replicator" | "uu_assembly_bench" => tick_replicator(host, event, level, pos, bare, spec),
        "uu_scanner" => tick_scanner(host, event, level, pos, bare, spec),
        "pattern_storage" => tick_pattern_storage(host, event, pos, bare, spec),
        "electrolyzer" | "classic_electrolyzer" => tick_electrolyzer(host, event, pos, bare, spec),
        "fermenter" => tick_fermenter(host, event, pos, bare, spec),
        "fluid_bottler" => tick_fluid_bottler(host, event, pos, bare, spec),
        "fluid_distributor" | "weighted_fluid_distributor" | "fluid_regulator" => {
            tick_fluid_mover(host, event, level, pos, bare, spec)
        }
        "condenser" => tick_condenser(host, event, level, pos, bare, spec),
        "cropmatron" | "classic_cropmatron" => tick_cropmatron(host, event, level, pos, bare, spec),
        "crop_harvester" => tick_harvester(host, event, level, pos, bare, spec),
        "miner" | "advanced_miner" => tick_miner(host, event, level, pos, bare, spec),
        "pump" => tick_pump(host, event, level, pos, bare, spec),
        "sorting_machine" => tick_sorting(host, event, level, pos, bare, spec),
        "centrifuge" => tick_generic(host, event, level, pos, bare, spec, true, false, false),
        "ore_washing_plant" => tick_generic(host, event, level, pos, bare, spec, false, true, false),
        "blast_furnace" => tick_generic(host, event, level, pos, bare, spec, false, false, true),
        _ => tick_generic(host, event, level, pos, bare, spec, false, false, false),
    }
}

fn tick_generic(
    host: &mut dyn ServerHost,
    event: &mut BlockEntityTickEvent<'_>,
    level: LevelRef,
    pos: [i32; 3],
    bare: &str,
    spec: &BlockSpec,
    need_heat: bool,
    need_water: bool,
    need_air: bool,
) -> bool {
    let mut changed = false;
    let mut energy = read_energy(&event.entity.nbt);
    let mode = read_int(&event.entity.nbt, "mode").clamp(0, 2) as u8;
    let mut progress = event.entity.data.first().copied().unwrap_or(0).clamp(0, 1000) as u32;
    let was_active = event.entity.data.get(7).copied().unwrap_or(0) != 0;
    let mut active = false;

    if event.entity.items.len() == 5 {
        let mut ext = event.entity.items.clone();
        ext.resize(9, None);
        event.entity.items = ext;
        changed = true;
    }
    let overclockers = if event.entity.items.len() >= 9 {
        (5..9)
            .filter(|&i| slot_item_id(host, &event.entity.items, i).as_deref() == Some("ic2:overclocker_upgrade"))
            .count() as u32
    } else {
        0
    };
    if event.entity.items.len() >= 5 {
        let mut items = event.entity.items.clone();
        let water_avail = if need_water {
            let (held, amt) = fluid::read_tank(&event.entity.nbt, 0);
            if held.as_deref() == Some("minecraft:water") { amt } else { 0 }
        } else {
            0
        };
        let heat_avail = if need_heat { available_heat(host, level, pos) } else { 0 };
        let category = category_for(bare, mode);
        if let Some(cat) = category {
            if let Some(recipe) = recipe_matches(host, &items, cat) {
                let heat_ok = !need_heat || heat_avail >= recipe.req as u32;
                let water_ok = !need_water || water_avail >= recipe.req as u32;
                let air_ok = if need_air {
                    slot_item_id(host, &items, 1).as_deref() == Some("ic2:compressed_air_cell")
                        && items[1].as_ref().is_some_and(|s| s.count() >= recipe.req as u32)
                } else {
                    true
                };
                if heat_ok && water_ok && air_ok {
                    let outs = chosen_outputs(recipe, seed(level, host, pos, progress));
                    let mut trial = items.clone();
                    let mut fits = add_outputs(host, &mut trial, &outs);
                    if fits && need_air {
                        fits = insert_item_id(host, &mut trial, 2, "ic2:empty_cell", recipe.req as u32)
                            == recipe.req as u32;
                    }
                    if fits {
                        let cost = recipe.eu as u32 * (1u32 << overclockers.min(4));
                        if energy >= cost {
                            energy -= cost;
                            active = true;
                            let mut step = (1000u32 / recipe.time.max(1) as u32).max(1);
                            if bare.contains("induction_furnace") {
                                step = step.saturating_mul(2);
                            }
                            step = step.saturating_mul(1u32 << overclockers.min(4));
                            progress = progress.saturating_add(step);
                            if progress >= 1000 {
                                let mut ok = true;
                                if need_water {
                                    ok = fluid::take_fluid(
                                        &mut event.entity.nbt,
                                        0,
                                        1,
                                        "minecraft:water",
                                        recipe.req as u32,
                                    ) == recipe.req as u32;
                                }
                                if ok {
                                    if need_air {
                                        take_from_slot(&mut trial, 1, recipe.req as u32);
                                    }
                                    consume_inputs(&mut trial, recipe.inputs);
                                    items = trial;
                                    event.entity.items = items;
                                    changed = true;
                                    progress = 0;
                                } else {
                                    active = false;
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    if !active && progress > 0 {
        progress = 0;
        changed = true;
    }
    let mut mode_out = mode;
    if need_heat {
        mode_out = ((available_heat(host, level, pos) / 20).min(255)) as u8;
    }
    commit(host, event, pos, bare, spec, was_active, progress, energy, mode_out, active, &mut changed);
    changed
}

fn tick_furnace(
    host: &mut dyn ServerHost,
    event: &mut BlockEntityTickEvent<'_>,
    level: LevelRef,
    pos: [i32; 3],
    bare: &str,
    spec: &BlockSpec,
) -> bool {
    let mut changed = false;
    let mut energy = read_energy(&event.entity.nbt);
    let mut progress = event.entity.data.first().copied().unwrap_or(0).clamp(0, 1000) as u32;
    let was_active = event.entity.data.get(7).copied().unwrap_or(0) != 0;
    let mut active = false;
    let is_iron = bare.contains("iron_furnace");
    let is_induction = bare.contains("induction_furnace");

    let mut burn = read_int(&event.entity.nbt, "burn").max(0) as u32;
    let mut burn_max = read_int(&event.entity.nbt, "burn_max").max(1) as u32;

    if event.entity.items.len() >= 5 {
        let mut items = event.entity.items.clone();
        let cat = machine_recipes::CAT_FURNACE;
        let mut input_slot = 0usize;
        let mut recipe = if items.get(0).and_then(|s| s.as_ref()).is_some() {
            single_matches(host, items[0].as_ref(), cat)
        } else {
            None
        };
        if recipe.is_none() && is_induction {
            if let Some(r) = single_matches(host, items[1].as_ref(), cat) {
                recipe = Some(r);
                input_slot = 1;
            }
        }
        if recipe.is_none() {
            // induction furnace: try slot1 even if slot0 holds a non-matching item
            if let Some(r) = single_matches(host, items[1].as_ref(), cat) {
                if single_matches(host, items[0].as_ref(), cat).is_none() {
                    recipe = Some(r);
                    input_slot = 1;
                }
            }
        }
        if let Some(r) = recipe {
            if is_iron && burn == 0 && items.len() > 1 {
                if let Some(Some(stack)) = items.get_mut(1) {
                    let item = stack.item();
                    if let Some(bt) = host.item_burn_time(item) {
                        if bt > 0 {
                            burn = ((bt as u32) / 8).max(20);
                            burn_max = burn;
                            take_from_slot(&mut items, 1, 1);
                            changed = true;
                        }
                    }
                }
            }
            let power_ok = if is_iron { burn > 0 } else { energy >= r.eu as u32 };
            if power_ok {
                if let Some(mut trial) = Some(items.clone()) {
                    let outs = chosen_outputs(r, 0);
                    let fits = add_outputs(host, &mut trial, &outs);
                    if fits {
                        if is_iron {
                            burn = burn.saturating_sub(1);
                            changed = true;
                        } else {
                            energy -= r.eu as u32;
                        }
                        active = true;
                        let mut step = (1000u32 / r.time.max(1) as u32).max(1);
                        if is_induction {
                            step = step.saturating_mul(2);
                        }
                        progress = progress.saturating_add(step);
                        if progress >= 1000 {
                            take_from_slot(&mut trial, input_slot, 1);
                            items = trial;
                            event.entity.items = items;
                            progress = 0;
                            changed = true;
                        }
                    }
                }
            }
        }
    }
    if !active && progress > 0 {
        progress = 0;
        changed = true;
    }
    if is_iron {
        changed |= write_int(&mut event.entity.nbt, "burn", burn as i32);
        changed |= write_int(&mut event.entity.nbt, "burn_max", burn_max as i32);
    }
    let fuel_progress = if is_iron && burn_max > 0 {
        (burn.saturating_mul(1000) / burn_max).min(1000)
    } else {
        progress
    };
    commit(host, event, pos, bare, spec, was_active, fuel_progress, energy, 0, active, &mut changed);
    changed
}

fn tick_recycler(
    host: &mut dyn ServerHost,
    event: &mut BlockEntityTickEvent<'_>,
    level: LevelRef,
    pos: [i32; 3],
    bare: &str,
    spec: &BlockSpec,
) -> bool {
    let mut changed = false;
    let mut energy = read_energy(&event.entity.nbt);
    let mut progress = event.entity.data.first().copied().unwrap_or(0).clamp(0, 1000) as u32;
    let was_active = event.entity.data.get(7).copied().unwrap_or(0) != 0;
    let mut active = false;
    if event.entity.items.len() >= 5 {
        let mut items = event.entity.items.clone();
        if items[0].is_some() && energy >= 4 {
            energy -= 4;
            progress = progress.saturating_add(10);
            active = true;
            if progress >= 1000 {
                let roll = seed(level, host, pos, 0) % 100;
                let mut ok = true;
                if roll < 45 {
                    let trial_items = &mut items.clone();
                    ok = insert_item_id(host, trial_items, 2, "ic2:scrap", 1) == 1;
                    if ok {
                        items = trial_items.clone();
                    }
                }
                if ok {
                    take_from_slot(&mut items, 0, 1);
                    event.entity.items = items;
                    changed = true;
                }
                progress = 0;
            } else {
                // keep energy decrement, progress is written at commit
                changed = true;
            }
        }
    }
    if !active && progress > 0 {
        progress = 0;
        changed = true;
    }
    commit(host, event, pos, bare, spec, was_active, progress, energy, 0, active, &mut changed);
    changed
}

fn tick_matter(
    host: &mut dyn ServerHost,
    event: &mut BlockEntityTickEvent<'_>,
    pos: [i32; 3],
    bare: &str,
    spec: &BlockSpec,
) -> bool {
    let mut changed = false;
    let mut energy = read_energy(&event.entity.nbt);
    let mut matter = read_int(&event.entity.nbt, "matter").max(0) as u32;
    let was_active = event.entity.data.get(7).copied().unwrap_or(0) != 0;
    let mut active = false;
    if event.entity.items.len() >= 5 {
        let mut items = event.entity.items.clone();
        // Feed scrap into matter progress.
        if let Some(id) = slot_item_id(host, &items, 0) {
            let add = match id.as_str() {
                "ic2:scrap_box" => 45_000,
                "ic2:scrap" => 5_000,
                _ => 0,
            };
            if add > 0 {
                take_from_slot(&mut items, 0, 1);
                matter = matter.saturating_add(add);
                event.entity.items = items.clone();
                changed = true;
                active = true;
            }
        }
        // Draw EU to grow matter (1 EU -> 4 progress, 64 EU/t).
        if energy >= 64 && matter < 45_000 * 8 {
            energy -= 64;
            matter = matter.saturating_add(256);
            changed = true;
            active = true;
        }
        while matter >= 45_000 {
            let trial = &mut items.clone();
            if insert_item_id(host, trial, 2, "ic2:uu_matter", 1) == 1 {
                items = trial.clone();
                matter -= 45_000;
                event.entity.items = items.clone();
                changed = true;
            } else {
                break;
            }
        }
    }
    changed |= write_int(&mut event.entity.nbt, "matter", matter.min(i32::MAX as u32) as i32);
    let progress = ((matter % 45_000) * 1000 / 45_000) as u32;
    commit(host, event, pos, bare, spec, was_active, progress, energy, 0, active, &mut changed);
    changed
}

fn tick_scanner(
    host: &mut dyn ServerHost,
    event: &mut BlockEntityTickEvent<'_>,
    level: LevelRef,
    pos: [i32; 3],
    bare: &str,
    spec: &BlockSpec,
) -> bool {
    let mut changed = false;
    let mut energy = read_energy(&event.entity.nbt);
    let mut progress = event.entity.data.first().copied().unwrap_or(0).clamp(0, 1000) as u32;
    let was_active = event.entity.data.get(7).copied().unwrap_or(0) != 0;
    let mut active = false;
    if event.entity.items.len() >= 5 {
        let items = &event.entity.items;
        if let Some(id) = slot_item_id(host, items, 0) {
            if energy >= 32 && progress < 1000 {
                energy -= 32;
                progress += 10;
                active = true;
                changed = true;
                if progress >= 1000 {
                    changed |= write_string(&mut event.entity.nbt, "pattern", &id);
                    progress = 0;
                    active = false;
                }
            }
        } else if progress > 0 {
            progress = 0;
            changed = true;
        }
    }
    let _ = (level, pos);
    commit(host, event, pos, bare, spec, was_active, progress, energy, 0, active, &mut changed);
    changed
}

fn tick_pattern_storage(
    host: &mut dyn ServerHost,
    event: &mut BlockEntityTickEvent<'_>,
    pos: [i32; 3],
    bare: &str,
    spec: &BlockSpec,
) -> bool {
    let mut changed = false;
    let energy = read_energy(&event.entity.nbt);
    let was_active = event.entity.data.get(7).copied().unwrap_or(0) != 0;
    let mut active = false;
    if event.entity.items.len() >= 5 {
        if let Some(id) = slot_item_id(host, &event.entity.items, 0) {
            if read_string(&event.entity.nbt, "pattern").as_deref() != Some(id.as_str()) {
                changed |= write_string(&mut event.entity.nbt, "pattern", &id);
                active = true;
            }
        }
    }
    commit(host, event, pos, bare, spec, was_active, 0, energy, 0, active, &mut changed);
    changed
}

fn find_pattern_near(host: &dyn ServerHost, level: LevelRef, pos: [i32; 3]) -> Option<String> {
    for dir in Direction::ALL {
        let npos = offset(pos, dir);
        let Some(nbare) = bare_at(host, level, npos) else { continue };
        if nbare == "pattern_storage" || nbare == "uu_scanner" {
            if let Some(n) = neighbor_nbt(host, level, npos) {
                if let Some(p) = read_string(&n, "pattern") {
                    return Some(p);
                }
            }
        }
    }
    None
}

fn tick_replicator(
    host: &mut dyn ServerHost,
    event: &mut BlockEntityTickEvent<'_>,
    level: LevelRef,
    pos: [i32; 3],
    bare: &str,
    spec: &BlockSpec,
) -> bool {
    let mut changed = false;
    let mut energy = read_energy(&event.entity.nbt);
    let mut progress = event.entity.data.first().copied().unwrap_or(0).clamp(0, 1000) as u32;
    let was_active = event.entity.data.get(7).copied().unwrap_or(0) != 0;
    let mut active = false;
    if event.entity.items.len() >= 5 {
        let mut items = event.entity.items.clone();
        let template = slot_item_id(host, &items, 1)
            .or_else(|| read_string(&event.entity.nbt, "pattern"))
            .or_else(|| find_pattern_near(host, level, pos));
        let has_uu = slot_item_id(host, &items, 0).as_deref() == Some("ic2:uu_matter");
        if let (Some(tid), true) = (template, has_uu) {
            if energy >= 100 {
                energy -= 100;
                progress += 25;
                active = true;
                changed = true;
                if progress >= 1000 {
                    let mut trial = items.clone();
                    if insert_item_id(host, &mut trial, 2, &tid, 1) == 1 {
                        take_from_slot(&mut trial, 0, 1);
                        items = trial;
                        event.entity.items = items;
                        changed = true;
                    }
                    progress = 0;
                }
            }
        } else if progress > 0 {
            progress = 0;
            changed = true;
        }
    }
    commit(host, event, pos, bare, spec, was_active, progress, energy, 0, active, &mut changed);
    changed
}

fn tick_electrolyzer(
    host: &mut dyn ServerHost,
    event: &mut BlockEntityTickEvent<'_>,
    pos: [i32; 3],
    bare: &str,
    spec: &BlockSpec,
) -> bool {
    let mut changed = false;
    let mut energy = read_energy(&event.entity.nbt);
    let mut progress = event.entity.data.first().copied().unwrap_or(0).clamp(0, 1000) as u32;
    let was_active = event.entity.data.get(7).copied().unwrap_or(0) != 0;
    let mut active = false;
    if event.entity.items.len() >= 5 {
        let mut items = event.entity.items.clone();
        let src = slot_item_id(host, &items, 0);
        let (is_container, extra) = match src.as_deref() {
            Some("ic2:water_cell") => (true, None),
            Some("minecraft:water_bucket") => (true, Some("minecraft:bucket")),
            _ => (false, None),
        };
        if is_container && energy >= 8 {
            let mut trial = items.clone();
            let mut fits = insert_item_id(host, &mut trial, 2, "ic2:electrolyzed_water_cell", 1) == 1;
            if fits {
                if let Some(extra_id) = extra {
                    fits = insert_item_id(host, &mut trial, 2, extra_id, 1) == 1;
                }
            }
            if fits {
                energy -= 8;
                progress = progress.saturating_add(5);
                active = true;
                changed = true;
                if progress >= 1000 {
                    take_from_slot(&mut trial, 0, 1);
                    items = trial;
                    event.entity.items = items;
                    progress = 0;
                }
            }
        } else if !is_container && progress > 0 {
            progress = 0;
            changed = true;
        }
    }
    commit(host, event, pos, bare, spec, was_active, progress, energy, 0, active, &mut changed);
    changed
}

fn tick_fermenter(
    host: &mut dyn ServerHost,
    event: &mut BlockEntityTickEvent<'_>,
    pos: [i32; 3],
    bare: &str,
    spec: &BlockSpec,
) -> bool {
    let mut changed = false;
    let mut energy = read_energy(&event.entity.nbt);
    let mut progress = event.entity.data.first().copied().unwrap_or(0).clamp(0, 1000) as u32;
    let was_active = event.entity.data.get(7).copied().unwrap_or(0) != 0;
    let mut active = false;
    if event.entity.items.len() >= 5 {
        let mut items = event.entity.items.clone();
        let bio_ok = matches!(
            slot_item_id(host, &items, 0).as_deref(),
            Some("ic2:bio_chaff") | Some("ic2:weed") | Some("minecraft:sugar_cane")
        );
        let water_kind = slot_item_id(host, &items, 1);
        let water_cell = water_kind.as_deref() == Some("ic2:water_cell");
        let water_bucket = water_kind.as_deref() == Some("minecraft:water_bucket");
        if bio_ok && (water_cell || water_bucket) && energy >= 4 {
            let mut trial = items.clone();
            let mut fits = insert_item_id(host, &mut trial, 2, "ic2:biomass_bucket", 1) == 1;
            if fits && water_cell {
                fits = insert_item_id(host, &mut trial, 2, "ic2:empty_cell", 1) == 1;
            }
            if fits {
                energy -= 4;
                progress = progress.saturating_add(4);
                active = true;
                changed = true;
                if progress >= 1000 {
                    take_from_slot(&mut trial, 0, 1);
                    take_from_slot(&mut trial, 1, 1);
                    items = trial;
                    event.entity.items = items;
                    progress = 0;
                }
            }
        } else if !bio_ok && progress > 0 {
            progress = 0;
            changed = true;
        }
    }
    commit(host, event, pos, bare, spec, was_active, progress, energy, 0, active, &mut changed);
    changed
}

fn tick_fluid_bottler(
    host: &mut dyn ServerHost,
    event: &mut BlockEntityTickEvent<'_>,
    pos: [i32; 3],
    bare: &str,
    spec: &BlockSpec,
) -> bool {
    let mut changed = false;
    let mut energy = read_energy(&event.entity.nbt);
    let mut progress = event.entity.data.first().copied().unwrap_or(0).clamp(0, 1000) as u32;
    let was_active = event.entity.data.get(7).copied().unwrap_or(0) != 0;
    let mut active = false;
    let cap = tank_capacity(bare);
    if event.entity.items.len() >= 5 {
        let mut items = event.entity.items.clone();
        let src = slot_item_id(host, &items, 0);
        let action_ok = if let Some(id) = src.as_deref() {
            if let Some((fluid_id, empty_id, _)) = fluid::fluid_from_container(id) {
                let (held, amt) = fluid::read_tank(&event.entity.nbt, 0);
                (held.is_none() || held.as_deref() == Some(fluid_id)) && amt <= cap.saturating_sub(1000)
                    && key_for(host, empty_id).is_some()
            } else if id == "minecraft:bucket" || id == "ic2:empty_cell" {
                let (held, amt) = fluid::read_tank(&event.entity.nbt, 0);
                held.is_some_and(|f| amt >= 1000 && fluid::container_for_fluid(&f, id).is_some())
            } else {
                false
            }
        } else {
            false
        };
        if action_ok && energy >= 8 {
            energy -= 8;
            progress = progress.saturating_add(25);
            active = true;
            changed = true;
            if progress >= 1000 {
                let id = src.unwrap_or_default();
                if let Some((fluid_id, empty_id, amount)) = fluid::fluid_from_container(&id) {
                    let mut trial = items.clone();
                    if insert_item_id(host, &mut trial, 2, empty_id, 1) == 1 {
                        take_from_slot(&mut trial, 0, 1);
                        if fluid::add_fluid(&mut event.entity.nbt, 0, 1, fluid_id, amount, cap) == amount {
                            items = trial;
                            event.entity.items = items;
                            changed = true;
                        }
                    }
                } else if let Some((held, amt)) = {
                    let (h, a) = fluid::read_tank(&event.entity.nbt, 0);
                    h.map(|h| (h, a))
                } {
                    if amt >= 1000 {
                        if let Some(filled) = fluid::container_for_fluid(&held, &id) {
                            let mut trial = items.clone();
                            if insert_item_id(host, &mut trial, 2, filled, 1) == 1 {
                                take_from_slot(&mut trial, 0, 1);
                                if fluid::take_fluid(&mut event.entity.nbt, 0, 1, &held, 1000) == 1000 {
                                    items = trial;
                                    event.entity.items = items;
                                    changed = true;
                                }
                            }
                        }
                    }
                }
                progress = 0;
                active = false;
            }
        } else if !action_ok && progress > 0 {
            progress = 0;
            changed = true;
        }
    }
    commit(host, event, pos, bare, spec, was_active, progress, energy, 0, active, &mut changed);
    changed
}

fn fluid_pull_neighbor(
    host: &mut dyn ServerHost,
    level: LevelRef,
    pos: [i32; 3],
    dir: Direction,
    own_fluid: &mut Option<String>,
    cap: u32,
) -> (u32, bool) {
    let npos = offset(pos, dir);
    let Some(ncap) = level.capability(host, &FLUIDS, npos, Some(dir.opposite())) else {
        return (0, false);
    };
    let size = ncap.size(host);
    for i in 0..size {
        let Some(res) = ncap.resource(host, i) else { continue };
        let Some(fk) = res.to_stack(1).key() else { continue };
        let fid = fluid_id_of(host, fk);
        if let Some(own) = own_fluid.as_deref() {
            if fid.as_deref() != Some(own) {
                continue;
            }
        }
        let want = 500u32.min(cap);
        if want == 0 {
            return (0, false);
        }
        let moved = host
            .transaction(|h, tx| Ok::<u32, ()>(ncap.extract(h, tx, i, &res, want)))
            .unwrap_or(0);
        if moved > 0 {
            if own_fluid.is_none() {
                *own_fluid = fid;
                return (moved, true);
            }
            return (moved, false);
        }
    }
    (0, false)
}

fn fluid_push_neighbor(
    host: &mut dyn ServerHost,
    level: LevelRef,
    pos: [i32; 3],
    dir: Direction,
    fluid_id: &str,
    want: u32,
) -> u32 {
    let Some(fk) = host.fluid_key(fluid_id) else { return 0 };
    let stack = FluidStack::new(fk, 1);
    let res = FluidResource::of(&stack);
    let npos = offset(pos, dir);
    let Some(ncap) = level.capability(host, &FLUIDS, npos, Some(dir.opposite())) else {
        return 0;
    };
    if ncap.size(host) == 0 {
        return 0;
    }
    host.transaction(|h, tx| Ok::<u32, ()>(ncap.insert_any(h, tx, &res, want)))
        .unwrap_or(0)
        .min(want)
}

fn tick_fluid_mover(
    host: &mut dyn ServerHost,
    event: &mut BlockEntityTickEvent<'_>,
    level: LevelRef,
    pos: [i32; 3],
    bare: &str,
    spec: &BlockSpec,
) -> bool {
    let mut changed = false;
    let energy = read_energy(&event.entity.nbt);
    let was_active = event.entity.data.get(7).copied().unwrap_or(0) != 0;
    let mut active = false;
    let cap = tank_capacity(bare);
    let rate = if bare == "fluid_regulator" {
        100
    } else if bare.contains("weighted") {
        250
    } else {
        500
    };
    let facing = facing_normal_at(host, level, pos).unwrap_or([1, 0, 0]);
    let mut dirs: Vec<Direction> = Direction::ALL.to_vec();
    let start = (read_int(&event.entity.nbt, "cursor").max(0) as usize) % 6;
    dirs.rotate_left(start);
    let targets: Vec<Direction> = if bare == "fluid_regulator" {
        dirs.iter().copied().filter(|d| d.normal() == facing).collect()
    } else {
        dirs.clone()
    };
    let mut pushed_dirs: Vec<Direction> = Vec::new();
    // Push first so distributors do not immediately pull their own output back.
    let (held, amt) = fluid::read_tank(&event.entity.nbt, 0);
    if let (Some(fid), true) = (held.clone(), amt > 0) {
        let share = if targets.len() > 1 {
            (rate / targets.len() as u32).max(50)
        } else {
            rate
        };
        for dir in targets {
            let (_, now) = fluid::read_tank(&event.entity.nbt, 0);
            if now == 0 {
                break;
            }
            let moved = fluid_push_neighbor(host, level, pos, dir, &fid, share.min(now));
            if moved > 0 {
                pushed_dirs.push(dir);
                let left = now - moved;
                let id = if left == 0 { None } else { Some(fid.as_str()) };
                changed |= fluid::write_tank(&mut event.entity.nbt, 0, 1, id, left);
                active = true;
            }
        }
    }
    changed |= write_int(&mut event.entity.nbt, "cursor", ((start + 1) % 6) as i32);
    // Then pull from neighbours into own tank (not the faces just pushed this tick).
    let tick_now = level.game_time(host).unwrap_or(0);
    let (held, amt) = fluid::read_tank(&event.entity.nbt, 0);
    if (cap > 0) && (amt < cap) && (tick_now.rem_euclid(4) == 0 || amt == 0) {
        let mut own = held.clone();
        for dir in Direction::ALL {
            if pushed_dirs.contains(&dir) {
                continue;
            }
            if bare == "fluid_regulator" && dir.normal() == facing {
                continue;
            }
            let (_, now) = fluid::read_tank(&event.entity.nbt, 0);
            if now >= cap {
                break;
            }
            let (moved, new_fluid) =
                fluid_pull_neighbor(host, level, pos, dir, &mut own, (cap - now).min(rate));
            if moved > 0 {
                let fid = own.clone().unwrap_or_default();
                changed |= fluid::write_tank(&mut event.entity.nbt, 0, 1, Some(&fid), now + moved);
                if new_fluid {
                    own = Some(fid);
                }
                active = true;
            }
        }
    }
    let progress = if cap > 0 {
        (fluid::read_tank(&event.entity.nbt, 0).1 * 1000 / cap).min(1000)
    } else {
        0
    };
    commit(host, event, pos, bare, spec, was_active, progress, energy, 0, active, &mut changed);
    changed
}

fn tick_condenser(
    host: &mut dyn ServerHost,
    event: &mut BlockEntityTickEvent<'_>,
    level: LevelRef,
    pos: [i32; 3],
    bare: &str,
    spec: &BlockSpec,
) -> bool {
    let mut changed = false;
    let mut energy = read_energy(&event.entity.nbt);
    let mut progress = event.entity.data.first().copied().unwrap_or(0).clamp(0, 1000) as u32;
    let was_active = event.entity.data.get(7).copied().unwrap_or(0) != 0;
    let mut active = false;
    let _ = level;
    if event.entity.items.len() >= 5 {
        let mut items = event.entity.items.clone();
        if items[0].is_some() && energy >= 2 {
            energy -= 2;
            progress = progress.saturating_add(20);
            active = true;
            changed = true;
            if progress >= 1000 {
                let mut trial = items.clone();
                if insert_item_id(host, &mut trial, 2, "ic2:scrap", 1) == 1 {
                    take_from_slot(&mut trial, 0, 1);
                    items = trial;
                    event.entity.items = items;
                    changed = true;
                }
                progress = 0;
            }
        }
    }
    if !active && progress > 0 {
        progress = 0;
        changed = true;
    }
    commit(host, event, pos, bare, spec, was_active, progress, energy, 0, active, &mut changed);
    changed
}

fn auto_water(host: &dyn ServerHost, level: LevelRef, pos: [i32; 3], nbt: &mut Compound, cap: u32) -> bool {
    let (held, amt) = fluid::read_tank(nbt, 0);
    if amt >= 1000 {
        return false;
    }
    if held.is_some() && held.as_deref() != Some("minecraft:water") {
        return false;
    }
    for dir in Direction::ALL {
        let npos = offset(pos, dir);
        if let Some(s) = state_string_at(host, level, npos) {
            if s.starts_with("minecraft:water") {
                return fluid::add_fluid(nbt, 0, 1, "minecraft:water", 1000, cap) > 0;
            }
        }
    }
    false
}

fn crop_max_age(bare: &str) -> Option<u32> {
    CROP_MAX_AGE
        .iter()
        .find(|(n, _)| *n == bare)
        .map(|(_, a)| *a as u32)
}

fn parse_age(state: &str) -> Option<u32> {
    for part in state.split(['[', ',', ']']) {
        if let Some(v) = part.trim().strip_prefix("age=") {
            return v.parse().ok();
        }
    }
    None
}

fn tick_cropmatron(
    host: &mut dyn ServerHost,
    event: &mut BlockEntityTickEvent<'_>,
    level: LevelRef,
    pos: [i32; 3],
    bare: &str,
    spec: &BlockSpec,
) -> bool {
    let mut changed = false;
    let mut energy = read_energy(&event.entity.nbt);
    let was_active = event.entity.data.get(7).copied().unwrap_or(0) != 0;
    let mut active = false;
    let cap = tank_capacity(bare);
    changed |= auto_water(host, level, pos, &mut event.entity.nbt, cap);
    let time = level.game_time(host).unwrap_or(0);
    if time % 10 == 0 && energy >= 20 {
        let (held, water) = fluid::read_tank(&event.entity.nbt, 0);
        let has_water = held.as_deref() == Some("minecraft:water") && water >= 10;
        if has_water {
            'outer: for dx in -3..=3 {
                for dz in -3..=3 {
                    for dy in -1..=2 {
                        let npos = [pos[0] + dx, pos[1] + dy, pos[2] + dz];
                        let Some(nb) = bare_at(host, level, npos) else { continue };
                        let Some(max_age) = crop_max_age(&nb) else { continue };
                        let Some(state) = state_string_at(host, level, npos) else { continue };
                        let age = parse_age(&state).unwrap_or(0);
                        if age < max_age && level.bone_meal(host, npos) {
                            energy -= 20;
                            fluid::take_fluid(&mut event.entity.nbt, 0, 1, "minecraft:water", 10);
                            active = true;
                            changed = true;
                            break 'outer;
                        }
                    }
                }
            }
        }
    }
    let progress = if cap > 0 {
        fluid::read_tank(&event.entity.nbt, 0).1 * 1000 / cap
    } else {
        0
    };
    commit(host, event, pos, bare, spec, was_active, progress, energy, 0, active, &mut changed);
    changed
}

fn tick_harvester(
    host: &mut dyn ServerHost,
    event: &mut BlockEntityTickEvent<'_>,
    level: LevelRef,
    pos: [i32; 3],
    bare: &str,
    spec: &BlockSpec,
) -> bool {
    let mut changed = false;
    let mut energy = read_energy(&event.entity.nbt);
    let was_active = event.entity.data.get(7).copied().unwrap_or(0) != 0;
    let mut active = false;
    let time = level.game_time(host).unwrap_or(0);
    if time % 10 == 0 && energy >= 20 && event.entity.items.len() >= 5 {
        let room = event.entity.items[2..5].iter().any(|s| s.is_none());
        if room {
            'outer: for dx in -4..=4 {
                for dz in -4..=4 {
                    for dy in -1..=2 {
                        let npos = [pos[0] + dx, pos[1] + dy, pos[2] + dz];
                        let Some(nb) = bare_at(host, level, npos) else { continue };
                        let Some(max_age) = crop_max_age(&nb) else { continue };
                        let Some(state) = state_string_at(host, level, npos) else { continue };
                        if parse_age(&state) == Some(max_age) {
                            if let Ok(Some(drops)) =
                                level.destroy_block(host, npos, true, None, true)
                            {
                                let mut items = event.entity.items.clone();
                                for stack in drops {
                                    insert_item(host, &mut items, 2, stack.item(), stack.count());
                                }
                                event.entity.items = items;
                                energy -= 20;
                                active = true;
                                changed = true;
                                break 'outer;
                            }
                        }
                    }
                }
            }
        }
    }
    commit(host, event, pos, bare, spec, was_active, 0, energy, 0, active, &mut changed);
    changed
}

fn is_mineable_block(name: &str) -> bool {
    let id = name.split(['[', '{']).next().unwrap_or(name);
    if id == "minecraft:air"
        || id == "minecraft:cave_air"
        || id == "minecraft:void_air"
        || id == "minecraft:water"
        || id == "minecraft:lava"
        || id == "minecraft:bedrock"
        || id == "minecraft:barrier"
    {
        return false;
    }
    if let Some(bare) = id.strip_prefix("ic2:") {
        if spec_for(bare).is_some() || bare.ends_with("_crop") || bare == "crop_stick" {
            return false;
        }
    }
    true
}

fn tick_miner(
    host: &mut dyn ServerHost,
    event: &mut BlockEntityTickEvent<'_>,
    level: LevelRef,
    pos: [i32; 3],
    bare: &str,
    spec: &BlockSpec,
) -> bool {
    let mut changed = false;
    let mut energy = read_energy(&event.entity.nbt);
    let was_active = event.entity.data.get(7).copied().unwrap_or(0) != 0;
    let mut active = false;
    let advanced = bare == "advanced_miner";
    let cost = if advanced { 64 } else { 32 };
    let mut timer = read_int(&event.entity.nbt, "timer");
    if timer > 0 {
        timer -= 1;
        changed |= write_int(&mut event.entity.nbt, "timer", timer);
    }
    let has_room = event.entity.items.len() >= 5
        && event.entity.items[2..5].iter().any(|s| s.is_none());
    if timer <= 0 && energy >= cost && has_room {
        let range: &[i32] = if advanced { &[-1, 0, 1] } else { &[0] };
        let depth = if advanced { 12 } else { 16 };
        let mut target: Option<[i32; 3]> = None;
        'scan: for dy in 1..=depth {
            for dx in range {
                for dz in range {
                    let npos = [pos[0] + dx, pos[1] - dy, pos[2] + dz];
                    let Some(st) = state_string_at(host, level, npos) else { continue };
                    if !is_mineable_block(&st) {
                        continue;
                    }
                    target = Some(npos);
                    break 'scan;
                }
            }
        }
        if let Some(tpos) = target {
            if let Ok(Some(drops)) = level.destroy_block(host, tpos, true, None, true) {
                let mut items = event.entity.items.clone();
                for stack in drops {
                    insert_item(host, &mut items, 2, stack.item(), stack.count());
                }
                event.entity.items = items;
                energy -= cost;
                timer = if advanced { 20 } else { 40 };
                changed |= write_int(&mut event.entity.nbt, "timer", timer);
                active = true;
                changed = true;
            }
        }
    }
    commit(host, event, pos, bare, spec, was_active, 0, energy, 0, active, &mut changed);
    changed
}

fn tick_pump(
    host: &mut dyn ServerHost,
    event: &mut BlockEntityTickEvent<'_>,
    level: LevelRef,
    pos: [i32; 3],
    bare: &str,
    spec: &BlockSpec,
) -> bool {
    let mut changed = false;
    let mut energy = read_energy(&event.entity.nbt);
    let was_active = event.entity.data.get(7).copied().unwrap_or(0) != 0;
    let mut active = false;
    let cap = tank_capacity(bare);
    if energy >= 8 {
        'outer: for dir in Direction::ALL {
            let npos = offset(pos, dir);
            let Some(st) = state_string_at(host, level, npos) else { continue };
            let fluid_id = if st.starts_with("minecraft:water") {
                "minecraft:water"
            } else if st.starts_with("minecraft:lava") {
                "minecraft:lava"
            } else {
                continue;
            };
            // Only source blocks (no level, or level=0).
            if st.contains("level=") && !st.contains("level=0") {
                continue;
            }
            let (held, amt) = fluid::read_tank(&event.entity.nbt, 0);
            if amt + 1000 > cap || (held.is_some() && held.as_deref() != Some(fluid_id)) {
                break;
            }
            if let Some(air_key) = host.block_key("minecraft:air") {
                if let Ok(air_state) = BlockState::of(&host.block_states(), air_key, &[]) {
                    let _ = level.set_block(
                        host,
                        npos,
                        air_state,
                        BlockUpdateFlags::KNOWN_SHAPE,
                    );
                    if fluid::add_fluid(&mut event.entity.nbt, 0, 1, fluid_id, 1000, cap) == 1000 {
                        energy -= 8;
                        active = true;
                        changed = true;
                        break 'outer;
                    }
                }
            }
        }
    }
    let progress = if cap > 0 {
        fluid::read_tank(&event.entity.nbt, 0).1 * 1000 / cap
    } else {
        0
    };
    commit(host, event, pos, bare, spec, was_active, progress, energy, 0, active, &mut changed);
    changed
}

fn pull_one_item(
    host: &mut dyn ServerHost,
    level: LevelRef,
    npos: [i32; 3],
    side: Direction,
) -> Option<ItemStack> {
    let cap = level.capability(host, &ITEMS, npos, Some(side))?;
    let size = cap.size(host);
    for i in 0..size {
        let Some(res) = cap.resource(host, i) else { continue };
        let got = host
            .transaction(|h, tx| Ok::<u32, ()>(cap.extract(h, tx, i, &res, 1)))
            .unwrap_or(0);
        if got > 0 {
            return res.to_stack(got);
        }
    }
    None
}

fn push_item_to(
    host: &mut dyn ServerHost,
    level: LevelRef,
    npos: [i32; 3],
    side: Direction,
    stack: &ItemStack,
    amount: u32,
) -> u32 {
    let Some(cap) = level.capability(host, &ITEMS, npos, Some(side)) else {
        return 0;
    };
    let res = ItemResource::of(stack);
    host.transaction(|h, tx| Ok::<u32, ()>(cap.insert_any(h, tx, &res, amount)))
        .unwrap_or(0)
        .min(amount)
}

fn tick_sorting(
    host: &mut dyn ServerHost,
    event: &mut BlockEntityTickEvent<'_>,
    level: LevelRef,
    pos: [i32; 3],
    bare: &str,
    spec: &BlockSpec,
) -> bool {
    let mut changed = false;
    let energy = read_energy(&event.entity.nbt);
    let was_active = event.entity.data.get(7).copied().unwrap_or(0) != 0;
    let mut active = false;
    if event.entity.items.len() >= 5 {
        let mut items = event.entity.items.clone();
        if items[0].is_none() {
            let above = offset(pos, Direction::Up);
            if let Some(stack) = pull_one_item(host, level, above, Direction::Down) {
                items[0] = Some(stack);
                event.entity.items = items;
                changed = true;
                active = true;
            }
        } else if let Some(stack) = items[0].clone() {
            let mut moved = false;
            for dir in [Direction::Down, Direction::North, Direction::South, Direction::West, Direction::East] {
                let npos = offset(pos, dir);
                let got = push_item_to(host, level, npos, dir.opposite(), &stack, 1);
                if got > 0 {
                    take_from_slot(&mut items, 0, got);
                    event.entity.items = items;
                    changed = true;
                    active = true;
                    moved = true;
                    break;
                }
            }
            let _ = moved;
        }
    }
    commit(host, event, pos, bare, spec, was_active, 0, energy, 0, active, &mut changed);
    changed
}
