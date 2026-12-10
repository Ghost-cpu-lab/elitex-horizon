# Elite X Quality Guns — Horizon (Rust 26.3)

🌐 **English** | [Português (BR)](README.pt-BR.md)

Complete Rust port of **Elite X Quality Guns** for **[Horizon](https://playhorizon.dev)** (Minecraft 26.3 in Rust) — packaged in a **single all-in-one `.hmod` file (~30 MiB)** containing the native Rust engine and all game assets together.

📦 **Direct download:** **[Latest Release (v0.3.2)](https://github.com/Ghost-cpu-lab/elitex-horizon/releases/latest)**

## Easy Installation via Horizon Launcher (no terminal required)

### Option 1 — From the official Horizon mod store (once approved)
1. Open the **Horizon Launcher** and select your instance.
2. Go to **Mods → Horizon** and search for **Elite X Quality Guns**.
3. Click **Install** → **Build** → **Play**!

### Option 2 — Direct from GitHub (works right now!)
1. Open the **Horizon Launcher** and select your instance.
2. Open the **Mods** tab and click **Add from GitHub**.
3. Paste this repository URL:
   ```text
   https://github.com/Ghost-cpu-lab/elitex-horizon
   ```
4. Accept the native mod prompt, then click **Install** → **Build** → **Play**!

> **Tip:** If the launcher says *"mod tools aren't ready yet"* because your instance is on an older `-mirror` build, switch the instance version to **`nightly-2026-12-06-11cd443`** and click **Build** again.

## What's Included
- **47 3D firearms** with Bedrock `.geo.json` models, clean transparent inventory icons, UV textures, aligned first-person player arms, full 3D third-person rendering, and fullbright `*_illuminated` parts
- **Kinetic ballistics** (muzzle velocity, gravity, drag, damage falloff, piercing, headshots, armor-piercing damage split, and full-auto hit registration with cooldown bypass)
- **Complete Bedrock animations** (`draw`, `shoot`, `shoot_last`, `shoot_left`/`right`, `reload_tactical`, `reload_empty`, shell-by-shell reload loops, `bolt`, `inspect`, `walk_*`, `run_*`, fire-mode selector, camera kick, and smooth high-FPS ADS transitions)
- **Visual effects:** 2-layer fullbright muzzle flashes, 3D spinning shell ejection, barrel smoke, 3D glowing tracers, chain lightning (Wunderwaffe / Electric Staff), plasma rings (Ray Gun), crimson laser (Ray Gun Mk2), elemental effects, and AoE explosions
- **Functional 3D Gun Smith Table (`elitex:elitebench`):** craft the bench on a normal Crafting Table (unlocked in the Recipe Book), then right-click either block of the 2-block bench to open the tactical crafting GUI with 9 category tabs, 83 recipes (47 weapons, 20 ammo types, 16 attachments), weapon stats, clickable ammo lookup, live inventory counts, and server-validated crafting
- **571 `.ogg` sounds** synchronized with firing, reloading, dry-fire, hitmarkers, and animation keyframes

## Controls
- **Left Click:** Shoot
- **Right Click:** Aim Down Sights (ADS with zoom)
- **`R`:** Reload
- **`G`:** Switch fire mode (`SEMI` / `AUTO` / `BURST`)
- **`H`:** Inspect weapon
- **Right Click on the Gun Smith Table:** Open the weapon crafting menu

## Alternative CLI Installation (optional)
To install from a terminal into a specific Horizon instance:
```bash
horizon-launcher mods add-github https://github.com/Ghost-cpu-lab/elitex-horizon --instance MY_INSTANCE --trust-native-code
horizon-launcher native-build --instance MY_INSTANCE --version nightly-2026-12-06-11cd443 --trust-native-code
```

Or using the included helper script:
```bash
./install.sh MY_INSTANCE
```

## Credits & License
- **Rust code (engine, 3D renderer, animations, VFX, Gun Smith Table, and tooling):** MIT — by **Wess2**.
- **Original mod & assets (*Elite X Quality Guns*):** **Argos Williams / ElitexUltraStudios** ([CurseForge](https://www.curseforge.com/minecraft/mc-mods/elite-x-quality-guns)), licensed under *All Rights Reserved / Creative Commons Attribution*.
  > **Notice:** Per the [Horizon Mods Policy](https://github.com/horizon-rust/horizon-mods/blob/main/MOD-POLICY.md), distributing original third-party mod assets in the official Horizon store requires written permission from the original author. All native Rust code in this repository is 100% original under the MIT license.
