//! Shared IC2 machine helpers, block-entity dispatch and custom screens.

use crate::fluid;
use crate::machine_blocks::*;
use mod_api::*;
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

pub const MAX_HEAT: u32 = 5000;

fn item_keys() -> &'static Mutex<HashMap<String, Option<ItemKey>>> {
    static CACHE: OnceLock<Mutex<HashMap<String, Option<ItemKey>>>> = OnceLock::new();
    CACHE.get_or_init(Default::default)
}

fn tag_keys() -> &'static Mutex<HashMap<String, Option<TagKey>>> {
    static CACHE: OnceLock<Mutex<HashMap<String, Option<TagKey>>>> = OnceLock::new();
    CACHE.get_or_init(Default::default)
}

pub fn key_for(host: &dyn ServerHost, id: &str) -> Option<ItemKey> {
    if let Some(found) = item_keys().lock().unwrap_or_else(|e| e.into_inner()).get(id) {
        return *found;
    }
    let key = Identifier::parse(id).ok().and_then(|i| host.item_key(&i));
    item_keys()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .insert(id.to_owned(), key);
    key
}

pub fn tag_key(host: &dyn ServerHost, name: &str) -> Option<TagKey> {
    if let Some(found) = tag_keys().lock().unwrap_or_else(|e| e.into_inner()).get(name) {
        return *found;
    }
    let key = Identifier::parse(name)
        .ok()
        .and_then(|i| host.tags().key(&i));
    tag_keys()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .insert(name.to_owned(), key);
    key
}

pub fn spec_for(bare: &str) -> Option<&'static BlockSpec> {
    BLOCK_SPECS.iter().find(|s| s.name == bare)
}

pub fn block_bare(state_name: &str) -> Option<String> {
    let id = state_name.split(['[', '{']).next().unwrap_or(state_name);
    id.strip_prefix("ic2:").map(|s| s.to_owned())
}

pub fn read_energy(nbt: &Compound) -> u32 {
    match nbt.get(&"energy".into()) {
        Some(Tag::Int(v)) if *v > 0 => *v as u32,
        _ => 0,
    }
}

pub fn write_energy(nbt: &mut Compound, energy: u32) -> bool {
    let value = energy.min(i32::MAX as u32) as i32;
    let old = match nbt.get(&"energy".into()) {
        Some(Tag::Int(v)) => *v,
        _ => -1,
    };
    if old == value {
        return false;
    }
    nbt.insert("energy".into(), Tag::Int(value));
    true
}

pub fn read_int(nbt: &Compound, key: &str) -> i32 {
    match nbt.get(&key.into()) {
        Some(Tag::Int(v)) => *v,
        _ => 0,
    }
}

pub fn write_int(nbt: &mut Compound, key: &str, value: i32) -> bool {
    let old = match nbt.get(&key.into()) {
        Some(Tag::Int(v)) => Some(*v),
        _ => None,
    };
    if old == Some(value) {
        return false;
    }
    nbt.insert(key.into(), Tag::Int(value));
    true
}

pub fn read_string(nbt: &Compound, key: &str) -> Option<String> {
    match nbt.get(&key.into()) {
        Some(Tag::String(s)) => Some(s.to_string_lossy()),
        _ => None,
    }
}

pub fn write_string(nbt: &mut Compound, key: &str, value: &str) -> bool {
    let old = read_string(nbt, key);
    if old.as_deref() == Some(value) {
        return false;
    }
    nbt.insert(key.into(), Tag::String(value.into()));
    true
}

pub fn offset(pos: [i32; 3], dir: Direction) -> [i32; 3] {
    let n = dir.normal();
    [pos[0] + n[0], pos[1] + n[1], pos[2] + n[2]]
}

pub fn bare_at(host: &dyn ServerHost, level: LevelRef, pos: [i32; 3]) -> Option<String> {
    let state = level.block_state(host, pos)?;
    let name = host.block_state_string(state)?;
    block_bare(&name)
}

pub fn state_string_at(host: &dyn ServerHost, level: LevelRef, pos: [i32; 3]) -> Option<String> {
    let state = level.block_state(host, pos)?;
    host.block_state_string(state)
}

