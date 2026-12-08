#!/usr/bin/env python3
"""
Checks every Elite X gun display against `content/` render assets:
  - geo model (`assets/elitex/tacz/geo/<rel>.json`)
  - animation (`assets/elitex/tacz/animations/<rel>.animation.json` or `.gltf`)
  - default_animation (`assets/elitex/tacz/animations/<rel>.animation.json`)
  - UV texture (`assets/elitex/textures/entity/tacz/<rel>.png` -> sprite `elitex:entity/tacz/<rel>`)
  - muzzle_flash texture & optional LOD model/texture
  - `sound_effects` inside all `*.animation.json` vs `assets/elitex/sounds.json`

With `--write-report`, also writes `COLAB/ANIMACOES.md` (all 47 guns, requested vs present animations,
special bones, missing render paths, and animation `sound_effects` audit).
"""

import argparse
import json
import re
import sys
from pathlib import Path

ROOT = Path("/home/Wess2/horizon-research/elitex-port")
CONTENT = ROOT / "content"
TACZ_DEFAULT_SM = Path(
    "/tmp/claude-1001/s/317123918847/scratchpad/ref/tacz/src/main/resources/"
    "assets/tacz/custom/tacz_default_gun/assets/tacz/scripts/default_state_machine.lua"
)

SPECIAL_BONES = [
    "lefthand_pos",
    "righthand_pos",
    "additional_magazine",
    "magazine",
    "bullet_in_barrel",
    "bullet_in_mag",
    "bullet_chain",
    "mag_standard",
    "mag_extended_1",
    "mag_extended_2",
    "mag_extended_3",
    "handguard_default",
    "handguard_tactical",
    "sight",
    "sight_folded",
    "carry",
    "mount",
    "muzzle_flash",
    "shell",
    "scope_pos",
    "iron_view",
    "idle_view",
    "constraint",
    "camera",
]


def strip_ns(ref: str) -> tuple[str, str]:
    if ":" in ref:
        ns, p = ref.split(":", 1)
        return ns, p
    return "elitex", ref


def resolve_anim_path(ref: str) -> tuple[Path | None, str]:
    ns, rel = strip_ns(ref)
    base = CONTENT / "assets/elitex/tacz/animations"
    for cand in [
        base / f"{rel}.animation.json",
        base / f"{rel}.json",
        base / f"{rel}.gltf",
    ]:
        if cand.exists():
            return cand, cand.relative_to(CONTENT).as_posix()
    return None, f"assets/elitex/tacz/animations/{rel}.animation.json (ns={ns})"


def read_anim_names(path: Path | None) -> set[str]:
    if not path or not path.exists():
        return set()
    if path.suffix.lower() == ".gltf":
        try:
            d = json.loads(path.read_text(encoding="utf-8"))
            return {a.get("name", "") for a in d.get("animations", []) if a.get("name")}
        except Exception:
            return set()
    try:
        d = json.loads(path.read_text(encoding="utf-8"))
        return set(d.get("animations", {}).keys())
    except Exception:
        return set()


def extract_lua_requested_anims(lua_path: Path) -> set[str]:
    """Extracts animation names passed to context:runAnimation("...", ...) in a TACZ state machine."""
    if not lua_path or not lua_path.exists():
        return set()
    txt = lua_path.read_text(encoding="utf-8-sig", errors="ignore")
    # Strip Lua -- comments
    txt = re.sub(r"--\[\[.*?\]\]", "", txt, flags=re.S)
    txt = re.sub(r"--[^\n]*", "", txt)
    found = set()
    # Direct string literal in runAnimation("name", ...)
    for m in re.finditer(r'runAnimation\s*\(\s*"([^"]+)"', txt):
        found.add(m.group(1))
    # Table-based or helper calls like `animation = "foo"` or `runAnimation(foo, ...)`
    for m in re.finditer(r'hasAnimation\s*\(\s*"([^"]+)"', txt):
        found.add(m.group(1))
    # Also check string literals inside `local ... = "shoot"` / `shoot_anim` etc. if concatenated
    # Handle common dynamic patterns in TACZ state machines:
    # e.g. reload_empty_xmag_1/2/3, reload_tactical_xmag_1/2/3, inspect_empty, static_idle, static_bolt_caught
    if re.search(r"static_idle", txt):
        found.add("static_idle")
    if re.search(r"static_bolt_caught", txt):
        found.add("static_bolt_caught")
    if re.search(r"reload_empty_xmag_", txt):
        for n in ("1", "2", "3"):
            found.add(f"reload_empty_xmag_{n}")
    if re.search(r"reload_tactical_xmag_", txt):
        for n in ("1", "2", "3"):
            found.add(f"reload_tactical_xmag_{n}")
    return found


