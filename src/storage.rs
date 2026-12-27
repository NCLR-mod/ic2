//! EU cables, transformers, chargepads and energy/fluid storage blocks.

use crate::fluid;
use crate::machine::*;
use crate::machine_blocks::*;
use mod_api::*;

fn opposite(n: [i32; 3]) -> [i32; 3] {
    [-n[0], -n[1], -n[2]]
}

fn cable_loss_tenths(bare: &str) -> u32 {
    if bare.contains("glass") { 1 }
    else if bare.contains("tin") { 2 }
    else if bare.contains("copper") { 4 }
    else if bare.contains("gold") { 8 }
    else if bare.contains("hv") || bare.contains("aluminum_aluminium") { 16 }
    else if bare.contains("detector") || bare.contains("splitter") { 5 }
    else { 5 }
}

fn shock_nearby(host: &mut dyn ServerHost, level: LevelRef, pos: [i32; 3], voltage: u32) {
    let c = [pos[0] as f64 + 0.5, pos[1] as f64 + 0.8, pos[2] as f64 + 0.5];
    let min = [c[0] - 3.5, c[1] - 2.5, c[2] - 3.5];
    let max = [c[0] + 3.5, c[1] + 2.5, c[2] + 3.5];
    let dmg = (voltage as f32 / 64.0).clamp(2.0, 12.0);
    if let Some(ents) = level.entities_in(host, min, max) {
        for e in ents {
            let Some(k) = e.kind(host) else { continue };
            if matches!(k.category(host), Some(MobCategory::Monster) | Some(MobCategory::Creature)) {
                let _ = e.hurt(host, "minecraft:lightning_bolt", dmg, None, None);
            }
        }
    }
    let _ = level.play_sound(host, "minecraft:entity.lightning_bolt.thunder", c, SoundSource::Blocks, 0.6, 1.2);
}

/// One cable position in a connected component, with the visited path from a
/// source for loss and over-voltage checks.
#[derive(Clone)]
struct RouteNode {
    pos: [i32; 3],
    bare: String,
    parent: Option<usize>,
    dist: u32,
}

fn is_cable_at(host: &dyn ServerHost, level: LevelRef, p: [i32; 3]) -> Option<String> {
    let b = bare_at(host, level, p)?;
    let s = spec_for(&b)?;
    if s.kind == K_CABLE { Some(b) } else { None }
}

