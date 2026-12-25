//! Chargepads, teleporters, tesla coils, luminators, terraformers and solar helper.

use crate::machine::*;
use crate::machine_blocks::*;
use mod_api::*;

fn commit_extra(
    host: &mut dyn ServerHost,
    event: &mut BlockEntityTickEvent<'_>,
    pos: [i32; 3],
    bare: &str,
    spec: &BlockSpec,
    was_active: bool,
    progress: u32,
    energy: u32,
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
        0,
        active,
    );
    sync_active_property(host, pos, was_active, active);
}

fn electric_item_capacity(id: &str) -> Option<u32> {
    Some(match id {
        "ic2:battery" | "ic2:re_battery" | "ic2:electric_wrench" | "ic2:electric_treetap"
        | "ic2:scanner" | "ic2:meter" | "ic2:wind_meter" => 10_000,
        "ic2:single_use_battery" => 1_000,
        "ic2:advanced_re_battery" | "ic2:energy_crystal" | "ic2:advanced_scanner" => 100_000,
        "ic2:lapotron_crystal" => 1_000_000,
        "ic2:drill" | "ic2:chainsaw" | "ic2:jetpack" | "ic2:electric_boat" => 30_000,
        "ic2:diamond_drill" => 60_000,
        "ic2:iridium_drill" => 120_000,
        "ic2:mining_laser" => 200_000,
        "ic2:nano_saber" | "ic2:nano_helmet" | "ic2:nano_chestplate" | "ic2:nano_leggings"
        | "ic2:nano_boots" => 100_000,
        "ic2:quantum_helmet" | "ic2:quantum_chestplate" | "ic2:quantum_leggings"
        | "ic2:quantum_boots" => 1_000_000,
        _ => return None,
    })
}

fn tick_chargepad(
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
    let mut budget_left = (spec.rate as u32).max(8);
    if energy > 0 {
        if let Some(players) = level.online_players(host) {
            for player in players {
                if energy == 0 {
                    break;
                }
                if !player.level(host).is_some_and(|l| l == level) {
                    continue;
                }
                let Some(ppos) = player.entity().position(host) else { continue };
                if (ppos[0] - pos[0] as f64).abs() > 1.6
                    || (ppos[2] - pos[2] as f64).abs() > 1.6
                    || ppos[1] < pos[1] as f64 - 1.0
                    || ppos[1] > pos[1] as f64 + 2.6
                {
                    continue;
                }
                let Some(slots) = player.inventory_slots(host) else { continue };
                for (slot, mut stack) in slots {
                    if energy == 0 {
                        break;
                    }
                    let Some(id) = item_id_of(host, stack.item()) else { continue };
                    let Some(cap) = electric_item_capacity(&id) else { continue };
                    let cur = stack_energy(&stack);
                    if cur >= cap {
                        continue;
                    }
                    let add = (cap - cur).min(energy).min(budget_left);
                    if add == 0 {
                        break;
                    }
                    if set_stack_energy(&mut stack, cur + add) {
                        if player.update_inventory_slot(host, slot, stack).is_ok() {
                            energy -= add;
                            budget_left -= add;
                            active = true;
                            changed = true;
                        }
                    }
                }
            }
        }
    }
    let progress = if spec.capacity > 0 {
        (energy.min(spec.capacity) * 1000 / spec.capacity).min(1000)
    } else {
        0
    };
    commit_extra(host, event, pos, bare, spec, was_active, progress, energy, active, &mut changed);
    changed
}

fn tick_luminator(
    host: &mut dyn ServerHost,
    event: &mut BlockEntityTickEvent<'_>,
    level: LevelRef,
    pos: [i32; 3],
    bare: &str,
    spec: &BlockSpec,
) -> bool {
    let mut changed = false;
    let mut energy = read_energy(&event.entity.nbt);
    let was_active = state_prop(host, level, pos, "active").as_deref() == Some("true");
    let active = if energy >= 1 {
        energy -= 1;
        true
    } else {
        false
    };
    let progress = if spec.capacity > 0 {
        (energy.min(spec.capacity) * 1000 / spec.capacity).min(1000)
    } else {
        0
    };
    commit_extra(host, event, pos, bare, spec, was_active, progress, energy, active, &mut changed);
    changed
}

