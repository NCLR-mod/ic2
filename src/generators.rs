//! Generator, kinetic and heat-generator logic.

use crate::fluid;
use crate::machine::*;
use mod_api::*;
use crate::machine_blocks::*;

fn commit_gen(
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

fn fuel_ticks(host: &dyn ServerHost, item: ItemKey) -> u32 {
    host.item_burn_time(item)
        .filter(|t| *t > 0)
        .map(|t| ((t as u32) / 8).max(20))
        .unwrap_or(0)
}

fn liquid_fuel(id: &str) -> Option<(u32, &'static str)> {
    Some(match id {
        "ic2:biomass_bucket" => (8_000, "minecraft:bucket"),
        "ic2:biofuel_cell" => (16_000, "ic2:empty_cell"),
        "ic2:coalfuel_cell" => (24_000, "ic2:empty_cell"),
        "ic2:creosote_bucket" => (2_000, "minecraft:bucket"),
        "ic2:hydrated_coal_cell" => (12_000, "ic2:empty_cell"),
        _ => return None,
    })
}

fn add_energy(energy: &mut u32, amount: u32, cap: u32) -> bool {
    let room = cap.saturating_sub(*energy);
    let add = room.min(amount);
    if add == 0 {
        return false;
    }
    *energy += add;
    true
}

fn heat_source_nearby(host: &dyn ServerHost, level: LevelRef, pos: [i32; 3], min_heat: u32) -> Option<u32> {
    let h = available_heat(host, level, pos);
    if h >= min_heat { Some(h) } else { None }
}

fn adjacent_block(host: &dyn ServerHost, level: LevelRef, pos: [i32; 3], prefix: &str) -> bool {
    for dir in Direction::ALL {
        if let Some(st) = state_string_at(host, level, offset(pos, dir)) {
            if st.starts_with(prefix) {
                return true;
            }
        }
    }
    false
}

fn reactor_part_name(n: &str) -> bool {
    matches!(
        n,
        "reactor_vessel" | "reactor_chamber" | "reactor_fluid_port"
            | "reactor_redstone_port" | "reactor_access_hatch"
    )
}

fn vent_cooling(id: &str) -> u32 {
    match id {
        "ic2:heat_vent" | "ic2:component_heat_vent" => 12,
        "ic2:reactor_heat_vent" => 20,
        "ic2:advanced_heat_vent" | "ic2:overclocked_heat_vent" => 35,
        "ic2:component_heat_exchanger" | "ic2:heat_exchanger" => 15,
        "ic2:reactor_heat_exchanger" | "ic2:advanced_heat_exchanger"
        | "ic2:liquid_heat_exchanger" => 25,
        _ => 0,
    }
}

fn coolant_capacity(id: &str) -> Option<u32> {
    Some(match id {
        "ic2:reactor_coolant_cell" => 10_000,
        "ic2:triple_reactor_coolant_cell" => 30_000,
        "ic2:sextuple_reactor_coolant_cell" => 60_000,
        _ => return None,
    })
}

fn plating_bonus(id: &str) -> u32 {
    match id {
        "ic2:reactor_plating" => 2_000,
        "ic2:reactor_heat_plating" => 3_000,
        "ic2:containment_reactor_plating" => 5_000,
        _ => 0,
    }
}

pub fn tick(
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
    let mut progress = 0u32;
    let mut mode = 0u8;

    // ---------------- heat generators ----------------
    if bare == "electric_heat_generator" {
        let heat: u32 = if energy >= 8 {
            energy -= 8;
            changed = true;
            active = true;
            1500
        } else {
            0
        };
        changed |= write_int(&mut event.entity.nbt, "heat", heat as i32);
        progress = (heat * 1000 / 1500).min(1000);
        commit_gen(host, event, pos, bare, spec, was_active, progress, energy, 0, active, &mut changed);
        return changed;
    }
    if bare == "rt_heat_generator" {
        changed |= write_int(&mut event.entity.nbt, "heat", 1000);
        active = true;
        progress = 667;
        commit_gen(host, event, pos, bare, spec, was_active, progress, energy, 0, active, &mut changed);
        return changed;
    }
    if bare == "solid_heat_generator" || bare == "fluid_heat_generator" {
        let fluid_fuel = bare == "fluid_heat_generator";
        let heat_level = if fluid_fuel { 3000 } else { 1000 };
        let mut burn = read_int(&event.entity.nbt, "burn").max(0) as u32;
        let mut burn_max = read_int(&event.entity.nbt, "burn_max").max(1) as u32;
        if burn == 0 && event.entity.items.len() >= 5 {
            let mut items = event.entity.items.clone();
            if let Some(id) = slot_item_id(host, &items, 0) {
                if fluid_fuel {
                    if let Some((ticks, empty_id)) = liquid_fuel(&id) {
                        let mut trial = items.clone();
                        if insert_item_id(host, &mut trial, 2, empty_id, 1) == 1 {
                            take_from_slot(&mut trial, 0, 1);
                            items = trial;
                            event.entity.items = items;
                            burn = ticks;
                            burn_max = ticks;
                            changed = true;
                        }
                    }
                } else if let Some(Some(stack)) = items.get(0) {
                    let ticks = fuel_ticks(host, stack.item());
                    if ticks > 0 {
                        take_from_slot(&mut items, 0, 1);
                        event.entity.items = items;
                        burn = ticks;
                        burn_max = ticks;
                        changed = true;
                    }
                }
            }
        }
        if burn > 0 {
            burn -= 1;
            active = true;
            changed = true;
            progress = (burn.saturating_mul(1000) / burn_max.max(1)).min(1000);
        }
        changed |= write_int(&mut event.entity.nbt, "burn", burn as i32);
        changed |= write_int(&mut event.entity.nbt, "burn_max", burn_max as i32);
        changed |= write_int(&mut event.entity.nbt, "heat", if active { heat_level } else { 0 });
        commit_gen(host, event, pos, bare, spec, was_active, progress, energy, 0, active, &mut changed);
        return changed;
    }

    // ---------------- nuclear reactors ----------------
    if bare == "nuclear_reactor" || bare == "nuke" || bare == "classic_nuke" {
        return crate::reactor::tick_reactor(host, event, level, pos, bare, spec);
    }

    // ---------------- solar / wind / water / geo / kinetic ----------------
    if bare.contains("solar_generator") {
        let can_sky = level.can_see_sky(host, pos).unwrap_or(false);
        let time = level.game_time(host).unwrap_or(0).rem_euclid(24000);
        let raining = level.is_raining_at(host, pos).unwrap_or(false);
        if can_sky && time < 12000 {
            let rate = if raining { (spec.rate as u32 / 2).max(1) } else { spec.rate as u32 };
            if add_energy(&mut energy, rate, spec.capacity) {
                changed = true;
                active = true;
            }
        }
        progress = if active { 1000 } else { 0 };
        commit_gen(host, event, pos, bare, spec, was_active, progress, energy, 0, active, &mut changed);
        return changed;
    }
    if bare.contains("wind") {
        let can_sky = level.can_see_sky(host, pos).unwrap_or(true);
        if can_sky {
            let boost = if pos[1] >= 100 { 2 } else { 1 };
            if add_energy(&mut energy, spec.rate as u32 * boost, spec.capacity) {
                changed = true;
                active = true;
            }
        }
        commit_gen(host, event, pos, bare, spec, was_active, if active { 1000 } else { 0 }, energy, 0, active, &mut changed);
        return changed;
    }
    if bare.contains("water") {
        if adjacent_block(host, level, pos, "minecraft:water")
            && add_energy(&mut energy, spec.rate as u32, spec.capacity)
        {
            changed = true;
            active = true;
        }
        commit_gen(host, event, pos, bare, spec, was_active, if active { 1000 } else { 0 }, energy, 0, active, &mut changed);
        return changed;
    }
    if bare.contains("geo") {
        if adjacent_block(host, level, pos, "minecraft:lava")
            && add_energy(&mut energy, spec.rate as u32, spec.capacity)
        {
            changed = true;
            active = true;
        }
        commit_gen(host, event, pos, bare, spec, was_active, if active { 1000 } else { 0 }, energy, 0, active, &mut changed);
        return changed;
    }
    if bare.contains("stirling") || bare.contains("steam_kinetic") {
        if let Some(h) = heat_source_nearby(host, level, pos, 1000) {
            mode = ((h / 20).min(255)) as u8;
            if add_energy(&mut energy, spec.rate as u32, spec.capacity) {
                changed = true;
                active = true;
            }
        }
        commit_gen(host, event, pos, bare, spec, was_active, if active { 1000 } else { 0 }, energy, mode, active, &mut changed);
        return changed;
    }
    if bare == "manual_kinetic_generator" || bare == "kinetic_generator" {
        if bare == "manual_kinetic_generator" && add_energy(&mut energy, 4, spec.capacity) {
            changed = true;
            active = true;
        }
        commit_gen(host, event, pos, bare, spec, was_active, if active { 1000 } else { 0 }, energy, 0, active, &mut changed);
        return changed;
    }
    if bare == "solar_distiller" {
        let can_sky = level.can_see_sky(host, pos).unwrap_or(false);
        let time = level.game_time(host).unwrap_or(0).rem_euclid(24000);
        let (held, amt) = fluid::read_tank(&event.entity.nbt, 0);
        let has_water = held.as_deref() == Some("minecraft:water") && amt >= 1;
        if can_sky && time < 12000 && has_water {
            active = true;
            if time.rem_euclid(20) == 0 || level.game_time(host).unwrap_or(0).rem_euclid(20) == 0 {
                let left = amt - 1;
                let id = if left == 0 { None } else { Some("minecraft:water") };
                changed |= fluid::write_tank(&mut event.entity.nbt, 0, 1, id, left);
            }
            changed |= add_energy(&mut energy, spec.rate as u32, spec.capacity);
        }
        let cap = tank_capacity(bare);
        let progress = if cap > 0 {
            (fluid::read_tank(&event.entity.nbt, 0).1 * 1000 / cap).min(1000)
        } else {
            0
        };
        commit_gen(host, event, pos, bare, spec, was_active, progress, energy, 0, active, &mut changed);
        return changed;
    }
    if bare == "electric_kinetic_generator" {
        if let Some(h) = heat_source_nearby(host, level, pos, 100) {
            mode = ((h / 20).min(255)) as u8;
            if add_energy(&mut energy, spec.rate as u32, spec.capacity) {
                changed = true;
                active = true;
            }
        }
        commit_gen(host, event, pos, bare, spec, was_active, if active { 1000 } else { 0 }, energy, mode, active, &mut changed);
        return changed;
    }
    if bare == "rt_generator" {
        if add_energy(&mut energy, spec.rate as u32, spec.capacity) {
            changed = true;
        }
        active = true;
        commit_gen(host, event, pos, bare, spec, was_active, 1000, energy, 0, active, &mut changed);
        return changed;
    }

    // ---------------- steam repressurizer ----------------
    if bare == "steam_repressurizer" {
        let mut steam = read_int(&event.entity.nbt, "steam").max(0) as u32;
        let mut hot = read_int(&event.entity.nbt, "superheated_steam").max(0) as u32;
        if steam >= 100 && energy >= 5 && hot <= 399_900 {
            steam -= 100;
            hot += 100;
            energy -= 5;
            active = true;
            changed = true;
            changed |= write_int(&mut event.entity.nbt, "steam", steam as i32);
            changed |= write_int(&mut event.entity.nbt, "superheated_steam", hot as i32);
        }
        commit_gen(host, event, pos, bare, spec, was_active, 1000, energy, 0, active, &mut changed);
        return changed;
    }

    // ---------------- steam generator ----------------
    if bare == "steam_generator" {
        // Accept water buckets/cells from slot 0 as well as pipes.
        if event.entity.items.len() >= 5 {
            let cap0 = tank_capacity(bare);
            let (_, amt0) = fluid::read_tank(&event.entity.nbt, 0);
            if amt0 + 1000 <= cap0 {
                if let Some(id) = slot_item_id(host, &event.entity.items, 0) {
                    if let Some((fluid_id, empty_id, amount)) = fluid::fluid_from_container(&id) {
                        if fluid_id == "minecraft:water" {
                            let mut trial = event.entity.items.clone();
                            if insert_item_id(host, &mut trial, 2, empty_id, 1) == 1 {
                                if fluid::add_fluid(&mut event.entity.nbt, 0, 1, fluid_id, amount, cap0) == amount {
                                    take_from_slot(&mut trial, 0, 1);
                                    event.entity.items = trial;
                                    changed = true;
                                }
                            }
                        }
                    }
                }
            }
        }
        // Exact fluid chain: 1 mB water -> 100 mB steam, then steam is
        // consumed at 100 mB per operation to produce `spec.rate` EU/t.
        let mut steam = read_int(&event.entity.nbt, "steam").max(0) as u32;
        let mut hot = read_int(&event.entity.nbt, "superheated_steam").max(0) as u32;
        let (held, amt) = fluid::read_tank(&event.entity.nbt, 0);
        if held.as_deref() == Some("minecraft:water") && amt >= 1 && steam + hot <= 400_000 {
            let left = amt - 1;
            let id = if left == 0 { None } else { Some("minecraft:water") };
            changed |= fluid::write_tank(&mut event.entity.nbt, 0, 1, id, left);
            steam += fluid::STEAM_PER_WATER;
            active = true;
        }
        if energy < spec.capacity {
            // Superheated steam first: 100 mB -> 2x output, then plain steam.
            let mut produced = 0u32;
            if hot >= 100 {
                hot -= 100;
                produced = spec.rate as u32 * 2;
            } else if steam >= 100 {
                steam -= 100;
                produced = spec.rate as u32;
            }
            if produced > 0 {
                changed |= add_energy(&mut energy, produced, spec.capacity);
                active = true;
            }
        }
        if read_int(&event.entity.nbt, "steam").max(0) as u32 != steam {
            changed |= write_int(&mut event.entity.nbt, "steam", steam as i32);
        }
        if read_int(&event.entity.nbt, "superheated_steam").max(0) as u32 != hot {
            changed |= write_int(&mut event.entity.nbt, "superheated_steam", hot as i32);
        }
        let cap = tank_capacity(bare);
        let progress = if cap > 0 {
            (fluid::read_tank(&event.entity.nbt, 0).1 * 1000 / cap).min(1000)
        } else {
            0
        };
        commit_gen(host, event, pos, bare, spec, was_active, progress, energy, 0, active, &mut changed);
        return changed;
    }

    // ---------------- fuel-burning generators ----------------
    if bare.contains("generator") || bare == "matter_generator" {
        let mut burn = read_int(&event.entity.nbt, "burn").max(0) as u32;
        let mut burn_max = read_int(&event.entity.nbt, "burn_max").max(1) as u32;
        if burn == 0 {
            let mut consumed = false;
            if event.entity.items.len() >= 5 {
                if let Some(id) = slot_item_id(host, &event.entity.items, 0) {
                    let mut items = event.entity.items.clone();
                    if bare == "semifluid_generator" {
                        if let Some((ticks, empty_id)) = liquid_fuel(&id) {
                            let mut trial = items.clone();
                            if insert_item_id(host, &mut trial, 2, empty_id, 1) == 1 {
                                take_from_slot(&mut trial, 0, 1);
                                items = trial;
                                event.entity.items = items;
                                burn = ticks;
                                burn_max = ticks;
                                consumed = true;
                            }
                        }
                    } else if bare == "matter_generator" {
                        let ticks = match id.as_str() {
                            "ic2:scrap_box" => 9_000,
                            "ic2:scrap" => 1_000,
                            _ => 0,
                        };
                        if ticks > 0 {
                            take_from_slot(&mut items, 0, 1);
                            event.entity.items = items;
                            burn = ticks;
                            burn_max = ticks;
                            consumed = true;
                        }
                    } else if let Some(Some(stack)) = items.get(0) {
                        let ticks = fuel_ticks(host, stack.item());
                        if ticks > 0 {
                            take_from_slot(&mut items, 0, 1);
                            event.entity.items = items;
                            burn = ticks;
                            burn_max = ticks;
                            consumed = true;
                        }
                    }
                }
            }
            if consumed {
                changed = true;
            }
        }
        if burn > 0 && add_energy(&mut energy, spec.rate as u32, spec.capacity) {
            burn -= 1;
            active = true;
            changed = true;
            progress = (burn.saturating_mul(1000) / burn_max.max(1)).min(1000);
        } else if burn > 0 {
            active = burn > 0;
            progress = (burn.saturating_mul(1000) / burn_max.max(1)).min(1000);
        }
        changed |= write_int(&mut event.entity.nbt, "burn", burn as i32);
        changed |= write_int(&mut event.entity.nbt, "burn_max", burn_max as i32);
        commit_gen(host, event, pos, bare, spec, was_active, progress, energy, 0, active, &mut changed);
        return changed;
    }

    // Unknown generator part: keep GUI in sync.
    commit_gen(host, event, pos, bare, spec, was_active, 0, energy, 0, false, &mut changed);
    changed
}
