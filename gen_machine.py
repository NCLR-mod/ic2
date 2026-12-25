#!/usr/bin/env python3
"""Generate IC2 machine content: machine menu, block specs, and static machine recipe table."""
import json, os, glob, re, collections

ROOT = os.path.dirname(os.path.abspath(__file__))

# ---------------- recipe categories ----------------
CAT = {
    'macerator': 0, 'compressor': 1, 'extractor': 2, 'centrifuge': 3, 'block_cutter': 4,
    'metal_former_rolling': 5, 'metal_former_extruding': 6, 'metal_former_cutting': 7,
    'ore_washer': 8, 'blast_furnace': 9, 'canner': 10, 'furnace': 11, 'matter_fabricator': 12,
}
CAT_TIME = {
    0: 200, 1: 300, 2: 300, 3: 500, 4: 100, 5: 100, 6: 100, 7: 100, 8: 200, 9: 400,
    10: 100, 11: 200, 12: 200,
}
CAT_EU = {0: 4, 1: 4, 2: 4, 3: 6, 4: 8, 5: 8, 6: 8, 7: 8, 8: 6, 9: 12, 10: 6, 11: 4, 12: 8}

def ing_obj(x, default_count=1):
    """Return (kind, id, count) where kind is 'item' or 'tag'; None if unsupported."""
    if not isinstance(x, dict): return None
    if 'item' in x: kind, ident = 'item', x['item']
    elif 'tag' in x: kind, ident = 'tag', x['tag']
    else: return None
    cnt = int(x.get('count', x.get('amount', default_count))) if isinstance(x.get('count', default_count), int) else default_count
    cnt = max(1, min(99, cnt))
    return (kind, ident, cnt)

def out_list(r):
    if isinstance(r, dict):
        if 'item' not in r: return None
        return [(r['item'], max(1, min(99, int(r.get('count', 1)))), int(r.get('weight', 0)))]
    if isinstance(r, list):
        res = []
        for x in r:
            if not isinstance(x, dict) or 'item' not in x: return None
            if 'fluid' in x: continue
            res.append((x['item'], max(1, min(99, int(x.get('count', 1)))), int(x.get('weight', 0))))
        return res or None
    return None

recipes = []  # (cat, [(kind,id,count)...], [(id,count,weight)...], weighted, time, eu)
skipped = []

def add_recipe(cat, inputs, outputs, weighted, time=None, eu=None, req=0):
    if not inputs or not outputs: skipped.append((cat, 'empty')); return
    if len(inputs) > 2: skipped.append((cat, 'too many inputs')); return
    if len(outputs) > 3: skipped.append((cat, 'too many outputs')); return
    recipes.append((cat, inputs, outputs, weighted, time or CAT_TIME[cat], eu or CAT_EU[cat], min(60000, max(0, int(req or 0)))))

legacy_files = glob.glob(os.path.join(ROOT, 'legacy_recipes', '**', '*.json'), recursive=True)

def legacy_order(path):
    # Fluid enrichment recipes share the water bucket: try larger lapis counts first.
    if os.path.basename(os.path.dirname(path)) == 'canner_enrich':
        try:
            d = json.load(open(path))
            add = d.get('additive_ingredient', {})
            return (0, -int(add.get('count', 1)), path)
        except Exception:
            pass
    return (1, 0, path)

FLUID_FROM_BUCKET = {
    'minecraft:water': 'minecraft:water_bucket',
    'ic2:distilled_water': 'minecraft:water_bucket',
}
FLUID_TO_BUCKET = {
    'ic2:biomass': 'ic2:biomass_bucket',
    'ic2:construction_foam': 'ic2:construction_foam_bucket',
    'ic2:coolant': 'ic2:coolant_bucket',
}

