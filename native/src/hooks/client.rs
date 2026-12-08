//! The client's side: the trigger, the recoil, aiming and the HUD. The client predicts its rounds so
//! a fast gun fires on time; the server's copy in the item wins whenever the gun is at rest.

use std::sync::{LazyLock, Mutex};
use std::time::Instant;

use elitex_engine::gun::{Bolt, FireMode};
use elitex_engine::machine::Input as AnimInput;
use elitex_engine::math::Rng;
use elitex_engine::recoil::Recoil;
use elitex_engine::stack::{Fire, GunStack, ReloadKind};
use elitex_engine::trigger::Trigger;
use mod_api::{ClientHost, Hand, KeyRegistration, LivingRef, PlayerRef, Registrar, SoundPlay};

use super::catalog::{catalog, Gun};
use super::net::{self, NextFireMode, Reload, Shoot};
use super::render::{self, HandSnapshot};
use super::stack_nbt;

const MOD: &str = "elitex";
const KEY_RELOAD: &str = "reload";
const KEY_FIRE_MODE: &str = "fire_mode";
const KEY_INSPECT: &str = "inspect";
/// The item's copy is trusted again this long after the last shot.
const RESYNC_AFTER: f64 = 0.35;

struct Held {
    slot: usize,
    gun: &'static Gun,
    predicted: GunStack,
    trigger: Trigger,
    recoil: Recoil,
    last_shot: f64,
    pending_bolt_at: Option<f64>,
    reload: Option<(ReloadKind, f64, f64)>,
    aiming: bool,
}

struct State {
    held: Option<Held>,
    /// Aiming progress, 0 (hip) to 1 (sights), and the zoom it reaches.
    aim: f64,
    zoom: f64,
    last_frame: f64,
    ammo_in_inventory: u32,
    creative: bool,
    hit_until: f64,
    hit_head: bool,
    hit_kill: bool,
    pending_hit_sound: Option<(bool, bool)>,
    last_dry_fire: f64,
    crosshair_bloom: f32,
    /// An attack click the game saw since the last frame: a click shorter than a frame still
    /// pulls the trigger once.
    pending_press: bool,
    walk_dist: f32,
    smooth_speed: f32,
    last_yaw: f32,
    last_pitch: f32,
    sway_yaw: f32,
    sway_pitch: f32,
    strafe_tilt: f32,
    rng: Rng,
}

static STATE: LazyLock<Mutex<State>> = LazyLock::new(|| {
    Mutex::new(State {
        held: None,
        aim: 0.0,
        zoom: 1.0,
        last_frame: 0.0,
        ammo_in_inventory: 0,
        creative: false,
        hit_until: 0.0,
        hit_head: false,
        hit_kill: false,
        pending_hit_sound: None,
        last_dry_fire: -10.0,
        crosshair_bloom: 0.0,
        pending_press: false,
        walk_dist: 0.0,
        smooth_speed: 0.0,
        last_yaw: 0.0,
        last_pitch: 0.0,
        sway_yaw: 0.0,
        sway_pitch: 0.0,
        strafe_tilt: 0.0,
        rng: Rng::new(START.elapsed().as_nanos() as u64 ^ 0x5EED),
    })
});
static START: LazyLock<Instant> = LazyLock::new(Instant::now);

fn now() -> f64 {
    START.elapsed().as_secs_f64()
}

fn state() -> std::sync::MutexGuard<'static, State> {
    STATE.lock().unwrap_or_else(|e| e.into_inner())
}

pub fn register(r: &mut dyn Registrar) {
    r.register_key_mapping(KeyRegistration::new(KEY_RELOAD, "key.keyboard.r").label("key.elitex.reload"));
    r.register_key_mapping(KeyRegistration::new(KEY_FIRE_MODE, "key.keyboard.g").label("key.elitex.fire_mode"));
    r.register_key_mapping(KeyRegistration::new(KEY_INSPECT, "key.keyboard.h").label("key.elitex.inspect"));
}

/// The local player and the gun in their main hand, if they hold one.
fn gun_in_hand(host: &dyn ClientHost) -> Option<(PlayerRef, usize, mod_api::item::item_stack::ItemStack, &'static Gun)> {
    let player = host.local_player()?;
    let slot = player.selected_slot(host)?;
    let stack = LivingRef::new(player.entity()).hand_item(host, Hand::Main)?;
    let gun = catalog().get(&stack.item().id(host))?;
    Some((player, slot, stack, gun))
}