pub fn state_prop(host: &dyn ServerHost, level: LevelRef, pos: [i32; 3], key: &str) -> Option<String> {
    let state = state_string_at(host, level, pos)?;
    let props = state.split_once("[")?.1;
    let props = props.strip_suffix("]").unwrap_or(props);
    for part in props.split(',') {
        if let Some((k, v)) = part.split_once('=') {
            if k.trim() == key {
                return Some(v.trim().to_owned());
            }
        }
    }
    None
}

pub fn facing_normal_at(host: &dyn ServerHost, level: LevelRef, pos: [i32; 3]) -> Option<[i32; 3]> {
    let name = state_prop(host, level, pos, "facing")?;
    Some(match name.as_str() {
        "north" => [0, 0, -1],
        "south" => [0, 0, 1],
        "east" => [1, 0, 0],
        "west" => [-1, 0, 0],
        "up" => [0, 1, 0],
        "down" => [0, -1, 0],
        _ => return None,
    })
}

pub fn facing_at(host: &dyn ServerHost, level: LevelRef, pos: [i32; 3]) -> Option<Direction> {
    let name = state_prop(host, level, pos, "facing")?;
    match name.as_str() {
        "north" => Some(Direction::North),
        "south" => Some(Direction::South),
        "east" => Some(Direction::East),
        "west" => Some(Direction::West),
        "up" => Some(Direction::Up),
        "down" => Some(Direction::Down),
        _ => None,
    }
}

pub fn set_block_id(
    host: &mut dyn ServerHost,
    level: LevelRef,
    pos: [i32; 3],
    id: &str,
) -> bool {
    let Some(key) = host.block_key(id) else { return false };
    let Ok(state) = BlockState::of(&host.block_states(), key, &[]) else { return false };
    matches!(level.set_block(host, pos, state, BlockUpdateFlags::KNOWN_SHAPE), Ok(true))
}

fn custom_data_of(stack: &ItemStack) -> Compound {
    if let Some(c) = stack.components() {
        if let Some(Tag::Compound(cd)) = c.as_nbt().get(&"minecraft:custom_data".into()) {
            return cd.clone();
        }
    }
    Compound::new()
}

pub fn stack_energy(stack: &ItemStack) -> u32 {
    match custom_data_of(stack).get(&"energy".into()) {
        Some(Tag::Int(v)) if *v > 0 => *v as u32,
        _ => 0,
    }
}

pub fn set_stack_energy(stack: &mut ItemStack, energy: u32) -> bool {
    let old = stack_energy(stack);
    let value = energy.min(i32::MAX as u32);
    if old == value {
        return false;
    }
    let mut cd = custom_data_of(stack);
    cd.insert("energy".into(), Tag::Int(value as i32));
    let mut patch = Compound::new();
    patch.insert("minecraft:custom_data".into(), Tag::Compound(cd));
    stack.apply_components(&patch).is_ok()
}

pub fn stack_custom_int(stack: &ItemStack, key: &str) -> i32 {
    match custom_data_of(stack).get(&key.into()) {
        Some(Tag::Int(v)) => *v,
        _ => 0,
    }
}

pub fn set_stack_custom_int(stack: &mut ItemStack, key: &str, value: i32) -> bool {
    let mut cd = custom_data_of(stack);
    if let Some(Tag::Int(old)) = cd.get(&key.into()) {
        if *old == value {
            return false;
        }
    }
    cd.insert(key.into(), Tag::Int(value));
    let mut patch = Compound::new();
    patch.insert("minecraft:custom_data".into(), Tag::Compound(cd));
    stack.apply_components(&patch).is_ok()
}

pub fn container_slots(bare: &str) -> usize {
    match bare {
        "wooden_storage_box" => 9,
        "iron_storage_box" => 18,
        "bronze_storage_box" => 27,
        "steel_storage_box" => 36,
        "iridium_storage_box" => 45,
        _ => 5,
    }
}

pub fn neighbor_nbt(host: &dyn ServerHost, level: LevelRef, pos: [i32; 3]) -> Option<Compound> {
    let be = host.block_entity(level, pos)?;
    be.data(host)
}

pub fn pull_energy(
    host: &mut dyn ServerHost,
    cap: &Capability<dyn EnergyHandler>,
    want: u32,
) -> u32 {
    host.transaction(|h, tx| Ok::<u32, ()>(cap.extract(h, tx, want)))
        .unwrap_or(0)
}