/// Packet-based EnergyNet pass: one tick per cable component (run by its
/// lowest-coordinate cable). Builds the cable graph, pairs sources with the
/// nearest sinks, applies per-block cable loss, burns over-voltaged cables,
/// blows up machines fed above their tier and shocks nearby entities.
fn tick_network(
    host: &mut dyn ServerHost,
    event: &mut BlockEntityTickEvent<'_>,
    level: LevelRef,
    pos: [i32; 3],
    spec: &BlockSpec,
) -> bool {
    let mut changed = false;
    // Collect the connected cable component.
    let mut cables: Vec<([i32; 3], String)> = vec![(pos, spec.name.to_owned())];
    let mut seen: std::collections::HashSet<[i32; 3]> = std::collections::HashSet::new();
    seen.insert(pos);
    let mut qi = 0;
    while qi < cables.len() {
        let (p, _) = cables[qi].clone();
        qi += 1;
        for dir in Direction::ALL {
            let np = offset(p, dir);
            if seen.contains(&np) { continue; }
            if let Some(cb) = is_cable_at(host, level, np) {
                seen.insert(np);
                cables.push((np, cb));
            }
        }
    }
    // Only the lowest cable in the component drives the network tick.
    if cables.iter().any(|(p, _)| *p < pos) {
        return false;
    }
    let idx_of = |p: [i32; 3]| -> Option<usize> { cables.iter().position(|(cp, _)| *cp == p) };

    struct Port { cable: usize, node: [i32; 3], dir: Direction, bare: String, spec: &'static BlockSpec, role: u8 } // 1 = source, 2 = sink
    let mut ports: Vec<Port> = Vec::new();
    for (ci, (cp, _)) in cables.iter().enumerate() {
        for dir in Direction::ALL {
            let np = offset(*cp, dir);
            if seen.contains(&np) { continue; }
            let Some(nb) = bare_at(host, level, np) else { continue };
            let Some(ns) = spec_for(&nb) else { continue };
            if ns.kind == K_CABLE { continue; }
            if nb.contains("_tank") || is_plain_container(&nb) { continue; }
            if nb.contains("transformer") {
                // Output facing side is a source to the cable; other sides are sinks.
                let facing = facing_normal_at(host, level, np).unwrap_or([1, 0, 0]);
                // direction from transformer to cable is opposite of (cp - np) = dir from cable to transformer => cable->transformer normal is -normal(dir)
                let to_cable = [-dir.normal()[0], -dir.normal()[1], -dir.normal()[2]];
                if facing == to_cable {
                    ports.push(Port { cable: ci, node: np, dir, bare: nb, spec: ns, role: 1 });
                } else {
                    ports.push(Port { cable: ci, node: np, dir, bare: nb, spec: ns, role: 2 });
                }
                continue;
            }
            let is_heat = nb == "electric_heat_generator";
            match ns.kind {
                K_GENERATOR => ports.push(Port { cable: ci, node: np, dir, bare: nb, spec: ns, role: 1 }),
                K_STORAGE => {
                    if is_heat { ports.push(Port { cable: ci, node: np, dir, bare: nb, spec: ns, role: 1 }); }
                    else { ports.push(Port { cable: ci, node: np, dir, bare: nb, spec: ns, role: 1 }); }
                }
                K_PROCESSING => {
                    ports.push(Port { cable: ci, node: np, dir, bare: nb, spec: ns, role: 2 });
                }
                _ => { if is_heat { ports.push(Port { cable: ci, node: np, dir, bare: nb, spec: ns, role: 1 }); } }
            }
        }
    }
    // Deduplicate ports by (node, dir, role).
    ports.sort_by_key(|p| (p.node, p.role, p.dir as u8));
    ports.dedup_by_key(|p| (p.node, p.role, p.dir as u8));

    // Cables also receive EU from their own buffer (legacy saves / transformer push).
    let mut cable_energy = read_energy(&event.entity.nbt);
    if cable_energy > 0 {
        // Hand the buffered EU to the nearest sink as a low-voltage packet.
        let src_cable = idx_of(pos).unwrap_or(0);
        if let Some(sink) = ports.iter().find(|p| p.role == 2) {
            if let Some(cap) = level.capability(host, &ENERGY, sink.node, Some(sink.dir.opposite())) {
                let send = cable_energy.min(spec.rate as u32);
                let moved = push_energy(host, &cap, send);
                if moved > 0 { cable_energy -= moved; changed = true; }
            }
        }
        let _ = src_cable;
        changed |= write_energy(&mut event.entity.nbt, cable_energy);
    }
    if ports.iter().all(|p| p.role != 1) { return changed; }

    let sources: Vec<usize> = (0..ports.len()).filter(|i| ports[*i].role == 1).collect();
    let mut burned_positions: Vec<[i32; 3]> = Vec::new();
    let mut exploded_nodes: Vec<[i32; 3]> = Vec::new();

    for si in sources {
        let sp = &ports[si];
        if burned_positions.contains(&cables[sp.cable].0) || exploded_nodes.contains(&sp.node) { continue; }
        // BFS over the cable graph starting at the source's cable to nearest sink.
        let mut route: Vec<RouteNode> = vec![RouteNode { pos: cables[sp.cable].0, bare: cables[sp.cable].1.clone(), parent: None, dist: 0 }];
        let mut route_seen: std::collections::HashSet<[i32; 3]> = std::collections::HashSet::new();
        route_seen.insert(route[0].pos);
        let mut head = 0usize;
        let mut best: Option<(usize, usize, u32)> = None; // (route idx, sink port idx, dist)
        while head < route.len() {
            let node = route[head].clone();
            let ci = idx_of(node.pos).unwrap_or(sp.cable);
            for (pi, p) in ports.iter().enumerate() {
                if p.role != 2 || p.cable != ci || p.node == sp.node { continue; }
                if exploded_nodes.contains(&p.node) { continue; }
                let better = best.map_or(true, |(_, _, bd)| route[head].dist < bd);
                if better { best = Some((head, pi, route[head].dist)); }
            }
            head += 1;
            let _ = ci;
            if let Some((_, _, bd)) = best {
                if route[head - 1].dist >= bd { continue; }
            }
            for dir in Direction::ALL {
                let np = offset(node.pos, dir);
                if route_seen.contains(&np) { continue; }
                if let Some(cb) = is_cable_at(host, level, np) {
                    route_seen.insert(np);
                    route.push(RouteNode { pos: np, bare: cb, parent: Some(head - 1), dist: node.dist + 1 });
                }
            }
        }
        let Some((best_idx, sink_idx, _)) = best else { continue; };
        let sink = &ports[sink_idx];
        // Reconstruct path from sink back to the source cable and check voltages.
        let mut path_idx: Vec<usize> = Vec::new();
        let mut cur = Some(best_idx);
        while let Some(i) = cur { path_idx.push(i); cur = route[i].parent; }
        path_idx.reverse();
        let voltage = sp.spec.rate as u32;
        let mut path_loss = 0u32;
        let mut over_cable: Option<[i32; 3]> = None;
        for &pi in &path_idx {
            let r = &route[pi];
            let cs = spec_for(&r.bare).map(|s| s.rate as u32).unwrap_or(32);
            if voltage > cs { over_cable = Some(r.pos); break; }
            if r.dist > 0 { path_loss = path_loss.saturating_add(cable_loss_tenths(&r.bare)); }
        }
        path_loss = (path_loss / 10).max(1).min(voltage.saturating_sub(1).max(1));
        if let Some(bp) = over_cable {
            // Over-voltage melts the first undersized cable and shocks entities.
            let _ = set_block_id(host, level, bp, "minecraft:air");
            shock_nearby(host, level, bp, voltage);
            burned_positions.push(bp);
            changed = true;
            continue;
        }
        // Over-voltage at a processing machine destroys it.
        let sink_voltage = sink.spec.rate as u32;
        if sink.spec.kind == K_PROCESSING && voltage > sink_voltage.saturating_mul(2) {
            let c = [sink.node[0] as f64 + 0.5, sink.node[1] as f64 + 0.5, sink.node[2] as f64 + 0.5];
            let _ = level.explode(host, None, c, 1.5, false, ExplosionInteraction::Block, ExplosionSettings::default());
            let _ = set_block_id(host, level, sink.node, "minecraft:air");
            exploded_nodes.push(sink.node);
            changed = true;
            continue;
        }
        let Some(src_cap) = level.capability(host, &ENERGY, sp.node, Some(sp.dir.opposite())) else { continue; };
        let pull_limit = sp.spec.rate as u32;
        let packet = pull_energy(host, &src_cap, pull_limit);
        if packet == 0 { continue; }
        let deliver = packet.saturating_sub(path_loss);
        if deliver == 0 { continue; }
        let Some(sink_cap) = level.capability(host, &ENERGY, sink.node, Some(sink.dir.opposite())) else {
            let _ = push_energy(host, &src_cap, packet);
            continue;
        };
        let moved = push_energy(host, &sink_cap, deliver);
        if moved < packet {
            let _ = push_energy(host, &src_cap, packet - moved);
        }
        if moved > 0 { changed = true; }
    }
    changed
}

pub fn tick_cable(
    host: &mut dyn ServerHost,
    event: &mut BlockEntityTickEvent<'_>,
    level: LevelRef,
    pos: [i32; 3],
    spec: &BlockSpec,
) -> bool {
    tick_network(host, event, level, pos, spec)
}

fn tick_transformer(
    host: &mut dyn ServerHost,
    event: &mut BlockEntityTickEvent<'_>,
    level: LevelRef,
    pos: [i32; 3],
    bare: &str,
    spec: &BlockSpec,
) -> bool {
    // Energy movement is handled by the packet network dispatcher; the
    // transformer keeps its tier buffer (low output facing / high inputs) and
    // refreshes its GUI + active state here. Inputs are capped at 4x the low
    // rate by the registered energy buffer.
    let energy = read_energy(&event.entity.nbt);
    let was_active = event.entity.data.get(7).copied().unwrap_or(0) != 0;
    let active = energy > 0;
    let cap = spec.capacity.max(1);
    let progress = (energy.min(cap) * 1000 / cap).min(1000);
    let gui_nbt = event.entity.nbt.clone();
    let mut changed = write_gui(&mut event.entity.data, &gui_nbt, bare, spec, progress, energy, 0, active);
    sync_active_property(host, pos, was_active, active);
    changed |= false;
    let _ = level;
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
