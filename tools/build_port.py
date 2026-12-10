#!/usr/bin/env python3
"""
Elite X Quality Guns -> Horizon (Minecraft 26.3) Content Mod pipeline.

Reads unpacked/assets/elitex/custom/elitex_quality_guns/ and generates:
  1. content/          Complete Horizon content mod (id = "elitex", api = "0.2")
                       matching the exact contract in PLANO.md for Claude's native mod (`elitex_core`).
  2. build/elitex.hmod Packaged `.hmod` archive ready for testing in a dev instance.

Does NOT touch native/ (owned by Claude).
"""

import glob
import json
import re
import shutil
import zipfile
from pathlib import Path

ROOT = Path("/home/Wess2/horizon-research/elitex-port")
SRC = ROOT / "unpacked/assets/elitex/custom/elitex_quality_guns"
CONTENT = ROOT / "content"
BUILD = ROOT / "build"

# Easy-to-swap vanilla template constants (per PLANO.md)
GUN_TEMPLATE = "minecraft:stick"
AMMO_TEMPLATE = "minecraft:iron_nugget"
ATTACHMENT_TEMPLATE = "minecraft:iron_ingot"
WORKBENCH_TEMPLATE = "minecraft:stonecutter"

# Vanilla ingredient mapping for TaCZ recipe tags
TAG_MAP = {
    "forge:ingots/iron": "minecraft:iron_ingot",
    "forge:ingots/gold": "minecraft:gold_ingot",
    "forge:ingots/copper": "minecraft:copper_ingot",
    "forge:nuggets/iron": "minecraft:iron_nugget",
    "forge:gems/diamond": "minecraft:diamond",
    "forge:dusts/redstone": "minecraft:redstone",
    "forge:gunpowder": "minecraft:gunpowder",
    "forge:glass": "minecraft:glass",
    "forge:leather": "minecraft:leather",
    "forge:nether_stars": "minecraft:nether_star",
    "minecraft:planks": "#minecraft:planks",
    "minecraft:logs": "#minecraft:logs",
}

# Classic TaCZ items referenced by Elite X (remapped to elitex:* so the port is standalone)
TACZ_AMMO_REMAP = {
    "tacz:9mm": ("9mm", "9mm Parabellum Ammo", "Munição 9mm Parabellum", 64),
    "tacz:556x45": ("556x45", "5.56x45mm NATO Ammo", "Munição 5.56x45mm NATO", 64),
    "tacz:762x39": ("762x39", "7.62x39mm Rifle Ammo", "Munição 7.62x39mm", 64),
    "tacz:45acp": ("45acp", ".45 ACP Ammo", "Munição .45 ACP", 64),
    "tacz:12g": ("12g", "12 Gauge Shotgun Shells", "Cartucho Calibre 12", 48),
    "tacz:308": ("308", ".308 Winchester Ammo", "Munição .308 Winchester", 48),
}

TACZ_ATT_REMAP = {
    "tacz:scope_standard_8x": ("scope_standard_8x", "Standard 8x Scope", "Mira Telescópica 8x", "scope"),
}


def load_json5(path: Path):
    txt = path.read_text(encoding="utf-8-sig")
    out_lines = []
    for line in txt.splitlines():
        in_str = False
        esc = False
        cut = len(line)
        for i, ch in enumerate(line):
            if esc:
                esc = False
                continue
            if ch == "\\" and in_str:
                esc = True
                continue
            if ch == '"':
                in_str = not in_str
            elif not in_str and ch == "/" and i + 1 < len(line) and line[i + 1] == "/":
                cut = i
                break
        out_lines.append(line[:cut])
    txt = "\n".join(out_lines)
    txt = re.sub(r",\s*([}\]])", r"\1", txt)
    return json.loads(txt)


def sanitize_id(s: str) -> str:
    return re.sub(r"[^a-z0-9_]", "_", s.lower())


def sanitize_rel_path(rel: str) -> str:
    parts = [re.sub(r"[^a-z0-9._-]", "_", p.lower()) for p in rel.replace("\\", "/").split("/")]
    return "/".join(p for p in parts if p)


