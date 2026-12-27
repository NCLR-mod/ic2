//! IC2 crop system: crop sticks, genotypes (growth / gain / resistance /
//! strength), growth conditions, cross-breeding, seed bags and drops.

use crate::machine::*;
use crate::machine_blocks::*;
use mod_api::*;
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

#[derive(Clone, Copy)]
pub struct Genes {
    pub growth: u8,
    pub gain: u8,
    pub resistance: u8,
    pub strength: u8,
}

impl Genes {
    fn encode(&self) -> String {
        format!("{},{},{},{}", self.growth, self.gain, self.resistance, self.strength)
    }
    fn decode(s: &str) -> Option<Genes> {
        let p: Vec<u8> = s.split(',').filter_map(|x| x.parse().ok()).collect();
        if p.len() != 4 { return None; }
        Some(Genes { growth: p[0].clamp(1, 31), gain: p[1].clamp(1, 31), resistance: p[2].clamp(1, 31), strength: p[3].clamp(1, 31) })
    }
}

fn base_genes(crop: &str) -> Genes {
    let h = crop.bytes().fold(2166136261u32, |a, b| (a ^ b as u32).wrapping_mul(16777619));
    Genes {
        growth: (1 + (h & 7) % 3) as u8,
        gain: (1 + (h >> 3) % 3) as u8,
        resistance: (1 + (h >> 6) % 3) as u8,
        strength: (1 + (h >> 9) % 3) as u8,
    }
}

fn pending_genes() -> &'static Mutex<HashMap<[i32; 3], (String, Genes)>> {
    static MAP: OnceLock<Mutex<HashMap<[i32; 3], (String, Genes)>>> = OnceLock::new();
    MAP.get_or_init(Default::default)
}

fn nbt_genes(nbt: &Compound) -> Option<Genes> {
    match nbt.get(&"crop_genes".into()) {
        Some(Tag::String(s)) => Genes::decode(&s.to_string_lossy()),
        _ => None,
    }
}

fn write_genes(nbt: &mut Compound, g: Genes) -> bool {
    let s = g.encode();
    match nbt.get(&"crop_genes".into()) {
        Some(Tag::String(old)) if old.to_string_lossy() == s => false,
        _ => { nbt.insert("crop_genes".into(), Tag::String(s.as_str().into())); true }
    }
}

fn crop_from_bare(bare: &str) -> Option<&'static str> {
    let s = bare.strip_suffix("_crop")?;
    CROP_MAX_AGE.iter().find(|(n, _)| n.strip_suffix("_crop") == Some(s)).map(|(n, _)| *n)
}

fn max_age(bare: &str) -> u32 {
    CROP_MAX_AGE.iter().find(|(n, _)| *n == bare).map(|(_, a)| *a as u32).unwrap_or(3)
}

fn crop_type_name(bare: &str) -> String {
    bare.strip_suffix("_crop").unwrap_or(bare).to_owned()
}

fn light_ok(host: &dyn ServerHost, level: LevelRef, pos: [i32; 3]) -> bool {
    if level.can_see_sky(host, pos).unwrap_or(true) {
        let t = level.game_time(host).unwrap_or(0).rem_euclid(24000);
        return t < 12000 || t >= 23000;
    }
    // Indoor crops: require a nearby torch-like light block.
    for dx in -3..=3 {
        for dy in -2..=3 {
            for dz in -3..=3 {
                if let Some(b) = bare_at(host, level, [pos[0] + dx, pos[1] + dy, pos[2] + dz]) {
                    if b == "minecraft:torch" || b == "minecraft:lantern" || b.ends_with("_torch") {
                        return true;
                    }
                }
            }
        }
    }
    false
}

fn soil_ok(host: &dyn ServerHost, level: LevelRef, pos: [i32; 3]) -> bool {
    let Some(b) = bare_at(host, level, [pos[0], pos[1] - 1, pos[2]]) else { return false };
    matches!(b.as_str(), "minecraft:farmland" | "minecraft:dirt" | "minecraft:grass_block" | "minecraft:coarse_dirt" | "minecraft:rooted_dirt")
}

