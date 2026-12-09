# Pronto para colar no Merge Request #1922 (`horizon-rust/horizon-mods`)

## Arquivos que devem estar no MR (no fork `corporacaocapsulawesley/horizon-mods`)
1. **Substituir** `mods/elitex.toml` pelo conteúdo de [`store/elitex.toml`](elitex.toml)
2. **Adicionar** `icons/elitex.png` copiando [`store/icon.png`](icon.png) (PNG 256×256, 43,5 KiB)
3. **Remover** `mods/elitex_core.toml` (o mod foi unificado em um único pacote `elitex-0.3.1.hmod` de 30,24 MiB, abaixo do limite de 64 MiB da loja)

---

## Descrição pronta para colar no MR #1922

```markdown
## Summary

Adds **Elite X Quality Guns** (`elitex` `0.3.1`), an all-in-one Horizon native mod for Minecraft `26.3` (pinned to Horizon Nightly `2026-12-06` `11cd4438f756aa5ed1fb90802dfde0cf7a9e38be` and `horizon-mixins` `e59da9094f0c2fdda6c627fe9eff22dec6a906f0`).

Updated to a **single unified native `.hmod` package (30.24 MiB)** containing the Rust engine and all optimized assets together, plus `icons/elitex.png` (256×256 PNG). Includes resized <=512px textures for all 47 weapons & muzzle flashes, real AoE explosions, Wunderwaffe/Electric Staff chain lightning, elemental staff effects, dynamic crosshair/HUD, dry-fire & auto-reload, hitmarker audio, weapon inertia sway, improved ADS precision/ballistics, and proper Gun Smith Table-only crafting progression.

| Entry | Source | Release file |
| --- | --- | --- |
| `elitex` 0.3.1 (Elite X Quality Guns) | https://github.com/Ghost-cpu-lab/elitex-horizon | https://github.com/Ghost-cpu-lab/elitex-horizon/releases/download/v0.3.1/elitex-0.3.1.hmod |

## Features
- 47 3D firearms with Bedrock `.geo.json` models, UV textures, aligned player arms, and fullbright `*_illuminated` parts
- Kinetic ballistics (muzzle velocity, gravity, drag, damage falloff, piercing, headshots, armor-piercing damage split)
- Bedrock animation state machine (draw, shoot, tactical/empty/shell-by-shell reloads, bolt action, inspect, walk/run, fire selector, iron-sight ADS)
- Visual effects: 2-layer fullbright muzzle flash, 3D spinning shell casings, 3D glowing tracers, plasma rings, lightning arcs, and impact particles
- Interactive 3D Gun Smith Table (`elitex:elitebench`) with 9 category tabs and 83 recipes
- 571 synchronized `.ogg` sounds

## Security & Capabilities
- `capabilities = ["registries"]` only
- Zero `unsafe` code
- Zero external crate dependencies (`Cargo.lock` contains only `mod-elitex` and internal `elitex-engine`; `horizon-mod-api` comes from `.horizon/sdk`)
- Zero network, process, or runtime filesystem access (the only `std::fs` calls are inside `#[cfg(test)]` unit tests)
- All 29 source/manifest files inside `elitex-0.3.1.hmod` match `Ghost-cpu-lab/elitex-horizon` (`v0.3.1`) byte-for-byte

## Exact-SDK Build Proof
- `cargo test --manifest-path native/src/engine/Cargo.toml`: **58 passed, 0 failed**
- `horizon-launcher mods add-github https://github.com/Ghost-cpu-lab/elitex-horizon --instance elite-x-test --trust-native-code`: **installed `elitex 0.3.1` (`sha256: 9e4f177701eae7aae334f7aa5410f3132b6166660a115d9478fd4bd6c840578d`)**
- `horizon-launcher native-build --instance elite-x-test --version nightly-2026-12-06-11cd443 --trust-native-code`: **`native-11cd443-8cda16c4a5ae built and selected for its instance.`**

## Credits & Licence
- Rust engine, 3D renderer, animations, VFX, and Gun Smith Table: **MIT** by **Wess2**
- Original mod and assets (*Elite X Quality Guns*): **Argos Williams (ElitexUltraStudios)** — https://www.curseforge.com/minecraft/mc-mods/elite-x-quality-guns
  *(Attach written permission from Argos Williams here if requested by reviewers for the original assets.)*
```
