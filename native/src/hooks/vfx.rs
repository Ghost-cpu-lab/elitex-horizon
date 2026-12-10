//! Visual effects (VFX) for Elite X Quality Guns:
//! - Registered vanilla particle keys (`smoke`, `flame`, `lava`, `crit`, `end_rod`, `electric_spark`,
//!   `white_ash`, `snowflake`, `cloud`, `glow_squid_ink`, `explosion`, `poof`, `enchanted_hit`)
//! - Local first-person muzzle smoke / spark / elemental puff on fire
//! - Server-side impact sparks, flight trails, and explosive bursts
//! - Client-side world-space 3D glowing bullet tracers, Ray Gun plasma rings, Ray Gun Mk2 lasers,
//!   jagged Wunderwaffe/Electric Staff lightning bolts, and Fire/Ice/Wind Staff beams via
//!   `submit_custom_geometry` (`WorldDrawContext::lines`).

use std::collections::VecDeque;
use std::sync::{LazyLock, Mutex, OnceLock};
use std::time::Instant;

use elitex_engine::math;
use mod_api::{
    ClientHost, LevelRef, ParticleKey, ParticleOptions, PlayerRef, Registrar, ServerHost,
    WorldDepth, WorldDrawContext, WorldLine,
};

use super::catalog::{Gun, VfxStyle};
use super::net::{self, ShotVfx};

pub const HIT_AIR: u8 = 0;
pub const HIT_BLOCK: u8 = 1;
pub const HIT_ENTITY: u8 = 2;
pub const HIT_HEADSHOT: u8 = 3;

const MAX_TRACERS: usize = 96;

struct ParticleKeys {
    smoke: ParticleKey,
    poof: ParticleKey,
    flame: ParticleKey,
    lava: ParticleKey,
    crit: ParticleKey,
    enchanted_hit: ParticleKey,
    end_rod: ParticleKey,
    electric_spark: ParticleKey,
    white_ash: ParticleKey,
    snowflake: ParticleKey,
    cloud: ParticleKey,
    glow_squid_ink: ParticleKey,
    explosion: ParticleKey,
    soul_fire_flame: ParticleKey,
}

static KEYS: OnceLock<ParticleKeys> = OnceLock::new();
static START: LazyLock<Instant> = LazyLock::new(Instant::now);

fn now_s() -> f64 {
    START.elapsed().as_secs_f64()
}

pub fn register(r: &mut dyn Registrar) {
    let _ = KEYS.set(ParticleKeys {
        smoke: r.particle_key("minecraft:smoke"),
        poof: r.particle_key("minecraft:poof"),
        flame: r.particle_key("minecraft:flame"),
        lava: r.particle_key("minecraft:lava"),
        crit: r.particle_key("minecraft:crit"),
        enchanted_hit: r.particle_key("minecraft:enchanted_hit"),
        end_rod: r.particle_key("minecraft:end_rod"),
        electric_spark: r.particle_key("minecraft:electric_spark"),
        white_ash: r.particle_key("minecraft:white_ash"),
        snowflake: r.particle_key("minecraft:snowflake"),
        cloud: r.particle_key("minecraft:cloud"),
        glow_squid_ink: r.particle_key("minecraft:glow_squid_ink"),
        explosion: r.particle_key("minecraft:explosion"),
        soul_fire_flame: r.particle_key("minecraft:soul_fire_flame"),
    });
}

pub fn style_to_u8(s: VfxStyle) -> u8 {
    match s {
        VfxStyle::Bullet => 0,
        VfxStyle::Shotgun => 1,
        VfxStyle::Explosive => 2,
        VfxStyle::RayGun => 3,
        VfxStyle::RayGunMk2 => 4,
        VfxStyle::Wunderwaffe => 5,
        VfxStyle::FireStaff => 6,
        VfxStyle::IceStaff => 7,
        VfxStyle::ElectricStaff => 8,
        VfxStyle::WindStaff => 9,
    }
}