def write_json(path: Path, obj, compact: bool = False):
    path.parent.mkdir(parents=True, exist_ok=True)
    if compact:
        path.write_text(json.dumps(obj, separators=(",", ":"), ensure_ascii=False), encoding="utf-8")
    else:
        path.write_text(json.dumps(obj, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")


def convert_recipe(tacz_recipe: dict, result_item_id: str, default_count: int = 1):
    mats = tacz_recipe.get("materials", [])
    unique_mats = []
    for m in mats:
        it = m.get("item", {})
        cnt = int(m.get("count", 1))
        if "tag" in it:
            ing = TAG_MAP.get(it["tag"], "minecraft:iron_ingot")
        elif "item" in it:
            ing = it["item"]
        else:
            ing = "minecraft:iron_ingot"
        unique_mats.append((ing, cnt))
    if not unique_mats:
        unique_mats = [("minecraft:iron_ingot", 4), ("minecraft:gunpowder", 1)]

    ingredients = []
    total = sum(c for _, c in unique_mats)
    if total <= 9:
        for ing, cnt in unique_mats:
            ingredients.extend([ing] * cnt)
    else:
        unique_mats = unique_mats[:9]
        alloc = [1] * len(unique_mats)
        rem = 9 - len(unique_mats)
        weights = [max(1, c - 1) for _, c in unique_mats]
        wsum = sum(weights)
        if rem > 0 and wsum > 0:
            for idx, w in enumerate(weights):
                add = min(rem, int(round(rem * (w / wsum))))
                alloc[idx] += add
                rem -= add
            idx = 0
            while rem > 0:
                alloc[idx % len(alloc)] += 1
                rem -= 1
                idx += 1
        for (ing, _), cnt in zip(unique_mats, alloc):
            ingredients.extend([ing] * cnt)

    res_count = max(1, min(64, int(tacz_recipe.get("result", {}).get("count", default_count))))
    return {
        "type": "minecraft:crafting_shapeless",
        "category": "equipment",
        "ingredients": ingredients[:9],
        "result": {"id": result_item_id, "count": res_count},
    }


def render_bench_icon(geo_path: Path, tex_path: Path, out_path: Path, size: int = 64):
    """Software-rasterizes the 3D elitebench poly_mesh + UV texture into a crisp isometric 64x64 PNG."""
    import math
    from PIL import Image, ImageDraw

    out_path.parent.mkdir(parents=True, exist_ok=True)
    if not geo_path.exists() or not tex_path.exists():
        return

    geo = load_json5(geo_path)["minecraft:geometry"][0]
    bone = geo["bones"][0]
    mesh = bone["poly_mesh"]
    positions = mesh["positions"]
    uvs = mesh["uvs"]
    polys = mesh["polys"]
    normalized = mesh.get("normalized_uvs", False)
    tw = float(geo.get("description", {}).get("texture_width", 128))
    th = float(geo.get("description", {}).get("texture_height", 128))
    tex = Image.open(tex_path).convert("RGBA")
    tex_px = tex.load()
    iw, ih = tex.size

    # Center model around its bbox center and apply isometric view (yaw=-38 deg, pitch=24 deg)
    xs = [p[0] for p in positions]
    ys = [p[1] for p in positions]
    zs = [p[2] for p in positions]
    cx, cy, cz = (min(xs) + max(xs)) * 0.5, (min(ys) + max(ys)) * 0.5, (min(zs) + max(zs)) * 0.5
    yaw = math.radians(-35.0)
    pitch = math.radians(22.0)
    cyw, syw = math.cos(yaw), math.sin(yaw)
    cpt, spt = math.cos(pitch), math.sin(pitch)

    def xform(p):
        x, y, z = p[0] - cx, p[1] - cy, p[2] - cz
        x1 = x * cyw - z * syw
        z1 = x * syw + z * cyw
        y2 = y * cpt - z1 * spt
        z2 = y * spt + z1 * cpt
        return (x1, y2, z2)

    xpts = [xform(p) for p in positions]
    span = max(max(abs(p[0]) for p in xpts), max(abs(p[1]) for p in xpts), 1.0)
    scale = (size * 0.44) / span

    def proj(p):
        return (size * 0.5 + p[0] * scale, size * 0.52 - p[1] * scale, p[2])

    faces = []
    for poly in polys:
        corners = poly[:3] if (len(poly) == 4 and poly[3][0] == poly[0][0]) else poly
        pts3 = [xpts[c[0]] for c in corners]
        pts2 = [proj(p) for p in pts3]
        # Compute face normal for shading
        ax, ay, az = pts3[1][0] - pts3[0][0], pts3[1][1] - pts3[0][1], pts3[1][2] - pts3[0][2]
        bx, by, bz = pts3[2][0] - pts3[0][0], pts3[2][1] - pts3[0][1], pts3[2][2] - pts3[0][2]
        nx, ny, nz = ay * bz - az * by, az * bx - ax * bz, ax * by - ay * bx
        nl = math.sqrt(nx * nx + ny * ny + nz * nz) or 1.0
        nx, ny, nz = nx / nl, ny / nl, nz / nl
        shade = max(0.45, min(1.05, 0.72 + 0.25 * ny + 0.18 * nz + 0.10 * nx))
        # Sample average texture color at face UV centroid
        u_avg = sum(uvs[c[2]][0] for c in corners) / len(corners)
        v_avg = sum(uvs[c[2]][1] for c in corners) / len(corners)
        if not normalized:
            u_avg /= tw
            v_avg /= th
        tx = int(max(0, min(iw - 1, u_avg * iw)))
        ty = int(max(0, min(ih - 1, (1.0 - v_avg) * ih)))
        r, g, b, a = tex_px[tx, ty]
        if a < 10:
            continue
        col = (int(min(255, r * shade)), int(min(255, g * shade)), int(min(255, b * shade)), a)
        depth = sum(p[2] for p in pts3) / len(pts3)
        faces.append((depth, [(p[0], p[1]) for p in pts2], col))

    faces.sort(key=lambda f: f[0])
    # Supersample 2x for crisp anti-aliased edges
    hi = Image.new("RGBA", (size * 2, size * 2), (0, 0, 0, 0))
    dr = ImageDraw.Draw(hi)
    for _, poly2, col in faces:
        dr.polygon([(x * 2, y * 2) for x, y in poly2], fill=col)
    hi.resize((size, size), Image.Resampling.LANCZOS).save(out_path)


def clean_item_icon(src_path: Path, dst_path: Path):
    """Copies an item icon PNG and strips the TaCZ bottom-right green/white branding swoosh."""
    import math
    from collections import deque
    from PIL import Image

    dst_path.parent.mkdir(parents=True, exist_ok=True)
    im = Image.open(src_path).convert("RGBA")
    w, h = im.size
    if w != 64 or h != 64:
        im.save(dst_path)
        return

    px = im.load()
    cr, cg, cb, ca = px[63, 63]
    if not (ca > 200 and cr > 180 and cg > 180 and cb > 180):
        im.save(dst_path)
        return

    greens = []
    for i in range(64):
        for (x, y) in ((i, 63), (i, 62), (i, 60), (63, i), (62, i), (60, i)):
            r, g, b, a = px[x, y]
            if a > 230 and (g - max(r, b)) > 65 and g > 140:
                greens.append((r, g, b))
    if not greens:
        im.save(dst_path)
        return

    gr = sorted(c[0] for c in greens)[len(greens) // 2]
    gg = sorted(c[1] for c in greens)[len(greens) // 2]
    gb = sorted(c[2] for c in greens)[len(greens) // 2]
    green_col = (float(gr), float(gg), float(gb))
    white_col = (float(cr), float(cg), float(cb))

    def dist_to_seg(p):
        ab = (white_col[0] - green_col[0], white_col[1] - green_col[1], white_col[2] - green_col[2])
        ap = (p[0] - green_col[0], p[1] - green_col[1], p[2] - green_col[2])
        denom = ab[0] * ab[0] + ab[1] * ab[1] + ab[2] * ab[2]
        t = 0.0 if denom < 1e-6 else max(0.0, min(1.0, (ap[0] * ab[0] + ap[1] * ab[1] + ap[2] * ab[2]) / denom))
        cx, cy, cz = green_col[0] + t * ab[0], green_col[1] + t * ab[1], green_col[2] + t * ab[2]
        return math.sqrt((p[0] - cx) ** 2 + (p[1] - cy) ** 2 + (p[2] - cz) ** 2), t

    def is_swoosh(x, y):
        r, g, b, a = px[x, y]
        if a == 0:
            return False
        d, t = dist_to_seg((float(r), float(g), float(b)))
        if d < 32.0:
            return (x + y) >= 80 if t > 0.65 else g > 145
        if a < 210 and (g - max(r, b)) > 12 and g > r + 10:
            return True
        if a < 140 and g >= r and g >= b and r < 45 and b < 45:
            return True
        return False

    visited = [[False] * 64 for _ in range(64)]
    removed = [[False] * 64 for _ in range(64)]
    q = deque()

    for i in range(64):
        for (x, y) in ((i, 63), (63, i), (i, 62), (62, i)):
            if not visited[y][x] and is_swoosh(x, y):
                visited[y][x] = True
                q.append((x, y))

    for y in range(64):
        for x in range(64):
            if visited[y][x] or (x + y) < 42:
                continue
            r, g, b, a = px[x, y]
            if a > 170 and g > 145:
                d, t = dist_to_seg((float(r), float(g), float(b)))
                if d < 24.0 and t < 0.55 and (g - max(r, b)) > 60:
                    visited[y][x] = True
                    q.append((x, y))

    while q:
        x, y = q.popleft()
        removed[y][x] = True
        px[x, y] = (0, 0, 0, 0)
        for dx, dy in ((-1, 0), (1, 0), (0, -1), (0, 1)):
            nx, ny = x + dx, y + dy
            if 0 <= nx < 64 and 0 <= ny < 64 and not visited[ny][nx] and is_swoosh(nx, ny):
                visited[ny][nx] = True
                q.append((nx, ny))

    # Strip faint floating green glow mist
    for y in range(64):
        for x in range(64):
            if removed[y][x]:
                continue
            r, g, b, a = px[x, y]
            if a == 0:
                continue
            if a < 75 and g >= r and g >= b and (g - min(r, b)) >= 2:
                opaque_nb = sum(
                    1
                    for dy in (-1, 0, 1)
                    for dx in (-1, 0, 1)
                    if 0 <= x + dx < 64 and 0 <= y + dy < 64 and px[x + dx, y + dy][3] > 200
                )
                if opaque_nb == 0 or (g - max(r, b)) >= 8:
                    px[x, y] = (0, 0, 0, 0)
                    removed[y][x] = True

    # Strip remaining 1-2px green/white fringe pixels adjacent to removed swoosh or edges
    for _ in range(3):
        changed = False
        for y in range(64):
            for x in range(64):
                if removed[y][x]:
                    continue
                r, g, b, a = px[x, y]
                if a == 0:
                    continue
                adj_bg = (x == 63 or y == 63) or any(
                    0 <= x + dx < 64 and 0 <= y + dy < 64 and removed[y + dy][x + dx]
                    for dx, dy in ((-1, 0), (1, 0), (0, -1), (0, 1))
                )
                if not adj_bg:
                    continue
                d, t = dist_to_seg((float(r), float(g), float(b)))
                green_ex = g - max(r, b)
                if a < 115 and (green_ex > 5 or (r < 35 and g < 65 and b < 35)):
                    px[x, y] = (0, 0, 0, 0)
                    removed[y][x] = True
                    changed = True
                elif d < 55.0 and ((green_ex > 28 and g > 130) or (t > 0.7 and (x + y) >= 86)):
                    px[x, y] = (0, 0, 0, 0)
                    removed[y][x] = True
                    changed = True
                elif (x == 63 or y == 63) and green_ex > 20 and g > 110:
                    px[x, y] = (0, 0, 0, 0)
                    removed[y][x] = True
                    changed = True
        if not changed:
            break

    # Decontaminate 1-2px anti-aliased gun silhouette edges against removed green/white corner
    for _ in range(2):
        updates = []
        for y in range(64):
            for x in range(64):
                if removed[y][x]:
                    continue
                r, g, b, a = px[x, y]
                if a == 0:
                    continue
                adj_rem = (x == 63 or y == 63) or any(
                    0 <= x + dx < 64 and 0 <= y + dy < 64 and removed[y + dy][x + dx]
                    for dx, dy in ((-1, 0), (1, 0), (0, -1), (0, 1))
                )
                if not adj_rem:
                    continue
                green_ex = g - max(r, b)
                if green_ex > 14 and g > 85:
                    bg_ge = max(50.0, gg - max(gr, gb))
                    w_bg = min(0.85, max(0.15, green_ex / bg_ge))
                    w_fg = 1.0 - w_bg
                    nr = int(max(0, min(255, (r - w_bg * gr) / w_fg)))
                    ng = int(max(0, min(255, (g - w_bg * gg) / w_fg)))
                    nb = int(max(0, min(255, (b - w_bg * gb) / w_fg)))
                    na = int(max(0, min(255, a * w_fg)))
                    updates.append((x, y, (nr, ng, nb, na), na < 25))
                elif (x + y) >= 84 and r > 145 and g > 150 and b > 145:
                    darks = []
                    for dy in (-1, 0, 1):
                        for dx in (-1, 0, 1):
                            nx, ny = x + dx, y + dy
                            if 0 <= nx < 64 and 0 <= ny < 64 and not removed[ny][nx]:
                                nr0, ng0, nb0, na0 = px[nx, ny]
                                if na0 > 200 and (nr0 + ng0 + nb0) < 380:
                                    darks.append((nr0 + ng0 + nb0) / 3.0)
                    if darks:
                        avg_d = sum(darks) / len(darks)
                        cur_l = (r + g + b) / 3.0
                        if cur_l - avg_d > 40:
                            w_bg = min(0.88, (cur_l - avg_d) / max(1.0, (cr + cg + cb) / 3.0 - avg_d))
                            w_fg = 1.0 - w_bg
                            nr = int(max(0, min(255, (r - w_bg * cr) / w_fg)))
                            ng = int(max(0, min(255, (g - w_bg * cg) / w_fg)))
                            nb = int(max(0, min(255, (b - w_bg * cb) / w_fg)))
                            na = int(max(0, min(255, a * w_fg)))
                            updates.append((x, y, (nr, ng, nb, na), na < 25))
        for x, y, col, is_rem in updates:
            px[x, y] = col
            if is_rem:
                removed[y][x] = True

    im.save(dst_path)


def pack_hmod(src_dir: Path, out_file: Path):
    out_file.parent.mkdir(parents=True, exist_ok=True)
    with zipfile.ZipFile(out_file, "w", compression=zipfile.ZIP_DEFLATED, compresslevel=6) as zf:
        for path in sorted(src_dir.rglob("*")):
            if path.is_file():
                arcname = path.relative_to(src_dir).as_posix()
                zi = zipfile.ZipInfo(arcname, date_time=(2026, 1, 1, 0, 0, 0))
                zi.compress_type = zipfile.ZIP_DEFLATED
                zf.writestr(zi, path.read_bytes())


def main():
    print("=== Elite X Quality Guns -> Horizon Content Mod Pipeline (PLANO.md contract) ===")
    if CONTENT.exists():
        shutil.rmtree(CONTENT)
    CONTENT.mkdir(parents=True)

    en_lang_src = load_json5(SRC / "assets/elitex/lang/en_us.json")
    lang_en = {
        "itemGroup.elitex.elitex": "Elite X Quality Guns",
        "block.elitex.elitebench": "Elite X Gun Smith Table",
        "block.elitex.elitebench_part": "Elite X Gun Smith Table",
        "item.elitex.elitebench": "Elite X Gun Smith Table",
        "death.attack.elitex.bullet": "%1$s was shot by %2$s",
        "death.attack.elitex.bullet.item": "%1$s was shot by %2$s using %3$s",
        "key.categories.elitex_core": "Elite X Quality Guns",
        "key.elitex_core.reload": "Reload Weapon",
        "key.elitex_core.fire_mode": "Switch Fire Mode",
        "key.elitex_core.melee": "Weapon Melee",
        "key.elitex_core.inspect": "Inspect Weapon",
    }
    lang_pt = {
        "itemGroup.elitex.elitex": "Elite X Quality Guns",
        "block.elitex.elitebench": "Bancada de Armas Elite X",
        "block.elitex.elitebench_part": "Bancada de Armas Elite X",
        "item.elitex.elitebench": "Bancada de Armas Elite X",
        "death.attack.elitex.bullet": "%1$s foi baleado por %2$s",
        "death.attack.elitex.bullet.item": "%1$s foi baleado por %2$s usando %3$s",
        "key.categories.elitex_core": "Elite X Quality Guns",
        "key.elitex_core.reload": "Recarregar Arma",
        "key.elitex_core.fire_mode": "Trocar Modo de Tiro",
        "key.elitex_core.melee": "Ataque Corpo a Corpo",
        "key.elitex_core.inspect": "Inspecionar Arma",
    }

    # 1. Content mod manifest
    (CONTENT / "horizon-mod.toml").write_text(
        'id = "elitex"\n'
        'name = "Elite X Quality Guns"\n'
        'version = "6.1.0"\n'
        'description = "Content mod for the local Horizon port of Elite X Quality Guns (47 firearms, ammo, attachments, sounds, 3D models and TACZ data)."\n'
        'authors = ["Argos Williams"]\n'
        'license = "All Rights Reserved"\n'
        'api = "0.2"\n'
        'side = "both"\n'
        'capabilities = ["registries"]\n',
        encoding="utf-8",
    )

    # 2. Damage types & vanilla tags
    write_json(
        CONTENT / "data/elitex/damage_type/bullet.json",
        {
            "message_id": "elitex.bullet",
            "exhaustion": 0.1,
            "scaling": "when_caused_by_living_non_player",
        },
    )
    write_json(
        CONTENT / "data/elitex/damage_type/bullet_void.json",
        {
            "message_id": "elitex.bullet",
            "exhaustion": 0.1,
            "scaling": "when_caused_by_living_non_player",
        },
    )
    write_json(
        CONTENT / "data/minecraft/tags/damage_type/is_projectile.json",
        {"replace": False, "values": ["elitex:bullet", "elitex:bullet_void"]},
    )
    write_json(
        CONTENT / "data/minecraft/tags/damage_type/bypasses_armor.json",
        {"replace": False, "values": ["elitex:bullet_void"]},
    )
    write_json(
        CONTENT / "data/minecraft/tags/damage_type/bypasses_cooldown.json",
        {"replace": False, "values": ["elitex:bullet", "elitex:bullet_void"]},
    )

    def write_item_2d_assets(item_id: str, icon_src: Path | None):
        write_json(
            CONTENT / "assets/elitex/items" / f"{item_id}.json",
            {"model": {"type": "minecraft:model", "model": f"elitex:item/{item_id}"}},
        )
        write_json(
            CONTENT / "assets/elitex/models/item" / f"{item_id}.json",
            {"parent": "minecraft:item/generated", "textures": {"layer0": f"elitex:item/{item_id}"}},
        )
        dst = CONTENT / "assets/elitex/textures/item" / f"{item_id}.png"
        dst.parent.mkdir(parents=True, exist_ok=True)
        if icon_src and icon_src.exists():
            clean_item_icon(icon_src, dst)
        else:
            shutil.copy2(SRC / "assets/elitex/textures/ammo/slot/rifles_ammo.png", dst)

    creative_items = []
    index_guns = []
    index_ammo = []
    index_attachments = []
    remap = {}

    # 3. Guns (47)
    gun_files = sorted(glob.glob(str(SRC / "data/elitex/index/guns/*.json")))
    for gp_str in gun_files:
        gp = Path(gp_str)
        gid = sanitize_id(gp.stem)
        idx = load_json5(gp)
        data_name = idx["data"].split(":")[-1]
        data = load_json5(SRC / "data/elitex/data/guns" / f"{data_name}.json")
        disp_name = idx["display"].split(":")[-1]
        disp = load_json5(SRC / "assets/elitex/display/guns" / f"{disp_name}.json")

        gtype = idx.get("type", "rifle")
        display_name = en_lang_src.get(idx.get("name", f"elitex.gun.{gid}.name"), gid.replace("_", " ").title())
        lang_en[f"item.elitex.{gid}"] = display_name
        lang_pt[f"item.elitex.{gid}"] = display_name

        write_json(CONTENT / "data/elitex/tacz/guns" / f"{gid}.json", {"index": idx, "data": data})
        write_json(CONTENT / "assets/elitex/tacz/display/guns" / f"{gid}.json", disp)

        is_wonder = gid.startswith("origin_") or gid in ("raygun_bo6", "ray_gun_mk2", "wonder_waffle")
        rarity = "epic" if is_wonder else ("rare" if gtype in ("sniper", "mg") else "uncommon")
        write_json(
            CONTENT / "data/elitex/horizon/item" / f"{gid}.json",
            {
                "template": GUN_TEMPLATE,
                "max_stack_size": 1,
                "rarity": rarity,
            },
        )
        slot_rel = disp.get("slot", disp.get("hud", "")).split(":")[-1]
        write_item_2d_assets(gid, SRC / "assets/elitex/textures" / f"{slot_rel}.png")

        # Weapons are crafted exclusively at the Elite X Gun Smith Table (`elitex:elitebench`),
        # never on the vanilla crafting table.

        index_guns.append(f"elitex:{gid}")
        creative_items.append(f"elitex:{gid}")

    # 4. Ammo (14 native + 6 remapped TaCZ calibers)
    for ap_str in sorted(glob.glob(str(SRC / "data/elitex/index/ammo/*.json"))):
        ap = Path(ap_str)
        aid = sanitize_id(ap.stem)
        idx = load_json5(ap)
        stack_size = max(1, min(64, int(idx.get("stack_size", 64))))
        display_name = en_lang_src.get(idx.get("name", f"elitex.ammo.{aid}.name"), aid.replace("_", " ").title())
        lang_en[f"item.elitex.{aid}"] = display_name
        lang_pt[f"item.elitex.{aid}"] = display_name

        write_json(CONTENT / "data/elitex/tacz/ammo" / f"{aid}.json", {"index": idx})
        disp_name = idx.get("display", f"elitex:{ap.stem}_display").split(":")[-1]
        dp = SRC / "assets/elitex/display/ammo" / f"{disp_name}.json"
        if dp.exists():
            write_json(CONTENT / "assets/elitex/tacz/display/ammo" / f"{aid}.json", load_json5(dp))

        write_json(
            CONTENT / "data/elitex/horizon/item" / f"{aid}.json",
            {"template": AMMO_TEMPLATE, "max_stack_size": stack_size},
        )
        write_item_2d_assets(aid, SRC / "assets/elitex/textures/ammo/slot" / f"{ap.stem}.png")

        # Ammo is crafted exclusively at the Elite X Gun Smith Table (`elitex:elitebench`).
        index_ammo.append(f"elitex:{aid}")
        creative_items.append(f"elitex:{aid}")

    for raw_tacz, (aid, en_name, pt_name, stack_size) in sorted(TACZ_AMMO_REMAP.items()):
        remap[raw_tacz] = f"elitex:{aid}"
        lang_en[f"item.elitex.{aid}"] = en_name
        lang_pt[f"item.elitex.{aid}"] = pt_name
        write_json(
            CONTENT / "data/elitex/tacz/ammo" / f"{aid}.json",
            {"index": {"name": f"item.elitex.{aid}", "stack_size": stack_size}},
        )
        write_json(
            CONTENT / "data/elitex/horizon/item" / f"{aid}.json",
            {"template": AMMO_TEMPLATE, "max_stack_size": stack_size},
        )
        icon_src = SRC / "assets/elitex/textures/ammo/slot/rifles_ammo.png"
        if aid == "12g":
            icon_src = SRC / "assets/elitex/textures/ammo/slot/sp_ammo.png"
        elif aid in ("9mm", "45acp"):
            icon_src = SRC / "assets/elitex/textures/ammo/slot/five_seven_ammo.png"
        elif aid == "308":
            icon_src = SRC / "assets/elitex/textures/ammo/slot/dmr_rifles_ammo.png"
        write_item_2d_assets(aid, icon_src)
        # Remapped TaCZ ammo is crafted exclusively at the Elite X Gun Smith Table (`elitex:elitebench`).
        index_ammo.append(f"elitex:{aid}")
        creative_items.append(f"elitex:{aid}")

    # 5. Attachments (15 native + remapped TaCZ standard 8x scope)
    for att_str in sorted(glob.glob(str(SRC / "data/elitex/index/attachments/*.json"))):
        ap = Path(att_str)
        att_id = sanitize_id(ap.stem)
        idx = load_json5(ap)
        data_name = idx.get("data", f"elitex:{ap.stem}_data").split(":")[-1]
        data_p = SRC / "data/elitex/data/attachments" / f"{data_name}.json"
        data = load_json5(data_p) if data_p.exists() else {}
        display_name = en_lang_src.get(idx.get("name", f"elitex.attachment.{att_id}.name"), att_id.replace("_", " ").title())
        lang_en[f"item.elitex.{att_id}"] = display_name
        lang_pt[f"item.elitex.{att_id}"] = display_name

        write_json(CONTENT / "data/elitex/tacz/attachments" / f"{att_id}.json", {"index": idx, "data": data})
        disp_name = idx.get("display", f"elitex:{ap.stem}_display").split(":")[-1]
        dp = SRC / "assets/elitex/display/attachments" / f"{disp_name}.json"
        icon_src = None
        if dp.exists():
            dd = load_json5(dp)
            write_json(CONTENT / "assets/elitex/tacz/display/attachments" / f"{att_id}.json", dd)
            slot_rel = dd.get("slot", "").split(":")[-1]
            if slot_rel:
                icon_src = SRC / "assets/elitex/textures" / f"{slot_rel}.png"
        if not icon_src or not icon_src.exists():
            icon_src = SRC / "assets/elitex/textures/attachments/slot" / f"{ap.stem}.png"

        write_json(
            CONTENT / "data/elitex/horizon/item" / f"{att_id}.json",
            {"template": ATTACHMENT_TEMPLATE, "max_stack_size": 1, "rarity": "uncommon"},
        )
        write_item_2d_assets(att_id, icon_src)
        # Attachments are crafted exclusively at the Elite X Gun Smith Table (`elitex:elitebench`).
        index_attachments.append(f"elitex:{att_id}")
        creative_items.append(f"elitex:{att_id}")

    for raw_tacz, (att_id, en_name, pt_name, att_type) in sorted(TACZ_ATT_REMAP.items()):
        remap[raw_tacz] = f"elitex:{att_id}"
        lang_en[f"item.elitex.{att_id}"] = en_name
        lang_pt[f"item.elitex.{att_id}"] = pt_name
        write_json(
            CONTENT / "data/elitex/tacz/attachments" / f"{att_id}.json",
            {"index": {"name": f"item.elitex.{att_id}", "type": att_type}, "data": {"weight": 2.0, "ads_addend": 0.04}},
        )
        write_json(
            CONTENT / "data/elitex/horizon/item" / f"{att_id}.json",
            {"template": ATTACHMENT_TEMPLATE, "max_stack_size": 1, "rarity": "rare"},
        )
        write_item_2d_assets(att_id, SRC / "assets/elitex/textures/attachments/slot/inter_m200_scope.png")
        index_attachments.append(f"elitex:{att_id}")
        creative_items.append(f"elitex:{att_id}")

    # 6. Gun Smith Table block (`elitex:elitebench` + companion `elitex:elitebench_part`)
    remap["tacz:workbench_b"] = "elitex:elitebench"
    full_box = {"default": [[0.0, 0.0, 0.0, 1.0, 1.0, 1.0]]}
    write_json(
        CONTENT / "data/elitex/horizon/block/elitebench.json",
        {
            "template": WORKBENCH_TEMPLATE,
            "properties": {
                "hardness": 2.5,
                "occludes": False,
                "render_shape": "ENTITYBLOCK_ANIMATED",
                "push_reaction": "IMMOVEABLE",
                "sounds": "minecraft:iron_block",
            },
            "shapes": full_box,
            "collision_shapes": full_box,
            "item": True,
        },
    )
    write_json(
        CONTENT / "data/elitex/horizon/block/elitebench_part.json",
        {
            "template": WORKBENCH_TEMPLATE,
            "properties": {
                "hardness": 2.5,
                "occludes": False,
                "render_shape": "INVISIBLE",
                "push_reaction": "IMMOVEABLE",
                "sounds": "minecraft:iron_block",
            },
            "shapes": full_box,
            "collision_shapes": full_box,
            "item": False,
            "pick_item": "elitex:elitebench",
        },
    )
    bench_blockstate = {
        "variants": {
            "facing=north": {"model": "elitex:block/elitebench"},
            "facing=south": {"model": "elitex:block/elitebench"},
            "facing=east": {"model": "elitex:block/elitebench"},
            "facing=west": {"model": "elitex:block/elitebench"},
        }
    }
    write_json(CONTENT / "assets/elitex/blockstates/elitebench.json", bench_blockstate)
    write_json(CONTENT / "assets/elitex/blockstates/elitebench_part.json", bench_blockstate)
    bench_loot = {
        "type": "minecraft:block",
        "pools": [
            {
                "condition": {"type": "minecraft:survives_explosion"},
                "entries": [{"type": "minecraft:item", "name": "elitex:elitebench"}],
                "rolls": 1,
            }
        ],
        "random_sequence": "elitex:blocks/elitebench",
    }
    write_json(CONTENT / "data/elitex/loot_table/blocks/elitebench.json", bench_loot)
    write_json(CONTENT / "data/elitex/loot_table/blocks/elitebench_part.json", bench_loot)
    write_json(
        CONTENT / "data/minecraft/tags/block/mineable/pickaxe.json",
        {"replace": False, "values": ["elitex:elitebench", "elitex:elitebench_part"]},
    )
    # Empty block model: the real 3D Bedrock poly_mesh is rendered by elitex_core's BlockEntityPart!
    write_json(
        CONTENT / "assets/elitex/models/block/elitebench.json",
        {"textures": {"particle": "elitex:block/elitebench"}, "elements": []},
    )
    write_json(
        CONTENT / "assets/elitex/models/item/elitebench.json",
        {"parent": "minecraft:item/generated", "textures": {"layer0": "elitex:item/elitebench"}},
    )
    write_json(
        CONTENT / "assets/elitex/items/elitebench.json",
        {"model": {"type": "minecraft:model", "model": "elitex:item/elitebench"}},
    )
    bench_tex = SRC / "assets/elitex/textures/block/uv/elitebench.png"
    dst_bench = CONTENT / "assets/elitex/textures/block/elitebench.png"
    dst_bench.parent.mkdir(parents=True, exist_ok=True)
    if bench_tex.exists():
        shutil.copy2(bench_tex, dst_bench)
    else:
        shutil.copy2(SRC / "assets/elitex/textures/gun/slot/ak47.png", dst_bench)
    render_bench_icon(
        SRC / "assets/elitex/geo_models/block/elitebench.json",
        bench_tex,
        CONTENT / "assets/elitex/textures/item/elitebench.png",
    )
    write_json(
        CONTENT / "data/elitex/recipe/elitebench.json",
        {
            "type": "minecraft:crafting_shaped",
            "category": "misc",
            "pattern": ["III", "GCG", "PPP"],
            "key": {
                "I": "minecraft:iron_ingot",
                "G": "minecraft:gunpowder",
                "C": "minecraft:crafting_table",
                "P": "#minecraft:planks",
            },
            "result": {"id": "elitex:elitebench", "count": 1},
        },
    )
    creative_items.insert(0, "elitex:elitebench")

    # 7. Master index.json & remap.json (contract)
    write_json(
        CONTENT / "data/elitex/tacz/index.json",
        {
            "guns": index_guns,
            "ammo": index_ammo,
            "attachments": index_attachments,
            "blocks": ["elitex:elitebench"],
        },
    )
    write_json(CONTENT / "data/elitex/tacz/remap.json", remap)

    # 8. Copy ALL Bedrock geo_models -> assets/elitex/tacz/geo/<rel>.json (cleaned JSON)
    geo_count = 0
    geo_root = SRC / "assets/elitex/geo_models"
    for p in sorted(geo_root.rglob("*.json")):
        rel = sanitize_rel_path(p.relative_to(geo_root).as_posix())
        try:
            obj = load_json5(p)
            write_json(CONTENT / "assets/elitex/tacz/geo" / rel, obj, compact=True)
            geo_count += 1
        except Exception as e:
            print(f"  WARN geo {rel}: {e}")

    # 9. Copy ALL Bedrock animations -> assets/elitex/tacz/animations/<name>
    anim_count = 0
    for adir in [SRC / "assets/elitex/animations", SRC / "assets/elitex/default animations"]:
        if not adir.exists():
            continue
        for p in sorted(adir.rglob("*")):
            if not p.is_file():
                continue
            rel = sanitize_rel_path(p.relative_to(adir).as_posix())
            dst = CONTENT / "assets/elitex/tacz/animations" / rel
            dst.parent.mkdir(parents=True, exist_ok=True)
            if p.suffix.lower() == ".json":
                try:
                    write_json(dst, load_json5(p), compact=True)
                except Exception:
                    shutil.copy2(p, dst)
            else:
                shutil.copy2(p, dst)
            anim_count += 1

    # 10. Copy ALL Lua scripts (server data + client state machines)
    script_count = 0
    for sdir, ddir in [
        (SRC / "data/elitex/scripts", CONTENT / "data/elitex/tacz/scripts"),
        (SRC / "assets/elitex/scripts", CONTENT / "assets/elitex/tacz/scripts"),
    ]:
        if sdir.exists():
            for p in sorted(sdir.rglob("*.lua")):
                rel = sanitize_rel_path(p.relative_to(sdir).as_posix())
                dst = ddir / rel
                dst.parent.mkdir(parents=True, exist_ok=True)
                shutil.copy2(p, dst)
                script_count += 1

    # 11. Copy PNG textures -> assets/elitex/textures/entity/tacz/<rel>.png
    #     Exclude unused LabPBR normal (*_n.png) and specular (*_s.png) maps to keep atlas small!
    tex_count = 0
    skipped_pbr = 0
    tex_root = SRC / "assets/elitex/textures"
    for p in sorted(tex_root.rglob("*.png")):
        if p.stem.endswith("_n") or p.stem.endswith("_s"):
            skipped_pbr += 1
            continue
        rel = sanitize_rel_path(p.relative_to(tex_root).as_posix())
        dst = CONTENT / "assets/elitex/textures/entity/tacz" / rel
        dst.parent.mkdir(parents=True, exist_ok=True)
        shutil.copy2(p, dst)
        tex_count += 1

    # 12. Copy ALL .ogg sounds -> assets/elitex/sounds/tacz/<rel>.ogg + sounds.json
    sounds_json = {}
    snd_root = SRC / "assets/elitex/tacz_sounds"
    snd_count = 0
    for p in sorted(snd_root.rglob("*.ogg")):
        rel_no_ext = sanitize_rel_path(p.relative_to(snd_root).with_suffix("").as_posix())
        dst = CONTENT / "assets/elitex/sounds/tacz" / (rel_no_ext + ".ogg")
        dst.parent.mkdir(parents=True, exist_ok=True)
        shutil.copy2(p, dst)
        event_key = "tacz." + rel_no_ext.replace("/", ".")
        sounds_json[event_key] = {"sounds": [f"elitex:tacz/{rel_no_ext}"]}
        snd_count += 1

    # Alias any typos/missing sound refs in upstream display JSONs to existing sounds of the same gun
    aliased = 0
    for disp_p in sorted((CONTENT / "assets/elitex/tacz/display/guns").glob("*.json")):
        dd = json.loads(disp_p.read_text(encoding="utf-8"))
        snds = dd.get("sounds", {})
        gun_shoot = snds.get("shoot", "")
        gun_shoot_ev = "tacz." + gun_shoot.split(":", 1)[1].replace("/", ".") if gun_shoot.startswith("elitex:") else ""
        for k, v in snds.items():
            if not isinstance(v, str) or not v.startswith("elitex:"):
                continue
            p_rel = v.split(":", 1)[1]
            ev = "tacz." + p_rel.replace("/", ".")
            if ev in sounds_json:
                continue
            candidates = [
                ev.rstrip("s"),
                ev[:-3] if ev.endswith("_3p") else "",
                ev.replace("_suppressed", "_fire"),
                ev.replace("_silence", "_fire"),
                gun_shoot_ev,
                "tacz.assault_rifles.ak47.ak47_fire_select" if "fire_select" in k else "",
                "tacz.assault_rifles.ak47.ak47_dry_fire" if "dry_fire" in k else "",
            ]
            for cand in candidates:
                if cand and cand in sounds_json:
                    sounds_json[ev] = sounds_json[cand]
                    aliased += 1
                    break
    # Alias 2 upstream typos in animation sound_effects so all 231 animation sound_effects resolve cleanly
    anim_sound_aliases = {
        "tacz.bolt_action_rifles.sp_m1903_bolt_action": "tacz.bolt_action_rifles.sp_m1903.sp_m1903_bolt_action",
        "tacz.ww_fire_last": "tacz.wonder_weapons.wonder_waffle.ww_fire_last",
    }
    for alias_k, target_k in anim_sound_aliases.items():
        if alias_k not in sounds_json and target_k in sounds_json:
            sounds_json[alias_k] = sounds_json[target_k]
            aliased += 1

    write_json(CONTENT / "assets/elitex/sounds.json", sounds_json)

    # 13. Creative tab & lang files
    write_json(
        CONTENT / "data/elitex/horizon/creative_tab/elitex.json",
        {"title": "itemGroup.elitex.elitex", "icon": "elitex:ak47", "items": creative_items},
    )
    write_json(CONTENT / "assets/elitex/lang/en_us.json", lang_en)
    write_json(CONTENT / "assets/elitex/lang/pt_br.json", lang_pt)

    # 14. Package build/elitex.hmod
    hmod_out = BUILD / "elitex.hmod"
    pack_hmod(CONTENT, hmod_out)

    # 15. Verify every file path inside content/
    bad_paths = []
    for p in CONTENT.rglob("*"):
        if p.is_file():
            rel = p.relative_to(CONTENT).as_posix()
            if rel != "horizon-mod.toml" and not re.fullmatch(r"(assets|data)/[a-z0-9_.-]+/[a-z0-9/._-]+", rel):
                bad_paths.append(rel)

    print("Done!")
    print(f"  Guns:        {len(index_guns)}")
    print(f"  Ammos:       {len(index_ammo)} (14 Elite X + 6 remapped TaCZ)")
    print(f"  Attachments: {len(index_attachments)} (15 Elite X + 1 remapped TaCZ)")
    print(f"  Blocks:      1 (elitex:elitebench)")
    print(f"  Damage types: 2 (elitex:bullet, elitex:bullet_void) + 2 vanilla tags")
    print(f"  Geo models:  {geo_count}, Animations: {anim_count}, Lua scripts: {script_count}")
    print(f"  Textures:    {tex_count} entity/tacz sprites (removed {skipped_pbr} unused *_n/*_s PBR maps) + {len(creative_items)} item icons")
    print(f"  Sounds:      {snd_count} .ogg files ({len(sounds_json)} events, {aliased} aliased)")
    print(f"  Packaged:    {hmod_out} ({hmod_out.stat().st_size/(1024*1024):.2f} MiB)")
    if bad_paths:
        print(f"  WARNING invalid paths ({len(bad_paths)}):", bad_paths[:10])
    else:
        print("  Path check:  ALL paths valid Horizon resource paths!")


if __name__ == "__main__":
    main()
