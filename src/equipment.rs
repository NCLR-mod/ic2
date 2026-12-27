//! Electric tools, jetpack / nano / quantum armour behaviour, electric wrench
//! rotations & dismantling and the electric treetap.

use crate::machine::*;
use crate::machine_blocks::*;
use mod_api::*;

fn item_id(host: &dyn ServerHost, stack: &ItemStack) -> Option<String> {
    item_id_of(host, stack.item())
}

fn consume_tool_energy(host: &mut dyn ServerHost, player: PlayerRef, wanted: &str, amount: u32) -> bool {
    let Some(slots) = player.inventory_slots(host) else { return false };
    for (slot, mut stack) in slots {
        if item_id(host, &stack).as_deref() != Some(wanted) { continue; }
        let cur = stack_energy(&stack);
        if cur < amount { continue; }
        if set_stack_energy(&mut stack, cur - amount) && player.update_inventory_slot(host, slot, stack).is_ok() {
            return true;
        }
    }
    false
}

fn energy_of_equipment(host: &dyn ServerHost, living: LivingRef, slot: EquipmentSlot) -> Option<(String, u32)> {
    let st = living.equipment(host, slot)?;
    let id = item_id_of(host, st.item())?;
    Some((id, stack_energy(&st)))
}

fn drain_equipment(host: &mut dyn ServerHost, living: LivingRef, slot: EquipmentSlot, amount: u32) -> bool {
    let Some(st) = living.equipment(host, slot) else { return false };
    let cur = stack_energy(&st);
    if cur < amount { return false; }
    let mut ns = st;
    if !set_stack_energy(&mut ns, cur - amount) { return false; }
    living.set_equipment(host, slot, Some(ns)).is_ok()
}

/// Called for every player on the server after its tick.
pub fn on_player_tick(host: &mut dyn ServerHost, player: PlayerRef) {
    let pe = player.entity();
    let Some(level) = pe.level(host) else { return };
    if pe.is_alive(host) != Some(true) { return; }
    let Some(living) = host.living(pe) else { return };
    let Some(vel) = pe.velocity(host) else { return };
    let on_ground = pe.on_ground(host).unwrap_or(true);
    let jumping = living.is_jumping(host).unwrap_or(false);

    // --- Chest: jetpack thrust / quantum armour flight & hover ---
    if let Some((chest_id, chest_eu)) = energy_of_equipment(host, living, EquipmentSlot::Chest) {
        if !on_ground && chest_eu >= 1 {
            if chest_id == "ic2:jetpack" || chest_id == "ic2:jetpack_electric" {
                if jumping || vel[1] < -0.18 {
                    let mut nv = vel;
                    if jumping {
                        nv[1] = (vel[1] + 0.18).min(0.42);
                    } else if vel[1] < -0.18 {
                        // Slow descent while the jetpack is running.
                        nv[1] = (vel[1] * 0.55).max(-0.22);
                    }
                    if pe.set_velocity(host, nv) && drain_equipment(host, living, EquipmentSlot::Chest, 1) {
                        if let Some(p) = pe.position(host) {
                            let _ = level.play_sound(host, "ic2:item.battery.use", p, SoundSource::Players, 0.25, 1.2);
                        }
                    }
                }
            } else if chest_id == "ic2:quantum_chestplate" {
                // Creative-like quantum flight: hold jump to rise, hover otherwise.
                let mut nv = vel;
                if jumping {
                    nv[1] = (vel[1] + 0.16).min(0.45);
                } else if vel[1] < -0.08 {
                    nv[1] = -0.03;
                }
                if pe.set_velocity(host, nv) && drain_equipment(host, living, EquipmentSlot::Chest, 1) {
                    let _ = level.play_sound(host, "ic2:item.battery.use", [0.0, 0.0, 0.0], SoundSource::Players, 0.25, 1.4);
                }
            }
        } else if !on_ground && (chest_id == "ic2:quantum_chestplate" || chest_id == "ic2:jetpack") && chest_eu > 0 {
            // Keep a little brake for both while falling even without holding jump.
            if vel[1] < -0.6 {
                let mut nv = vel;
                nv[1] = -0.6;
                let _ = pe.set_velocity(host, nv);
            }
        }
    }

    // --- Feet: quantum boots slow descent to prevent fall damage ---
    if !on_ground && vel[1] < -0.05 {
        if let Some((boots_id, boots_eu)) = energy_of_equipment(host, living, EquipmentSlot::Feet) {
            if boots_id == "ic2:quantum_boots" && boots_eu >= 1 {
                let mut nv = vel;
                nv[1] = (vel[1] * 0.35).max(-0.35);
                if pe.set_velocity(host, nv) {
                    drain_equipment(host, living, EquipmentSlot::Feet, 1);
                }
            }
        }
    }

    // --- Head: quantum helmet underwater air + night vision help ---
    if let Some((helmet_id, helmet_eu)) = energy_of_equipment(host, living, EquipmentSlot::Head) {
        if helmet_id == "ic2:quantum_helmet" || helmet_id == "ic2:nano_helmet" {
            let air = pe.air_supply(host).unwrap_or(300);
            let max_air = pe.max_air_supply(host).unwrap_or(300);
            if air < max_air && helmet_eu >= 1 {
                let _ = pe.set_air_supply(host, max_air);
                drain_equipment(host, living, EquipmentSlot::Head, 1);
            }
        }
    }

    // --- Held electric tools: passive energy use (drill/chainsaw/laser/sabre) ---
    if let Some((hand_id, hand_eu)) = energy_of_equipment(host, living, EquipmentSlot::MainHand) {
        if matches!(hand_id.as_str(), "ic2:drill" | "ic2:diamond_drill" | "ic2:iridium_drill" | "ic2:chainsaw" | "ic2:mining_laser" | "ic2:nano_saber") {
            // Consume 1 EU every 20 ticks for an active held tool so it cannot
            // be kept on indefinitely without charge; actual block breaks are
            // accelerated through the tool's attack/mining attributes.
            if hand_eu == 0 {
                let mut ns = match living.equipment(host, EquipmentSlot::MainHand) { Some(s) => s, None => return };
                let _ = set_stack_energy(&mut ns, 0);
            } else if level.game_time(host).unwrap_or(0) % 20 == 0 {
                drain_equipment(host, living, EquipmentSlot::MainHand, 1);
            }
        }
    }
    let _ = &pe;
}