def resolve_state_machine_path(sm_ref: str | None) -> tuple[str, Path | None]:
    if not sm_ref:
        return ("padrão TACZ", TACZ_DEFAULT_SM if TACZ_DEFAULT_SM.exists() else None)
    ns, rel = strip_ns(sm_ref)
    if ns == "tacz":
        return (sm_ref, TACZ_DEFAULT_SM if TACZ_DEFAULT_SM.exists() else None)
    p = CONTENT / "assets/elitex/tacz/scripts" / f"{rel}.lua"
    return (sm_ref, p if p.exists() else None)


def find_geo_special_bones(geo_path: Path | None) -> list[str]:
    if not geo_path or not geo_path.exists():
        return []
    d = json.loads(geo_path.read_text(encoding="utf-8"))
    all_bones = set()
    for geom in d.get("minecraft:geometry", []):
        for b in geom.get("bones", []):
            all_bones.add(b.get("name", ""))
    present = []
    for sb in SPECIAL_BONES:
        if sb in all_bones:
            present.append(sb)
        elif sb == "shell":
            # Also note shell_eject / shell_pos variants if exact 'shell' absent
            matches = sorted(b for b in all_bones if b == "shell" or b.startswith("shell_"))
            if matches:
                present.append(f"shell({','.join(matches)})")
    return present


