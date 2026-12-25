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
        // Multi-block structure: surrounding reactor parts improve output and heat capacity.
        let mut vessels = 0u32;
        let mut water_cooling = 0u32;
        for dx in -1..=1 {
            for dy in -1..=1 {
                for dz in -1..=1 {
                    if dx == 0 && dy == 0 && dz == 0 {
                        continue;
                    }
                    let npos = [pos[0] + dx, pos[1] + dy, pos[2] + dz];
                    let Some(nb) = bare_at(host, level, npos) else { continue };
                    if reactor_part_name(&nb) {
                        vessels += 1;
                    }
                    if nb == "reactor_fluid_port" {
                        if let Some(be) = host.block_entity(level, npos) {
                            if let Some(mut data) = neighbor_nbt(host, level, npos) {
                                let (held, amt) = fluid::read_tank(&data, 0);
                                if held.as_deref() == Some("minecraft:water") && amt >= 1 {
                                    let take = amt.min(8);
                                    let id = if amt == take { None } else { Some("minecraft:water") };
                                    if fluid::write_tank(&mut data, 0, 1, id, amt - take) {
                                        let _ = be.merge_data(host, data);
                                    }
                                    water_cooling = water_cooling.saturating_add(take * 50);
                                    changed = true;
                                }
                            }
                        }
                    }
                }
            }
        }
        let mut max_heat = 10_000u32 + vessels.min(26) * 1_500;
        let mut cooling = 1u32 + vessels.min(26) + water_cooling;
        let mut heat = read_int(&event.entity.nbt, "heat").max(0) as u32;

        // Component slots 1..4: vents, exchangers, coolant cells and plating.
        if event.entity.items.len() >= 5 {
            let mut items = event.entity.items.clone();
            for i in 1..5 {
                let id = slot_item_id(host, &items, i);
                let Some(id) = id else { continue };
                if id == "ic2:reactor_coolant_cell"
                    || id == "ic2:triple_reactor_coolant_cell"
                    || id == "ic2:sextuple_reactor_coolant_cell"
                {
                    if let Some(capacity) = coolant_capacity(&id) {
                        if let Some(Some(stack)) = items.get_mut(i) {
                            let stored = stack_custom_int(stack, "reactor_heat").max(0) as u32;
                            let absorb = (capacity - stored).min(heat.min(40));
                            if absorb > 0 {
                                let new = stored + absorb;
                                set_stack_custom_int(stack, "reactor_heat", new as i32);
                                cooling = cooling.saturating_add(absorb);
                                changed = true;
                                if new >= capacity {
                                    take_from_slot(&mut items, i, 1);
                                }
                            }
                        }
                    }
                } else if let Some(bonus) = {
                    let b = plating_bonus(&id);
                    if b > 0 { Some(b) } else { None }
                } {
                    max_heat = max_heat.saturating_add(bonus);
                } else {
                    cooling = cooling.saturating_add(vent_cooling(&id));
                }
            }
            event.entity.items = items;
        }

        let mut burn = read_int(&event.entity.nbt, "burn").max(0) as u32;
        let burn_max = read_int(&event.entity.nbt, "burn_max").max(1) as u32;
        let mut rod_rate = read_int(&event.entity.nbt, "rod_rate").max(0) as u32;
        if burn == 0 && event.entity.items.len() >= 5 {
            if let Some(id) = slot_item_id(host, &event.entity.items, 0) {
                let info = match id.as_str() {
                    "ic2:uranium_fuel_rod" => Some((20000u32, 20u32)),
                    "ic2:dual_uranium_fuel_rod" => Some((40000, 40)),
                    "ic2:quad_uranium_fuel_rod" => Some((80000, 80)),
                    "ic2:mox_fuel_rod" => Some((20000, 40)),
                    "ic2:dual_mox_fuel_rod" => Some((40000, 80)),
                    "ic2:quad_mox_fuel_rod" => Some((80000, 160)),
                    "ic2:lithium_fuel_rod" | "ic2:tritium_fuel_rod" => Some((30000, 60)),
                    _ => None,
                };
                if let Some((ticks, rate)) = info {
                    let mut items = event.entity.items.clone();
                    take_from_slot(&mut items, 0, 1);
                    event.entity.items = items;
                    burn = ticks;
                    rod_rate = rate;
                    changed |= write_string(&mut event.entity.nbt, "rod", &id);
                    changed |= write_int(&mut event.entity.nbt, "burn_max", ticks as i32);
                    changed = true;
                }
            }
        }
        if burn > 0 {
            let out = rod_rate.max(spec.rate as u32) + vessels.min(26) * 2;
            if add_energy(&mut energy, out, spec.capacity) {
                burn -= 1;
                active = true;
                changed = true;
                heat = heat.saturating_add((rod_rate / 4).max(3));
                if burn == 0 {
                    if let Some(rod_id) = read_string(&event.entity.nbt, "rod") {
                        let depleted = match rod_id.as_str() {
                            "ic2:uranium_fuel_rod" => Some("ic2:depleted_uranium_fuel_rod"),
                            "ic2:dual_uranium_fuel_rod" => Some("ic2:depleted_dual_uranium_fuel_rod"),
                            "ic2:quad_uranium_fuel_rod" => Some("ic2:depleted_quad_uranium_fuel_rod"),
                            "ic2:mox_fuel_rod" => Some("ic2:depleted_mox_fuel_rod"),
                            "ic2:dual_mox_fuel_rod" => Some("ic2:depleted_dual_mox_fuel_rod"),
                            "ic2:quad_mox_fuel_rod" => Some("ic2:depleted_quad_mox_fuel_rod"),
                            "ic2:lithium_fuel_rod" | "ic2:tritium_fuel_rod" => {
                                Some("ic2:depleted_isotope_fuel_rod")
                            }
                            _ => None,
                        };
                        if let Some(dep) = depleted {
                            let mut items = event.entity.items.clone();
                            insert_item_id(host, &mut items, 2, dep, 1);
                            event.entity.items = items;
                            changed |= write_string(&mut event.entity.nbt, "rod", "");
                        }
                    }
                }
                progress = (burn.saturating_mul(1000) / burn_max.max(1)).min(1000);
            }
        }
        heat = heat.saturating_sub(cooling);
        if heat >= max_heat {
            let radius = if bare == "nuclear_reactor" { 8.0 } else { 14.0 };
            let center = [pos[0] as f64 + 0.5, pos[1] as f64 + 0.5, pos[2] as f64 + 0.5];
            let _ = level.explode(
                host,
                None,
                center,
                radius,
                true,
                ExplosionInteraction::Block,
                ExplosionSettings::default(),
            );
            changed |= write_int(&mut event.entity.nbt, "heat", 0);
            changed |= write_int(&mut event.entity.nbt, "burn", 0);
            changed |= write_energy(&mut event.entity.nbt, 0);
            return true;
        }
        mode = ((heat.min(max_heat) * 255) / max_heat.max(1)).min(255) as u8;
        changed |= write_int(&mut event.entity.nbt, "heat", heat.min(i32::MAX as u32) as i32);
        changed |= write_int(&mut event.entity.nbt, "burn", burn as i32);
        changed |= write_int(&mut event.entity.nbt, "rod_rate", rod_rate as i32);
        commit_gen(host, event, pos, bare, spec, was_active, progress, energy, mode, active, &mut changed);
        return changed;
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
        let (held, amt) = fluid::read_tank(&event.entity.nbt, 0);
        if held.as_deref() == Some("minecraft:water") && amt >= 1 && energy < spec.capacity {
            let left = amt - 1;
            let id = if left == 0 { None } else { Some("minecraft:water") };
            changed |= fluid::write_tank(&mut event.entity.nbt, 0, 1, id, left);
            changed |= add_energy(&mut energy, spec.rate as u32, spec.capacity);
            active = true;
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