fn hydrated(host: &dyn ServerHost, level: LevelRef, pos: [i32; 3]) -> bool {
    for dx in -4..=4 {
        for dz in -4..=4 {
            for dy in -1..=2 {
                if let Some(b) = bare_at(host, level, [pos[0] + dx, pos[1] + dy, pos[2] + dz]) {
                    if b == "minecraft:water" { return true; }
                }
            }
        }
    }
    false
}

fn is_crop_block(bare: &str) -> bool {
    CROP_MAX_AGE.iter().any(|(n, _)| *n == bare)
}

pub fn tick_crop(host: &mut dyn ServerHost, event: &mut BlockEntityTickEvent<'_>, level: LevelRef, pos: [i32; 3], bare: &str) -> bool {
    if !is_crop_block(bare) { return false; }
    let mut changed = false;
    let mut genes = nbt_genes(&event.entity.nbt).unwrap_or_else(|| {
        pending_genes().lock().unwrap_or_else(|e| e.into_inner()).remove(&pos)
            .map(|(_, g)| g).unwrap_or_else(|| base_genes(bare))
    });
    changed |= write_genes(&mut event.entity.nbt, genes);

    let age = state_prop(host, level, pos, "age").and_then(|a| a.parse::<u32>().ok()).unwrap_or(0);
    let max = max_age(bare);
    let now = level.game_time(host).unwrap_or(0) as u64;

    let cseed = match event.entity.nbt.get(&"crop_seed".into()) {
        Some(Tag::Int(v)) => *v as u32,
        _ => {
            // First tick: derive a per-position random seed so growth isn't lockstep.
            let s = seed(level, host, pos, 31);
            event.entity.nbt.insert("crop_seed".into(), Tag::Int(s as i32));
            changed = true;
            s
        }
    };

    if age < max && now % 8 == cseed as u64 % 8 {
        let ok_conditions = soil_ok(host, level, pos) && light_ok(host, level, pos);
        let resist = genes.resistance as u32 + if hydrated(host, level, pos) { 10 } else { 0 };
        let growth = genes.growth as u32 * 3;
        let need = (40u32).saturating_sub(growth + resist.min(20));
        let roll = (seed(level, host, pos, (now & 0xffff_ffff) as u32) ^ cseed) % 100;
        if ok_conditions && roll < need.max(4) {
            let next = (age + 1).min(max);
            if host.set_block_property(pos, "age", &next.to_string()) {
                changed = true;
            }
        }
    }

    // Cross-breeding: a mature crop with a different mature crop within 2
    // blocks may spread a hybrid onto an adjacent empty crop stick.
    if age >= max && now % 64 == cseed as u64 % 64 {
        let mut partners: Vec<(String, Genes)> = Vec::new();
        for dx in -2..=2 {
            for dz in -2..=2 {
                if dx == 0 && dz == 0 { continue; }
                let p = [pos[0] + dx, pos[1], pos[2] + dz];
                let Some(nb) = bare_at(host, level, p) else { continue };
                if nb == bare || !is_crop_block(&nb) { continue; }
                let pg = neighbor_genes(host, level, p).unwrap_or_else(|| base_genes(&nb));
                partners.push((nb.clone(), pg));
            }
        }
        if !partners.is_empty() {
            for dir in [Direction::North, Direction::South, Direction::East, Direction::West] {
                let p = offset(pos, dir);
                let Some(nb) = bare_at(host, level, p) else { continue };
                if nb != "crop_stick" { continue; }
                let cross_base = state_prop(host, level, p, "crossing_base").as_deref() == Some("true");
                let roll = seed(level, host, pos, (now & 0xffff_ffff) as u32) % 100;
                if !cross_base && roll > 20 { continue; }
                if roll > 35 { continue; }
                let pick = (seed(level, host, p, 7) as usize) % (partners.len() + 1);
                let child_bare = if pick < partners.len() {
                    partners[pick].0.clone()
                } else {
                    mutated_type(bare, &partners[0].0)
                };
                if child_bare == bare && pick >= partners.len() { continue; }
                let pg = if pick < partners.len() { partners[pick].1 } else { partners[0].1 };
                let child = Genes {
                    growth: ((genes.growth as u16 + pg.growth as u16 + 1) / 2 + (roll % 3) as u16 - 1).clamp(1, 31) as u8,
                    gain: ((genes.gain as u16 + pg.gain as u16 + 1) / 2).clamp(1, 31) as u8,
                    resistance: ((genes.resistance as u16 + pg.resistance as u16 + 1) / 2).clamp(1, 31) as u8,
                    strength: ((genes.strength as u16 + pg.strength as u16 + 1) / 2).clamp(1, 31) as u8,
                };
                pending_genes().lock().unwrap_or_else(|e| e.into_inner()).insert(p, (child_bare.clone(), child));
                if set_block_id(host, level, p, &format!("ic2:{child_bare}")) {
                    changed = true;
                }
                break;
            }
        }
    }
    let _ = &mut genes;
    changed
}