fn u8_to_style(v: u8) -> VfxStyle {
    match v {
        1 => VfxStyle::Shotgun,
        2 => VfxStyle::Explosive,
        3 => VfxStyle::RayGun,
        4 => VfxStyle::RayGunMk2,
        5 => VfxStyle::Wunderwaffe,
        6 => VfxStyle::FireStaff,
        7 => VfxStyle::IceStaff,
        8 => VfxStyle::ElectricStaff,
        9 => VfxStyle::WindStaff,
        _ => VfxStyle::Bullet,
    }
}

/// Spawns subtle local muzzle smoke/sparks right in front of the player's barrel on the client.
pub fn spawn_local_muzzle(host: &mut dyn ClientHost, player: PlayerRef, gun: &Gun) {
    let Some(keys) = KEYS.get() else { return };
    let ent = player.entity();
    let (Some(eye), Some(rot)) = (ent.eye_position(host), ent.rotation(host)) else {
        return;
    };
    let dir = math::view_vector(rot[1] as f64, rot[0] as f64);
    // Offset slightly forward & right-down so smoke emerges from the barrel, not blocking the eye.
    let right = [-dir[2], 0.0, dir[0]];
    let rlen = (right[0] * right[0] + right[2] * right[2]).sqrt().max(1e-5);
    let rx = right[0] / rlen;
    let rz = right[2] / rlen;
    let pos = [
        eye[0] + dir[0] * 0.95 + rx * 0.14,
        eye[1] + dir[1] * 0.95 - 0.10,
        eye[2] + dir[2] * 0.95 + rz * 0.14,
    ];
    let vel = [dir[0] * 0.12, dir[1] * 0.12 + 0.02, dir[2] * 0.12];

    match gun.vfx {
        VfxStyle::Bullet | VfxStyle::Explosive => {
            host.add_particle(&ParticleOptions::simple(keys.smoke), pos, vel);
        }
        VfxStyle::Shotgun => {
            host.add_particle(&ParticleOptions::simple(keys.smoke), pos, vel);
            host.add_particle(
                &ParticleOptions::simple(keys.poof),
                pos,
                [dir[0] * 0.18, dir[1] * 0.18 + 0.03, dir[2] * 0.18],
            );
        }
        VfxStyle::RayGun | VfxStyle::RayGunMk2 => {
            host.add_particle(&ParticleOptions::simple(keys.glow_squid_ink), pos, vel);
        }
        VfxStyle::Wunderwaffe | VfxStyle::ElectricStaff => {
            host.add_particle(&ParticleOptions::simple(keys.electric_spark), pos, vel);
            host.add_particle(&ParticleOptions::simple(keys.end_rod), pos, vel);
        }
        VfxStyle::FireStaff => {
            host.add_particle(&ParticleOptions::simple(keys.flame), pos, vel);
            host.add_particle(&ParticleOptions::simple(keys.lava), pos, vel);
        }
        VfxStyle::IceStaff => {
            host.add_particle(&ParticleOptions::simple(keys.snowflake), pos, vel);
        }
        VfxStyle::WindStaff => {
            host.add_particle(&ParticleOptions::simple(keys.cloud), pos, vel);
        }
    }
}