def audit_animation_sound_effects() -> list[tuple[str, str, str, bool]]:
    """Returns (anim_file, anim_name, sound_id, exists_in_sounds_json)."""
    sounds_json = json.loads((CONTENT / "assets/elitex/sounds.json").read_text(encoding="utf-8"))
    results = []
    for p in sorted((CONTENT / "assets/elitex/tacz/animations").glob("*.json")):
        try:
            d = json.loads(p.read_text(encoding="utf-8"))
        except Exception:
            continue
        for aname, anim in d.get("animations", {}).items():
            se = anim.get("sound_effects")
            if not isinstance(se, dict):
                continue
            for _ts, entry in se.items():
                effs = entry if isinstance(entry, list) else [entry]
                for eff in effs:
                    if isinstance(eff, dict) and "effect" in eff:
                        sid = str(eff["effect"])
                        if sid.startswith("elitex:"):
                            ev = "tacz." + sid.split(":", 1)[1].replace("/", ".")
                            ok = ev in sounds_json
                        elif ":" not in sid:
                            ev = "tacz." + sid.replace("/", ".")
                            ok = ev in sounds_json
                        else:
                            ok = False  # tacz: or external
                        results.append((p.name, aname, sid, ok))
    return results


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--write-report", action="store_true", help="Write COLAB/ANIMACOES.md")
    args = ap.parse_args()

    disp_dir = CONTENT / "assets/elitex/tacz/display/guns"
    displays = sorted(disp_dir.glob("*.json"))

    missing_items = []
    rows = []

    for dp in displays:
        gid = dp.stem
        d = json.loads(dp.read_text(encoding="utf-8"))

        # 1. Geo model
        model_ref = d.get("model", "")
        _, mrel = strip_ns(model_ref)
        geo_path = CONTENT / "assets/elitex/tacz/geo" / f"{mrel}.json"
        if not geo_path.exists():
            missing_items.append((gid, "geo", model_ref, geo_path.relative_to(CONTENT).as_posix()))

        # 2. Main texture -> entity/tacz/...
        tex_ref = d.get("texture", "")
        _, trel = strip_ns(tex_ref)
        tex_path = CONTENT / "assets/elitex/textures/entity/tacz" / f"{trel}.png"
        if not tex_path.exists():
            missing_items.append((gid, "texture", tex_ref, tex_path.relative_to(CONTENT).as_posix()))

        # 3. Muzzle flash texture
        mf = d.get("muzzle_flash", {})
        if isinstance(mf, dict) and mf.get("texture"):
            fref = mf["texture"]
            fns, frel = strip_ns(fref)
            fpath = CONTENT / "assets/elitex/textures/entity/tacz" / f"{frel}.png"
            if fns != "elitex" or not fpath.exists():
                missing_items.append((gid, "muzzle_flash", fref, fpath.relative_to(CONTENT).as_posix()))

        # 4. LOD model/texture if present
        lod = d.get("lod", {})
        if isinstance(lod, dict):
            if lod.get("model"):
                _, lrel = strip_ns(lod["model"])
                lp = CONTENT / "assets/elitex/tacz/geo" / f"{lrel}.json"
                if not lp.exists():
                    missing_items.append((gid, "lod.model", lod["model"], lp.relative_to(CONTENT).as_posix()))
            if lod.get("texture"):
                _, ltrel = strip_ns(lod["texture"])
                ltp = CONTENT / "assets/elitex/textures/entity/tacz" / f"{ltrel}.png"
                if not ltp.exists():
                    missing_items.append((gid, "lod.texture", lod["texture"], ltp.relative_to(CONTENT).as_posix()))

        # 5. Animation file
        anim_ref = d.get("animation", "")
        anim_path, anim_expected = resolve_anim_path(anim_ref)
        if not anim_path:
            missing_items.append((gid, "animation", anim_ref, anim_expected))

        # 6. Default animation
        use_def = d.get("use_default_animation", "")
        def_anim_ref = d.get("default_animation", "")
        def_anim_path = None
        if def_anim_ref:
            def_anim_path, def_expected = resolve_anim_path(def_anim_ref)
            if not def_anim_path:
                missing_items.append((gid, "default_animation", def_anim_ref, def_expected))

        # 7. State machine & requested vs present animations
        sm_label, sm_path = resolve_state_machine_path(d.get("state_machine"))
        if d.get("state_machine") and (sm_path is None or not sm_path.exists()):
            missing_items.append((gid, "state_machine", d["state_machine"], str(sm_path)))

        gun_anims = read_anim_names(anim_path)
        def_anims = read_anim_names(def_anim_path)
        have_anims = gun_anims | def_anims
        req_anims = extract_lua_requested_anims(sm_path)
        missing_anims = sorted(req_anims - have_anims)

        bones = find_geo_special_bones(geo_path if geo_path.exists() else None)

        rows.append({
            "id": gid,
            "sm": sm_label,
            "use_def": use_def or "—",
            "def_anim": def_anim_ref or "—",
            "anim_file": anim_path.name if anim_path else f"MISSING({anim_ref})",
            "gun_anims": sorted(gun_anims),
            "missing_anims": missing_anims,
            "bones": bones,
        })

    sound_effects = audit_animation_sound_effects()

    print(f"Checked {len(displays)} gun displays.")
    print(f"Missing render paths: {len(missing_items)}")
    for item in missing_items:
        print("  MISSING:", item)
    print(f"Animation sound_effects entries: {len(sound_effects)}")
    missing_se = [x for x in sound_effects if not x[3]]
    print(f"Missing sound_effects in sounds.json: {len(missing_se)}")
    for x in missing_se[:15]:
        print("  MISSING SE:", x)

    if args.write_report:
        out = [
            "# Auditoria de Animações, Ossos Especiais e Caminhos de Render (47 armas)",
            "",
            "Gerado por `tools/check_render_paths.py --write-report` a partir de `content/`.",
            "Nota: `jrx` usa animação em formato `.gltf` (`jrx.gltf`), e `elitex:elitex_default_walking` fornece animações base (`walk`, `run`, `run_start`, `run_end`, `idle`, `put_away`, etc. conforme o arquivo).",
            "",
            "## 1. Matriz das 47 armas (state machine × animações)",
            "",
            "| id | state_machine | use_default_animation | default_animation | animações que a arma TEM | pedidas pela SM e faltando (nem na arma, nem no default_animation) |",
            "|---|---|---|---|---|---|",
        ]
        for r in rows:
            have_s = ", ".join(f"`{a}`" for a in r["gun_anims"]) if r["gun_anims"] else "*(nenhuma)*"
            miss_s = ", ".join(f"`{a}`" for a in r["missing_anims"]) if r["missing_anims"] else "*(nenhuma)*"
            out.append(
                f"| `{r['id']}` | `{r['sm']}` | `{r['use_def']}` | `{r['def_anim']}` | {have_s} | {miss_s} |"
            )

        out += [
            "",
            "## 2. Ossos especiais presentes em cada `.geo.json`",
            "",
            "| id | ossos especiais encontrados |",
            "|---|---|",
        ]
        for r in rows:
            bs = ", ".join(f"`{b}`" for b in r["bones"]) if r["bones"] else "*(nenhum)*"
            out.append(f"| `{r['id']}` | {bs} |")

        out += [
            "",
            "## 3. Checagem de caminhos de render (`tools/check_render_paths.py`)",
            "",
        ]
        if not missing_items:
            out.append("Todos os caminhos de geo, textura (`elitex:entity/tacz/...`), animação, `default_animation`, `muzzle_flash` e `lod` existem no `content/`.")
        else:
            out.append(f"Encontrados **{len(missing_items)}** problemas:")
            out.append("")
            out.append("| arma | campo | referência | caminho esperado no `content/` |")
            out.append("|---|---|---|---|")
            for gid, kind, ref, exp in missing_items:
                out.append(f"| `{gid}` | `{kind}` | `{ref}` | `{exp}` |")

        out += [
            "",
            "## 4. `sound_effects` dentro de `*.animation.json` vs `sounds.json`",
            "",
        ]
        if not sound_effects:
            out.append("Nenhum `*.animation.json` do pack define `sound_effects`.")
        else:
            out.append(f"Total de referências `sound_effects`: **{len(sound_effects)}** (faltando em `sounds.json`: **{len(missing_se)}**).")
            out.append("")
            out.append("| arquivo | animação | sound id | em `sounds.json`? |")
            out.append("|---|---|---|---|")
            for af, an, sid, ok in sound_effects:
                out.append(f"| `{af}` | `{an}` | `{sid}` | {'sim' if ok else '**NÃO**'} |")

        report_path = ROOT / "COLAB/ANIMACOES.md"
        report_path.write_text("\n".join(out) + "\n", encoding="utf-8")
        print(f"Wrote {report_path}")

    return 1 if missing_items else 0


if __name__ == "__main__":
    sys.exit(main())