pub fn holds_gun(host: &dyn ClientHost) -> bool {
    gun_in_hand(host).is_some()
}

pub fn is_aiming() -> bool {
    state().aim > 0.5
}

/// The game turned an attack click into an attack while a gun is in hand.
pub fn queue_press() {
    state().pending_press = true;
}

fn mapping_down(host: &dyn ClientHost, name: &str) -> bool {
    matches!(host.mapping(name), Ok(Some(m)) if m.down)
}

/// Once a tick: what the inventory holds for the gun in hand.
pub fn tick(host: &mut dyn ClientHost) {
    let Some((player, _, _, gun)) = gun_in_hand(host) else {
        return;
    };
    let ammo: u32 = player
        .inventory(host)
        .unwrap_or_default()
        .iter()
        .filter(|s| s.item().id(host) == gun.ammo_item)
        .map(|s| s.count())
        .sum();
    let creative = player.is_creative(host) == Some(true);
    let mut st = state();
    st.ammo_in_inventory = ammo;
    st.creative = creative;
}

/// Every frame: the trigger, the keys, the recoil.
pub fn frame(host: &mut dyn ClientHost) {
    let now = now();
    let mut guard = state();
    let st = &mut *guard;
    let dt = (now - st.last_frame).clamp(0.0, 0.25);
    st.last_frame = now;
    if host.is_paused() {
        return;
    }
    let Some((player, slot, stack, gun)) = gun_in_hand(host) else {
        st.held = None;
        aim_toward(&mut st.aim, 0.0, dt * 6.0);
        return;
    };
    let data = &gun.data;
    let real = stack_nbt::read(&stack, gun);
    // A new gun in hand: it has to be drawn first.
    if st.held.as_ref().is_none_or(|h| h.slot != slot || h.gun.id != gun.id) {
        let mut trigger = Trigger::default();
        trigger.hold_until(now + data.draw_time);
        st.held = Some(Held {
            slot,
            gun,
            predicted: real,
            trigger,
            recoil: Recoil::default(),
            last_shot: f64::NEG_INFINITY,
            pending_bolt_at: None,
            reload: None,
            aiming: false,
        });
    }
    let Some(h) = st.held.as_mut() else { return };

    // The reload under way ends; then the item's copy, fed by the server, is the truth again.
    if let Some((_, _, until)) = h.reload {
        if now >= until {
            h.reload = None;
            h.predicted = real;
        }
    } else if now - h.last_shot > RESYNC_AFTER {
        h.predicted = real;
    }

    let ent = player.entity();
    let sprinting = ent.is_sprinting(host) == Some(true);
    if sprinting {
        h.trigger.hold_until(now + data.sprint_time);
    }

    // Smoothly advance `walk_dist` every render frame from horizontal velocity (blocks/sec)
    // so walk/run animations never stutter at 20 TPS!
    let on_ground = ent.on_ground(host).unwrap_or(true);
    let moving_keys = mapping_down(host, "key.forward")
        || mapping_down(host, "key.back")
        || mapping_down(host, "key.left")
        || mapping_down(host, "key.right");
    let raw_speed = if on_ground && moving_keys {
        ent.velocity(host)
            .map(|v| ((v[0] * v[0] + v[2] * v[2]).sqrt() * 20.0) as f32)
            .unwrap_or(0.0)
            .clamp(0.0, 12.0)
    } else {
        0.0
    };
    let alpha = (dt as f32 * 18.0).clamp(0.0, 1.0);
    st.smooth_speed += (raw_speed - st.smooth_speed) * alpha;
    if st.smooth_speed > 0.05 {
        st.walk_dist += st.smooth_speed * (dt as f32) * 0.6;
    }

    // Keys.
    let mut send_reload = false;
    while host.consume_click(MOD, KEY_RELOAD) {
        if h.reload.is_none() && h.predicted.can_reload(data) && (st.creative || st.ammo_in_inventory > 0) {
            let kind = h.predicted.reload_kind(data);
            let cooldown = match kind {
                ReloadKind::Empty => data.reload.cooldown.0,
                ReloadKind::Tactical => data.reload.cooldown.1,
            };
            h.reload = Some((kind, now, now + cooldown));
            h.trigger.cancel_burst();
            h.trigger.hold_until(now + cooldown);
            send_reload = true;
        }
    }
    let mut send_mode = false;
    while host.consume_click(MOD, KEY_FIRE_MODE) {
        if data.fire_modes.len() > 1 && h.reload.is_none() {
            h.predicted.next_fire_mode(data);
            h.trigger.cancel_burst();
            send_mode = true;
        }
    }
    let mut do_inspect = false;
    while host.consume_click(MOD, KEY_INSPECT) {
        if h.reload.is_none() && !h.aiming {
            do_inspect = true;
        }
    }

    // Aiming.
    h.aiming = mapping_down(host, "key.use") && !sprinting && (h.reload.is_none() || data.allow_aim_during_reload);
    aim_toward(&mut st.aim, if h.aiming { 1.0 } else { 0.0 }, dt / data.aim_time.max(0.05));
    st.zoom = gun.iron_zoom;

    // The trigger.
    let down = mapping_down(host, "key.attack") || std::mem::take(&mut st.pending_press);
    let manual = data.bolt == Bolt::ManualAction;
    let reloading = h.reload.is_some();
    let pred = &mut h.predicted;
    let shots = h.trigger.update(data, pred.fire_mode, now, down, || {
        if reloading {
            return false;
        }
        if pred.can_fire(data) == Fire::NeedsBolt {
            pred.work_bolt(data);
        }
        if pred.fire(data) != Fire::Fired {
            return false;
        }
        if manual {
            pred.work_bolt(data);
        }
        true
    });
    let rotation = player.entity().rotation(host).unwrap_or([0.0, 0.0]);
    // Smooth weapon mouse-turn inertia sway & strafe roll tilt.
    let mut dyaw = rotation[0] - st.last_yaw;
    while dyaw > 180.0 { dyaw -= 360.0; }
    while dyaw < -180.0 { dyaw += 360.0; }
    let dpitch = rotation[1] - st.last_pitch;
    st.last_yaw = rotation[0];
    st.last_pitch = rotation[1];
    let sway_decay = (-dt as f32 * 11.0).exp();
    st.sway_yaw = (st.sway_yaw * sway_decay + dyaw * 0.22).clamp(-6.5, 6.5);
    st.sway_pitch = (st.sway_pitch * sway_decay + dpitch * 0.22).clamp(-5.0, 5.0);
    let strafe_target = (i32::from(mapping_down(host, "key.left")) - i32::from(mapping_down(host, "key.right"))) as f32;
    let tilt_alpha = (dt as f32 * 10.0).clamp(0.0, 1.0);
    st.strafe_tilt += (strafe_target - st.strafe_tilt) * tilt_alpha;

    // Crosshair bloom decays smoothly each frame, with a small bump while moving.
    let bloom_decay = (-dt as f32 * 9.0).exp();
    let move_floor = (st.smooth_speed * 0.45).clamp(0.0, 3.5);
    st.crosshair_bloom = (st.crosshair_bloom * bloom_decay).max(move_floor);

    let pending_hit_sound = st.pending_hit_sound.take();
    let mut dry_fire_sound: Option<String> = None;

    // Smart dry-fire click + auto-reload when pulling trigger on an empty mag.
    let mut outgoing = Vec::new();
    let mut trigger_bolt_now = false;
    if let Some(at) = h.pending_bolt_at {
        if now >= at && h.reload.is_none() {
            h.pending_bolt_at = None;
            trigger_bolt_now = true;
        }
    }
    if shots == 0 && down && h.reload.is_none() && h.predicted.total() == 0 && now - st.last_dry_fire > 0.35 {
        st.last_dry_fire = now;
        if let Some(snd) = gun.sound("dry_fire") {
            dry_fire_sound = Some(snd.to_owned());
        }
        if h.predicted.can_reload(data) && (st.creative || st.ammo_in_inventory > 0) {
            let kind = h.predicted.reload_kind(data);
            let cooldown = match kind {
                ReloadKind::Empty => data.reload.cooldown.0,
                ReloadKind::Tactical => data.reload.cooldown.1,
            };
            h.reload = Some((kind, now, now + cooldown));
            h.trigger.cancel_burst();
            h.trigger.hold_until(now + cooldown);
            send_reload = true;
        }
    }
    if shots > 0 {
        h.last_shot = now;
        st.crosshair_bloom = (st.crosshair_bloom + 4.5).min(16.0);
        if manual && h.predicted.total() > 0 {
            h.trigger.hold_until(now + data.bolt_action_time.max(data.shoot_interval()));
            // Let the shoot recoil animation kick before cycling the bolt/pump.
            let bolt_delay = (data.shoot_interval() * 0.5).clamp(0.12, 0.25);
            h.pending_bolt_at = Some(now + bolt_delay);
        }
        let crawling = player.entity().pose(host) == Some("swimming");
        let crawl_mod = if crawling { data.crawl_recoil_multiplier } else { 1.0 };
        let aim_mod = if h.aiming { 0.60 } else { 1.0 };
        let modifier = crawl_mod * aim_mod;
        for _ in 0..shots {
            h.recoil.shoot(data, now * 1000.0, modifier, modifier, &mut st.rng);
            outgoing.push(Shoot { slot: slot as u8, pitch: rotation[1], yaw: rotation[0], aiming: h.aiming });
        }
    }
    if send_reload {
        h.pending_bolt_at = None;
    }
    let (up, right) = h.recoil.step(now * 1000.0);
    drop(guard);

    if let Some((head, kill)) = pending_hit_sound {
        let pitch = if kill { 1.85 } else if head { 1.55 } else { 1.15 };
        let vol = if kill || head { 0.45 } else { 0.30 };
        host.play_local_sound(
            &SoundPlay::ui("minecraft:entity.arrow.hit_player")
                .with_volume(vol)
                .with_pitch(pitch),
            0,
        );
    }
    if let Some(snd) = dry_fire_sound {
        host.play_local_sound(&SoundPlay::ui(&snd).with_volume(0.75), 0);
    }

    if shots > 0 {
        for _ in 0..shots {
            render::trigger(AnimInput::Shoot, now);
        }
        super::vfx::spawn_local_muzzle(host, player, gun);
    }
    if trigger_bolt_now {
        render::trigger(AnimInput::Bolt, now);
    }
    if send_reload {
        render::trigger(AnimInput::Reload, now);
    }
    if send_mode {
        render::trigger(AnimInput::FireMode, now);
    }
    if do_inspect {
        render::trigger(AnimInput::Inspect, now);
    }

    if up != 0.0 || right != 0.0 {
        let pitch = (rotation[1] as f64 - up).clamp(-90.0, 90.0) as f32;
        let yaw = (rotation[0] as f64 + right) as f32;
        let _ = host.set_local_rotation(yaw, pitch);
    }
    let Some(ch) = net::channels() else { return };
    for shot in &outgoing {
        let _ = ch.shoot.send(host, shot);
    }
    if send_reload {
        let _ = ch.reload.send(host, &Reload { slot: slot as u8 });
    }
    if send_mode {
        let _ = ch.fire_mode.send(host, &NextFireMode { slot: slot as u8 });
    }
}