pub fn push_energy(
    host: &mut dyn ServerHost,
    cap: &Capability<dyn EnergyHandler>,
    want: u32,
) -> u32 {
    host.transaction(|h, tx| Ok::<u32, ()>(cap.insert(h, tx, want)))
        .unwrap_or(0)
}

/// Capacity of the block's internal fluid tank (0 = no tank).
pub fn tank_capacity(bare: &str) -> u32 {
    match bare {
        "iridium_tank" => 128_000,
        "steel_tank" => 64_000,
        "iron_tank" => 32_000,
        "bronze_tank" => 16_000,
        "tank" => 8_000,
        "ore_washing_plant" | "fluid_bottler" | "fluid_distributor"
        | "weighted_fluid_distributor" | "fluid_regulator" | "pump"
        | "steam_repressurizer" | "liquid_heat_exchanger" | "canner"
        | "solid_canner" | "classic_canner" | "steam_generator" => 8_000,
        "cropmatron" | "classic_cropmatron" | "crop_harvester" | "fermenter"
        | "electrolyzer" | "classic_electrolyzer" | "solar_distiller"
        | "reactor_fluid_port" => 4_000,
        _ => 0,
    }
}

/// Fluid filter for blocks limited to one fluid.
pub fn tank_filter(bare: &str) -> Option<&'static str> {
    match bare {
        "ore_washing_plant" | "cropmatron" | "classic_cropmatron" | "crop_harvester"
        | "fermenter" | "electrolyzer" | "classic_electrolyzer"
        | "steam_generator" | "steam_repressurizer" | "solar_distiller"
        | "reactor_fluid_port" => Some("minecraft:water"),
        _ => None,
    }
}

pub fn is_tank_block(bare: &str) -> bool {
    matches!(bare, "tank" | "iron_tank" | "bronze_tank" | "steel_tank" | "iridium_tank")
}

pub fn is_plain_container(bare: &str) -> bool {
    bare.contains("storage_box") || bare == "item_buffer" || bare.starts_with("reactor_")
}

/// Write the 12 menu data slots (progress, EU, capacity, kind, mode, active and tank).
pub fn write_gui(
    data: &mut Vec<i32>,
    nbt: &Compound,
    bare: &str,
    spec: &BlockSpec,
    progress: u32,
    energy: u32,
    mode: u8,
    active: bool,
) -> bool {
    let cap = tank_capacity(bare);
    let (_, fluid_amount) = if cap > 0 { fluid::read_tank(nbt, 0) } else { (None, 0) };
    let mut new = data.clone();
    new.resize(12, 0);
    new[0] = progress.min(1000) as i32;
    new[1] = (energy & 0xffff) as i32;
    new[2] = ((energy >> 16) & 0xffff) as i32;
    new[3] = (spec.capacity & 0xffff) as i32;
    new[4] = ((spec.capacity >> 16) & 0xffff) as i32;
    new[5] = spec.kind as i32;
    new[6] = mode as i32;
    new[7] = if active { 1 } else { 0 };
    new[8] = (fluid_amount & 0xffff) as i32;
    new[9] = ((fluid_amount >> 16) & 0xffff) as i32;
    new[10] = (cap & 0xffff) as i32;
    new[11] = ((cap >> 16) & 0xffff) as i32;
    if *data == new {
        false
    } else {
        *data = new;
        true
    }
}

pub fn combine_u32(lo: i32, hi: i32) -> u32 {
    ((lo as u32) & 0xffff) | (((hi as u32) & 0xffff) << 16)
}

/// Heat available from adjacent heat generators (stored in their block entity NBT).
pub fn available_heat(host: &dyn ServerHost, level: LevelRef, pos: [i32; 3]) -> u32 {
    let mut total = 0u32;
    for dir in Direction::ALL {
        let npos = offset(pos, dir);
        let Some(nbare) = bare_at(host, level, npos) else { continue };
        if !nbare.contains("heat_generator") {
            continue;
        }
        let stored = neighbor_nbt(host, level, npos)
            .map(|n| read_int(&n, "heat").max(0) as u32)
            .unwrap_or(0);
        let fallback = if nbare == "fluid_heat_generator" {
            3000
        } else {
            1000
        };
        total = total.saturating_add(if stored > 0 { stored } else { fallback });
    }
    total.min(u32::MAX as u32)
}