/// Server-side shot VFX: broadcasts a 3D world tracer packet to players in the level and spawns
/// flight-trail particles, impact sparks/smoke, and explosions where appropriate.
pub fn spawn_server_shot_vfx(
    host: &mut dyn ServerHost,
    level: LevelRef,
    from: [f64; 3],
    to: [f64; 3],
    gun: &Gun,
    hit_kind: u8,
) {
    let style = style_to_u8(gun.vfx);
    if let Some(ch) = net::channels() {
        let pkt = ShotVfx {
            from_x: from[0] as f32,
            from_y: from[1] as f32,
            from_z: from[2] as f32,
            to_x: to[0] as f32,
            to_y: to[1] as f32,
            to_z: to[2] as f32,
            style,
            hit_kind,
        };
        if let Some(players) = level.online_players(host) {
            for p in players {
                let _ = ch.shot_vfx.send(host, p, &pkt);
            }
        }
    }

    let Some(keys) = KEYS.get() else { return };

    // 1. Flight-trail particles for Wonder Weapons (matching ammo_display.json particle specs).
    let trail_key = match gun.vfx {
        VfxStyle::RayGun | VfxStyle::RayGunMk2 => Some((keys.glow_squid_ink, 0.02)),
        VfxStyle::Wunderwaffe | VfxStyle::ElectricStaff => Some((keys.end_rod, 0.04)),
        VfxStyle::FireStaff => Some((keys.flame, 0.03)),
        VfxStyle::IceStaff => Some((keys.snowflake, 0.02)),
        VfxStyle::WindStaff => Some((keys.cloud, 0.04)),
        _ => None,
    };
    if let Some((pkey, speed)) = trail_key {
        let dx = to[0] - from[0];
        let dy = to[1] - from[1];
        let dz = to[2] - from[2];
        let dist = (dx * dx + dy * dy + dz * dz).sqrt().min(80.0);
        let steps = ((dist / 2.2) as usize).clamp(3, 24);
        let mut pts = Vec::with_capacity(steps);
        for i in 1..=steps {
            let f = (i as f64) / (steps as f64 + 0.5);
            pts.push([from[0] + dx * f, from[1] + dy * f, from[2] + dz * f]);
        }
        let opts = ParticleOptions::simple(pkey);
        for pt in pts {
            level.send_particles(host, &opts, None, pt, [0.08, 0.08, 0.08], speed, 2);
        }
    }

    // 2. Impact VFX at `to`.
    let explosive = gun.data.bullet.explosion.is_some()
        || matches!(gun.vfx, VfxStyle::Explosive | VfxStyle::RayGun | VfxStyle::FireStaff);

    if hit_kind != HIT_AIR && explosive {
        level.send_particles(
            host,
            &ParticleOptions::simple(keys.explosion),
            None,
            to,
            [0.35, 0.35, 0.35],
            0.05,
            3,
        );
        let burst_key = match gun.vfx {
            VfxStyle::RayGun => keys.glow_squid_ink,
            VfxStyle::FireStaff => keys.lava,
            _ => keys.flame,
        };
        level.send_particles(
            host,
            &ParticleOptions::simple(burst_key),
            None,
            to,
            [0.45, 0.45, 0.45],
            0.14,
            10,
        );
    } else if hit_kind == HIT_BLOCK {
        // Pull impact slightly back toward shooter so particles aren't buried inside the hit block.
        let dx = from[0] - to[0];
        let dy = from[1] - to[1];
        let dz = from[2] - to[2];
        let len = (dx * dx + dy * dy + dz * dz).sqrt().max(1e-4);
        let at = [
            to[0] + dx / len * 0.08,
            to[1] + dy / len * 0.08,
            to[2] + dz / len * 0.08,
        ];
        match gun.vfx {
            VfxStyle::Wunderwaffe | VfxStyle::ElectricStaff => {
                level.send_particles(host, &ParticleOptions::simple(keys.electric_spark), None, at, [0.25, 0.25, 0.25], 0.15, 10);
                level.send_particles(host, &ParticleOptions::simple(keys.soul_fire_flame), None, at, [0.15, 0.15, 0.15], 0.06, 5);
            }
            VfxStyle::IceStaff => {
                level.send_particles(host, &ParticleOptions::simple(keys.snowflake), None, at, [0.3, 0.3, 0.3], 0.08, 12);
                level.send_particles(host, &ParticleOptions::simple(keys.white_ash), None, at, [0.25, 0.25, 0.25], 0.05, 8);
            }
            VfxStyle::WindStaff => {
                level.send_particles(host, &ParticleOptions::simple(keys.cloud), None, at, [0.35, 0.35, 0.35], 0.12, 10);
            }
            VfxStyle::RayGunMk2 => {
                level.send_particles(host, &ParticleOptions::simple(keys.glow_squid_ink), None, at, [0.2, 0.2, 0.2], 0.1, 8);
                level.send_particles(host, &ParticleOptions::simple(keys.crit), None, at, [0.15, 0.15, 0.15], 0.15, 5);
            }
            _ => {
                level.send_particles(host, &ParticleOptions::simple(keys.smoke), None, at, [0.06, 0.06, 0.06], 0.03, 3);
                level.send_particles(host, &ParticleOptions::simple(keys.crit), None, at, [0.08, 0.08, 0.08], 0.16, 4);
            }
        }
    } else if hit_kind == HIT_ENTITY || hit_kind == HIT_HEADSHOT {
        let key = if hit_kind == HIT_HEADSHOT { keys.enchanted_hit } else { keys.crit };
        let count = if hit_kind == HIT_HEADSHOT { 10 } else { 5 };
        level.send_particles(host, &ParticleOptions::simple(key), None, to, [0.18, 0.18, 0.18], 0.20, count);
        match gun.vfx {
            VfxStyle::Wunderwaffe | VfxStyle::ElectricStaff => {
                level.send_particles(host, &ParticleOptions::simple(keys.electric_spark), None, to, [0.3, 0.3, 0.3], 0.2, 12);
            }
            VfxStyle::IceStaff => {
                level.send_particles(host, &ParticleOptions::simple(keys.snowflake), None, to, [0.3, 0.3, 0.3], 0.1, 10);
            }
            VfxStyle::WindStaff => {
                level.send_particles(host, &ParticleOptions::simple(keys.cloud), None, to, [0.3, 0.3, 0.3], 0.15, 10);
            }
            _ => {}
        }
    }
}

