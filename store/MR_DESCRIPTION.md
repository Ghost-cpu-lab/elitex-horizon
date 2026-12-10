# Submission PR for `horizon-rust/horizon-mods`

## Files included in the PR
1. `mods/elitex.toml` — from [`store/elitex.toml`](elitex.toml)
2. `icons/elitex.png` — from [`store/icon.png`](icon.png) (PNG 256×256, 43.5 KiB)
3. `screenshots/elitex/1.jpg`, `2.jpg`, `3.jpg` — from [`store/screenshots/`](screenshots/) (JPEG 1920×1080, < 270 KiB each)

---

## Pull Request Body

```markdown
## Summary

Adds **Elite X Quality Guns** (`elitex` `0.3.2`), an all-in-one Horizon native mod for Minecraft `26.3` (pinned to Horizon Nightly `2026-12-06` `11cd4438f756aa5ed1fb90802dfde0cf7a9e38be` and `horizon-mixins` `e59da9094f0c2fdda6c627fe9eff22dec6a906f0`).

Packaged as a **single unified native `.hmod` (30.16 MiB)** containing the Rust engine and all optimized assets together, plus `icons/elitex.png` (256×256 PNG) and 3 in-game screenshots.

| Entry | Source | Release file |
| --- | --- | --- |
| `elitex` 0.3.2 (Elite X Quality Guns) | https://github.com/Ghost-cpu-lab/elitex-horizon | https://github.com/Ghost-cpu-lab/elitex-horizon/releases/download/v0.3.2/elitex-0.3.2.hmod |

## Features
- 47 3D firearms with Bedrock `.geo.json` models, clean transparent inventory icons, UV textures, aligned player arms, full 3D third-person rendering, and fullbright `*_illuminated` parts
- Kinetic ballistics (muzzle velocity, gravity, drag, damage falloff, piercing, headshots, armor-piercing damage split, and full-auto/multi-pellet cooldown bypass)
- Bedrock animation state machine (draw, shoot, tactical/empty/shell-by-shell reloads, bolt action, inspect, walk/run, fire selector, smooth high-FPS iron-sight ADS)
- Visual effects: 2-layer fullbright muzzle flash, 3D spinning shell casings, 3D glowing tracers, plasma rings, lightning arcs, AoE explosions, and impact particles
- Interactive 3D 2-block Gun Smith Table (`elitex:elitebench`) with 9 category tabs and 83 recipes
- 571 synchronized `.ogg` sounds

## Security & Capabilities
- `capabilities = ["registries"]` only
- Zero `unsafe` code
- Zero external crate dependencies (`Cargo.lock` contains only `mod-elitex` and internal `elitex-engine`; `horizon-mod-api` comes from `.horizon/sdk`)
- Zero network, process, or runtime filesystem access (the only `std::fs` calls are inside `#[cfg(test)]` unit tests)
- All 29 source, manifest, and license files inside `elitex-0.3.2.hmod` match `Ghost-cpu-lab/elitex-horizon` (`v0.3.2`) byte-for-byte

## Exact-SDK Build Proof
- `cargo test --manifest-path native/src/engine/Cargo.toml`: **59 passed, 0 failed**
- Package hash (`elitex-0.3.2.hmod`, 31,621,263 bytes): `460adcad5ca440f3fd3dab15acf38acc6f770448588a6c4a64391085c420152d`
- `horizon-launcher native-build --instance elite-x-test --version nightly-2026-12-06-11cd443 --trust-native-code`: **`native-11cd443-f2125c8b70f3 built and selected for its instance.`**

## Credits & Licence
- Rust engine, 3D renderer, animations, VFX, and Gun Smith Table: **MIT** by **Wess2**
- Original mod and assets (*Elite X Quality Guns*): **Argos Williams (ElitexUltraStudios)** — https://www.curseforge.com/minecraft/mc-mods/elite-x-quality-guns
```
