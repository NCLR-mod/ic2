//! Full IC2-style nuclear reactor simulation.
//!
//! Layout: a 6x6 component grid (36 slots). Fuel rods pulse their 4 orthogonal
//! neighbours; pulses make heat and EU. Components (vents, heat exchangers,
//! coolant cells, neutron reflectors, condensators and heat plating) move,
//! absorb or dissipate heat, lose durability and break. Reactor chambers
//! placed next to the core expand the usable heat buffer and cooling, and the
//! hull melts down with an explosion scaled by stored heat.

use crate::machine::*;
use crate::machine_blocks::*;
use mod_api::*;

pub const GRID: usize = 6;
pub const SLOTS: usize = GRID * GRID;

#[derive(Clone, Copy)]
struct RodInfo {
    pulses: u32,
    fuel: u32,
    depleted: &'static str,
    mox: bool,
}

fn rod_info(id: &str) -> Option<RodInfo> {
    Some(match id {
        "ic2:uranium_fuel_rod" => RodInfo { pulses: 1, fuel: 20_000, depleted: "ic2:depleted_uranium_fuel_rod", mox: false },
        "ic2:dual_uranium_fuel_rod" => RodInfo { pulses: 2, fuel: 40_000, depleted: "ic2:depleted_dual_uranium_fuel_rod", mox: false },
        "ic2:quad_uranium_fuel_rod" => RodInfo { pulses: 4, fuel: 80_000, depleted: "ic2:depleted_quad_uranium_fuel_rod", mox: false },
        "ic2:mox_fuel_rod" => RodInfo { pulses: 1, fuel: 20_000, depleted: "ic2:depleted_mox_fuel_rod", mox: true },
        "ic2:dual_mox_fuel_rod" => RodInfo { pulses: 2, fuel: 40_000, depleted: "ic2:depleted_dual_mox_fuel_rod", mox: true },
        "ic2:quad_mox_fuel_rod" => RodInfo { pulses: 4, fuel: 80_000, depleted: "ic2:depleted_quad_mox_fuel_rod", mox: true },
        "ic2:lithium_fuel_rod" | "ic2:tritium_fuel_rod" => RodInfo { pulses: 3, fuel: 30_000, depleted: "ic2:depleted_isotope_fuel_rod", mox: false },
        _ => return None,
    })
}

fn is_reflector(id: &str) -> bool {
    matches!(id, "ic2:neutron_reflector" | "ic2:thick_neutron_reflector" | "ic2:iridium_neutron_reflector")
}

fn vent_rate(id: &str) -> Option<(u32, u32)> {
    // (self ventilation, component pull)
    Some(match id {
        "ic2:heat_vent" => (6, 0),
        "ic2:reactor_heat_vent" => (10, 0),
        "ic2:advanced_heat_vent" => (12, 2),
        "ic2:overclocked_heat_vent" => (20, 0),
        "ic2:component_heat_vent" => (0, 4),
        _ => return None,
    })
}

fn exchanger_rate(id: &str) -> Option<(u32, u32, u32)> {
    // (reactor-hull pull, component transfer, advanced routing)
    Some(match id {
        "ic2:reactor_heat_exchanger" => (4, 4, 0),
        "ic2:advanced_heat_exchanger" => (8, 8, 8),
        "ic2:component_heat_exchanger" => (0, 4, 4),
        "ic2:heat_conductor" => (0, 0, 2),
        _ => return None,
    })
}

fn coolant_capacity(id: &str) -> Option<u32> {
    Some(match id {
        "ic2:reactor_coolant_cell" => 10_000,
        "ic2:triple_reactor_coolant_cell" => 30_000,
        "ic2:sextuple_reactor_coolant_cell" => 60_000,
        _ => return None,
    })
}