/// Broadcasts a 3D jagged lightning arc between two chained targets for Wunderwaffe / Electric Staff.
pub fn spawn_chain_lightning_vfx(
    host: &mut dyn ServerHost,
    level: LevelRef,
    from: [f64; 3],
    to: [f64; 3],
    gun: &Gun,
) {
    if let Some(ch) = net::channels() {
        let pkt = ShotVfx {
            from_x: from[0] as f32,
            from_y: from[1] as f32,
            from_z: from[2] as f32,
            to_x: to[0] as f32,
            to_y: to[1] as f32,
            to_z: to[2] as f32,
            style: style_to_u8(gun.vfx),
            hit_kind: HIT_ENTITY,
        };
        if let Some(players) = level.online_players(host) {
            for p in players {
                let _ = ch.shot_vfx.send(host, p, &pkt);
            }
        }
    }
    if let Some(keys) = KEYS.get() {
        level.send_particles(host, &ParticleOptions::simple(keys.electric_spark), None, to, [0.35, 0.35, 0.35], 0.22, 14);
        level.send_particles(host, &ParticleOptions::simple(keys.soul_fire_flame), None, to, [0.2, 0.2, 0.2], 0.08, 6);
    }
}

struct LiveTracer {
    from: [f64; 3],
    to: [f64; 3],
    style: VfxStyle,
    hit_kind: u8,
    spawn_s: f64,
    duration_s: f64,
    seed: u64,
}

static TRACERS: LazyLock<Mutex<(VecDeque<LiveTracer>, u64)>> =
    LazyLock::new(|| Mutex::new((VecDeque::new(), 1)));

pub fn on_shot_vfx(vfx: &ShotVfx) {
    let style = u8_to_style(vfx.style);
    let duration_s = match style {
        VfxStyle::Bullet => 0.13,
        VfxStyle::Shotgun => 0.10,
        VfxStyle::Explosive => 0.18,
        VfxStyle::RayGun | VfxStyle::RayGunMk2 => 0.24,
        VfxStyle::Wunderwaffe | VfxStyle::ElectricStaff => 0.28,
        VfxStyle::FireStaff | VfxStyle::IceStaff | VfxStyle::WindStaff => 0.26,
    };
    let mut guard = TRACERS.lock().unwrap_or_else(|e| e.into_inner());
    let (queue, seq) = &mut *guard;
    *seq = seq.wrapping_add(1);
    if queue.len() >= MAX_TRACERS {
        queue.pop_front();
    }
    queue.push_back(LiveTracer {
        from: [vfx.from_x as f64, vfx.from_y as f64, vfx.from_z as f64],
        to: [vfx.to_x as f64, vfx.to_y as f64, vfx.to_z as f64],
        style,
        hit_kind: vfx.hit_kind,
        spawn_s: now_s(),
        duration_s,
        seed: *seq,
    });
}