/// Builds the per-frame snapshot for `hooks::render::render_hand`.
pub fn hand_snapshot(host: &dyn ClientHost) -> Option<HandSnapshot> {
    let (player, slot, stack, gun) = gun_in_hand(host)?;
    let now_s = now();
    let st = state();
    let (ammo, bullet_in_barrel, fire_mode, shoot_cooldown, reloading) = match st.held.as_ref() {
        Some(h) if h.slot == slot && h.gun.id == gun.id => (
            h.predicted.ammo,
            h.predicted.barrel,
            match h.predicted.fire_mode {
                FireMode::Semi => 0,
                FireMode::Auto => 1,
                FireMode::Burst => 2,
            },
            now_s - h.last_shot < gun.data.shoot_interval().max(0.15),
            h.reload.is_some(),
        ),
        _ => {
            let real = stack_nbt::read(&stack, gun);
            (
                real.ammo,
                real.barrel,
                match real.fire_mode {
                    FireMode::Semi => 0,
                    FireMode::Auto => 1,
                    FireMode::Burst => 2,
                },
                false,
                false,
            )
        }
    };
    let aim = st.aim as f32;
    let walk_dist = st.walk_dist;
    let sway_yaw = st.sway_yaw;
    let sway_pitch = st.sway_pitch;
    let strafe_tilt = st.strafe_tilt;
    drop(st);

    let ent = player.entity();
    let sprinting = ent.is_sprinting(host) == Some(true);
    let on_ground = ent.on_ground(host).unwrap_or(true);
    let vel_y = ent.velocity(host).map_or(0.0, |v| v[1] as f32);
    let input_up = mapping_down(host, "key.forward");
    let input_down = mapping_down(host, "key.back");
    let input_side = mapping_down(host, "key.left") || mapping_down(host, "key.right");

    Some(HandSnapshot {
        slot,
        gun,
        now_s,
        ammo,
        max_ammo: gun.data.ammo_amount,
        bullet_in_barrel,
        fire_mode,
        aim,
        shoot_cooldown,
        reloading,
        manual_bolt: gun.data.bolt == Bolt::ManualAction,
        sprinting,
        on_ground,
        vel_y,
        input_up,
        input_down,
        input_side,
        walk_dist,
        sway_yaw,
        sway_pitch,
        strafe_tilt,
    })
}

