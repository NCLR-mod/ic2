//! Internal tank helpers (the same `fluids` NBT shape the default provider uses)
//! and item <-> fluid conversions for IC2 fluid containers.

use mod_api::*;

pub fn read_tank(nbt: &Compound, index: usize) -> (Option<String>, u32) {
    let Some(Tag::List(list)) = nbt.get(&"fluids".into()) else {
        return (None, 0);
    };
    let Some(Tag::Compound(map)) = list.get(index) else {
        return (None, 0);
    };
    let fluid = match map.get(&"Fluid".into()) {
        Some(Tag::String(s)) => {
            let text = s.to_string_lossy();
            if text == "minecraft:empty" { None } else { Some(text) }
        }
        _ => None,
    };
    let amount = match map.get(&"Amount".into()) {
        Some(Tag::Int(v)) if *v > 0 => *v as u32,
        _ => 0,
    };
    if fluid.is_none() { (None, 0) } else { (fluid, amount) }
}

pub fn write_tank(
    nbt: &mut Compound,
    index: usize,
    count: usize,
    fluid: Option<&str>,
    amount: u32,
) -> bool {
    let mut tanks: Vec<(Option<String>, i32)> = (0..count)
        .map(|i| {
            let (f, a) = read_tank(nbt, i);
            (f, a as i32)
        })
        .collect();
    if index >= tanks.len() {
        return false;
    }
    let amount = amount.min(i32::MAX as u32) as i32;
    if tanks[index].0.as_deref() == fluid && tanks[index].1 == amount {
        return false;
    }
    tanks[index] = (fluid.map(|s| s.to_owned()), if fluid.is_none() { 0 } else { amount });
    let list: Vec<Tag> = tanks
        .into_iter()
        .map(|(f, a)| {
            let mut map = Compound::new();
            map.insert(
                "Fluid".into(),
                Tag::String(f.as_deref().unwrap_or("minecraft:empty").into()),
            );
            map.insert("Amount".into(), Tag::Int(a));
            Tag::Compound(map)
        })
        .collect();
    nbt.insert("fluids".into(), Tag::List(list));
    true
}

pub fn add_fluid(
    nbt: &mut Compound,
    index: usize,
    count: usize,
    fluid: &str,
    amount: u32,
    capacity: u32,
) -> u32 {
    let (held, cur) = read_tank(nbt, index);
    if cur >= capacity {
        return 0;
    }
    if let Some(h) = held {
        if h != fluid {
            return 0;
        }
    }
    let add = amount.min(capacity - cur);
    if add == 0 {
        return 0;
    }
    write_tank(nbt, index, count, Some(fluid), cur + add);
    add
}

pub fn take_fluid(
    nbt: &mut Compound,
    index: usize,
    count: usize,
    fluid: &str,
    amount: u32,
) -> u32 {
    let (held, cur) = read_tank(nbt, index);
    if held.as_deref() != Some(fluid) {
        return 0;
    }
    let take = amount.min(cur);
    if take == 0 {
        return 0;
    }
    let left = cur - take;
    write_tank(
        nbt,
        index,
        count,
        if left == 0 { None } else { Some(fluid) },
        left,
    );
    take
}

