//! IndustrialCraft 2 for Horizon.

mod extras;
mod fluid;
mod generators;
mod machine;
mod machine_blocks;
mod machine_recipes;
mod processing;
mod reactor;
mod equipment;
mod crops;
mod storage;

use machine::MachinePart;
use machine_blocks::*;
use mod_api::*;

#[derive(Default)]
pub struct Mod;

#[mod_api::horizon_mod]
impl Hooks for Mod {
    fn register(&self, r: &mut dyn Registrar, _cx: &RegistrationContext) {
        let names: Vec<&str> = BLOCK_SPECS.iter().map(|s| s.name).collect();
        let kind = r.block_entity_type("machine").blocks(&names).build();
        let _ = r.block_entity_part(&kind, MachinePart);

        // Crop blocks and crop sticks share one block entity that stores the
        // genotype, growth state and cross-breeding data.
        let mut crop_names: Vec<&str> = CROP_MAX_AGE.iter().map(|(n, _)| *n).collect();
        crop_names.push("crop_stick");
        let crop_kind = r.block_entity_type("crop").blocks(&crop_names).build();
        let _ = r.block_entity_part(&crop_kind, crops::CropPart);

        for spec in BLOCK_SPECS {
            let block = r.block_key(&format!("ic2:{}", spec.name));
            let rate = spec.rate.min(2048) as i32;

            // Fluid tanks (ore washer, canners, fluid machines, tanks, crops).
            let tank_cap = machine::tank_capacity(spec.name);
            if tank_cap > 0 {
                let filter = machine::tank_filter(spec.name)
                    .map(|f| vec![f.to_owned()])
                    .unwrap_or_default();
                r.block_fluids(
                    &block,
                    {
                        let mut tanks = ModFluidTanks::default();
                        tanks.tanks = vec![tank_cap as i32];
                        tanks.faces = std::array::from_fn(|_| vec![0]);
                        tanks.inputs = vec![0];
                        tanks.outputs = vec![0];
                        tanks.filters = vec![filter];
                        tanks.facing = None;
                        tanks
                    },
                );
            }

            // Plain containers and fluid tanks do not need an EU buffer.
            if spec.kind == K_STORAGE
                && (machine::is_plain_container(spec.name) || machine::is_tank_block(spec.name))
            {
                continue;
            }
            let buffer = if spec.name == "electric_heat_generator" {
                ModEnergyBuffer {
                    capacity: spec.capacity.min(i32::MAX as u32) as i32,
                    max_insert: 128,
                    max_extract: 0,
                    insert_faces: [true; 6],
                    extract_faces: [false; 6],
                    facing: None,
                }
            } else {
                match spec.kind {
                    K_CABLE => ModEnergyBuffer {
                        capacity: spec.capacity.min(i32::MAX as u32) as i32,
                        max_insert: rate,
                        max_extract: rate,
                        insert_faces: [true; 6],
                        extract_faces: [true; 6],
                        facing: None,
                    },
                    K_GENERATOR => ModEnergyBuffer {
                        capacity: spec.capacity.min(i32::MAX as u32) as i32,
                        max_insert: 0,
                        max_extract: rate,
                        insert_faces: [false; 6],
                        extract_faces: [true; 6],
                        facing: None,
                    },
                    K_STORAGE => {
                        let (ins, ext) = if spec.name.contains("transformer") {
                            ((spec.rate as i32).saturating_mul(4).min(2048), rate)
                        } else {
                            (rate, rate)
                        };
                        ModEnergyBuffer {
                            capacity: spec.capacity.min(i32::MAX as u32) as i32,
                            max_insert: ins,
                            max_extract: ext,
                            insert_faces: [true; 6],
                            extract_faces: [true; 6],
                            facing: None,
                        }
                    },
                    _ => ModEnergyBuffer {
                        capacity: spec.capacity.min(i32::MAX as u32) as i32,
                        max_insert: spec.rate.min(2048) as i32,
                        max_extract: 0,
                        insert_faces: [true; 6],
                        extract_faces: [false; 6],
                        facing: None,
                    },
                }
            };
            r.block_energy(&block, buffer);
        }
    }

    fn player_tick_post(&self, host: HostSide, event: &mut PlayerTickPostEvent) {
        if let HostSide::Server(h) = host {
            equipment::on_player_tick(h, event.player);
        }
    }

    fn right_click_block(&self, host: HostSide, event: &mut RightClickBlockEvent<'_>) -> Flow {
        equipment::on_right_click_block(host, event)
    }

    fn block_drops(&self, level: &dyn LevelHost, event: &mut BlockDropsEvent<'_>) -> Flow {
        crops::on_block_drops(level, event)
    }

    fn add_pack_finders(&self, _host: HostSide<'_>, event: &mut AddPackFindersEvent<'_>) {
        for kind in [PackType::ClientResources, PackType::ServerData] {
            let mut pack = PackRegistration::new(
                Identifier::parse("ic2:data/ic2/vanilla_pack").unwrap(),
                kind,
                Text::literal("IC2 Vanilla Overrides"),
            );
            pack.always_active = true;
            pack.hidden = true;
            pack.position = PackPosition::Top;
            let _ = event.packs.add_pack_finders(pack);
        }
    }
}