fn aim_toward(aim: &mut f64, target: f64, step: f64) {
    if *aim < target {
        *aim = (*aim + step).min(target);
    } else {
        *aim = (*aim - step).max(target);
    }
}

/// The view's field of view while aiming.
pub fn fov(degrees: f32) -> f32 {
    let st = state();
    if st.aim <= 0.0 {
        return degrees;
    }
    let zoom = 1.0 + (st.zoom - 1.0) * smooth(st.aim);
    (degrees as f64 / zoom) as f32
}

/// The mouse turns slower in the sights, as the view is narrower.
pub fn sensitivity(sensitivity: f64) -> f64 {
    let st = state();
    if st.aim <= 0.0 {
        return sensitivity;
    }
    sensitivity / (1.0 + (st.zoom - 1.0) * smooth(st.aim))
}

fn smooth(t: f64) -> f64 {
    t * t * (3.0 - 2.0 * t)
}

pub fn on_hit(head: bool, kill: bool) {
    let mut st = state();
    st.hit_until = now() + if kill { 0.36 } else { 0.22 };
    st.hit_head = head;
    st.hit_kill = kill;
    st.pending_hit_sound = Some((head, kill));
}

fn fill_rect(draw: &mut dyn mod_api::DrawContext, x: f32, y: f32, w: f32, h: f32, color: u32) {
    draw.quad([[x, y], [x + w, y], [x + w, y + h], [x, y + h]], color);
}