/// Renders active glowing 3D bullet tracers, elemental beams, plasma rings, and lightning bolts.
pub fn render_world(draw: &mut dyn WorldDrawContext) {
    let now = now_s();
    let active: Vec<LiveTracer> = {
        let mut guard = TRACERS.lock().unwrap_or_else(|e| e.into_inner());
        let queue = &mut guard.0;
        while queue
            .front()
            .is_some_and(|t| now - t.spawn_s > t.duration_s)
        {
            queue.pop_front();
        }
        if queue.is_empty() {
            return;
        }
        queue
            .iter()
            .map(|t| LiveTracer {
                from: t.from,
                to: t.to,
                style: t.style,
                hit_kind: t.hit_kind,
                spawn_s: t.spawn_s,
                duration_s: t.duration_s,
                seed: t.seed,
            })
            .collect()
    };

    let mut lines = Vec::with_capacity(active.len() * 6);
    for tr in &active {
        let progress = ((now - tr.spawn_s) / tr.duration_s).clamp(0.0, 1.0);
        let fade = (1.0 - progress).powf(1.3);
        let alpha = ((fade * 255.0) as u32).clamp(1, 255);

        let dx = tr.to[0] - tr.from[0];
        let dy = tr.to[1] - tr.from[1];
        let dz = tr.to[2] - tr.from[2];
        let dist = (dx * dx + dy * dy + dz * dz).sqrt();
        if dist < 0.3 {
            continue;
        }
        // Start slightly forward of the eye (so it never clips right into the camera center).
        let start_t = (1.1 / dist).min(0.45);
        let dir = [dx / dist, dy / dist, dz / dist];

        match tr.style {
            VfxStyle::Bullet | VfxStyle::Shotgun | VfxStyle::Explosive => {
                // Fast streaking bullet tracer: head zips along the ray, tail follows closely.
                let head_t = (start_t + progress * 1.45).min(1.0);
                let streak_frac = (14.0 / dist).clamp(0.08, 0.55);
                let tail_t = (head_t - streak_frac).max(start_t);
                let p0 = lerp3(tr.from, tr.to, tail_t);
                let p1 = lerp3(tr.from, tr.to, head_t);
                let (outer_rgb, core_rgb, w) = match tr.style {
                    VfxStyle::Explosive => (0xFF6622u32, 0xFFEEAAu32, 3.2f32),
                    VfxStyle::Shotgun => (0xFF9944u32, 0xFFF0BBu32, 1.8f32),
                    _ => (0xFFAA44u32, 0xFFFFDDu32, 2.2f32),
                };
                lines.push(WorldLine::new(p0, p1, (alpha << 24) | outer_rgb, w, WorldDepth::Tested));
                lines.push(WorldLine::new(
                    lerp3(p0, p1, 0.35),
                    p1,
                    ((alpha.min(230)) << 24) | core_rgb,
                    (w * 0.5).max(1.0),
                    WorldDepth::Tested,
                ));
                // Impact spark star on block/entity hit during first half of lifetime.
                if tr.hit_kind != HIT_AIR && progress < 0.55 {
                    let s = 0.18 * (1.0 - progress / 0.55);
                    let sc = (((1.0 - progress / 0.55) * 240.0) as u32) << 24 | core_rgb;
                    push_spark_cross(&mut lines, tr.to, s, sc);
                }
            }
            VfxStyle::RayGun => {
                // Neon green plasma bolt + iconic expanding green rings!
                let p0 = lerp3(tr.from, tr.to, start_t);
                let head_t = (start_t + progress * 1.6).min(1.0);
                let p1 = lerp3(tr.from, tr.to, head_t);
                lines.push(WorldLine::new(p0, p1, (alpha << 24) | 0x33FF55, 3.5, WorldDepth::Tested));
                lines.push(WorldLine::new(p0, p1, (alpha << 24) | 0xCCFFCC, 1.5, WorldDepth::Tested));
                // 3 expanding plasma rings along the beam.
                for r_i in 0..3 {
                    let frac = start_t + ((r_i as f64 + 0.5) / 3.2) * (head_t - start_t);
                    let center = lerp3(tr.from, tr.to, frac);
                    let radius = 0.14 + progress * 0.28 + (r_i as f64) * 0.03;
                    push_ring(&mut lines, center, dir, radius, (alpha << 24) | 0x44FF66, 2.0);
                }
            }
            VfxStyle::RayGunMk2 => {
                // Sharp crimson-red laser beam with hot white-pink core.
                let p0 = lerp3(tr.from, tr.to, start_t);
                lines.push(WorldLine::new(p0, tr.to, (alpha << 24) | 0xFF1144, 4.0, WorldDepth::Tested));
                lines.push(WorldLine::new(p0, tr.to, (alpha << 24) | 0xFFCCDD, 1.6, WorldDepth::Tested));
            }
            VfxStyle::Wunderwaffe | VfxStyle::ElectricStaff => {
                // Multi-segment jagged electric lightning arc!
                let p0 = lerp3(tr.from, tr.to, start_t);
                let outer = if tr.style == VfxStyle::Wunderwaffe { 0x44EEFF } else { 0x8899FF };
                push_lightning(&mut lines, p0, tr.to, dir, tr.seed, (alpha << 24) | outer, (alpha << 24) | 0xFFFFFF, 0.35);
                // Secondary thinner fork offset with different seed.
                push_lightning(&mut lines, p0, tr.to, dir, tr.seed ^ 0xBEEF, ((alpha / 2) << 24) | outer, ((alpha / 2) << 24) | 0xCCF8FF, 0.55);
            }
            VfxStyle::FireStaff => {
                let p0 = lerp3(tr.from, tr.to, start_t);
                lines.push(WorldLine::new(p0, tr.to, (alpha << 24) | 0xFF4400, 4.5, WorldDepth::Tested));
                lines.push(WorldLine::new(p0, tr.to, (alpha << 24) | 0xFFEE88, 2.0, WorldDepth::Tested));
                if tr.hit_kind != HIT_AIR {
                    push_spark_cross(&mut lines, tr.to, 0.45 * (0.4 + progress), (alpha << 24) | 0xFF8822);
                }
            }
            VfxStyle::IceStaff => {
                let p0 = lerp3(tr.from, tr.to, start_t);
                lines.push(WorldLine::new(p0, tr.to, (alpha << 24) | 0x66DDFF, 4.0, WorldDepth::Tested));
                lines.push(WorldLine::new(p0, tr.to, (alpha << 24) | 0xEEFFFF, 1.8, WorldDepth::Tested));
                if tr.hit_kind != HIT_AIR {
                    push_spark_cross(&mut lines, tr.to, 0.40, (alpha << 24) | 0xAAEEFF);
                }
            }
            VfxStyle::WindStaff => {
                let head_t = (start_t + progress * 1.4).min(1.0);
                let p0 = lerp3(tr.from, tr.to, start_t);
                let p1 = lerp3(tr.from, tr.to, head_t);
                lines.push(WorldLine::new(p0, p1, ((alpha * 2 / 3) << 24) | 0xCCFFEE, 3.0, WorldDepth::Tested));
                for r_i in 0..4 {
                    let frac = start_t + ((r_i as f64 + 0.5) / 4.2) * (head_t - start_t);
                    let center = lerp3(tr.from, tr.to, frac);
                    let radius = 0.18 + (r_i as f64) * 0.12 + progress * 0.35;
                    push_ring(&mut lines, center, dir, radius, (alpha << 24) | 0xDDFFEE, 2.2);
                }
            }
        }
    }

    if !lines.is_empty() {
        let _ = draw.lines(&lines);
    }
}

