#!/usr/bin/env python3
"""Generate Horizon block/item/creative-tab declarations and modern item model definitions for IC2."""
import json, os, glob

ROOT = os.path.dirname(os.path.abspath(__file__))
ASSETS = os.path.join(ROOT, "assets", "ic2")
HORIZON = os.path.join(ROOT, "data", "ic2", "horizon")

blocks = sorted(os.path.splitext(os.path.basename(p))[0] for p in glob.glob(os.path.join(ASSETS, "blockstates", "*.json")))
items = sorted(os.path.splitext(os.path.basename(p))[0] for p in glob.glob(os.path.join(ASSETS, "models", "item", "*.json")))
item_set = set(items)
block_set = set(blocks)

TEMPLATE_PROPS = {
    "minecraft:stone": set(),
    "minecraft:oak_planks": set(),
    "minecraft:oak_door": {"facing","half","hinge","open","powered"},
    "minecraft:oak_trapdoor": {"facing","half","open","powered","waterlogged"},
    "minecraft:oak_fence_gate": {"facing","in_wall","open","powered"},
    "minecraft:oak_button": {"face","facing","powered"},
    "minecraft:oak_pressure_plate": {"powered"},
    "minecraft:oak_stairs": {"facing","half","shape","waterlogged"},
    "minecraft:oak_slab": {"type","waterlogged"},
    "minecraft:oak_fence": {"east","north","south","west","waterlogged"},
    "minecraft:oak_sapling": {"stage"},
    "minecraft:oak_leaves": {"distance","persistent","waterlogged"},
    "minecraft:oak_log": {"axis"},
    "minecraft:oak_wood": {"axis"},
    "minecraft:wheat": {"age"},
}

def scan_blockstate(name):
    p = os.path.join(ASSETS, "blockstates", name + ".json")
    d = json.load(open(p))
    props = {}

    def add(kv):
        for part in kv.split(","):
            if "=" not in part: continue
            k, v = part.split("=", 1)
            k = k.strip(); v = v.strip()
            vals = props.setdefault(k, [])
            for item in v.split("|"):
                item = item.strip()
                if item not in vals: vals.append(item)

    for k in (d.get("variants") or {}).keys():
        if k: add(k)

    def walk_when(w):
        if not isinstance(w, dict): return
        if "OR" in w:
            for x in w["OR"]: walk_when(x)
        elif "AND" in w:
            for x in w["AND"]: walk_when(x)
        else:
            for k, v in w.items():
                if isinstance(v, str): add(f"{k}={v}")
                elif isinstance(v, list):
                    for x in v: add(f"{k}={x}")
    for part in d.get("multipart") or []:
        walk_when(part.get("when"))

    # determine sensible default state
    default = {}
    for k, vals in props.items():
        if set(vals) <= {"true", "false"}:
            default[k] = "false" if "false" in vals else vals[0]
        elif "0" in vals:
            default[k] = "0"
        elif "none" in vals:
            default[k] = "none"
        elif "plain" in vals:
            default[k] = "plain"
        elif "normal" in vals:
            default[k] = "normal"
        else:
            default[k] = vals[0]
    return props, default

def block_template_and_props(name):
    tpl = "minecraft:stone"
    def match(suffixes):
        for sfx, t in suffixes:
            if name.endswith(sfx): return t
        return None
    t = None
    if name in ("rubber_door", "reinforced_door"): t = "minecraft:oak_door"
    elif name == "rubber_trapdoor": t = "minecraft:oak_trapdoor"
    elif name == "rubber_fence_gate": t = "minecraft:oak_fence_gate"
    elif name == "rubber_button": t = "minecraft:oak_button"
    elif name == "rubber_pressure_plate": t = "minecraft:oak_pressure_plate"
    elif name == "rubber_stairs": t = "minecraft:oak_stairs"
    elif name in ("rubber_slab", "foam"): t = "minecraft:oak_slab"
    elif name in ("rubber_fence", "iron_fence"): t = "minecraft:oak_fence"
    elif name == "rubber_sapling": t = "minecraft:oak_sapling"
    elif name == "rubber_leaves": t = "minecraft:oak_leaves"
    elif name in ("rubber_log", "stripped_rubber_log"): t = "minecraft:oak_log"
    elif name in ("rubber_wood", "stripped_rubber_wood"): t = "minecraft:oak_wood"
    elif name == "rubber_planks": t = "minecraft:oak_planks"
    elif name == "crop" or name.endswith("_crop"): t = "minecraft:wheat"
    if t: tpl = t
    props, default = scan_blockstate(name)
    known = TEMPLATE_PROPS.get(tpl, set())
    extra_props = {k: v for k, v in props.items() if k not in known}
    extra_default = {k: default[k] for k in extra_props}
    decl = {"template": tpl}
    if extra_props:
        sp = {}
        for k, vals in extra_props.items():
            if set(vals) <= {"true", "false"}:
                sp[k] = {"type": "boolean"}
            else:
                sp[k] = {"type": "enum", "values": vals}
        decl["state_properties"] = sp
        decl["default_state"] = extra_default
    return decl