pub fn insert_item(
    host: &dyn ServerHost,
    items: &mut Vec<Option<ItemStack>>,
    start: usize,
    key: ItemKey,
    mut count: u32,
) -> u32 {
    let original = count;
    let max = host.max_stack_size(key).unwrap_or(64).max(1) as u32;
    for idx in start..items.len() {
        if count == 0 {
            break;
        }
        match items[idx].as_mut() {
            Some(stack) if stack.item() == key && stack.count() < max => {
                let add = (max - stack.count()).min(count);
                if stack.set_count(stack.count() + add).is_ok() {
                    count -= add;
                }
            }
            None => {
                let add = max.min(count);
                if let Some(stack) = ItemStack::new(key, add) {
                    items[idx] = Some(stack);
                    count -= add;
                }
            }
            _ => {}
        }
    }
    original - count
}

pub fn insert_item_id(
    host: &dyn ServerHost,
    items: &mut Vec<Option<ItemStack>>,
    start: usize,
    id: &str,
    count: u32,
) -> u32 {
    match key_for(host, id) {
        Some(key) => insert_item(host, items, start, key, count),
        None => 0,
    }
}

pub fn take_from_slot(items: &mut [Option<ItemStack>], slot: usize, count: u32) -> u32 {
    let Some(Some(stack)) = items.get_mut(slot) else { return 0 };
    let held = stack.count();
    let take = held.min(count);
    if take == 0 {
        return 0;
    }
    let left = held - take;
    if left == 0 {
        items[slot] = None;
    } else {
        let _ = stack.set_count(left);
    }
    take
}

fn reverse_items() -> &'static Mutex<Option<HashMap<ItemKey, String>>> {
    static CACHE: OnceLock<Mutex<Option<HashMap<ItemKey, String>>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(None))
}

fn reverse_fluids() -> &'static Mutex<Option<HashMap<FluidKey, String>>> {
    static CACHE: OnceLock<Mutex<Option<HashMap<FluidKey, String>>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(None))
}

pub fn item_id_of(host: &dyn ServerHost, key: ItemKey) -> Option<String> {
    let mut guard = reverse_items().lock().unwrap_or_else(|e| e.into_inner());
    if guard.is_none() {
        let mut map = HashMap::new();
        if let Some(entries) = host.registry_entries("minecraft:item") {
            for ident in entries {
                let id = ident.to_string();
                if let Some(k) = host.item_key(&ident) {
                    map.insert(k, id);
                }
            }
        }
        if map.is_empty() {
            return None;
        }
        *guard = Some(map);
    }
    guard.as_ref().and_then(|m| m.get(&key).cloned())
}

pub fn fluid_id_of(host: &dyn ServerHost, key: FluidKey) -> Option<String> {
    let mut guard = reverse_fluids().lock().unwrap_or_else(|e| e.into_inner());
    if guard.is_none() {
        let mut map = HashMap::new();
        if let Some(entries) = host.registry_entries("minecraft:fluid") {
            for ident in entries {
                let id = ident.to_string();
                if let Some(k) = host.fluid_key(&id) {
                    map.insert(k, id);
                }
            }
        }
        if map.is_empty() {
            return None;
        }
        *guard = Some(map);
    }
    guard.as_ref().and_then(|m| m.get(&key).cloned())
}

pub fn slot_item_id(host: &dyn ServerHost, items: &[Option<ItemStack>], slot: usize) -> Option<String> {
    let stack = items.get(slot)?.as_ref()?;
    item_id_of(host, stack.item())
}

pub fn seed(level: LevelRef, host: &dyn ServerHost, pos: [i32; 3], extra: u32) -> u32 {
    let t = level.game_time(host).unwrap_or(0) as u32;
    t.wrapping_mul(1103515245)
        .wrapping_add(pos[0] as u32)
        .wrapping_add(pos[1] as u32 * 31)
        .wrapping_add(pos[2] as u32 * 17)
        .wrapping_add(extra)
}

pub fn sync_active_property(
    host: &mut dyn ServerHost,
    pos: [i32; 3],
    was_active: bool,
    active: bool,
) {
    if was_active != active {
        host.set_block_property(pos, "active", if active { "true" } else { "false" });
    }
}

#[derive(Default)]
pub struct MachinePart;

#[mod_api::horizon_part]
impl BlockPart for MachinePart {}

