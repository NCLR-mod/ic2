//! EU cables, transformers, chargepads and energy/fluid storage blocks.

use crate::fluid;
use crate::machine::*;
use crate::machine_blocks::*;
use mod_api::*;

fn opposite(n: [i32; 3]) -> [i32; 3] {
    [-n[0], -n[1], -n[2]]
}

pub fn tick_cable(
    host: &mut dyn ServerHost,
    event: &mut BlockEntityTickEvent<'_>,
    level: LevelRef,
    pos: [i32; 3],
    spec: &BlockSpec,
) -> bool {
    let mut changed = false;
    let mut energy = read_energy(&event.entity.nbt);
    let cap = spec.capacity;
    let rate = spec.rate as u32;
    let cable_voltage = spec.rate as u32;

    // Pull: generators/storage, electric heat generators and higher-charged cables.
    for dir in Direction::ALL {
        if energy >= cap {
            break;
        }
        let npos = offset(pos, dir);
        let Some(nbare) = bare_at(host, level, npos) else { continue };
        let Some(nspec) = spec_for(&nbare) else { continue };
        match nspec.kind {
            K_CABLE => {
                if energy + 4 < cap {
                    let Some(neighbor) = level.capability(host, &ENERGY, npos, Some(dir.opposite())) else {
                        continue;
                    };
                    let ne = neighbor.amount(host);
                    if ne > energy + 8 {
                        let want = ((ne - energy) / 2).min(rate).min(cap - energy);
                        let got = pull_energy(host, &neighbor, want);
                        if got > 0 {
                            energy += got;
                            changed = true;
                        }
                    }
                }
            }
            K_GENERATOR | K_STORAGE => {
                if nbare == "electric_heat_generator"
                    || nbare.contains("_tank")
                    || is_plain_container(&nbare)
                {
                    continue;
                }
                // Do not pull from a transformer's high-voltage input faces: cables
                // feed those; only the facing low-voltage output feeds a cable.
                if nbare.contains("transformer") {
                    let out = facing_normal_at(host, level, npos).unwrap_or([1, 0, 0]);
                    if out != opposite(dir.normal()) {
                        continue;
                    }
                }
                // Over-voltage burns the cable out.
                if !nbare.contains("transformer")
                    && !nbare.contains("chargepad")
                    && !nbare.contains("electric_heat_generator")
                    && nspec.rate as u32 > cable_voltage
                {
                    let _ = set_block_id(host, level, pos, "minecraft:air");
                    return true;
                }
                let Some(neighbor) = level.capability(host, &ENERGY, npos, Some(dir.opposite())) else {
                    continue;
                };
                let want = (cap - energy).min(rate);
                let got = pull_energy(host, &neighbor, want);
                if got > 0 {
                    energy += got;
                    changed = true;
                }
            }
            _ => {}
        }
    }

    // Push: processing machines, storage and the electric heat generator.
    for dir in Direction::ALL {
        if energy == 0 {
            break;
        }
        let npos = offset(pos, dir);
        let Some(nbare) = bare_at(host, level, npos) else { continue };
        let Some(nspec) = spec_for(&nbare) else { continue };
        let accepts = matches!(nspec.kind, K_PROCESSING | K_STORAGE)
            || nbare == "electric_heat_generator";
        if !accepts || nspec.kind == K_STORAGE && (nbare.contains("_tank") || is_plain_container(&nbare)) {
            continue;
        }
        if nbare.contains("transformer") {
            let out = facing_normal_at(host, level, npos).unwrap_or([1, 0, 0]);
            if out == opposite(dir.normal()) {
                continue;
            }
        }
        let Some(neighbor) = level.capability(host, &ENERGY, npos, Some(dir.opposite())) else {
            continue;
        };
        let want = energy.min(rate);
        let moved = push_energy(host, &neighbor, want);
        if moved > 0 {
            energy -= moved;
            changed = true;
        }
    }
    changed |= write_energy(&mut event.entity.nbt, energy);
    changed
}