fn find_other_teleporter(
    host: &dyn ServerHost,
    level: LevelRef,
    pos: [i32; 3],
) -> Option<[i32; 3]> {
    let min = [pos[0] - 32, pos[1] - 16, pos[2] - 32];
    let max = [pos[0] + 33, pos[1] + 17, pos[2] + 33];
    let list = level.block_entities(host, min, max)?;
    let mut best: Option<([i32; 3], i64)> = None;
    for be in list {
        if be.id != "ic2:machine" || be.pos == pos {
            continue;
        }
        if bare_at(host, level, be.pos).as_deref() != Some("teleporter") {
            continue;
        }
        let dx = (be.pos[0] - pos[0]) as i64;
        let dy = (be.pos[1] - pos[1]) as i64;
        let dz = (be.pos[2] - pos[2]) as i64;
        let d2 = dx * dx + dy * dy + dz * dz;
        if best.map_or(true, |(_, bd)| d2 < bd) {
            best = Some((be.pos, d2));
        }
    }
    best.map(|(p, _)| p)
}

fn tick_teleporter(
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
    let mut cooldown = read_int(&event.entity.nbt, "cooldown").max(0);
    let mut active = false;
    if cooldown > 0 {
        cooldown -= 1;
        changed |= write_int(&mut event.entity.nbt, "cooldown", cooldown);
    } else if energy >= 100 {
        if let Some(players) = level.online_players(host) {
            let mut teleported = false;
            for player in players {
                if !player.level(host).is_some_and(|l| l == level) {
                    continue;
                }
                let Some(ppos) = player.entity().position(host) else { continue };
                if (ppos[0] - pos[0] as f64 - 0.5).abs() > 0.9
                    || (ppos[2] - pos[2] as f64 - 0.5).abs() > 0.9
                    || ppos[1] < pos[1] as f64 - 0.2
                    || ppos[1] > pos[1] as f64 + 1.6
                {
                    continue;
                }
                let Some(dest) = find_other_teleporter(host, level, pos) else { continue };
                let dx = (dest[0] - pos[0]) as f64;
                let dy = (dest[1] - pos[1]) as f64;
                let dz = (dest[2] - pos[2]) as f64;
                let dist = (dx * dx + dy * dy + dz * dz).sqrt().ceil() as u32;
                let cost = 500 + dist * 20;
                if energy < cost {
                    continue;
                }
                let target = [dest[0] as f64 + 0.5, dest[1] as f64 + 1.05, dest[2] as f64 + 0.5];
                if player.entity().teleport_to(host, target, None) {
                    energy -= cost;
                    cooldown = 80;
                    changed = true;
                    changed |= write_int(&mut event.entity.nbt, "cooldown", cooldown);
                    active = true;
                    teleported = true;
                    if let Some(be) = host.block_entity(level, dest) {
                        if let Some(mut data) = be.data(host) {
                            data.insert("cooldown".into(), Tag::Int(80));
                            let _ = be.merge_data(host, data);
                        }
                    }
                }
                if teleported {
                    break;
                }
            }
        }
    }
    let progress = if spec.capacity > 0 {
        (read_energy(&event.entity.nbt).min(spec.capacity) * 1000 / spec.capacity).min(1000)
    } else {
        0
    };
    commit_extra(host, event, pos, bare, spec, was_active, progress, energy, active, &mut changed);
    changed
}

fn tick_tesla(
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
    let now = level.game_time(host).unwrap_or(0);
    let last = read_int(&event.entity.nbt, "last_pulse") as i64;
    if energy >= 10 && (now - last).abs() >= 10 {
        let min = [pos[0] as f64 - 4.0, pos[1] as f64 - 2.0, pos[2] as f64 - 4.0];
        let max = [pos[0] as f64 + 5.0, pos[1] as f64 + 5.0, pos[2] as f64 + 5.0];
        let mut hit = false;
        if let Some(entities) = level.entities_in(host, min, max) {
            for entity in entities {
                let Some(kind) = entity.kind(host) else { continue };
                let Some(cat) = kind.category(host) else { continue };
                if !matches!(cat, MobCategory::Monster | MobCategory::Creature) {
                    continue;
                }
                if entity.is_alive(host) == Some(false) {
                    continue;
                }
                if entity.hurt(host, "minecraft:magic", 4.0, None, None) == Some(true) {
                    hit = true;
                }
            }
        }
        if hit {
            energy -= 10;
            active = true;
            changed = true;
        }
        changed |= write_int(&mut event.entity.nbt, "last_pulse", now as i32);
    }
    let progress = if spec.capacity > 0 {
        (read_energy(&event.entity.nbt).min(spec.capacity) * 1000 / spec.capacity).min(1000)
    } else {
        0
    };
    commit_extra(host, event, pos, bare, spec, was_active, progress, energy, active, &mut changed);
    changed
}