#[mod_api::horizon_part]
impl BlockEntityPart for MachinePart {
    fn block_entity_ticks(&self, _host: &dyn Host, event: &mut BlockEntityTicksEvent<'_>) {
        event.ticks = true;
    }

    fn block_entity_tick(&self, host: &mut dyn ServerHost, event: &mut BlockEntityTickEvent<'_>) {
        let pos = event.pos;
        let mut found: Option<(LevelRef, String)> = None;
        for level in host.levels().list_levels() {
            let Some(state) = level.block_state(host, pos) else { continue };
            let Some(name) = host.block_state_string(state) else { continue };
            let Some(bare) = block_bare(&name) else { continue };
            if spec_for(&bare).is_none() {
                continue;
            }
            if host.block_entity(level, pos).is_none()
                && host.block_entity_identity(level, pos).is_some()
            {
                found = Some((level, bare));
                break;
            }
            if found.is_none() {
                found = Some((level, bare));
            }
        }
        let Some((level, bare)) = found else {
            *event.reply = BlockEntityTickReply::Unchanged;
            return;
        };
        let Some(spec) = spec_for(&bare) else {
            *event.reply = BlockEntityTickReply::Unchanged;
            return;
        };
        let changed = match spec.kind {
            K_CABLE => crate::storage::tick_cable(host, event, level, pos, spec),
            K_GENERATOR => crate::generators::tick(host, event, level, pos, &bare, spec),
            K_STORAGE => crate::storage::tick(host, event, level, pos, &bare, spec),
            _ => crate::processing::tick(host, event, level, pos, &bare, spec),
        };
        if !changed {
            *event.reply = BlockEntityTickReply::Unchanged;
        }
        // Ambient machine / generator loop, rate-limited to once every 40 ticks.
        if event.entity.data.get(7).copied().unwrap_or(0) != 0 {
            if true {
                if level.game_time(host).unwrap_or(0).rem_euclid(40) == 0 {
                    let sound = match bare.as_str() {
                        "macerator" | "advanced_macerator" => Some("ic2:machine.macerator.operate"),
                        "compressor" => Some("ic2:machine.compressor.operate"),
                        "extractor" => Some("ic2:machine.extractor.operate"),
                        "recycler" => Some("ic2:machine.recycler.operate"),
                        "electric_furnace" => Some("ic2:machine.furnace.electric.loop"),
                        "induction_furnace" => Some("ic2:machine.furnace.induction.loop"),
                        b if b.contains("generator") => Some("ic2:generator.generator.loop"),
                        "nuclear_reactor" | "nuke" | "classic_nuke" => Some("ic2:generator.nuclear.loop"),
                        _ => None,
                    };
                    if let Some(snd) = sound {
                        let _ = level.play_sound(
                            host,
                            snd,
                            [pos[0] as f64 + 0.5, pos[1] as f64 + 0.5, pos[2] as f64 + 0.5],
                            SoundSource::Blocks,
                            0.4,
                            1.0,
                        );
                    }
                }
            }
        }
    }

    fn screen(&self, _host: &dyn Host, event: &mut ScreenEvent<'_>) -> Option<Screen> {
        let bare = block_bare(event.block)?;
        let spec = spec_for(&bare)?;
        if spec.kind == K_CABLE || !MENU_BLOCKS.contains(&bare.as_str()) {
            return None;
        }
        let slot = |x: f32, y: f32| Some(ScreenSlot { position: [x, y], no_item_icon: None });
        let is_reactor = matches!(bare.as_str(), "nuclear_reactor" | "nuke" | "classic_nuke");
        let width = 190.0;
        let height = if is_reactor { 252.0 } else { 196.0 };
        let inventory_y = if is_reactor { 156.0 } else { 116.0 };
        let mut slots: Vec<Option<ScreenSlot>> = if is_reactor { vec![None; 36] } else { vec![None; 5] };
        if is_tank_block(&bare) {
            // Tanks show only the fluid gauge.
        } else if is_plain_container(&bare) {
            let count = container_slots(&bare);
            slots = vec![None; count];
            for i in 0..count {
                let col = i % 9;
                let row = i / 9;
                slots[i] = slot(20.0 + col as f32 * 18.0, 20.0 + row as f32 * 18.0);
            }
        } else if spec.kind == K_PROCESSING {
            // Slots 0-1 inputs, 2-4 outputs, 5-8 upgrade slots.
            slots = vec![None; 9];
            slots[0] = slot(26.0, 24.0);
            slots[1] = slot(26.0, 48.0);
            slots[2] = slot(98.0, 20.0);
            slots[3] = slot(118.0, 20.0);
            slots[4] = slot(138.0, 20.0);
            for i in 5..9 {
                slots[i] = slot(152.0, 8.0 + (i - 5) as f32 * 18.0);
            }
        } else if spec.kind == K_GENERATOR {
            if is_reactor {
                for i in 0..36 {
                    slots[i] = slot(34.0 + (i % 6) as f32 * 20.0, 20.0 + (i / 6) as f32 * 20.0);
                }
            } else if generator_has_fuel_slot(&bare) {
                slots[0] = slot(26.0, 32.0);
            }
        } else if spec.kind == K_STORAGE {
            if bare == "terraformer" {
                slots[0] = slot(26.0, 32.0);
            }
        }
        Some(Screen {
            width,
            height,
            slots,
            inventory_x: 12.0,
            inventory_y,
            ..Default::default()
        })
    }