/// Fluid container item -> (fluid id, empty container item id, amount mB).
pub fn fluid_from_container(id: &str) -> Option<(&'static str, &'static str, u32)> {
    Some(match id {
        "minecraft:water_bucket" => ("minecraft:water", "minecraft:bucket", 1000),
        "minecraft:lava_bucket" => ("minecraft:lava", "minecraft:bucket", 1000),
        "ic2:water_cell" => ("minecraft:water", "ic2:empty_cell", 1000),
        "ic2:lava_cell" => ("minecraft:lava", "ic2:empty_cell", 1000),
        "ic2:biomass_bucket" => ("ic2:biomass", "minecraft:bucket", 1000),
        "ic2:construction_foam_bucket" => ("ic2:construction_foam", "minecraft:bucket", 1000),
        "ic2:coolant_bucket" => ("ic2:coolant", "minecraft:bucket", 1000),
        "ic2:hot_coolant_bucket" => ("ic2:hot_coolant", "minecraft:bucket", 1000),
        "ic2:heavy_water_bucket" => ("ic2:heavy_water", "minecraft:bucket", 1000),
        "ic2:creosote_bucket" => ("ic2:creosote", "minecraft:bucket", 1000),
        "ic2:uu_matter_bucket" => ("ic2:uu_matter", "minecraft:bucket", 1000),
        "ic2:pahoehoe_lava_bucket" => ("ic2:pahoehoe_lava", "minecraft:bucket", 1000),
        "ic2:weed_ex_bucket" => ("ic2:weed_ex", "minecraft:bucket", 1000),
        "ic2:weed_ex_cell" => ("ic2:weed_ex", "ic2:empty_cell", 1000),
        "ic2:biofuel_cell" => ("ic2:biofuel", "ic2:empty_cell", 1000),
        "ic2:coalfuel_cell" => ("ic2:coalfuel", "ic2:empty_cell", 1000),
        "ic2:hydrated_coal_cell" => ("ic2:hydrated_coal", "ic2:empty_cell", 1000),
        "ic2:hydrated_coal" => ("ic2:hydrated_coal", "ic2:empty_cell", 1000),
        "ic2:electrolyzed_water_cell" => ("ic2:electrolyzed_water", "ic2:empty_cell", 1000),
        "ic2:reactor_coolant_cell" => ("ic2:coolant", "ic2:empty_cell", 1000),
        "ic2:filled_fuel_can" => ("ic2:fuel", "ic2:empty_fuel_can", 1000),
        "ic2:compressed_air_cell" => ("ic2:compressed_air", "ic2:empty_cell", 1000),
        "ic2:air_cell" => ("ic2:air", "ic2:empty_cell", 1000),
        "ic2:bio_cell" => ("ic2:biogas", "ic2:empty_cell", 1000),
        "ic2:hydration_cell" => ("minecraft:water", "ic2:empty_cell", 1000),
        "ic2:coalfuel_cell" => ("ic2:coalfuel", "ic2:empty_cell", 1000),
        _ => return None,
    })
}

/// Fluid id + empty container -> filled container item id.
pub fn container_for_fluid(fluid: &str, empty_id: &str) -> Option<&'static str> {
    if empty_id == "minecraft:bucket" {
        return Some(match fluid {
            "minecraft:water" => "minecraft:water_bucket",
            "minecraft:lava" => "minecraft:lava_bucket",
            "ic2:biomass" => "ic2:biomass_bucket",
            "ic2:construction_foam" => "ic2:construction_foam_bucket",
            "ic2:coolant" => "ic2:coolant_bucket",
            "ic2:hot_coolant" => "ic2:hot_coolant_bucket",
            "ic2:heavy_water" => "ic2:heavy_water_bucket",
            "ic2:creosote" => "ic2:creosote_bucket",
            "ic2:uu_matter" => "ic2:uu_matter_bucket",
            "ic2:pahoehoe_lava" => "ic2:pahoehoe_lava_bucket",
            "ic2:weed_ex" => "ic2:weed_ex_bucket",
            _ => return None,
        });
    }
    if empty_id == "ic2:empty_cell" {
        return Some(match fluid {
            "minecraft:water" => "ic2:water_cell",
            "minecraft:lava" => "ic2:lava_cell",
            "ic2:weed_ex" => "ic2:weed_ex_cell",
            "ic2:biofuel" => "ic2:biofuel_cell",
            "ic2:coalfuel" => "ic2:coalfuel_cell",
            "ic2:hydrated_coal" => "ic2:hydrated_coal_cell",
            "ic2:electrolyzed_water" => "ic2:electrolyzed_water_cell",
            "ic2:coolant" => "ic2:reactor_coolant_cell",
            "ic2:fuel" => "ic2:filled_fuel_can",
            "ic2:compressed_air" => "ic2:compressed_air_cell",
            "ic2:air" => "ic2:air_cell",
            "ic2:biogas" => "ic2:bio_cell",
            _ => return None,
        });
    }
    None
} 

/// Water -> steam expansion ratio (1 mB of water boils into 100 mB of steam).
pub const STEAM_PER_WATER: u32 = 100;
/// EU yielded per mB of steam / superheated steam in a steam turbine stage.
pub fn eu_per_steam_mb(fluid: &str) -> Option<u32> {
    match fluid {
        "ic2:steam" => Some(1),             // 100 mB steam -> 100 EU
        "ic2:superheated_steam" => Some(2), // superheated carries twice the work
        _ => None,
    }
}