fn terraform_target(blueprint: &str, block: &str, rel_y: i32) -> Option<&'static str> {
    match blueprint {
        "ic2:cultivation_tfbp" => match block {
            "minecraft:sand" => Some("minecraft:dirt"),
            "minecraft:dirt" | "minecraft:coarse_dirt" | "minecraft:rooted_dirt" => Some("minecraft:grass_block"),
            _ => None,
        },
        "ic2:desertification_tfbp" => match block {
            "minecraft:grass_block" | "minecraft:dirt" | "minecraft:coarse_dirt" => Some("minecraft:sand"),
            _ => None,
        },
        "ic2:irrigation_tfbp" => match block {
            "minecraft:sand" | "minecraft:dirt" | "minecraft:coarse_dirt" => Some("minecraft:farmland"),
            _ => None,
        },
        "ic2:chilling_tfbp" => match block {
            "minecraft:water" => Some("minecraft:ice"),
            "minecraft:grass_block" | "minecraft:dirt" | "minecraft:sand" => Some("minecraft:snow_block"),
            _ => None,
        },
        "ic2:mushroom_tfbp" => match block {
            "minecraft:grass_block" | "minecraft:dirt" | "minecraft:coarse_dirt" => Some("minecraft:mycelium"),
            _ => None,
        },
        "ic2:flatification_tfbp" => {
            if rel_y > 0 && block != "minecraft:air" && !block.starts_with("ic2:") && block != "minecraft:bedrock" {
                Some("minecraft:air")
            } else if rel_y <= 0 && block == "minecraft:air" {
                Some("minecraft:dirt")
            } else {
                None
            }
        }
        _ => None,
    }
}

fn tick_terraformer(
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
    let blueprint = slot_item_id(host, &event.entity.items, 0);
    if let Some(bp) = blueprint.as_deref() {
        if energy >= 10 && bp.ends_with("_tfbp") {
            active = true;
            let now = level.game_time(host).unwrap_or(0);
            let last = read_int(&event.entity.nbt, "last_op") as i64;
            if (now - last).abs() >= 10 {
                let mut cursor = read_int(&event.entity.nbt, "cursor").max(0) as u32;
                let mut done = false;
                for _ in 0..24 {
                    let h = cursor.wrapping_mul(2654435761).wrapping_add(seed(level, host, pos, 7));
                    cursor = cursor.wrapping_add(1);
                    let dx = (h % 9) as i32 - 4;
                    let dz = ((h / 9) % 9) as i32 - 4;
                    let dy = ((h / 81) % 5) as i32 - 2;
                    if dx == 0 && dy == 0 && dz == 0 {
                        continue;
                    }
                    let tpos = [pos[0] + dx, pos[1] + dy, pos[2] + dz];
                    let Some(st) = state_string_at(host, level, tpos) else { continue };
                    let id = st.split(['[', '{']).next().unwrap_or(&st);
                    if let Some(to) = terraform_target(bp, id, dy) {
                        if set_block_id(host, level, tpos, to) {
                            energy -= 10;
                            active = true;
                            changed = true;
                            done = true;
                            changed |= write_int(&mut event.entity.nbt, "last_op", now as i32);
                            break;
                        }
                    }
                }
                changed |= write_int(&mut event.entity.nbt, "cursor", cursor as i32);
                let _ = done;
            }
        }
    }
    let progress = if spec.capacity > 0 {
        (energy.min(spec.capacity) * 1000 / spec.capacity).min(1000)
    } else {
        0
    };
    commit_extra(host, event, pos, bare, spec, was_active, progress, energy, active, &mut changed);
    changed
}

pub fn tick_storage_extra(
    host: &mut dyn ServerHost,
    event: &mut BlockEntityTickEvent<'_>,
    level: LevelRef,
    pos: [i32; 3],
    bare: &str,
    spec: &BlockSpec,
) -> Option<bool> {
    match bare {
        "luminator_flat" => Some(tick_luminator(host, event, level, pos, bare, spec)),
        "teleporter" => Some(tick_teleporter(host, event, level, pos, bare, spec)),
        "tesla_coil" => Some(tick_tesla(host, event, level, pos, bare, spec)),
        "terraformer" => Some(tick_terraformer(host, event, level, pos, bare, spec)),
        _ if bare.contains("chargepad") => Some(tick_chargepad(host, event, level, pos, bare, spec)),
        _ => None,
    }
}