fn neighbor_genes(host: &mut dyn ServerHost, level: LevelRef, p: [i32; 3]) -> Option<Genes> {
    host.block_entity(level, p)?.data(host).and_then(|n| nbt_genes(&n))
}

fn mutated_type(a: &str, b: &str) -> String {
    // Deterministic mutation: pick a third crop from the table based on the pair.
    let seedv = (a.bytes().chain(b.bytes())).fold(17u32, |x, y| x.wrapping_mul(31).wrapping_add(y as u32));
    let list = CROP_MAX_AGE;
    let idx = (seedv as usize) % list.len();
    list[idx].0.to_owned()
}

/// Called by right-click handling when clicking `ic2:crop_stick` with a seed.
pub fn try_plant(host: &mut dyn ServerHost, player: PlayerRef, level: LevelRef, pos: [i32; 3], held_id: &str) -> bool {
    let Some(bare) = bare_at(host, level, pos) else { return false; };
    if bare != "crop_stick" { return false; }
    let crop = match held_id {
        "minecraft:wheat_seeds" => "wheat_crop",
        "minecraft:carrots" => "carrots_crop",
        "minecraft:potato" => "potato_crop",
        "minecraft:beetroot_seeds" => "beetroots_crop",
        "minecraft:pumpkin_seeds" => "pumpkin_crop",
        "minecraft:melon_seeds" => "melon_crop",
        "minecraft:cocoa_beans" => "cocoa_crop",
        "minecraft:nether_wart" => "nether_wart_crop",
        "minecraft:red_mushroom" => "red_mushroom_crop",
        "minecraft:brown_mushroom" => "brown_mushroom_crop",
        "minecraft:oak_sapling" => "oak_sapling_crop",
        "minecraft:spruce_sapling" => "spruce_sapling_crop",
        "minecraft:birch_sapling" => "birch_sapling_crop",
        "minecraft:jungle_sapling" => "jungle_sapling_crop",
        "minecraft:acacia_sapling" => "acacia_sapling_crop",
        "minecraft:dark_oak_sapling" => "dark_oak_sapling_crop",
        "minecraft:sugar_cane" => "reed_crop",
        "minecraft:dandelion" => "dandelion_crop",
        "minecraft:poppy" => "poppy_crop",
        "minecraft:tulip" => "tulip_crop",
        "ic2:coffee_beans" => "coffee_crop",
        "ic2:hops" => "hops_crop",
        "ic2:weed" => "weed_crop",
        "ic2:ferru_crop" => "ferru_crop",
        "ic2:aurelia_crop" => "aurelia_crop",
        "ic2:cyazint_crop" => "cyazint_crop",
        "ic2:blackthorn_crop" => "blackthorn_crop",
        "ic2:venomilia_crop" => "venomilia_crop",
        "ic2:shining_crop" => "shining_crop",
        "ic2:stagnium_crop" => "stagnium_crop",
        "ic2:cyprium_crop" => "cyprium_crop",
        "ic2:plumbiscus_crop" => "plumbiscus_crop",
        _ => return false,
    };
    let child = format!("ic2:{crop}");
    if key_for(host, &child).is_none() { /* block key checked below */ }
    if !set_block_id(host, level, pos, &child) { return false; }
    let g = base_genes(crop);
    pending_genes().lock().unwrap_or_else(|e| e.into_inner()).insert(pos, (crop.to_owned(), g));
    // Consume one seed from the player's hand.
    let pe = player.entity();
    if let Some(living) = host.living(pe) {
        if let Some(mut stack) = living.hand_item(host, Hand::Main) {
            let c = stack.count();
            if c <= 1 { let _ = living.set_hand_item(host, Hand::Main, None); }
            else if stack.set_count(c - 1).is_ok() { let _ = living.set_hand_item(host, Hand::Main, Some(stack)); }
        }
    }
    true
}