fn lerp3(a: [f64; 3], b: [f64; 3], t: f64) -> [f64; 3] {
    [
        a[0] + (b[0] - a[0]) * t,
        a[1] + (b[1] - a[1]) * t,
        a[2] + (b[2] - a[2]) * t,
    ]
}

fn ortho_basis(dir: [f64; 3]) -> ([f64; 3], [f64; 3]) {
    let up = if dir[1].abs() < 0.9 { [0.0, 1.0, 0.0] } else { [1.0, 0.0, 0.0] };
    let u = normalize3(cross3(dir, up));
    let v = cross3(dir, u);
    (u, v)
}

fn cross3(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn normalize3(a: [f64; 3]) -> [f64; 3] {
    let l = (a[0] * a[0] + a[1] * a[1] + a[2] * a[2]).sqrt().max(1e-6);
    [a[0] / l, a[1] / l, a[2] / l]
}

fn push_ring(
    out: &mut Vec<WorldLine>,
    center: [f64; 3],
    dir: [f64; 3],
    radius: f64,
    color: u32,
    width: f32,
) {
    let (u, v) = ortho_basis(dir);
    const N: usize = 8;
    let mut prev = [0.0; 3];
    for i in 0..=N {
        let ang = (i as f64) * std::f64::consts::TAU / (N as f64);
        let (s, c) = ang.sin_cos();
        let pt = [
            center[0] + (u[0] * c + v[0] * s) * radius,
            center[1] + (u[1] * c + v[1] * s) * radius,
            center[2] + (u[2] * c + v[2] * s) * radius,
        ];
        if i > 0 {
            out.push(WorldLine::new(prev, pt, color, width, WorldDepth::Tested));
        }
        prev = pt;
    }
}

fn push_lightning(
    out: &mut Vec<WorldLine>,
    from: [f64; 3],
    to: [f64; 3],
    dir: [f64; 3],
    seed: u64,
    outer_color: u32,
    core_color: u32,
    jitter: f64,
) {
    let (u, v) = ortho_basis(dir);
    let segs = 10usize;
    let mut prev = from;
    for i in 1..=segs {
        let t = (i as f64) / (segs as f64);
        let mut pt = lerp3(from, to, t);
        if i < segs {
            let h1 = hash_signed(seed.wrapping_mul(131).wrapping_add(i as u64 * 17));
            let h2 = hash_signed(seed.wrapping_mul(257).wrapping_add(i as u64 * 31));
            let env = (t * (1.0 - t) * 4.0).sqrt();
            pt[0] += (u[0] * h1 + v[0] * h2) * jitter * env;
            pt[1] += (u[1] * h1 + v[1] * h2) * jitter * env;
            pt[2] += (u[2] * h1 + v[2] * h2) * jitter * env;
        }
        out.push(WorldLine::new(prev, pt, outer_color, 3.6, WorldDepth::Tested));
        out.push(WorldLine::new(prev, pt, core_color, 1.4, WorldDepth::Tested));
        prev = pt;
    }
}

fn push_spark_cross(out: &mut Vec<WorldLine>, at: [f64; 3], s: f64, color: u32) {
    out.push(WorldLine::new([at[0] - s, at[1], at[2]], [at[0] + s, at[1], at[2]], color, 2.0, WorldDepth::Tested));
    out.push(WorldLine::new([at[0], at[1] - s, at[2]], [at[0], at[1] + s, at[2]], color, 2.0, WorldDepth::Tested));
    out.push(WorldLine::new([at[0], at[1], at[2] - s], [at[0], at[1], at[2] + s], color, 2.0, WorldDepth::Tested));
}

fn hash_signed(mut x: u64) -> f64 {
    x ^= x >> 33;
    x = x.wrapping_mul(0xFF51_AFD7_ED55_8CCD);
    x ^= x >> 33;
    x = x.wrapping_mul(0xC4CE_B9FE_1A85_EC53);
    x ^= x >> 33;
    let f = ((x >> 40) as f64) / ((1u32 << 24) as f64);
    f * 2.0 - 1.0
}