    fn screen_draw(&self, _host: &dyn ClientHost, event: &mut ScreenDrawEvent<'_>) {
        let Some(bare) = block_bare(event.block) else { return };
        let Some(spec) = spec_for(&bare) else { return };
        if spec.kind == K_CABLE {
            return;
        }
        let [ox, oy] = event.origin;
        let d = event.data;
        let get = |i: usize| d.get(i).copied().unwrap_or(0);
        let progress = get(0).clamp(0, 1000) as u32;
        let energy = combine_u32(get(1), get(2));
        let capacity = combine_u32(get(3), get(4));
        let mode = get(6);
        let is_reactor_draw = matches!(bare.as_str(), "nuclear_reactor" | "nuke" | "classic_nuke");
        let active = get(7) != 0;
        let fluid_amount = combine_u32(get(8), get(9));
        let fluid_cap = combine_u32(get(10), get(11));

        if is_tank_block(&bare) {
            event.draw.fill([ox + 26.0, oy + 32.0, 138.0, 16.0], 0xFF303030);
            let frac = if fluid_cap > 0 { (fluid_amount as f32 / fluid_cap as f32).clamp(0.0, 1.0) } else { 0.0 };
            if frac > 0.0 {
                event.draw.fill([ox + 26.0, oy + 32.0, 138.0 * frac, 16.0], 0xFF3A8FD8);
            }
            let text = format!("Fluid: {fluid_amount} / {fluid_cap} mB");
            event.draw.text(&text, [ox + 26.0, oy + 56.0], 0xFF203040, false);
            return;
        }
        if is_plain_container(&bare) {
            return;
        }

        if is_reactor_draw {
            let heat_pct = (mode.clamp(0, 255) as f32 / 255.0 * 100.0) as u32;
            event.draw.fill([ox + 34.0, oy + 142.0, 120.0, 8.0], 0xFF303030);
            event.draw.fill([ox + 34.0, oy + 142.0, 120.0 * (mode.clamp(0, 255) as f32 / 255.0), 8.0],
                if heat_pct > 75 { 0xFFD93F3F } else if heat_pct > 40 { 0xFFE3B341 } else { 0xFF39D353 });
            event.draw.text(&format!("Hull heat: {heat_pct}%"), [ox + 34.0, oy + 152.0], 0xFF203040, false);
        } else if spec.kind == K_PROCESSING {
            event.draw.fill([ox + 48.0, oy + 34.0, 44.0, 10.0], 0xFF404040);
            let w = 44.0 * (progress as f32 / 1000.0).clamp(0.0, 1.0);
            event.draw.fill([ox + 48.0, oy + 34.0, w, 10.0], 0xFFFF8C00);
            let status = if active {
                format!("{}%", progress / 10)
            } else if energy < spec.rate as u32 {
                "No EU".to_owned()
            } else {
                "Idle".to_owned()
            };
            event.draw.text(&status, [ox + 48.0, oy + 48.0], 0xFF555555, false);

            if bare.contains("metal_former") {
                event.draw.fill([ox + 108.0, oy + 86.0, 68.0, 14.0], 0xFF5A6E7F);
                let label = match mode {
                    0 => "Mode: Rolling",
                    1 => "Mode: Extruding",
                    _ => "Mode: Cutting",
                };
                event.draw.text(label, [ox + 112.0, oy + 89.0], 0xFFFFFFFF, false);
            }
        } else if spec.kind == K_GENERATOR && generator_has_fuel_slot(&bare) {
            event.draw.fill([ox + 48.0, oy + 32.0, 60.0, 10.0], 0xFF404040);
            let w = 60.0 * (progress as f32 / 1000.0).clamp(0.0, 1.0);
            event.draw.fill([ox + 48.0, oy + 32.0, w, 10.0], 0xFFFF8C00);
        }

        let eu_text = format!("EU: {energy} / {capacity}");
        event.draw.text(&eu_text, [ox + 26.0, oy + 68.0], 0xFF203040, false);
        event.draw.fill([ox + 26.0, oy + 80.0, 144.0, 8.0], 0xFF303030);
        let frac = if capacity > 0 { (energy as f32 / capacity as f32).clamp(0.0, 1.0) } else { 0.0 };
        if frac > 0.0 {
            let color = if frac > 0.5 { 0xFF39D353 } else { 0xFFE3B341 };
            event.draw.fill([ox + 26.0, oy + 80.0, 144.0 * frac, 8.0], color);
        }
        if fluid_cap > 0 {
            event.draw.fill([ox + 26.0, oy + 92.0, 144.0, 6.0], 0xFF303030);
            let ff = (fluid_amount as f32 / fluid_cap as f32).clamp(0.0, 1.0);
            if ff > 0.0 {
                event.draw.fill([ox + 26.0, oy + 92.0, 144.0 * ff, 6.0], 0xFF3A8FD8);
            }
        }
    }