fn condensator_capacity(id: &str) -> Option<u32> {
    Some(match id {
        "ic2:rsh_condensator" => 10_000,
        "ic2:lzh_condensator" => 100_000,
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

fn exchanger_stack_pull(id: &str) -> u32 {
    match id {
        "ic2:advanced_heat_exchanger" => 24,
        "ic2:reactor_heat_exchanger" => 12,
        "ic2:component_heat_exchanger" => 12,
        "ic2:heat_conductor" => 8,
        _ => 0,
    }
}

fn is_component_heat(id: &str) -> bool {
    vent_rate(id).is_some() || exchanger_rate(id).is_some() || coolant_capacity(id).is_some()
        || condensator_capacity(id).is_some() || is_reflector(id) || plating_bonus(id) > 0
}

fn chamber_structure(host: &dyn ServerHost, level: LevelRef, pos: [i32; 3], bare: &str) -> (u32, u32) {
    let mut chambers = 0u32;
    let mut vessels = 0u32;
    // Nearby vessel/chamber/hatch shell expands the interior.
    for dx in -1..=1 {
        for dy in -1..=1 {
            for dz in -1..=1 {
                if dx == 0 && dy == 0 && dz == 0 { continue; }
                let Some(nb) = bare_at(host, level, [pos[0] + dx, pos[1] + dy, pos[2] + dz]) else { continue };
                if nb == "reactor_chamber" { chambers += 1; }
                else if nb == "reactor_vessel" || nb == "reactor_access_hatch"
                    || nb == "reactor_fluid_port" || nb == "reactor_redstone_port" { vessels += 1; }
            }
        }
    }
    // Follow the facing direction: reactor chambers form a line of up to 6 on
    // either side of the core (multi-block size scales with the chain).
    if let Some(facing) = facing_normal_at(host, level, pos) {
        for sign in [1i32, -1] {
            for dist in 1..=6 {
                let p = [pos[0] + facing[0] * dist * sign, pos[1] + facing[1] * dist * sign, pos[2] + facing[2] * dist * sign];
                let Some(nb) = bare_at(host, level, p) else { break; };
                if nb == "reactor_chamber" { chambers = chambers.saturating_add(1); }
                else if nb != "reactor_vessel" { break; }
            }
        }
    }
    // Nuke types take slightly different casing sizes.
    let _ = bare;
    (chambers.min(12), vessels.min(8))
}

fn grid_neighbors(i: usize) -> Vec<usize> {
    let r = i / GRID;
    let c = i % GRID;
    let mut out = Vec::with_capacity(4);
    if r > 0 { out.push(i - GRID); }
    if r + 1 < GRID { out.push(i + GRID); }
    if c > 0 { out.push(i - 1); }
    if c + 1 < GRID { out.push(i + 1); }
    out
}

pub fn tick_reactor(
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

    let mut items: Vec<Option<ItemStack>> = event.entity.items.clone();
    if items.len() < SLOTS { items.resize(SLOTS, None); }

    let (chambers, vessels) = chamber_structure(host, level, pos, bare);
    let mut ids: Vec<Option<String>> = (0..SLOTS).map(|i| slot_item_id(host, &items, i)).collect();

    // Read component heat/durability once.
    let mut comp_heat: Vec<u32> = vec![0; SLOTS];
    let mut comp_dur: Vec<u32> = vec![0; SLOTS];
    for i in 0..SLOTS {
        if let Some(Some(st)) = items.get(i) {
            comp_heat[i] = stack_custom_int(st, "reactor_heat").max(0) as u32;
            comp_dur[i] = stack_custom_int(st, "reactor_dur").max(0) as u32;
        }
    }

    // 1. Pulse computation over the rod grid.
    let mut pulses = vec![0u32; SLOTS];
    let mut total_pulses = 0u32;
    let mut total_eu = 0u32;
    let mut total_heat = 0u32;
    for i in 0..SLOTS {
        let Some(id) = ids[i].as_deref() else { continue; };
        let Some(info) = rod_info(id) else { continue; };
        let mut bonus = 0u32;
        for n in grid_neighbors(i) {
            match ids[n].as_deref() {
                Some(nid) if rod_info(nid).is_some() => bonus += 1,
                Some(nid) if is_reflector(nid) => bonus += 1,
                _ => {}
            }
        }
        let p = info.pulses * (1 + bonus);
        pulses[i] = p;
        total_pulses += p;
        total_eu += p * 5;
        let rod_heat = p * if info.mox { 4 } else { 4 };
        total_heat += rod_heat;
        // Rod internal heat is directly distributed to adjacent components, or
        // goes into the hull through the next stage.
        let mut left = rod_heat;
        for n in grid_neighbors(i) {
            if left == 0 { break; }
            if let Some(nid) = ids[n].as_deref() {
                if coolant_capacity(nid).is_some() {
                    let cap = coolant_capacity(nid).unwrap();
                    let room = cap.saturating_sub(comp_heat[n]);
                    let take = room.min(left).min(p * 2);
                    comp_heat[n] += take;
                    left -= take;
                    if comp_heat[n] >= cap {
                        // Fully spent coolant cell turns into an empty cell.
                        let mut trial = items.clone();
                        if insert_item_id(host, &mut trial, n, "ic2:empty_cell", 1) == 1 {
                            // replace the single slot with the empty cell
                            items[n] = trial[n].clone();
                            ids[n] = Some("ic2:empty_cell".to_owned());
                            comp_heat[n] = 0;
                        }
                    }
                } else if let Some((self_v, _)) = vent_rate(nid) {
                    let take = left.min((self_v * 2).max(2));
                    let _ = take;
                    left -= left.min(4);
                } else if let Some((rh, _, _)) = exchanger_rate(nid) {
                    left -= left.min(rh.min(left));
                } else if plating_bonus(nid) > 0 {
                    // heat plating absorbs into hull buffer, handled below
                }
            }
        }
        // Reflector durability wears when it reflects a pulse.
        for n in grid_neighbors(i) {
            if let Some(nid) = ids[n].as_deref() {
                if is_reflector(nid) {
                    let wear = if nid == "ic2:iridium_neutron_reflector" { 0 } else if nid == "ic2:thick_neutron_reflector" { 1 } else { 2 };
                    if comp_dur[n] == 0 { comp_dur[n] = 30_000; }
                    comp_dur[n] = comp_dur[n].saturating_sub(wear);
                }
            }
        }
        // Unabsorbed heat goes to reactor hull: keep it in a local vector.
        let absorbed = rod_heat.saturating_sub(left);
        let _ = absorbed;
        // Store excess hull heat contribution in comp_heat index trick: use
        // `hull_from_rods` accumulator below instead of per-slot.
        total_heat = total_heat.saturating_sub(0);
        pulses[i] = p;
    }

    // Recompute hull from rod heat minus whatever adjacent components can pull.
    let mut hull_heat = read_int(&event.entity.nbt, "heat").max(0) as u32;
    let mut max_heat = 10_000u32 + chambers * 1_000 + vessels * 500;
    // plating bonus
    for i in 0..SLOTS {
        if let Some(id) = ids[i].as_deref() {
            max_heat = max_heat.saturating_add(plating_bonus(id));
        }
    }
    let mut cooling = 1u32 + chambers * 2;

    // 2. Component processing: vents, exchangers, coolant cells, condensators.
    // Vent self-ventilation and component-pull work on the stored component heat.
    for i in 0..SLOTS {
        let Some(id) = ids[i].clone() else { continue; };
        let id = id.as_str();
        if let Some((self_v, pull)) = vent_rate(id) {
            if self_v > 0 {
                let take = self_v.min(comp_heat[i]);
                comp_heat[i] -= take;
                cooling = cooling.saturating_add(self_v - take.min(self_v));
            }
            if pull > 0 {
                let mut left = pull;
                for n in grid_neighbors(i) {
                    if left == 0 { break; }
                    if let Some(nid) = ids[n].as_deref() {
                        if rod_info(nid).is_some() { continue; }
                        if let Some(nc) = coolant_capacity(nid).or_else(|| condensator_capacity(nid)).or_else(|| vent_rate(nid).map(|_| 10_000)) {
                            if comp_heat[n] > 0 && comp_heat[n] < nc {
                                let take = left.min(comp_heat[n]);
                                comp_heat[n] -= take;
                                left -= take;
                            }
                        }
                    }
                }
            }
            // Vents take hull heat when idle.
            let take = self_v.min(hull_heat);
            hull_heat -= take;
        }
        if let Some((hull_pull, comp_pull, route)) = exchanger_rate(id) {
            let mut moved = 0u32;
            if hull_pull > 0 && hull_heat > 0 {
                let take = hull_pull.min(hull_heat);
                hull_heat -= take;
                // Distribute hull heat to this cell's neighbours that can hold it.
                let mut left = take;
                for n in grid_neighbors(i) {
                    if left == 0 { break; }
                    if let Some(nid) = ids[n].as_deref() {
                        if let Some(cap) = coolant_capacity(nid).or_else(|| condensator_capacity(nid)) {
                            let room = cap.saturating_sub(comp_heat[n]);
                            let add = room.min(left);
                            comp_heat[n] += add;
                            left -= add;
                        } else if vent_rate(nid).is_some() {
                            let add = left.min(4);
                            comp_heat[n] += add;
                            left -= add;
                        }
                    }
                }
                // Whatever can't be stored returns to the hull.
                hull_heat += left;
                moved += take - left;
            }
            if comp_pull > 0 {
                let mut left = comp_pull;
                for n in grid_neighbors(i) {
                    if left == 0 { break; }
                    if let Some(nid) = ids[n].as_deref() {
                        if rod_info(nid).is_some() { continue; }
                        if is_component_heat(nid) && comp_heat[n] > 0 {
                            let take = left.min(comp_heat[n]);
                            comp_heat[n] -= take;
                            left -= take;
                        }
                    }
                }
                moved += comp_pull - left;
            }
            if route > 0 {
                // advanced exchangers push their stored heat into adjacent vents/cells.
                let mut left = route.min(comp_heat[i]);
                comp_heat[i] -= left;
                for n in grid_neighbors(i) {
                    if left == 0 { break; }
                    if let Some(nid) = ids[n].as_deref() {
                        if let Some(cap) = coolant_capacity(nid).or_else(|| condensator_capacity(nid)) {
                            let room = cap.saturating_sub(comp_heat[n]);
                            let add = room.min(left);
                            comp_heat[n] += add;
                            left -= add;
                        } else if vent_rate(nid).is_some() {
                            let add = left.min(4);
                            comp_heat[n] += add;
                            left -= add;
                        }
                    }
                }
                comp_heat[i] += left;
                cooling = cooling.saturating_add(moved);
            } else {
                cooling = cooling.saturating_add(moved / 2);
            }
        }
        if let Some(cap) = coolant_capacity(id) {
            // Coolant cells absorb up to 20 hull heat per tick and passively
            // cool one point, until completely filled.
            let room = cap.saturating_sub(comp_heat[i]);
            let take = room.min(hull_heat).min(20);
            hull_heat -= take;
            comp_heat[i] += take;
            if comp_heat[i] >= cap {
                let mut trial = items.clone();
                if insert_item_id(host, &mut trial, i, "ic2:hot_coolant_bucket", 1) == 1 {
                    items[i] = trial[i].clone();
                    ids[i] = Some("ic2:hot_coolant_bucket".to_owned());
                } else {
                    items[i] = None;
                    ids[i] = None;
                }
                comp_heat[i] = 0;
            } else if comp_heat[i] > 0 && level.game_time(host).unwrap_or(0) % 20 == 0 {
                comp_heat[i] = comp_heat[i].saturating_sub(1);
            }
        }
        if let Some(cap) = condensator_capacity(id) {
            let room = cap.saturating_sub(comp_heat[i]);
            let take = room.min(hull_heat).min(20);
            hull_heat -= take;
            comp_heat[i] += take;
            if comp_heat[i] >= cap {
                items[i] = None;
                ids[i] = None;
                comp_heat[i] = 0;
            }
        }
        if plating_bonus(id) > 0 && id == "ic2:reactor_heat_plating" {
            // Heat plating pulls heat off the hull into itself.
            let take = hull_heat.min(3);
            hull_heat -= take;
        }
        // Component durability wear for items with finite lifetime.
        if let Some(id) = ids[i].as_deref() {
            if vent_rate(id).is_some() || exchanger_rate(id).is_some() {
                if comp_dur[i] == 0 && (pulses.iter().any(|p| *p > 0) || comp_heat[i] > 0) {
                    comp_dur[i] = if id.contains("advanced") || id.contains("overclocked") { 2_000 } else { 1_000 };
                }
                if comp_dur[i] > 0 && (pulses.iter().any(|p| *p > 0) || comp_heat[i] > 0) {
                    comp_dur[i] = comp_dur[i].saturating_sub(1);
                    if comp_dur[i] == 0 {
                        items[i] = None;
                        ids[i] = None;
                        comp_heat[i] = 0;
                        changed = true;
                    }
                }
            }
        }
    }

    // 3. Fuel burn & hull heat update.
    let burn_heat_from_rods = total_heat;
    // subtract component absorption approximation from total rods heat:
    // components already consumed hull heat; rod heat enters hull directly here.
    hull_heat = hull_heat.saturating_add(burn_heat_from_rods.saturating_sub(cooling));
    hull_heat = hull_heat.saturating_sub(cooling / 2);

    let mut active = false;
    let mut progress = 0u32;
    if total_pulses > 0 {
        let eu = total_eu.min(spec.rate as u32 * 4 + chambers * 20);
        if add_energy_local(&mut energy, eu, spec.capacity) > 0 {
            active = true;
            changed = true;
        }
        // Consume fuel from every burning rod.
        let mut burned_total = 0u32;
        for i in 0..SLOTS {
            if pulses[i] == 0 { continue; }
            let Some(id) = ids[i].clone() else { continue; };
            let Some(info) = rod_info(&id) else { continue; };
            let Some(Some(st)) = items.get_mut(i) else { continue; };
            let mut fuel = stack_custom_int(st, "reactor_fuel");
            if fuel <= 0 { fuel = info.fuel as i32; }
            fuel -= pulses[i] as i32;
            burned_total += pulses[i];
            if fuel <= 0 {
                if let Some(k) = key_for(host, info.depleted) {
                    if let Some(new_stack) = ItemStack::new(k, 1) {
                        *st = new_stack;
                        ids[i] = Some(info.depleted.to_owned());
                        comp_heat[i] = 0;
                    }
                }
            } else {
                set_stack_custom_int(st, "reactor_fuel", fuel);
                progress = progress.max(((info.fuel as i32 - fuel) as u32 * 1000 / info.fuel.max(1)).min(1000));
            }
            changed = true;
        }
        if burned_total > 0 && progress == 0 { progress = 1000; }
    }

    // Write component heat/durability back.
    for i in 0..SLOTS {
        if let Some(Some(st)) = items.get_mut(i) {
            let id = ids[i].as_deref().unwrap_or("");
            if coolant_capacity(id).is_some() || condensator_capacity(id).is_some()
                || vent_rate(id).is_some() || exchanger_rate(id).is_some() {
                if set_stack_custom_int(st, "reactor_heat", comp_heat[i].min(i32::MAX as u32) as i32) { changed = true; }
            }
            if vent_rate(id).is_some() || exchanger_rate(id).is_some() || is_reflector(id) {
                if comp_dur[i] > 0 && set_stack_custom_int(st, "reactor_dur", comp_dur[i].min(i32::MAX as u32) as i32) { changed = true; }
            }
        }
    }
    event.entity.items = items;

    // 4. Meltdown.
    if hull_heat >= max_heat {
        let radius = if bare == "nuclear_reactor" {
            (8.0 + hull_heat as f64 / 1000.0).min(24.0)
        } else {
            (14.0 + hull_heat as f64 / 800.0).min(32.0)
        };
        let center = [pos[0] as f64 + 0.5, pos[1] as f64 + 0.5, pos[2] as f64 + 0.5];
        let _ = level.explode(host, None, center, radius as f32, true, ExplosionInteraction::Block, ExplosionSettings::default());
        let _ = write_int(&mut event.entity.nbt, "heat", 0);
        let _ = write_energy(&mut event.entity.nbt, 0);
        return true;
    }

    changed |= write_int(&mut event.entity.nbt, "heat", hull_heat.min(i32::MAX as u32) as i32);
    changed |= write_energy(&mut event.entity.nbt, energy);
    let mode = ((hull_heat.min(max_heat) * 255) / max_heat.max(1)).min(255) as u8;
    let gui_nbt = event.entity.nbt.clone();
    changed |= write_gui(&mut event.entity.data, &gui_nbt, bare, spec, progress, energy, mode, active);
    sync_active_property(host, pos, was_active, active);
    changed
}

fn add_energy_local(energy: &mut u32, amount: u32, cap: u32) -> u32 {
    let room = cap.saturating_sub(*energy);
    let add = room.min(amount);
    *energy += add;
    add
}