# ---------- clean and write ----------
os.makedirs(HORIZON, exist_ok=True)
for sub in ("block", "item", "creative_tab"):
    d = os.path.join(HORIZON, sub)
    os.makedirs(d, exist_ok=True)
    for p in glob.glob(os.path.join(d, "*.json")):
        os.remove(p)

# block declarations
for name in blocks:
    decl = block_template_and_props(name)
    decl["item"] = name in item_set
    json.dump(decl, open(os.path.join(HORIZON, "block", name + ".json"), "w"), indent=2, ensure_ascii=False)

# modern item model definitions for every item model
items_dir = os.path.join(ASSETS, "items")
os.makedirs(items_dir, exist_ok=True)
for name in items:
    json.dump({"model": {"type": "minecraft:model", "model": f"ic2:item/{name}"}},
              open(os.path.join(items_dir, name + ".json"), "w"), indent=2)

# item declarations for pure items
TOOLS = {
    "pickaxe": "minecraft:iron_pickaxe", "axe": "minecraft:iron_axe", "shovel": "minecraft:iron_shovel",
    "hoe": "minecraft:iron_hoe", "sword": "minecraft:iron_sword", "hammer": "minecraft:iron_axe",
    "wrench": "minecraft:iron_pickaxe", "cutter": "minecraft:shears", "treetap": "minecraft:iron_hoe",
    "scanner": "minecraft:iron_hoe", "mace": "minecraft:iron_axe", "saw": "minecraft:shears",
    "drill": "minecraft:iron_pickaxe", "chainsaw": "minecraft:iron_axe",
}
ARMOR = {
    "helmet": "minecraft:iron_helmet", "chestplate": "minecraft:iron_chestplate",
    "leggings": "minecraft:iron_leggings", "boots": "minecraft:iron_boots",
}
def item_decl(name):
    d = {"template": "minecraft:iron_ingot"}
    for sfx, tpl in TOOLS.items():
        if name.endswith("_" + sfx) or name.endswith(sfx):
            d["template"] = tpl
            d["max_stack_size"] = 1
            return d
    for sfx, tpl in ARMOR.items():
        if name.endswith("_" + sfx) or name.endswith(sfx):
            d["template"] = tpl
            d["max_stack_size"] = 1
            return d
    if name.endswith("_boat"):
        d = {"template": "minecraft:oak_boat", "max_stack_size": 1}
    elif name.endswith("_treetap"):
        d = {"template": "minecraft:iron_hoe", "max_stack_size": 1}
    return d

for name in items:
    if name in block_set:
        continue
    d = item_decl(name)
    d.setdefault("components", {})["minecraft:item_model"] = f"ic2:{name}"
    json.dump(d, open(os.path.join(HORIZON, "item", name + ".json"), "w"), indent=2, ensure_ascii=False)

# creative tabs: split blocks / machines / items
block_ids = [f"ic2:{b}" for b in blocks if b in item_set]
item_ids = [f"ic2:{i}" for i in items if i not in block_set]
machines = [i for i in block_ids if any(k in i for k in (
    "macerator","compressor","extractor","furnace","compactor","cutter","canner","former","centrifuge",
    "generator","reactor","batbox","cesu","mfe","mfsu","chargepad","transformer","cable","pipe","tank",
    "pump","reactor","solar","wind","water","geothermal","semifluid","steam","stirling","kinetic","electric"))]
other_blocks = [i for i in block_ids if i not in machines]
tabs = [
    ("ic2_machines", "IC2: Machines", "ic2:macerator", machines or block_ids),
    ("ic2_blocks", "IC2: Blocks", "ic2:rubber_planks", other_blocks or block_ids),
    ("ic2_items", "IC2: Items", "ic2:copper_ingot", item_ids or block_ids),
]
for name, title, icon, ids in tabs:
    if not ids: continue
    if icon not in ids: icon = ids[0]
    json.dump({"title": title, "icon": icon, "items": ids},
              open(os.path.join(HORIZON, "creative_tab", name + ".json"), "w"), indent=2, ensure_ascii=False)

print(f"blocks={len(blocks)} block_items={len(block_ids)} pure_items={len(item_ids)} machines={len(machines)} tabs={len([t for t in tabs if t[3]])}")