    fn screen_click(&self, _host: &dyn ClientHost, event: &mut ScreenClickEvent<'_>) -> Option<i32> {
        let bare = block_bare(event.block)?;
        if !bare.contains("metal_former") {
            return None;
        }
        let [x, y] = event.at;
        if (108.0..=176.0).contains(&x) && (86.0..=100.0).contains(&y) {
            Some(1)
        } else {
            None
        }
    }

    fn screen_tooltip(&self, _host: &dyn ClientHost, event: &mut ScreenTooltipEvent<'_>) {
        let Some(bare) = block_bare(event.block) else { return };
        let Some(spec) = spec_for(&bare) else { return };
        if spec.kind == K_CABLE || is_plain_container(&bare) {
            return;
        }
        let [x, y] = event.at;
        if !(26.0..=170.0).contains(&x) || !(68.0..=88.0).contains(&y) {
            return;
        }
        let d = event.data;
        let get = |i: usize| d.get(i).copied().unwrap_or(0);
        let energy = combine_u32(get(1), get(2));
        let capacity = combine_u32(get(3), get(4));
        event.lines.push(format!("§7Energy: §b{energy} §7/ §b{capacity} EU"));
        if capacity > 0 {
            event.lines.push(format!("§7Stored: §e{}%", energy as u64 * 100 / capacity as u64));
        }
        if is_tank_block(&bare) {
            let amount = combine_u32(get(8), get(9));
            let cap = combine_u32(get(10), get(11));
            event.lines.push(format!("§7Fluid: §b{amount} §7/ §b{cap} mB"));
        }
    }

    fn menu_button(&self, host: &mut dyn ServerHost, event: &mut MenuButtonEvent<'_>) {
        if event.context.id != 1 {
            return;
        }
        let mut is_former = false;
        for level in host.levels().list_levels() {
            if let Some(bare) = bare_at(host, level, event.context.pos) {
                if bare.contains("metal_former") {
                    is_former = true;
                    break;
                }
            }
        }
        if !is_former {
            return;
        }
        let old = read_int(&event.entity.nbt, "mode").clamp(0, 2);
        let new = (old + 1) % 3;
        write_int(&mut event.entity.nbt, "mode", new);
        if event.entity.data.is_empty() {
            event.entity.data.resize(12, 0);
        }
        event.entity.data[0] = 0;
        event.entity.data[6] = new;
    }
}

pub fn generator_has_fuel_slot(bare: &str) -> bool {
    matches!(
        bare,
        "generator" | "semifluid_generator" | "steam_generator" | "solid_heat_generator"
            | "fluid_heat_generator" | "matter_generator" | "nuclear_reactor" | "nuke"
            | "classic_nuke" | "electric_heat_generator"
    )
}