/// The HUD: tactical ammo panel, animated reload bar, dynamic hipfire crosshair, centered ADS dot, and hitmarker.
pub fn hud(draw: &mut dyn mod_api::DrawContext) {
    let now = now();
    let st = state();
    let Some(h) = st.held.as_ref() else { return };
    let data = &h.gun.data;
    let [w, hgt] = draw.size();
    let (cx, cy) = (w / 2.0, hgt / 2.0);

    // 1. Tactical bottom-right ammo & fire-mode panel with dark backing pill.
    let rounds = h.predicted.total();
    let reserve = if st.creative { "∞".to_owned() } else { st.ammo_in_inventory.to_string() };
    let big = format!("{rounds}");
    let small = format!(" / {reserve}");
    let mode = match h.predicted.fire_mode {
        FireMode::Semi => "SEMI",
        FireMode::Auto => "AUTO",
        FireMode::Burst => "RAJADA",
    };
    let small_w = draw.text_width(&small);
    let big_w = draw.text_width(&big);
    let mode_w = draw.text_width(mode);
    let panel_w = (big_w + small_w).max(mode_w).max(68.0) + 14.0;
    let panel_h = if h.reload.is_some() { 38.0 } else { 28.0 };
    let px = w - panel_w - 6.0;
    let py = hgt - panel_h - 14.0;

    fill_rect(draw, px, py, panel_w, panel_h, 0x8810141A);
    fill_rect(draw, px, py, 2.0, panel_h, if rounds == 0 { 0xFFFF5555 } else { 0xFF44CCFF });

    let x_right = w - 12.0;
    let y = py + 5.0;
    let color = if rounds == 0 {
        0xFFFF5555
    } else if rounds * 4 <= h.predicted.magazine_size(data) {
        0xFFFFCC55
    } else {
        0xFFFFFFFF
    };
    draw.text(&small, [x_right - small_w, y], 0xFFAAAAAA, true);
    draw.text(&big, [x_right - small_w - big_w, y], color, true);
    draw.text(mode, [x_right - mode_w, y + 11.0], 0xFF99CCFF, true);

    // Animated reload progress bar.
    if let Some((_, start, until)) = h.reload {
        let total = (until - start).max(0.05);
        let prog = ((now - start) / total).clamp(0.0, 1.0) as f32;
        let bar_x = px + 6.0;
        let bar_y = py + panel_h - 7.0;
        let bar_w = panel_w - 12.0;
        fill_rect(draw, bar_x, bar_y, bar_w, 3.0, 0xAA222830);
        fill_rect(draw, bar_x, bar_y, bar_w * prog, 3.0, 0xFF55DDFF);
    }

    // 2. Dynamic hipfire crosshair -> collapses smoothly into subtle centered ADS dot.
    if !render::hide_crosshair() {
        let aim = st.aim as f32;
        if aim > 0.55 {
            // Subtle centered ADS aiming dot.
            fill_rect(draw, cx - 1.5, cy - 1.5, 3.0, 3.0, 0xAA000000);
            fill_rect(draw, cx - 0.8, cy - 0.8, 1.6, 1.6, 0xEEFFFFFF);
        } else {
            // Dynamic 4-bar tactical hipfire crosshair that expands with recoil & movement.
            let fade = ((0.55 - aim) / 0.55).clamp(0.0, 1.0);
            let a = (fade * 225.0) as u32;
            let bg_a = (fade * 140.0) as u32;
            let fg = (a << 24) | 0x00FFFFFF;
            let bg = (bg_a << 24) | 0x00000000;
            let gap = 3.5 + st.crosshair_bloom * (1.0 - aim * 0.6);
            let len = 5.0;
            // Center dot
            fill_rect(draw, cx - 0.7, cy - 0.7, 1.4, 1.4, fg);
            // Left / Right / Top / Bottom bars with thin shadow
            fill_rect(draw, cx - gap - len - 0.6, cy - 1.0, len + 1.2, 2.0, bg);
            fill_rect(draw, cx - gap - len, cy - 0.5, len, 1.0, fg);

            fill_rect(draw, cx + gap - 0.6, cy - 1.0, len + 1.2, 2.0, bg);
            fill_rect(draw, cx + gap, cy - 0.5, len, 1.0, fg);

            fill_rect(draw, cx - 1.0, cy - gap - len - 0.6, 2.0, len + 1.2, bg);
            fill_rect(draw, cx - 0.5, cy - gap - len, 1.0, len, fg);

            fill_rect(draw, cx - 1.0, cy + gap - 0.6, 2.0, len + 1.2, bg);
            fill_rect(draw, cx - 0.5, cy + gap, 1.0, len, fg);
        }
    }

    // 3. Crisp animated hitmarker (white hit, gold headshot, crimson kill).
    if now < st.hit_until {
        let rem = ((st.hit_until - now) / if st.hit_kill { 0.36 } else { 0.22 }).clamp(0.0, 1.0) as f32;
        let alpha = ((rem.sqrt() * 255.0) as u32).clamp(30, 255);
        let rgb = if st.hit_kill {
            0x00FF3333
        } else if st.hit_head {
            0x00FFCC22
        } else {
            0x00FFFFFF
        };
        let c = (alpha << 24) | rgb;
        let kick = (1.0 - rem) * 2.5;
        let (a, b) = (3.5 + kick, if st.hit_head || st.hit_kill { 8.5 + kick } else { 7.5 + kick });
        let t = if st.hit_kill { 0.95 } else { 0.75 };
        for (sx, sy) in [(-1.0f32, -1.0f32), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
            draw.quad(
                [
                    [cx + sx * a - sy * t, cy + sy * a + sx * t],
                    [cx + sx * b - sy * t, cy + sy * b + sx * t],
                    [cx + sx * b + sy * t, cy + sy * b - sx * t],
                    [cx + sx * a + sy * t, cy + sy * a - sx * t],
                ],
                c,
            );
        }
    }
}