for p in sorted(legacy_files, key=legacy_order):
    try: d = json.load(open(p))
    except Exception as e: skipped.append((p, str(e))); continue
    t = d.get('type', '')
    folder = os.path.basename(os.path.dirname(p))
    cat = None
    inputs = []
    weighted = bool(d.get('weighted'))
    if t == 'ic2:canner_bottle':
        cat = CAT['canner']
        for key in ('container_ingredient', 'fill_ingredient'):
            x = ing_obj(d.get(key))
            if x: inputs.append(x)
        outs = out_list(d.get('result'))
    elif t == 'ic2:canner_enrich':
        # Fluid -> fluid enrichment. Approximate the fluid with the matching bucket
        # item so it works in the item-slot canner screen.
        cat = CAT['canner']
        fi = d.get('input_ingredient', {})
        fluid = fi.get('fluid', '') if isinstance(fi, dict) else ''
        bucket_in = FLUID_FROM_BUCKET.get(fluid)
        add = ing_obj(d.get('additive_ingredient'))
        res = d.get('result', {})
        res_fluid = res.get('fluid', '') if isinstance(res, dict) else ''
        bucket_out = FLUID_TO_BUCKET.get(res_fluid)
        if bucket_in and bucket_out and add:
            inputs = [('item', bucket_in, 1), add]
            outs = [(bucket_out, 1, 0)]
        else:
            outs = None
    elif t == 'ic2:matter_fabricator':
        cat = CAT['matter_fabricator']
        x = ing_obj(d.get('ingredient'))
        if x: inputs.append(x)
        outs = [('ic2:uu_matter', 1, 0)]
    else:
        cat = CAT.get(folder)
        if cat is None:
            cat = CAT.get(t.replace('ic2:', ''))
        if cat is None: skipped.append((p, 'unknown type '+t)); continue
        raw_ing = d.get('ingredient')
        extra_bucket = False
        if isinstance(raw_ing, dict) and 'fluid' in raw_ing:
            # Fluid ingredient in an item machine: approximate water with a bucket.
            bucket_in = FLUID_FROM_BUCKET.get(raw_ing.get('fluid', ''))
            if bucket_in:
                inputs.append(('item', bucket_in, 1))
                extra_bucket = True
            else:
                skipped.append((p, 'fluid ingredient '+str(raw_ing.get('fluid'))))
                continue
        else:
            x = ing_obj(raw_ing)
            if x: inputs.append(x)
        outs = out_list(d.get('result'))
        if outs and extra_bucket:
            outs = outs + [('minecraft:bucket', 1, 0)] if len(outs) < 3 else outs
    if cat is None or not inputs or not outs:
        skipped.append((p, 'unsupported shape')); continue
    time = None
    req = 0
    if cat == 9:  # blast furnace: reduced duration, air cells required
        dur = d.get('duration')
        if isinstance(dur, int): time = max(100, min(800, dur // 8))
        req = d.get('fluid', 1) if isinstance(d.get('fluid'), int) else 1
    elif cat == 3:  # centrifuge: minimum heat
        req = d.get('minHeat', 0) if isinstance(d.get('minHeat'), int) else 0
    elif cat == 8:  # ore washer: water amount in mB
        req = d.get('amount', 1000) if isinstance(d.get('amount'), int) else 1000
    elif cat == 4:  # block cutter: hardness scales cutting time
        hard = d.get('hardness', 1) if isinstance(d.get('hardness'), int) else 1
        req = hard
        time = max(40, min(400, 40 + hard * 30))
    add_recipe(cat, inputs, outs, weighted, time=time, req=req)

# vanilla smelting recipes for electric/induction/iron furnaces
smelt_count = 0
for p in sorted(glob.glob(os.path.join(ROOT, 'data', 'ic2', 'recipe', '**', '*.json'), recursive=True)):
    try: d = json.load(open(p))
    except Exception: continue
    if d.get('type') != 'minecraft:smelting': continue
    raw_ing = d.get('ingredient')
    if isinstance(raw_ing, str):
        if raw_ing.startswith('#'):
            x = ('tag', raw_ing[1:], 1)
        else:
            x = ('item', raw_ing, 1)
    else:
        x = ing_obj(raw_ing)
    r = d.get('result')
    outs = None
    if isinstance(r, dict) and 'id' in r:
        outs = [(r['id'], max(1, min(99, int(r.get('count', 1)))), 0)]
    elif isinstance(r, str):
        outs = [(r, 1, 0)]
    if not x or not outs: continue
    time = int(d.get('cookingtime', 200)); time = max(20, min(1000, time))
    add_recipe(CAT['furnace'], [x], outs, False, time=time, eu=4)
    smelt_count += 1

# Compressed air cell for the blast furnace (air_cell -> compressed_air_cell).
add_recipe(CAT['compressor'], [('item', 'ic2:air_cell', 1)], [('ic2:compressed_air_cell', 1, 0)], False, time=200, eu=4)

def rust_str(s):
    return '"' + s.replace('\\', '\\\\').replace('"', '\\"') + '"'

lines = []
lines.append('//! Generated by gen_machine.py. Do not edit by hand.')
lines.append('')
lines.append('pub const CAT_MACERATOR: u8 = 0;')
lines.append('pub const CAT_COMPRESSOR: u8 = 1;')
lines.append('pub const CAT_EXTRACTOR: u8 = 2;')
lines.append('pub const CAT_CENTRIFUGE: u8 = 3;')
lines.append('pub const CAT_BLOCK_CUTTER: u8 = 4;')
lines.append('pub const CAT_ROLLING: u8 = 5;')
lines.append('pub const CAT_EXTRUDING: u8 = 6;')
lines.append('pub const CAT_CUTTING: u8 = 7;')
lines.append('pub const CAT_ORE_WASHER: u8 = 8;')
lines.append('pub const CAT_BLAST_FURNACE: u8 = 9;')
lines.append('pub const CAT_CANNER: u8 = 10;')
lines.append('pub const CAT_FURNACE: u8 = 11;')
lines.append('pub const CAT_MATTER: u8 = 12;')
lines.append('')
lines.append('pub struct Ing { pub id: &\'static str, pub tag: bool, pub count: u8 }')
lines.append('pub struct Out { pub id: &\'static str, pub count: u8, pub weight: u8 }')
lines.append('pub struct Recipe { pub category: u8, pub inputs: &\'static [Ing], pub outputs: &\'static [Out], pub weighted: bool, pub time: u16, pub eu: u8, pub req: u16 }')
lines.append('')
lines.append('pub const RECIPES: &[Recipe] = &[')
for cat, inputs, outputs, weighted, time, eu, req in recipes:
    ins = ', '.join(f'Ing {{ id: {rust_str(i)}, tag: {"true" if k=="tag" else "false"}, count: {c} }}' for k, i, c in inputs)
    outs = ', '.join(f'Out {{ id: {rust_str(i)}, count: {c}, weight: {w} }}' for i, c, w in outputs)
    lines.append(f'    Recipe {{ category: {cat}, inputs: &[{ins}], outputs: &[{outs}], weighted: {"true" if weighted else "false"}, time: {time}, eu: {eu}, req: {req} }},')
lines.append('];')
open(os.path.join(ROOT, 'src', 'machine_recipes.rs'), 'w').write('\n'.join(lines) + '\n')
print('recipes:', len(recipes), 'smelting added:', smelt_count, 'skipped:', len(skipped))
for c in sorted(set(r[0] for r in recipes)):
    print('  cat', c, sum(1 for r in recipes if r[0] == c))

# ---------------- block specs ----------------
blocks = sorted(os.path.splitext(os.path.basename(p))[0] for p in glob.glob(os.path.join(ROOT, 'assets', 'ic2', 'blockstates', '*.json')))

def is_cable(n):
    return 'cable' in n

def is_generator(n):
    return any(k in n for k in ('generator', 'kinetic', 'reactor', 'nuke', 'solar_distiller'))

def is_storage(n):
    return any(k in n for k in ('batbox', 'cesu', 'mfe', 'mfsu', 'chargepad', 'transformer', 'storage_box', 'tank', 'teleporter', 'tesla_coil', 'buffer', 'luminator', 'terraformer'))

PROC_WORDS = ('macerator', 'recycler', 'compressor', 'extractor', 'furnace', 'block_cutter', 'canner',
              'centrifuge', 'ore_washing_plant', 'metal_former', 'matter_fabricator', 'mass_fabricator',
              'replicator', 'uu_assembly_bench', 'uu_scanner', 'pattern_storage', 'electrolyzer',
              'fermenter', 'fluid_bottler', 'fluid_distributor', 'weighted_fluid_distributor',
              'fluid_regulator', 'condenser', 'crop_matron', 'crop_harvester', 'miner', 'pump',
              'sorting_machine', 'batch_crafter', 'industrial_workbench', 'electric_', 'steam_',
              'liquid_heat_exchanger', 'classic_canner', 'classic_compressor', 'classic_mass_fabricator',
              'classic_electrolyzer', 'classic_nuke', 'matter_generator', 'machine')
def is_processing(n):
    return any(k in n for k in PROC_WORDS) and not is_cable(n) and not is_generator(n) and not is_storage(n)

REACTOR_PARTS = ('reactor_access_hatch', 'reactor_chamber', 'reactor_fluid_port', 'reactor_redstone_port', 'reactor_vessel')

def classify(n):
    if n.endswith('_crop'): return None
    if n in REACTOR_PARTS: return 3
    if is_cable(n): return 0
    if is_generator(n): return 2
    if is_storage(n): return 3
    if is_processing(n): return 1
    return None

def cap_rate(n, kind):
    # capacity, rate/throughput
    if kind == 0:
        if 'glass_fibre' in n: t = 512
        elif 'gold' in n: t = 128
        elif 'iron' in n: t = 256
        else: t = 32
        return (2048, t)
    if kind == 2:
        if 'nuclear' in n or 'nuke' in n: return (12000, 40)
        if 'solar' in n: return (4000, 6)
        if 'wind' in n: return (4000, 8)
        if 'water' in n: return (4000, 4)
        if 'geothermal' in n: return (8000, 20)
        if 'semifluid' in n: return (8000, 16)
        if 'steam' in n: return (8000, 20)
        if 'stirling' in n: return (8000, 12)
        if 'rt_' in n: return (8000, 16)
        if 'creative' in n: return (100000, 2048)
        return (6000, 20)
    if kind == 3:
        if 'mfsu' in n: return (40_000_000, 2048)
        if 'mfe' in n or 'classic_mfe' in n: return (4_000_000, 512)
        if 'cesu' in n: return (300_000, 128)
        if 'batbox' in n: return (40_000, 32)
        if 'chargepad' in n: return (40_000, 128)
        if n == 'lv_transformer': return (1000, 32)
        if n == 'mv_transformer': return (1000, 128)
        if n == 'hv_transformer': return (1000, 512)
        if n == 'ev_transformer': return (1000, 2048)
        if 'transformer' in n: return (1000, 128)
        return (100_000, 128)
    # processing capacities
    if 'blast_furnace' in n: return (8000, 12)
    if 'centrifuge' in n: return (4000, 6)
    if 'ore_washing' in n: return (4000, 6)
    if 'metal_former' in n: return (2000, 8)
    if 'block_cutter' in n: return (2000, 8)
    if 'matter' in n or 'mass_fabricator' in n or 'replicator' in n: return (8000, 8)
    if 'canner' in n: return (1000, 6)
    if 'extractor' in n or 'compressor' in n: return (800, 4)
    if 'furnace' in n: return (1000, 4)
    if 'macerator' in n or 'recycler' in n: return (800, 4)
    return (1000, 4)

specs = []
menu_blocks = []
for n in blocks:
    k = classify(n)
    if k is None: continue
    cap, rate = cap_rate(n, k)
    specs.append((n, k, cap, rate))
    if k != 0:
        menu_blocks.append(n)

# write machine block specs Rust
lines = ['//! Generated by gen_machine.py. Do not edit by hand.', '',
         'pub struct BlockSpec { pub name: &\'static str, pub kind: u8, pub capacity: u32, pub rate: u16 }',
         'pub const K_CABLE: u8 = 0;', 'pub const K_PROCESSING: u8 = 1;', 'pub const K_GENERATOR: u8 = 2;', 'pub const K_STORAGE: u8 = 3;', '',
         'pub const BLOCK_SPECS: &[BlockSpec] = &[']
for n, k, cap, rate in specs:
    lines.append(f'    BlockSpec {{ name: {rust_str(n)}, kind: {k}, capacity: {cap}, rate: {rate} }},')
lines.append('];')
lines.append('')
lines.append('pub const MENU_BLOCKS: &[&str] = &[')
for n in menu_blocks:
    lines.append(f'    {rust_str(n)},')
lines.append('];')
lines.append('')
lines.append('/// (crop block name, highest age) read from the blockstate variants.')
lines.append('pub const CROP_MAX_AGE: &[(&str, u8)] = &[')
crop_max = {}
for n in blocks:
    if not n.endswith('_crop'): continue
    try:
        bs = json.load(open(os.path.join(ROOT, 'assets', 'ic2', 'blockstates', n + '.json')))
        ages = []
        for key in bs.get('variants', {}):
            m = re.match(r'(?:^|,)age=(\d+)', key)
            if m: ages.append(int(m.group(1)))
        if ages: crop_max[n] = max(ages)
    except Exception:
        pass
for n, age in sorted(crop_max.items()):
    lines.append(f'    ({rust_str(n)}, {age}),')
lines.append('];')
open(os.path.join(ROOT, 'src', 'machine_blocks.rs'), 'w').write('\n'.join(lines) + '\n')

STORAGE_MENUS = {
    'wooden_storage_box': 9,
    'iron_storage_box': 18,
    'bronze_storage_box': 27,
    'steel_storage_box': 36,
    'iridium_storage_box': 45,
}

# add menu field to menu block JSONs and remove stale ones
for p in glob.glob(os.path.join(ROOT, 'data', 'ic2', 'horizon', 'block', '*.json')):
    n = os.path.splitext(os.path.basename(p))[0]
    d = json.load(open(p))
    want = n in menu_blocks
    menu = f'ic2:storage_{STORAGE_MENUS[n]}' if n in STORAGE_MENUS else 'ic2:machine'
    changed = False
    if want and d.get('menu') != menu:
        d['menu'] = menu; changed = True
    if not want and 'menu' in d:
        d.pop('menu', None); changed = True
    if changed:
        json.dump(d, open(p, 'w'), indent=2, ensure_ascii=False)

# write menu types
os.makedirs(os.path.join(ROOT, 'data', 'ic2', 'horizon', 'menu'), exist_ok=True)
json.dump({'slots': 5, 'data_slots': 12, 'results': [2, 3, 4], 'inputs': [0, 1]},
          open(os.path.join(ROOT, 'data', 'ic2', 'horizon', 'menu', 'machine.json'), 'w'), indent=2)
for n, slots in STORAGE_MENUS.items():
    json.dump({'slots': slots, 'data_slots': 0, 'results': [], 'inputs': list(range(slots))},
              open(os.path.join(ROOT, 'data', 'ic2', 'horizon', 'menu', f'storage_{slots}.json'), 'w'), indent=2)

print('block specs:', len(specs), 'menu blocks:', len(menu_blocks))
print('kinds:', collections.Counter(s[1] for s in specs))
print('menu sample:', menu_blocks[:10])