/// `block_drops`: mature crops tag their harvested drops with the genotype.
pub fn on_block_drops(level: &dyn LevelHost, event: &mut BlockDropsEvent<'_>) -> Flow {
    let Some(state_name) = level.state_string(event.state) else { return Flow::Continue };
    let Some(bare) = block_bare(&state_name) else { return Flow::Continue };
    if !is_crop_block(&bare) { return Flow::Continue; }
    let age = state_prop_level(level, event.state, "age").unwrap_or(0);
    if age < max_age(&bare) { return Flow::Continue; }
    let genes = event.block_entity
        .and_then(|be| level.block_entity_data(be))
        .and_then(|nbt| nbt_genes(&nbt))
        .unwrap_or_else(|| base_genes(&bare));
    let mut cd = Compound::new();
    cd.insert("crop_type".into(), Tag::String(crop_type_name(&bare).as_str().into()));
    cd.insert("crop_genes".into(), Tag::String(genes.encode().as_str().into()));
    let mut patch = Compound::new();
    patch.insert("minecraft:custom_data".into(), Tag::Compound(cd));
    for d in event.drops.iter_mut() {
        let _ = d.stack.apply_components(&patch);
    }
    Flow::Continue
}

fn state_prop_level(level: &dyn LevelHost, state: BlockState, key: &str) -> Option<u32> {
    let name = level.state_string(state)?;
    let props = name.split_once('[')?.1.strip_suffix(']').unwrap_or("");
    for part in props.split(',') {
        if let Some((k, v)) = part.split_once('=') {
            if k.trim() == key { return v.trim().parse().ok(); }
        }
    }
    None
}

#[derive(Default)]
pub struct CropPart;

#[mod_api::horizon_part]
impl BlockPart for CropPart {}

#[mod_api::horizon_part]
impl BlockEntityPart for CropPart {
    fn block_entity_ticks(&self, _host: &dyn Host, event: &mut BlockEntityTicksEvent<'_>) {
        event.ticks = true;
    }

    fn block_entity_tick(&self, host: &mut dyn ServerHost, event: &mut BlockEntityTickEvent<'_>) {
        let pos = event.pos;
        for level in host.levels().list_levels() {
            let Some(state) = level.block_state(host, pos) else { continue };
            let Some(name) = host.block_state_string(state) else { continue };
            let Some(bare) = block_bare(&name) else { continue };
            if bare == "crop_stick" || !is_crop_block(&bare) { continue; }
            let changed = tick_crop(host, event, level, pos, &bare);
            if !changed { *event.reply = BlockEntityTickReply::Unchanged; }
            return;
        }
        *event.reply = BlockEntityTickReply::Unchanged;
    }
}
