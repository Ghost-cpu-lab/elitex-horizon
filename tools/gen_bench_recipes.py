#!/usr/bin/env python3
"""Generates native/src/hooks/bench_recipes.rs from Elite X gunsmith recipes and content index."""

import json
import re
from pathlib import Path

ROOT = Path("/home/Wess2/horizon-research/elitex-port")
SRC = ROOT / "unpacked/assets/elitex/custom/elitex_quality_guns"
CONTENT = ROOT / "content"
OUT = ROOT / "native/src/hooks/bench_recipes.rs"


def load_json5(path: Path):
    text = path.read_text(encoding="utf-8", errors="replace")
    text = re.sub(r"//[^\n]*", "", text)
    text = re.sub(r"/\*.*?\*/", "", text, flags=re.S)
    text = re.sub(r",\s*([}\]])", r"\1", text)
    return json.loads(text)


TAG_TO_ENUM = {
    "forge:ingots/iron": "Ing::TagIronIngot",
    "forge:ingots/gold": "Ing::TagGoldIngot",
    "forge:ingots/copper": "Ing::TagCopperIngot",
    "forge:nuggets/iron": "Ing::TagIronNugget",
    "forge:gems/diamond": "Ing::TagDiamond",
    "forge:dusts/redstone": "Ing::TagRedstone",
    "forge:gunpowder": "Ing::TagGunpowder",
    "forge:glass": "Ing::TagGlass",
    "forge:leather": "Ing::TagLeather",
    "forge:nether_stars": "Ing::TagNetherStar",
    "minecraft:planks": "Ing::TagPlanks",
    "minecraft:logs": "Ing::TagLogs",
}

SPECIAL_GUNS = {
    "raygun_bo6",
    "ray_gun_mk2",
    "wonder_waffle",
    "origin_fire_staff",
    "origin_ice_staff",
    "origin_electric_staff",
    "origin_wind_staff",
    "mustang_and_sally",
}

GUN_TYPE_TO_CAT = {
    "rifle": "Category::Rifles",
    "pistol": "Category::Pistols",
    "smg": "Category::Smg",
    "shotgun": "Category::Shotguns",
    "sniper": "Category::Snipers",
    "mg": "Category::Lmg",
    "rpg": "Category::Special",
}

# Fallback recipes for the 6 remapped TaCZ calibers & any gun/attachment without a dedicated recipe file
FALLBACK_AMMO_RECIPES = {
    "9mm": (60, [("Ing::TagCopperIngot", 2), ("Ing::TagGunpowder", 1)]),
    "45acp": (48, [("Ing::TagCopperIngot", 3), ("Ing::TagGunpowder", 1)]),
    "556x45": (48, [("Ing::TagIronIngot", 3), ("Ing::TagGunpowder", 2)]),
    "762x39": (48, [("Ing::TagIronIngot", 4), ("Ing::TagGunpowder", 2)]),
    "12g": (36, [("Ing::TagCopperIngot", 3), ("Ing::TagGunpowder", 2), ("Ing::TagRedstone", 1)]),
    "308": (36, [("Ing::TagIronIngot", 4), ("Ing::TagCopperIngot", 2), ("Ing::TagGunpowder", 2)]),
}


def parse_materials(recipe_obj):
    mats = []
    for m in recipe_obj.get("materials", []):
        cnt = max(1, int(m.get("count", 1)))
        it = m.get("item", {})
        if "tag" in it and it["tag"] in TAG_TO_ENUM:
            mats.append((TAG_TO_ENUM[it["tag"]], cnt))
        elif "item" in it:
            mats.append((f'Ing::Item("{it["item"]}")', cnt))
    return mats


def rs_str(s: str) -> str:
    return json.dumps(s, ensure_ascii=False)