fn tick_transformer(
    host: &mut dyn ServerHost,
    event: &mut BlockEntityTickEvent<'_>,
    level: LevelRef,
    pos: [i32; 3],
    bare: &str,
    spec: &BlockSpec,
) -> bool {
    let mut changed = false;
    let mut energy = read_energy(&event.entity.nbt);
    let cap = spec.capacity;
    let low = spec.rate as u32;
    let high = (low * 4).min(2048);
    let was_active = event.entity.data.get(7).copied().unwrap_or(0) != 0;
    let facing = facing_normal_at(host, level, pos).unwrap_or([1, 0, 0]);
    let mut active = false;

    // Output side (facing): push low-voltage packets.
    let out_dir = Direction::ALL
        .into_iter()
        .find(|d| d.normal() == facing);
    if let Some(dir) = out_dir {
        if energy > 0 {
            let npos = offset(pos, dir);
            if let Some(nbare) = bare_at(host, level, npos) {
                if let Some(nspec) = spec_for(&nbare) {
                    let ok = matches!(nspec.kind, K_CABLE | K_PROCESSING | K_STORAGE)
                        && !(nspec.kind == K_STORAGE
                            && (nbare.contains("_tank") || is_plain_container(&nbare)))
                        || nbare == "electric_heat_generator";
                    if ok {
                        if let Some(neighbor) = level.capability(host, &ENERGY, npos, Some(dir.opposite())) {
                            let want = energy.min(low);
                            let moved = push_energy(host, &neighbor, want);
                            if moved > 0 {
                                energy -= moved;
                                changed = true;
                                active = true;
                            }
                        }
                    }
                }
            }
        }
    }

    // Input sides (all other faces): pull up to the high-voltage rate.
    for dir in Direction::ALL {
        if dir.normal() == facing || energy >= cap {
            continue;
        }
        let npos = offset(pos, dir);
        let Some(nbare) = bare_at(host, level, npos) else { continue };
        let Some(nspec) = spec_for(&nbare) else { continue };
        if nbare.contains("transformer") || is_plain_container(&nbare) || nbare.contains("_tank") {
            continue;
        }
        let accepts = matches!(nspec.kind, K_CABLE | K_GENERATOR | K_STORAGE)
            || nbare == "electric_heat_generator";
        if !accepts {
            continue;
        }
        if let Some(neighbor) = level.capability(host, &ENERGY, npos, Some(dir.opposite())) {
            let want = (cap - energy).min(high);
            let got = pull_energy(host, &neighbor, want);
            if got > 0 {
                energy += got;
                changed = true;
                active = true;
            }
        }
    }

    changed |= write_energy(&mut event.entity.nbt, energy);
    let progress = (energy.min(cap) * 1000 / cap.max(1)).min(1000);
    let gui_nbt = event.entity.nbt.clone();
    changed |= write_gui(
        &mut event.entity.data,
        &gui_nbt,
        bare,
        spec,
        progress,
        energy,
        0,
        active,
    );
    sync_active_property(host, pos, was_active, active);
    changed
}

pub fn tick(
    host: &mut dyn ServerHost,
    event: &mut BlockEntityTickEvent<'_>,
    level: LevelRef,
    pos: [i32; 3],
    bare: &str,
    spec: &BlockSpec,
) -> bool {
    if is_plain_container(bare) {
        // Storage boxes use their own per-tier menus and have no energy/data slots.
        return false;
    }
    if bare.contains("transformer") {
        return tick_transformer(host, event, level, pos, bare, spec);
    }
    if let Some(changed) = crate::extras::tick_storage_extra(host, event, level, pos, bare, spec) {
        return changed;
    }
    let energy = read_energy(&event.entity.nbt);
    let was_active = event.entity.data.get(7).copied().unwrap_or(0) != 0;
    let mut changed = false;
    let progress = if is_tank_block(bare) || tank_capacity(bare) > 0 {
        let cap = tank_capacity(bare);
        if cap > 0 {
            (fluid::read_tank(&event.entity.nbt, 0).1 * 1000 / cap).min(1000)
        } else {
            0
        }
    } else {
        (energy.min(spec.capacity) * 1000 / spec.capacity.max(1)).min(1000)
    };
    let gui_nbt = event.entity.nbt.clone();
    changed |= write_gui(
        &mut event.entity.data,
        &gui_nbt,
        bare,
        spec,
        progress,
        energy,
        0,
        false,
    );
    sync_active_property(host, pos, was_active, false);
    let _ = level;
    changed
}