/// Right-click block: electric wrench (rotate / sneak-dismantle), electric
/// treetap (rubber wood -> sticky resin). Returns Cancel when handled.
pub fn on_right_click_block(host: HostSide<'_>, event: &mut RightClickBlockEvent<'_>) -> Flow {
    let HostSide::Server(host) = host else { return Flow::Continue };
    let click = event.click;
    let Some(stack) = click.stack else { return Flow::Continue };
    let Some(tool_id) = item_id(host, stack) else { return Flow::Continue };
    let Some(player) = host.player(click.player) else { return Flow::Continue };
    let Some(level) = player.entity().level(host) else { return Flow::Continue };
    let pos = click.pos;
    // Planting a seed on crop sticks.
    if crate::crops::try_plant(host, player, level, pos, &tool_id) {
        return Flow::Cancel;
    }
    match tool_id.as_str() {
        "ic2:electric_wrench" => {
            let Some(bare) = bare_at(host, level, pos) else { return Flow::Continue };
            let Some(spec) = spec_for(&bare) else { return Flow::Continue };
            if player.entity().pose(host) == Some("sneaking") {
                // Dismantle: drops the machine item itself.
                if !consume_tool_energy(host, player, "ic2:electric_wrench", 100) {
                    return Flow::Continue;
                }
                let _ = set_block_id(host, level, pos, "minecraft:air");
                if let Some(key) = host.item_key(&Identifier::parse(&format!("ic2:{bare}")).unwrap_or_else(|_| Identifier::parse("ic2:machine").unwrap())) {
                    if let Some(item) = ItemStack::new(key, 1) {
                        let _ = player.give_stack(host, item);
                    }
                }
                let _ = level.play_sound(host, "ic2:item.wrench.use", [pos[0] as f64 + 0.5, pos[1] as f64 + 0.5, pos[2] as f64 + 0.5], SoundSource::Blocks, 0.8, 1.0);
                let _ = spec;
                return Flow::Cancel;
            }
            // Rotate the machine's facing property.
            if consume_tool_energy(host, player, "ic2:electric_wrench", 10) {
                let cur = state_prop(host, level, pos, "facing").unwrap_or_else(|| "north".to_owned());
                let next = match cur.as_str() {
                    "north" => "east", "east" => "south", "south" => "west", "west" => "north",
                    "up" => "down", "down" => "up", _ => "north",
                };
                let _ = host.set_block_property(pos, "facing", next);
                let _ = level.play_sound(host, "ic2:item.wrench.use", [pos[0] as f64 + 0.5, pos[1] as f64 + 0.5, pos[2] as f64 + 0.5], SoundSource::Blocks, 0.8, 1.0);
                return Flow::Cancel;
            }
        }
        "ic2:electric_treetap" | "ic2:treetap" => {
            let Some(bare) = bare_at(host, level, pos) else { return Flow::Continue };
            if bare == "rubber_log" || bare == "rubber_wood" {
                if tool_id == "ic2:electric_treetap" && !consume_tool_energy(host, player, &tool_id, 10) {
                    return Flow::Continue;
                }
                // Harvest sticky resin and strip the log face.
                let _ = set_block_id(host, level, pos, if bare == "rubber_log" { "ic2:stripped_rubber_log" } else { "ic2:stripped_rubber_wood" });
                if let Some(key) = key_for(host, "ic2:resin") {
                    if let Some(item) = ItemStack::new(key, 1) {
                        let _ = player.give_stack(host, item);
                    }
                }
                let _ = level.play_sound(host, "ic2:item.treetap.use", [pos[0] as f64 + 0.5, pos[1] as f64 + 0.5, pos[2] as f64 + 0.5], SoundSource::Blocks, 0.8, 1.0);
                return Flow::Cancel;
            }
        }
        "ic2:mining_laser" | "ic2:drill" | "ic2:diamond_drill" | "ic2:iridium_drill" | "ic2:chainsaw" => {
            // Tool use on a block: use the wrench-like fallback? Do nothing here
            // (block breaking is handled by the mining speed attributes).
        }
        _ => {}
    }
    Flow::Continue
}