def main():
    lang_pt = json.loads((CONTENT / "assets/elitex/lang/pt_br.json").read_text(encoding="utf-8"))
    lang_en = json.loads((CONTENT / "assets/elitex/lang/en_us.json").read_text(encoding="utf-8"))
    index = json.loads((CONTENT / "data/elitex/tacz/index.json").read_text(encoding="utf-8"))

    # Load all gunsmith recipe JSONs indexed by (type, short_id)
    raw_recipes = {}
    for p in sorted((SRC / "data/elitex/recipes").rglob("*.json")):
        if "/block/" in p.as_posix():
            continue
        try:
            d = load_json5(p)
        except Exception:
            continue
        if d.get("type") != "tacz:gun_smith_table_crafting":
            continue
        res = d.get("result", {})
        rid = res.get("id", "")
        short = rid.split(":", 1)[-1]
        raw_recipes[(res.get("type", ""), short)] = d

    rows = []

    # 1. Guns (47)
    for full_id in index["guns"]:
        short = full_id.split(":", 1)[-1]
        name = lang_pt.get(f"item.elitex.{short}") or lang_en.get(f"item.elitex.{short}") or short
        # Determine category from gun index type
        idx_path = SRC / f"data/elitex/index/guns/{short}.json"
        gtype = "rifle"
        if idx_path.exists():
            try:
                gtype = load_json5(idx_path).get("type", "rifle")
            except Exception:
                pass
        cat = "Category::Special" if short in SPECIAL_GUNS else GUN_TYPE_TO_CAT.get(gtype, "Category::Rifles")
        rec = raw_recipes.get(("gun", short))
        if rec:
            mats = parse_materials(rec)
        else:
            # Dual HR or any gun without recipe file
            mats = [("Ing::TagIronIngot", 24), ("Ing::TagGoldIngot", 4), ("Ing::TagDiamond", 2)]
        rows.append((full_id, name, cat, 1, mats))

    # 2. Ammos (20)
    for full_id in index["ammo"]:
        short = full_id.split(":", 1)[-1]
        name = lang_pt.get(f"item.elitex.{short}") or lang_en.get(f"item.elitex.{short}") or short
        rec = raw_recipes.get(("ammo", short))
        if rec:
            cnt = max(1, int(rec.get("result", {}).get("count", 32)))
            mats = parse_materials(rec)
        elif short in FALLBACK_AMMO_RECIPES:
            cnt, mats = FALLBACK_AMMO_RECIPES[short]
        else:
            cnt, mats = 32, [("Ing::TagIronIngot", 3), ("Ing::TagGunpowder", 1)]
        rows.append((full_id, name, "Category::Ammo", cnt, mats))

    # 3. Attachments (16)
    for full_id in index["attachments"]:
        short = full_id.split(":", 1)[-1]
        name = lang_pt.get(f"item.elitex.{short}") or lang_en.get(f"item.elitex.{short}") or short
        rec = raw_recipes.get(("attachment", short))
        if rec:
            mats = parse_materials(rec)
        else:
            mats = [("Ing::TagIronIngot", 12), ("Ing::TagGlass", 1)]
        rows.append((full_id, name, "Category::Attachments", 1, mats))

    lines = [
        "//! Auto-generated Gun Smith Table recipes for Elite X Quality Guns.",
        "//! Generated by tools/gen_bench_recipes.py.",
        "",
        "#[derive(Clone, Copy, Debug, PartialEq, Eq)]",
        "pub enum Category {",
        "    Rifles,",
        "    Pistols,",
        "    Smg,",
        "    Shotguns,",
        "    Snipers,",
        "    Lmg,",
        "    Special,",
        "    Ammo,",
        "    Attachments,",
        "}",
        "",
        "impl Category {",
        "    pub const ALL: &'static [Category] = &[",
        "        Category::Rifles,",
        "        Category::Pistols,",
        "        Category::Smg,",
        "        Category::Shotguns,",
        "        Category::Snipers,",
        "        Category::Lmg,",
        "        Category::Special,",
        "        Category::Ammo,",
        "        Category::Attachments,",
        "    ];",
        "",
        "    pub const fn label(self) -> &'static str {",
        "        match self {",
        '            Category::Rifles => "Rifles",',
        '            Category::Pistols => "Pistolas",',
        '            Category::Smg => "SMGs",',
        '            Category::Shotguns => "12g",',
        '            Category::Snipers => "Snipers",',
        '            Category::Lmg => "LMGs",',
        '            Category::Special => "Especiais",',
        '            Category::Ammo => "Munição",',
        '            Category::Attachments => "Peças",',
        "        }",
        "    }",
        "}",
        "",
        "#[derive(Clone, Copy, Debug, PartialEq, Eq)]",
        "pub enum Ing {",
        "    TagIronIngot,",
        "    TagGoldIngot,",
        "    TagCopperIngot,",
        "    TagIronNugget,",
        "    TagDiamond,",
        "    TagRedstone,",
        "    TagGunpowder,",
        "    TagGlass,",
        "    TagLeather,",
        "    TagNetherStar,",
        "    TagPlanks,",
        "    TagLogs,",
        "    Item(&'static str),",
        "}",
        "",
        "impl Ing {",
        "    /// Representative vanilla item id for GUI icon display.",
        "    pub const fn icon_item(self) -> &'static str {",
        "        match self {",
        '            Ing::TagIronIngot => "minecraft:iron_ingot",',
        '            Ing::TagGoldIngot => "minecraft:gold_ingot",',
        '            Ing::TagCopperIngot => "minecraft:copper_ingot",',
        '            Ing::TagIronNugget => "minecraft:iron_nugget",',
        '            Ing::TagDiamond => "minecraft:diamond",',
        '            Ing::TagRedstone => "minecraft:redstone",',
        '            Ing::TagGunpowder => "minecraft:gunpowder",',
        '            Ing::TagGlass => "minecraft:glass",',
        '            Ing::TagLeather => "minecraft:leather",',
        '            Ing::TagNetherStar => "minecraft:nether_star",',
        '            Ing::TagPlanks => "minecraft:oak_planks",',
        '            Ing::TagLogs => "minecraft:oak_log",',
        "            Ing::Item(id) => id,",
        "        }",
        "    }",
        "",
        "    /// Human-readable PT-BR ingredient name.",
        "    pub fn label(self) -> &'static str {",
        "        match self {",
        '            Ing::TagIronIngot => "Barra de Ferro",',
        '            Ing::TagGoldIngot => "Barra de Ouro",',
        '            Ing::TagCopperIngot => "Barra de Cobre",',
        '            Ing::TagIronNugget => "Pepita de Ferro",',
        '            Ing::TagDiamond => "Diamante",',
        '            Ing::TagRedstone => "Redstone",',
        '            Ing::TagGunpowder => "Pólvora",',
        '            Ing::TagGlass => "Vidro",',
        '            Ing::TagLeather => "Couro",',
        '            Ing::TagNetherStar => "Estrela do Nether",',
        '            Ing::TagPlanks => "Tábuas",',
        '            Ing::TagLogs => "Tronco",',
        '            Ing::Item("minecraft:black_dye") => "Corante Preto",',
        '            Ing::Item("minecraft:white_dye") => "Corante Branco",',
        '            Ing::Item("minecraft:green_dye") => "Corante Verde",',
        '            Ing::Item("minecraft:light_gray_dye") => "Corante Cinza-Claro",',
        '            Ing::Item("minecraft:blaze_powder") => "Pó de Blaze",',
        '            Ing::Item("minecraft:blue_ice") => "Gelo Azul",',
        '            Ing::Item("minecraft:packed_ice") => "Gelo Compactado",',
        '            Ing::Item("minecraft:end_crystal") => "Cristal do End",',
        '            Ing::Item("minecraft:end_rod") => "Haste do End",',
        '            Ing::Item("minecraft:ender_pearl") => "Pérola do Ender",',
        '            Ing::Item("minecraft:feather") => "Pena",',
        '            Ing::Item("minecraft:ghast_tear") => "Lágrima de Ghast",',
        '            Ing::Item("minecraft:glass") => "Vidro",',
        '            Ing::Item("minecraft:glowstone_dust") => "Pó de Pedra Luminosa",',
        '            Ing::Item("minecraft:leather") => "Couro",',
        '            Ing::Item("minecraft:magma_block") => "Bloco de Magma",',
        '            Ing::Item("minecraft:netherrack") => "Netherrack",',
        '            Ing::Item("minecraft:observer") => "Observador",',
        '            Ing::Item("minecraft:phantom_membrane") => "Membrana de Phantom",',
        '            Ing::Item("minecraft:quartz") => "Quartzo do Nether",',
        '            Ing::Item("minecraft:redstone") => "Redstone",',
        '            Ing::Item("minecraft:repeater") => "Repetidor",',
        '            Ing::Item("minecraft:stick") => "Graveto",',
        '            Ing::Item("minecraft:sugar") => "Açúcar",',
        "            Ing::Item(id) => id.strip_prefix(\"minecraft:\").unwrap_or(id),",
        "        }",
        "    }",
        "",
        "    /// Returns true if an inventory item id satisfies this ingredient.",
        "    pub fn matches(self, item_id: &str) -> bool {",
        "        match self {",
        '            Ing::TagIronIngot => item_id == "minecraft:iron_ingot",',
        '            Ing::TagGoldIngot => item_id == "minecraft:gold_ingot",',
        '            Ing::TagCopperIngot => item_id == "minecraft:copper_ingot",',
        '            Ing::TagIronNugget => item_id == "minecraft:iron_nugget",',
        '            Ing::TagDiamond => item_id == "minecraft:diamond",',
        '            Ing::TagRedstone => item_id == "minecraft:redstone",',
        '            Ing::TagGunpowder => item_id == "minecraft:gunpowder",',
        '            Ing::TagGlass => item_id == "minecraft:glass" || item_id.ends_with("_stained_glass"),',
        '            Ing::TagLeather => item_id == "minecraft:leather",',
        '            Ing::TagNetherStar => item_id == "minecraft:nether_star",',
        '            Ing::TagPlanks => item_id.ends_with("_planks"),',
        '            Ing::TagLogs => item_id.ends_with("_log") || item_id.ends_with("_stem") || item_id.ends_with("_wood"),',
        "            Ing::Item(id) => item_id == id,",
        "        }",
        "    }",
        "}",
        "",
        "#[derive(Clone, Copy, Debug)]",
        "pub struct BenchRecipe {",
        "    pub item_id: &'static str,",
        "    pub name: &'static str,",
        "    pub category: Category,",
        "    pub count: u32,",
        "    pub materials: &'static [(Ing, u32)],",
        "}",
        "",
        "pub const RECIPES: &[BenchRecipe] = &[",
    ]

    for item_id, name, cat, count, mats in rows:
        mat_str = ", ".join(f"({ing}, {cnt})" for ing, cnt in mats)
        lines.append(
            f"    BenchRecipe {{ item_id: {rs_str(item_id)}, name: {rs_str(name)}, category: {cat}, count: {count}, materials: &[{mat_str}] }},"
        )

    lines.append("];")
    lines.append("")
    OUT.write_text("\n".join(lines), encoding="utf-8")
    print(f"Wrote {len(rows)} recipes to {OUT}")


if __name__ == "__main__":
    main()
