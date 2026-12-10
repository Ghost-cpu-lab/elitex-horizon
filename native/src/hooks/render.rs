//! First-person 3D Bedrock gun renderer, player arms, iron-sight ADS alignment, ADS constraint,
//! camera animation, procedural shoot/jump sway, fullbright `*_illuminated` bones, 2-layer muzzle
//! flash, 3D spinning ejected shell casings, and animation state machine driver.

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, LazyLock, Mutex, OnceLock};
use std::time::{Duration, Instant};

use elitex_engine::anim::{AnimSet, Clip, Controller, Pose};
use elitex_engine::geo::Geo;
use elitex_engine::json::Json;
use elitex_engine::machine::{Context as AnimContext, Input as AnimInput, Machine};
use elitex_engine::mat::{
    lerp_rigid, q_axis_angle, q_axis_degrees, q_euler, q_mul, q_scale_angle, q_to_euler, Dynamics,
    Mat4,
};
use mod_api::{
    BlockEntityDrawContext, ClientHost, CubeDeformation, CubeListBuilder, EquipmentRenderPart,
    EquipmentRenderSlot, Flow, Hand, HumanoidPart, Identifier, LayerDefinition, LivingRef,
    MeshDefinition, ModelPart, ModelPolygon, ModelVertex, PackType, PartPose, RenderHandEvent,
    RenderPlayerPostEvent, RenderWornEquipmentEvent, SoundPlay,
};

use super::catalog::{catalog, sound_event, Gun, ShellConfig};

const FLASH_DURATION_S: f64 = 0.055;
const SHOOT_SWAY_TIME_S: f64 = 0.28;
const MAX_LIVE_SHELLS: usize = 48;

/// Cached parsed Bedrock geometry + pre-baked per-bone polygons + animation clips for one gun.
struct GunAssets {
    geo: Geo,
    bone_polys: Vec<Vec<ModelPolygon>>,
    anims: AnimSet,
    idle_inv: Mat4,
    iron_inv: Mat4,
    thirdperson_inv: Mat4,
    thirdperson_part: Arc<ModelPart>,
    thirdperson_illuminated: Vec<(Mat4, Arc<ModelPart>)>,
    thirdperson_muzzles: Vec<Mat4>,
    root_idx: Option<usize>,
    magazine_idx: Option<usize>,
    left_hand_path: Option<Vec<usize>>,
    right_hand_path: Option<Vec<usize>>,
    muzzle_paths: Vec<Vec<usize>>,
    shell_path: Option<Vec<usize>>,
    constraint_path: Option<Vec<usize>>,
    illuminated_paths: Vec<(usize, Vec<usize>)>,
}

/// One flying 3D ejected shell casing in hand view space (`ShellRender.java`).
#[derive(Clone)]
struct LiveShell {
    spawn_s: f64,
    /// Captured `shell` bone transform matrix (model-space under outer camera frame).
    origin: Mat4,
    rand_vel: [f32; 3],
    cfg: ShellConfig,
}

/// Active animation, spring, and shell state for the currently held gun.
struct ActiveAnim {
    gun_id: &'static str,
    slot: usize,
    assets: Arc<GunAssets>,
    machine: Machine,
    pose: Pose,
    aim_dyn: Dynamics,
    jump_dyn: Dynamics,
    jump_progress: f32,
    last_on_ground: bool,
    last_frame_s: f64,
    last_move: AnimInput,
    last_shot: f64,
    shot_seed: u64,
    shells: VecDeque<LiveShell>,
}

/// Recent held-gun record per entity id, populated by `get_arm_pose` so third-person rendering
/// works for both the local player and remote players in multiplayer.
#[derive(Clone, Copy)]
struct HeldGunRecord {
    gun: &'static Gun,
    main_arm_left: bool,
    seen_at: Instant,
}

const HELD_RECORD_TTL: Duration = Duration::from_millis(350);

struct RenderState {
    cache: HashMap<&'static str, Option<Arc<GunAssets>>>,
    shell_models: HashMap<&'static str, Option<Arc<ModelPart>>>,
    active: Option<ActiveAnim>,
    pending_events: Vec<AnimInput>,
    pending_shot_time: Option<f64>,
    last_local_shot_instant: Option<Instant>,
    local_shot_seed: u64,
    local_entity_id: Option<u32>,
    held_by_entity: HashMap<u32, HeldGunRecord>,
}

static RENDER: LazyLock<Mutex<RenderState>> = LazyLock::new(|| {
    Mutex::new(RenderState {
        cache: HashMap::new(),
        shell_models: HashMap::new(),
        active: None,
        pending_events: Vec::new(),
        pending_shot_time: None,
        last_local_shot_instant: None,
        local_shot_seed: 0,
        local_entity_id: None,
        held_by_entity: HashMap::new(),
    })
});

fn render_state() -> std::sync::MutexGuard<'static, RenderState> {
    RENDER.lock().unwrap_or_else(|e| e.into_inner())
}

/// Clears cached models/animations when client resource packs reload.
pub fn clear_cache() {
    let mut st = render_state();
    st.cache.clear();
    st.shell_models.clear();
    st.active = None;
    st.held_by_entity.clear();
}

/// Queues a gameplay animation trigger (`Shoot`, `Reload`, `Bolt`, `Inspect`, `FireMode`).
pub fn trigger(input: AnimInput, now_s: f64) {
    let mut st = render_state();
    if input == AnimInput::Shoot {
        st.pending_shot_time = Some(now_s);
        st.last_local_shot_instant = Some(Instant::now());
        st.local_shot_seed = st.local_shot_seed.wrapping_add(1);
    }
    st.pending_events.push(input);
}

/// Records the weapon held in a player's main hand during `get_arm_pose` so third-person rendering
/// and worn-equipment hiding know which Elite X gun each player (local or remote) is holding.
pub fn record_arm_pose(entity_id: u32, hand: Hand, gun: Option<&'static Gun>, main_arm_left: bool) {
    if hand != Hand::Main {
        return;
    }
    let mut st = render_state();
    match gun {
        Some(g) => {
            st.held_by_entity.insert(
                entity_id,
                HeldGunRecord {
                    gun: g,
                    main_arm_left,
                    seen_at: Instant::now(),
                },
            );
        }
        None => {
            st.held_by_entity.remove(&entity_id);
        }
    }
}

fn local_mainhand_gun(host: &dyn ClientHost) -> Option<&'static Gun> {
    let player = host.local_player()?;
    let stack = LivingRef::new(player.entity()).hand_item(host, Hand::Main)?;
    catalog().get(&stack.item().id(host))
}

/// Hides the flat vanilla 2D item in a player's main hand whenever they hold an Elite X gun,
/// so `render_player_post` can draw the full 3D Bedrock firearm model cleanly in its place.
pub fn render_worn_equipment(
    host: &dyn ClientHost,
    event: &mut RenderWornEquipmentEvent<'_>,
) {
    if event.entity.kind != "minecraft:player" {
        return;
    }
    let holds_gun = {
        let st = render_state();
        if st.local_entity_id == Some(event.entity.id) {
            local_mainhand_gun(host).is_some()
        } else {
            st.held_by_entity
                .get(&event.entity.id)
                .is_some_and(|r| r.seen_at.elapsed() <= HELD_RECORD_TTL)
        }
    };
    if holds_gun {
        event
            .equipment
            .hide(EquipmentRenderSlot::MainHand, EquipmentRenderPart::Base);
    }
}

/// Renders the full 3D Bedrock firearm model (plus fullbright `*_illuminated` parts and muzzle
/// flash) attached to the player's posed arm in third person (local F5 front/back & multiplayer).
pub fn render_player_post(host: &dyn ClientHost, event: &mut RenderPlayerPostEvent<'_>) {
    if event.player.death_time > 0 {
        return;
    }
    let Some(parts) = event.parts else {
        return;
    };

    let (gun, left_arm, assets, local_shot_dt, local_seed) = {
        let mut st = render_state();
        if event.who.local {
            st.local_entity_id = Some(event.player.id);
        }
        let rec = st
            .held_by_entity
            .get(&event.player.id)
            .copied()
            .filter(|r| r.seen_at.elapsed() <= HELD_RECORD_TTL);
        let gun = if event.who.local {
            local_mainhand_gun(host)
        } else {
            rec.map(|r| r.gun)
        };
        let Some(gun) = gun else {
            return;
        };
        let left_arm = rec.is_some_and(|r| r.main_arm_left);
        let Some(assets) = get_or_load(&mut st.cache, host, gun) else {
            return;
        };
        let local_shot_dt = if event.who.local {
            st.last_local_shot_instant
                .map(|t| t.elapsed().as_secs_f32())
        } else {
            None
        };
        (gun, left_arm, assets, local_shot_dt, st.local_shot_seed)
    };

    let Some(texture_sprite) = gun.texture_sprite.as_deref() else {
        return;
    };

    let arm_part = if left_arm {
        HumanoidPart::LeftArm
    } else {
        HumanoidPart::RightArm
    };
    let Some(arm) = parts.get(arm_part) else {
        return;
    };
    if !arm.visible {
        return;
    }

    let slim = if event.who.local {
        host.local_player_arm_skin().is_some_and(|(_, s)| s)
    } else {
        false
    };

    let draw: &mut dyn BlockEntityDrawContext = &mut *event.draw;
    let base_light = draw.light();
    draw.push();

    // 1. Convert from `mob_pose` (`T(feet - cam) * Ry(-body_yaw)`) to exact `PlayerModel` space:
    //    `Ry(180) * S(-1, -1, 1) == Rx(180)` (proper rotation, preserves triangle winding),
    //    followed by `AvatarRenderer.scale(0.9375)` and `T(0, -1.501, 0)`.
    draw.rotate_about([1.0, 0.0, 0.0], 180.0, [0.0; 3]);
    draw.scale([0.9375, 0.9375, 0.9375]);
    draw.translate([0.0, -1.501, 0.0]);

    // 2. Walk down the posed arm bone (`ModelPart.translateAndRotate` + slim hand offset).
    let slim_off = if slim {
        if left_arm { -0.5 } else { 0.5 }
    } else {
        0.0
    };
    let ap = arm.pose;
    draw.translate([(ap.x + slim_off) / 16.0, ap.y / 16.0, ap.z / 16.0]);
    if ap.z_rot.abs() > 1e-5 {
        draw.rotate_about([0.0, 0.0, 1.0], ap.z_rot.to_degrees(), [0.0; 3]);
    }
    if ap.y_rot.abs() > 1e-5 {
        draw.rotate_about([0.0, 1.0, 0.0], ap.y_rot.to_degrees(), [0.0; 3]);
    }
    if ap.x_rot.abs() > 1e-5 {
        draw.rotate_about([1.0, 0.0, 0.0], ap.x_rot.to_degrees(), [0.0; 3]);
    }
    if (ap.x_scale - 1.0).abs() > 1e-4
        || (ap.y_scale - 1.0).abs() > 1e-4
        || (ap.z_scale - 1.0).abs() > 1e-4
    {
        draw.scale([ap.x_scale, ap.y_scale, ap.z_scale]);
    }

    // 3. Exact `ItemInHandLayer.submitArmWithItem` (`hand_base`) transform into item space:
    //    (0,0,0) sits in the player's fist, +X is right, +Y is up, -Z is barrel forward.
    draw.rotate_about([1.0, 0.0, 0.0], -90.0, [0.0; 3]);
    draw.rotate_about([0.0, 1.0, 0.0], 180.0, [0.0; 3]);
    draw.translate([
        if left_arm { -1.0 } else { 1.0 } / 16.0,
        2.0 / 16.0,
        -10.0 / 16.0,
    ]);

    // 4. Subtle third-person firing kickback for the local player.
    if let Some(dt) = local_shot_dt {
        if dt >= 0.0 && dt < 0.14 {
            let k = 1.0 - (dt / 0.14);
            let k = k * k;
            draw.translate([0.0, 0.008 * k, 0.045 * k]);
            draw.rotate_about([1.0, 0.0, 0.0], 5.5 * k, [0.0; 3]);
        }
    }

    // 5. TACZ third-person scale + `thirdperson_hand` positioning node inverse.
    draw.scale(gun.thirdperson_scale);
    draw.translate([0.0, 1.5, 0.0]);
    draw.rotate_about([0.0, 0.0, 1.0], 180.0, [0.0; 3]);
    draw.translate([0.0, 1.5, 0.0]);
    apply_rigid(draw, &assets.thirdperson_inv);
    draw.translate([0.0, -1.5, 0.0]);

    // 6. Main 3D Bedrock gun geometry.
    draw.model_part(&assets.thirdperson_part, texture_sprite, 0xFFFFFF);

    // 7. Fullbright `*_illuminated` parts (glowing sights, Ray Gun coils, Wunderwaffe bulbs, staffs).
    if !assets.thirdperson_illuminated.is_empty() {
        draw.set_light(0x00F0_00F0);
        for (mat, part) in &assets.thirdperson_illuminated {
            draw.push();
            apply_rigid(draw, mat);
            draw.model_part(part, texture_sprite, 0xFFFFFF);
            draw.pop();
        }
        draw.set_light(base_light);
    }

    // 8. Third-person muzzle flash when the local player fires.
    if let (Some(dt), Some(flash_sprite)) = (local_shot_dt, gun.flash_sprite.as_deref()) {
        if dt >= 0.0 && dt < FLASH_DURATION_S as f32 && !assets.thirdperson_muzzles.is_empty() {
            let mat = &assets.thirdperson_muzzles[(local_seed as usize) % assets.thirdperson_muzzles.len()];
            let half = (FLASH_DURATION_S * 0.5) as f32;
            let ramp = if dt < half {
                (dt / half).clamp(0.35, 1.0)
            } else {
                (1.0 - (dt - half) / half).clamp(0.25, 1.0)
            };
            let base_s = 0.28 * gun.flash_scale.clamp(0.5, 2.8) * ramp;
            let roll = hash_f32(local_seed.wrapping_mul(0x517C_C1B7)) * 360.0;

            draw.push();
            draw.set_light(0x00F0_00F0);
            apply_rigid(draw, mat);
            draw.rotate_about([0.0, 0.0, 1.0], roll, [0.0; 3]);
            draw_double_sided_quad(draw, flash_sprite, base_s, 0.0, 0xFFFFFF);
            draw.push();
            draw.rotate_about([0.0, 0.0, 1.0], 45.0, [0.0; 3]);
            draw_double_sided_quad(draw, flash_sprite, base_s * 0.58, -0.04, 0xFFF2CC);
            draw.pop();
            draw.set_light(base_light);
            draw.pop();
        }
    }

    draw.pop();
}

/// Returns true while the gun's inspect animation wants the crosshair hidden.
pub fn hide_crosshair() -> bool {
    render_state()
        .active
        .as_ref()
        .is_some_and(|a| a.machine.hide_crosshair)
}

/// Snapshot passed from `client.rs` into `render_hand` so the renderer stays synchronized with
/// predicted ammo, ADS progress, fire mode, reload state, and player movement.
pub struct HandSnapshot {
    pub slot: usize,
    pub gun: &'static Gun,
    pub now_s: f64,
    pub ammo: u32,
    pub max_ammo: u32,
    pub bullet_in_barrel: bool,
    pub fire_mode: u8,
    pub aim: f32,
    pub shoot_cooldown: bool,
    pub reloading: bool,
    pub manual_bolt: bool,
    pub sprinting: bool,
    pub on_ground: bool,
    pub vel_y: f32,
    pub input_up: bool,
    pub input_down: bool,
    pub input_side: bool,
    pub walk_dist: f32,
    pub sway_yaw: f32,
    pub sway_pitch: f32,
    pub strafe_tilt: f32,
}

/// Renders the held Elite X 3D gun + player arms + muzzle flash + 3D ejected shells in first person.
pub fn render_hand(
    host: &dyn ClientHost,
    event: &mut RenderHandEvent<'_, '_>,
    snap: Option<HandSnapshot>,
) -> Flow {
    let Some(snap) = snap else {
        return Flow::Continue;
    };

    // Hide offhand while holding any Elite X gun (same as TACZ FirstPersonRenderEvent).
    if event.render.hand == Hand::Off {
        event.cancelled = true;
        return Flow::Cancel;
    }

    let Some(texture_sprite) = snap.gun.texture_sprite.as_deref() else {
        return Flow::Continue;
    };

    let now_ns = (snap.now_s * 1e9) as i64;
    let cx = AnimContext {
        now_ns,
        ammo: snap.ammo,
        max_ammo: snap.max_ammo,
        bullet_in_barrel: snap.bullet_in_barrel,
        fire_mode: snap.fire_mode,
        aim: snap.aim,
        on_ground: snap.on_ground,
        input_up: snap.input_up,
        input_down: snap.input_down,
        input_side: snap.input_side,
        walk_dist: snap.walk_dist,
        shoot_cooldown: snap.shoot_cooldown,
        reloading: snap.reloading,
        manual_bolt: snap.manual_bolt,
    };

    // 1. Load or fetch cached gun model + animations, advance state machine, springs & shells.
    let (
        assets,
        mut pose,
        aim_smooth,
        flash_dt,
        flash_seed,
        sounds_to_play,
        live_shells,
        shell_model,
    ) = {
        let mut st = render_state();
        let assets = get_or_load(&mut st.cache, host, snap.gun);
        let Some(assets) = assets else {
            return Flow::Continue;
        };

        let shell_model = snap
            .gun
            .shell
            .and_then(|sc| get_or_load_shell(&mut st.shell_models, host, sc.geo_resource));

        // Re-initialize state machine when switching gun or hotbar slot.
        let need_new = st
            .active
            .as_ref()
            .is_none_or(|a| a.gun_id != snap.gun.id || a.slot != snap.slot);
        if need_new {
            let mut machine = Machine::new(Controller::new(assets.anims.clone()), &cx);
            machine.trigger(AnimInput::Draw, &cx);
            let pose = Pose::new(assets.geo.bones.len());
            st.pending_events.clear();
            st.pending_shot_time = None;
            st.active = Some(ActiveAnim {
                gun_id: snap.gun.id,
                slot: snap.slot,
                assets: Arc::clone(&assets),
                machine,
                pose,
                aim_dyn: Dynamics::new(1.8, 1.05, 0.4, snap.aim),
                jump_dyn: Dynamics::new(0.28, 1.0, 0.65, 0.0),
                jump_progress: 0.0,
                last_on_ground: snap.on_ground,
                last_frame_s: snap.now_s,
                last_move: AnimInput::Idle,
                last_shot: f64::NEG_INFINITY,
                shot_seed: 0,
                shells: VecDeque::new(),
            });
        }

        let events: Vec<AnimInput> = st.pending_events.drain(..).collect();
        let shot_time = st.pending_shot_time.take();
        let active = st.active.as_mut().expect("active initialized");

        let dt = (snap.now_s - active.last_frame_s).clamp(0.0, 0.1) as f32;
        active.last_frame_s = snap.now_s;

        if let Some(t) = shot_time {
            active.last_shot = t;
            active.shot_seed = active.shot_seed.wrapping_add(1);
        }

        for ev in events {
            active.machine.trigger(ev, &cx);
        }

        // Drive movement state transitions (`Run` / `Walk` / `Idle`) from player input.
        let moving = snap.input_up || snap.input_down || snap.input_side;
        let desired_move = if snap.sprinting && moving {
            AnimInput::Run
        } else if moving {
            AnimInput::Walk
        } else {
            AnimInput::Idle
        };
        if desired_move != active.last_move {
            active.last_move = desired_move;
            active.machine.trigger(desired_move, &cx);
        }

        active.machine.update(&cx);
        active.pose.reset();
        let sounds = active.machine.ctl.update(now_ns, &mut active.pose);
        let aim_smooth = active.aim_dyn.update(snap.aim, snap.now_s).clamp(0.0, 1.0);

        // Jumping / landing spring sway (`FirstPersonRenderGunEvent.applyJumpingSway`).
        if snap.on_ground {
            if !active.last_on_ground {
                active.jump_progress = (snap.vel_y / -0.15).clamp(0.0, 1.0);
                active.last_on_ground = true;
            } else {
                active.jump_progress = (active.jump_progress - dt / 0.15).max(0.0);
            }
        } else if active.last_on_ground {
            active.jump_progress = (snap.vel_y / 0.42).clamp(0.0, 1.0);
            active.last_on_ground = false;
        } else {
            active.jump_progress = (active.jump_progress - dt / 0.30).max(0.0);
        }
        let jump_y_sway = active.jump_dyn.update(-2.0 * active.jump_progress, snap.now_s);

        // Apply procedural shoot & jump sway to `root` before capturing shell pose / drawing.
        let mut frame_pose = active.pose.clone();
        if let Some(root_idx) = active.assets.root_idx {
            // Jump sway (Bedrock Y is down -> negate)
            frame_pose.offset[root_idx][1] += -jump_y_sway / 16.0 * (1.0 - aim_smooth * 0.7);
            // Shoot sway (`applyShootSwayAndRotation`)
            let dt_shot = snap.now_s - active.last_shot;
            if dt_shot >= 0.0 && dt_shot < SHOOT_SWAY_TIME_S {
                let raw = (1.0 - (dt_shot / SHOOT_SWAY_TIME_S)) as f32;
                let p = 1.0 - (1.0 - raw).powi(3);
                let h = hash_f32(active.shot_seed);
                let h2 = hash_f32(active.shot_seed.wrapping_mul(0x9E37_79B9) ^ 0x55AA);
                let hip = 1.0 - aim_smooth;
                frame_pose.offset[root_idx][0] += ((h - 0.5) * 0.32 / 16.0) * p * hip;
                frame_pose.offset[root_idx][1] += (0.10 / 16.0) * p * hip;
                let yaw_kick = q_axis_angle([0.0, 1.0, 0.0], (h2 - 0.5) * 0.025 * p);
                frame_pose.rot[root_idx] = q_mul(frame_pose.rot[root_idx], yaw_kick);
            }
        }

        // Eject 3D shell casings triggered by the state machine (`popShellFrom`).
        let shells_to_pop = active.machine.take_shells();
        if shells_to_pop > 0 {
            if let (Some(cfg), Some(shell_path)) = (snap.gun.shell, &active.assets.shell_path) {
                let shell_mat = bone_world_matrix(&active.assets.geo, &frame_pose, shell_path);
                for k in 0..shells_to_pop {
                    if active.shells.len() >= MAX_LIVE_SHELLS {
                        active.shells.pop_front();
                    }
                    let seed = active
                        .shot_seed
                        .wrapping_mul(31)
                        .wrapping_add(k as u64)
                        .wrapping_add((snap.now_s * 1000.0) as u64);
                    let rv = [
                        hash_f32(seed) * cfg.random_velocity[0],
                        hash_f32(seed ^ 0xA5A5_1234) * cfg.random_velocity[1],
                        hash_f32(seed ^ 0x5A5A_4321) * cfg.random_velocity[2],
                    ];
                    active.shells.push_back(LiveShell {
                        spawn_s: snap.now_s,
                        origin: shell_mat,
                        rand_vel: rv,
                        cfg,
                    });
                }
            }
        }
        // Expire old shell casings.
        while active
            .shells
            .front()
            .is_some_and(|s| (snap.now_s - s.spawn_s) as f32 > s.cfg.living_time)
        {
            active.shells.pop_front();
        }

        let dt_shot = snap.now_s - active.last_shot;
        let flash_dt = if dt_shot >= 0.0 && dt_shot < FLASH_DURATION_S {
            Some(dt_shot as f32)
        } else {
            None
        };

        (
            Arc::clone(&active.assets),
            frame_pose,
            aim_smooth,
            flash_dt,
            active.shot_seed,
            sounds,
            active.shells.iter().cloned().collect::<Vec<_>>(),
            shell_model,
        )
    };

    // 2. Play any Bedrock animation keyframe sound_effects locally.
    for raw_snd in &sounds_to_play {
        if let Some(ev) = sound_event(raw_snd) {
            host.play_local_sound(&SoundPlay::ui(&ev), 0);
        }
    }

    // 3. Compute TACZ first-person camera positioning matrix (`idle_view` -> `iron_view`).
    let mut view_mat = assets.idle_inv;
    if aim_smooth > 1e-4 {
        lerp_rigid(&mut view_mat, &assets.idle_inv, &assets.iron_inv, aim_smooth);
    }

    // 4. Build posed `ModelPart` tree (non-illuminated pass).
    let gun_part = build_posed_root(&assets, &pose, snap.ammo, snap.bullet_in_barrel);
    let draw: &mut dyn BlockEntityDrawContext = &mut *event.draw;
    let base_light = draw.light();

    draw.push();

    // 4a. Apply Bedrock `camera` bone animation rotation (`GunItemRendererWrapper.applyItemInHandCameraAnimation`).
    let cam_mult = 1.0 - aim_smooth + aim_smooth / (snap.gun.iron_zoom as f32).sqrt().max(1.0);
    let cam_q = q_scale_angle(pose.camera, cam_mult);
    if let Some((axis, deg)) = q_axis_degrees(cam_q) {
        if deg.abs() > 1e-3 {
            draw.rotate_about(axis, deg, [0.0; 3]);
        }
    }

    // 4a2. Subtle mouse-turn weapon inertia sway, strafe roll tilt, and idle breathing (damped in ADS).
    let hip_factor = 1.0 - aim_smooth;
    let sway_scale = 0.12 + 0.88 * hip_factor;
    let sway_x = (-snap.sway_yaw * 0.0045 * sway_scale).clamp(-0.035, 0.035);
    let sway_y = (snap.sway_pitch * 0.0040 * sway_scale).clamp(-0.030, 0.030);
    let breath_y = if hip_factor > 0.05 {
        ((snap.now_s * 1.8).sin() as f32) * 0.0035 * hip_factor
    } else {
        0.0
    };
    if sway_x.abs() > 1e-5 || (sway_y + breath_y).abs() > 1e-5 {
        draw.translate([sway_x, sway_y + breath_y, 0.0]);
    }
    let roll_deg = (snap.strafe_tilt * 2.2 - snap.sway_yaw * 0.45) * hip_factor;
    if roll_deg.abs() > 1e-3 {
        draw.rotate_about([0.0, 0.0, 1.0], roll_deg, [0.0; 3]);
    }

    // 4b. Exact TACZ `GunItemRendererWrapper.renderFirstPerson` + `applyFirstPersonPositioningTransform`:
    draw.translate([0.0, 1.5, 0.0]);
    draw.rotate_about([0.0, 0.0, 1.0], 180.0, [0.0; 3]);
    draw.translate([0.0, 1.5, 0.0]);
    apply_rigid(draw, &view_mat);
    draw.translate([0.0, -1.5, 0.0]);

    // 4c. Apply TACZ ADS animation constraint (`FirstPersonRenderGunEvent.applyAnimationConstraintTransform`)
    // so iron sights stay rock-steady while aiming and firing/walking!
    if aim_smooth > 1e-3 {
        if let Some(c_path) = &assets.constraint_path {
            apply_animation_constraint(draw, &assets.geo, &pose, c_path, aim_smooth);
        }
    }

    // 4d. Draw main gun geometry.
    let drew_gun = draw.model_part(&gun_part, texture_sprite, 0xFFFFFF);
    if !drew_gun {
        crate::elog!("missing sprite on atlas: {texture_sprite}");
    }

    // 4e. Draw fullbright `*_illuminated` bones (tritium sights, Ray Gun cylinder, Wunderwaffe bulbs).
    if !assets.illuminated_paths.is_empty() {
        draw.set_light(0x00F0_00F0);
        for &(bone_idx, ref path) in &assets.illuminated_paths {
            let polys = &assets.bone_polys[bone_idx];
            if polys.is_empty() {
                continue;
            }
            if !is_bone_visible(&assets.geo, &pose, bone_idx, snap.ammo, snap.bullet_in_barrel) {
                continue;
            }
            draw.push();
            if apply_bone_path(draw, &assets.geo, &pose, path) {
                let leaf = ModelPart::new(polys.clone(), Vec::new(), PartPose::ZERO);
                draw.model_part(&leaf, texture_sprite, 0xFFFFFF);
            }
            draw.pop();
        }
        draw.set_light(base_light);
    }

    // 5. Render player's first-person arms attached to `lefthand_pos` and `righthand_pos`
    //    using the FULL bone path (translation + rotation + scale!).
    if let Some((skin_sprite, slim)) = host.local_player_arm_skin() {
        let arms = player_arms(slim);
        if let Some(path) = &assets.left_hand_path {
            draw.push();
            if apply_bone_path(draw, &assets.geo, &pose, path) {
                draw.rotate_about([0.0, 0.0, 1.0], 180.0, [0.0; 3]);
                draw.model_part(&arms.left, skin_sprite, 0xFFFFFF);
            }
            draw.pop();
        }
        if let Some(path) = &assets.right_hand_path {
            draw.push();
            if apply_bone_path(draw, &assets.geo, &pose, path) {
                draw.rotate_about([0.0, 0.0, 1.0], 180.0, [0.0; 3]);
                draw.model_part(&arms.right, skin_sprite, 0xFFFFFF);
            }
            draw.pop();
        }
    }

    // 6. Render 3D spinning ejected shell casings (`ShellRender.java` exact kinematics).
    if let Some(shell_part) = &shell_model {
        for sh in &live_shells {
            let t = (snap.now_s - sh.spawn_s) as f32;
            if t < 0.0 || t > sh.cfg.living_time {
                continue;
            }
            let x = (sh.cfg.initial_velocity[0] + sh.rand_vel[0]) * t
                + 0.5 * sh.cfg.acceleration[0] * t * t;
            let y = (sh.cfg.initial_velocity[1] + sh.rand_vel[1]) * t
                + 0.5 * sh.cfg.acceleration[1] * t * t;
            let z = (sh.cfg.initial_velocity[2] + sh.rand_vel[2]) * t
                + 0.5 * sh.cfg.acceleration[2] * t * t;
            draw.push();
            apply_rigid(draw, &sh.origin);
            draw.translate([-x, -y, z]);
            draw.rotate_about([1.0, 0.0, 0.0], -t * sh.cfg.angular_velocity[0], [0.0; 3]);
            draw.rotate_about([0.0, 1.0, 0.0], -t * sh.cfg.angular_velocity[1], [0.0; 3]);
            draw.rotate_about([0.0, 0.0, 1.0], t * sh.cfg.angular_velocity[2], [0.0; 3]);
            draw.translate([0.0, -1.5, 0.0]);
            draw.model_part(shell_part, sh.cfg.texture_sprite, sh.cfg.tint);
            draw.pop();
        }
    }

    // 7. Render 2-layer fullbright double-sided muzzle flash at `muzzle_flash` / `flash_right` / `flash_left` bone.
    if let Some(dt_s) = flash_dt {
        let muzzle_path = if assets.muzzle_paths.is_empty() {
            None
        } else {
            Some(&assets.muzzle_paths[(flash_seed as usize) % assets.muzzle_paths.len()])
        };
        if let (Some(flash_sprite), Some(path)) =
            (snap.gun.flash_sprite.as_deref(), muzzle_path)
        {
            let half = (FLASH_DURATION_S * 0.5) as f32;
            let ramp = if dt_s < half {
                (dt_s / half).clamp(0.35, 1.0)
            } else {
                (1.0 - (dt_s - half) / half).clamp(0.25, 1.0)
            };
            let base_s = 0.28 * snap.gun.flash_scale.clamp(0.5, 2.8) * ramp;
            let roll = hash_f32(flash_seed.wrapping_mul(0x517C_C1B7)) * 360.0;

            draw.push();
            draw.set_light(0x00F0_00F0);
            if apply_bone_path(draw, &assets.geo, &pose, path) {
                draw.rotate_about([0.0, 0.0, 1.0], roll, [0.0; 3]);
                // Outer muzzle flash quad (double-sided so never back-face culled).
                draw_double_sided_quad(draw, flash_sprite, base_s, 0.0, 0xFFFFFF);
                // Brighter inner core slightly forward along barrel (-Z) rotated 45 deg.
                draw.push();
                draw.rotate_about([0.0, 0.0, 1.0], 45.0, [0.0; 3]);
                draw_double_sided_quad(draw, flash_sprite, base_s * 0.58, -0.04, 0xFFF2CC);
                draw.pop();
            }
            draw.set_light(base_light);
            draw.pop();
        }
    }

    // Silence unused-mut warning on pose if unchanged.
    let _ = &mut pose;

    draw.pop();
    event.cancelled = true;
    Flow::Cancel
}

fn draw_double_sided_quad(
    draw: &mut dyn BlockEntityDrawContext,
    sprite: &str,
    s: f32,
    z: f32,
    tint: u32,
) {
    let front = [[-s, s, z], [-s, -s, z], [s, -s, z], [s, s, z]];
    let back = [[s, s, z], [s, -s, z], [-s, -s, z], [-s, s, z]];
    draw.quad(sprite, front, [0.0, 0.0, 16.0, 16.0], tint);
    draw.quad(sprite, back, [0.0, 0.0, 16.0, 16.0], tint);
}

fn hash_f32(mut x: u64) -> f32 {
    x ^= x >> 33;
    x = x.wrapping_mul(0xFF51_AFD7_ED55_8CCD);
    x ^= x >> 33;
    x = x.wrapping_mul(0xC4CE_B9FE_1A85_EC53);
    x ^= x >> 33;
    ((x >> 40) as f32) / ((1u32 << 24) as f32)
}

fn get_or_load(
    cache: &mut HashMap<&'static str, Option<Arc<GunAssets>>>,
    host: &dyn ClientHost,
    gun: &'static Gun,
) -> Option<Arc<GunAssets>> {
    if let Some(entry) = cache.get(gun.id) {
        return entry.clone();
    }
    let loaded = load_gun_assets(host, gun).map(Arc::new);
    cache.insert(gun.id, loaded.clone());
    loaded
}

fn get_or_load_shell(
    cache: &mut HashMap<&'static str, Option<Arc<ModelPart>>>,
    host: &dyn ClientHost,
    geo_path: &'static str,
) -> Option<Arc<ModelPart>> {
    if let Some(entry) = cache.get(geo_path) {
        return entry.clone();
    }
    let loaded = read_client_json(host, geo_path)
        .and_then(|j| Geo::parse(&j).ok())
        .map(|geo| Arc::new(build_static_geo(&geo)));
    cache.insert(geo_path, loaded.clone());
    loaded
}

fn build_static_geo(geo: &Geo) -> ModelPart {
    fn build_bone(geo: &Geo, idx: usize) -> ModelPart {
        let b = &geo.bones[idx];
        let polys: Vec<ModelPolygon> = b
            .faces
            .iter()
            .map(|f| {
                let verts = f.v.map(|v| ModelVertex::new(v.pos, v.uv[0], v.uv[1]));
                ModelPolygon::new(verts, f.normal)
            })
            .collect();
        let children: Vec<(String, ModelPart)> = b
            .children
            .iter()
            .map(|&c| (geo.bones[c].name.clone(), build_bone(geo, c)))
            .collect();
        ModelPart::new(
            polys,
            children,
            PartPose::offset_and_rotation(b.pos[0], b.pos[1], b.pos[2], b.rot[0], b.rot[1], b.rot[2]),
        )
    }
    let children = geo
        .roots
        .iter()
        .map(|&r| (geo.bones[r].name.clone(), build_bone(geo, r)))
        .collect();
    ModelPart::new(Vec::new(), children, PartPose::ZERO)
}

fn read_client_json(host: &dyn ClientHost, path: &str) -> Option<Json> {
    let id = Identifier::parse(&format!("elitex:{path}")).ok()?;
    let bytes = host.resource(PackType::ClientResources, &id)?;
    let text = std::str::from_utf8(&bytes).ok()?;
    Json::parse(text).ok()
}

fn load_gun_assets(host: &dyn ClientHost, gun: &Gun) -> Option<GunAssets> {
    let geo_path = gun.geo_resource.as_deref()?;
    let geo_json = read_client_json(host, geo_path)?;
    let geo = match Geo::parse(&geo_json) {
        Ok(g) => g,
        Err(e) => {
            crate::elog!("failed to parse geo {geo_path}: {e}");
            return None;
        }
    };

    let clips = gun
        .anim_resource
        .as_deref()
        .and_then(|p| read_client_json(host, p))
        .map(|j| Clip::parse_file(&j))
        .unwrap_or_default();

    let default_clips = gun
        .default_anim_resource
        .as_deref()
        .and_then(|p| read_client_json(host, p))
        .map(|j| Clip::parse_file(&j))
        .unwrap_or_default();

    let anims = AnimSet::new(clips, default_clips, &geo);

    let bone_polys: Vec<Vec<ModelPolygon>> = geo
        .bones
        .iter()
        .map(|b| {
            b.faces
                .iter()
                .map(|f| {
                    let verts = f.v.map(|v| ModelVertex::new(v.pos, v.uv[0], v.uv[1]));
                    ModelPolygon::new(verts, f.normal)
                })
                .collect()
        })
        .collect();

    let idle_inv = geo
        .path("idle_view")
        .map(|p| positioning_node_inverse(&geo, &p))
        .unwrap_or(Mat4::IDENTITY);
    let iron_inv = geo
        .path("iron_view")
        .map(|p| positioning_node_inverse(&geo, &p))
        .unwrap_or(idle_inv);
    let thirdperson_inv = geo
        .path("thirdperson_hand")
        .or_else(|| geo.path("root"))
        .map(|p| positioning_node_inverse(&geo, &p))
        .unwrap_or(Mat4::IDENTITY);

    let root_idx = geo.find("root");
    let magazine_idx = geo.find("magazine");
    let left_hand_path = geo.path("lefthand_pos");
    let right_hand_path = geo.path("righthand_pos");
    let mut muzzle_paths = Vec::new();
    if let Some(p) = geo.path("muzzle_flash").or_else(|| geo.path("muzzle")) {
        muzzle_paths.push(p);
    } else {
        if let Some(p) = geo.path("flash_right") {
            muzzle_paths.push(p);
        }
        if let Some(p) = geo.path("flash_left") {
            muzzle_paths.push(p);
        }
    }
    let shell_path = geo.path("shell");
    let constraint_path = geo.path("constraint");
    let illuminated_paths: Vec<(usize, Vec<usize>)> = geo
        .bones
        .iter()
        .enumerate()
        .filter(|(_, b)| b.name.ends_with("_illuminated") && !b.faces.is_empty())
        .filter_map(|(i, b)| geo.path(&b.name).map(|p| (i, p)))
        .collect();

    // Pre-bake rest-pose third-person geometry so rendering any number of players in third person
    // does zero per-frame mesh building.
    let rest_pose = Pose::new(geo.bones.len());
    let thirdperson_part = Arc::new(build_posed_root_parts(
        &geo,
        &bone_polys,
        magazine_idx,
        &rest_pose,
        1,
        true,
    ));
    let thirdperson_illuminated: Vec<(Mat4, Arc<ModelPart>)> = illuminated_paths
        .iter()
        .filter(|&&(bone_idx, _)| is_bone_visible(&geo, &rest_pose, bone_idx, 1, true))
        .map(|&(bone_idx, ref path)| {
            let mat = bone_world_matrix(&geo, &rest_pose, path);
            let leaf = Arc::new(ModelPart::new(
                bone_polys[bone_idx].clone(),
                Vec::new(),
                PartPose::ZERO,
            ));
            (mat, leaf)
        })
        .collect();
    let thirdperson_muzzles: Vec<Mat4> = muzzle_paths
        .iter()
        .map(|path| bone_world_matrix(&geo, &rest_pose, path))
        .collect();

    crate::elog!(
        "loaded 3D model {} ({} bones, {} faces, {} illuminated)",
        gun.id,
        geo.bones.len(),
        geo.face_count(),
        illuminated_paths.len(),
    );

    Some(GunAssets {
        geo,
        bone_polys,
        anims,
        idle_inv,
        iron_inv,
        thirdperson_inv,
        thirdperson_part,
        thirdperson_illuminated,
        thirdperson_muzzles,
        root_idx,
        magazine_idx,
        left_hand_path,
        right_hand_path,
        muzzle_paths,
        shell_path,
        constraint_path,
        illuminated_paths,
    })
}

/// Exact port of TACZ's `FirstPersonRenderGunEvent.getPositioningNodeInverse`.
fn positioning_node_inverse(geo: &Geo, path: &[usize]) -> Mat4 {
    let mut m = Mat4::IDENTITY;
    for &idx in path.iter().rev() {
        let b = &geo.bones[idx];
        if b.rot[0] != 0.0 {
            m.rotate(q_axis_angle([1.0, 0.0, 0.0], -b.rot[0]));
        }
        if b.rot[1] != 0.0 {
            m.rotate(q_axis_angle([0.0, 1.0, 0.0], -b.rot[1]));
        }
        if b.rot[2] != 0.0 {
            m.rotate(q_axis_angle([0.0, 0.0, 1.0], -b.rot[2]));
        }
        if b.parent.is_some() {
            m.translate([-b.pos[0] / 16.0, -b.pos[1] / 16.0, -b.pos[2] / 16.0]);
        } else {
            m.translate([-b.pos[0] / 16.0, 1.5 - b.pos[1] / 16.0, -b.pos[2] / 16.0]);
        }
    }
    m
}

/// Applies the EXACT `BedrockPart.translateAndRotateAndScale` chain along `path` (root -> leaf),
/// including `pose.scale` (essential for `lefthand`/`righthand` scales like `[1, 1.4, 1]` and `[2, 2.6, 2]`).
/// Returns `false` if any bone along the path is scaled to ~0 (hidden).
fn apply_bone_path(
    draw: &mut dyn BlockEntityDrawContext,
    geo: &Geo,
    pose: &Pose,
    path: &[usize],
) -> bool {
    for &idx in path {
        let b = &geo.bones[idx];
        let off = pose.offset.get(idx).copied().unwrap_or([0.0; 3]);
        let tx = b.pos[0] / 16.0 + off[0];
        let ty = b.pos[1] / 16.0 + off[1];
        let tz = b.pos[2] / 16.0 + off[2];
        if tx.abs() > 1e-6 || ty.abs() > 1e-6 || tz.abs() > 1e-6 {
            draw.translate([tx, ty, tz]);
        }
        let base_q = q_euler(b.rot[0], b.rot[1], b.rot[2]);
        let anim_q = pose.rot.get(idx).copied().unwrap_or([0.0, 0.0, 0.0, 1.0]);
        let combined = q_mul(base_q, anim_q);
        if let Some((axis, deg)) = q_axis_degrees(combined) {
            if deg.abs() > 1e-4 {
                draw.rotate_about(axis, deg, [0.0; 3]);
            }
        }
        let sc = pose.scale.get(idx).copied().unwrap_or([1.0; 3]);
        if sc[0].abs() < 1e-4 || sc[1].abs() < 1e-4 || sc[2].abs() < 1e-4 {
            return false;
        }
        if (sc[0] - 1.0).abs() > 1e-4 || (sc[1] - 1.0).abs() > 1e-4 || (sc[2] - 1.0).abs() > 1e-4 {
            draw.scale(sc);
        }
    }
    true
}

/// Computes the animated model-space rigid transform of a bone along `path` (root -> leaf).
fn bone_world_matrix(geo: &Geo, pose: &Pose, path: &[usize]) -> Mat4 {
    let mut m = Mat4::IDENTITY;
    for &idx in path {
        let b = &geo.bones[idx];
        let off = pose.offset.get(idx).copied().unwrap_or([0.0; 3]);
        m.translate([
            b.pos[0] / 16.0 + off[0],
            b.pos[1] / 16.0 + off[1],
            b.pos[2] / 16.0 + off[2],
        ]);
        let base_q = q_euler(b.rot[0], b.rot[1], b.rot[2]);
        let anim_q = pose.rot.get(idx).copied().unwrap_or([0.0, 0.0, 0.0, 1.0]);
        m.rotate(q_mul(base_q, anim_q));
    }
    m
}

/// Exact port of TACZ's `FirstPersonRenderGunEvent.applyAnimationConstraintTransform`:
/// dampens gun translation/rotation around the `constraint` bone while aiming (ADS).
fn apply_animation_constraint(
    draw: &mut dyn BlockEntityDrawContext,
    geo: &Geo,
    pose: &Pose,
    path: &[usize],
    weight: f32,
) {
    let Some(&last_idx) = path.last() else {
        return;
    };
    let mut anime = Mat4::IDENTITY;
    let mut origin = Mat4::IDENTITY;
    for &idx in path {
        let b = &geo.bones[idx];
        let is_leaf = idx == last_idx;
        if !is_leaf {
            let off = pose.offset.get(idx).copied().unwrap_or([0.0; 3]);
            anime.translate(off);
        }
        let dy = if b.parent.is_some() {
            b.pos[1] / 16.0
        } else {
            b.pos[1] / 16.0 - 1.5
        };
        anime.translate([b.pos[0] / 16.0, dy, b.pos[2] / 16.0]);
        origin.translate([b.pos[0] / 16.0, dy, b.pos[2] / 16.0]);

        let base_q = q_euler(b.rot[0], b.rot[1], b.rot[2]);
        if !is_leaf {
            let anim_q = pose.rot.get(idx).copied().unwrap_or([0.0, 0.0, 0.0, 1.0]);
            anime.rotate(anim_q);
        }
        anime.rotate(base_q);
        origin.rotate(base_q);
    }

    let anim_t = anime.translation();
    let orig_t = origin.translation();
    let anim_r = q_to_euler(anime.rotation());
    let orig_r = q_to_euler(origin.rotation());

    // Constraint ICA factors (TACZ stores texels/16 and degrees/180 or direct 0..1 factors in the keyframe).
    // In Bedrock animations, `constraint` keys small 0..1 values directly (e.g. [0.1, 0.1, 0.2]).
    let t_ica = [
        (pose.constraint_t[0] / 16.0).clamp(0.0, 1.0),
        (pose.constraint_t[1] / 16.0).clamp(0.0, 1.0),
        (pose.constraint_t[2] / 16.0).clamp(0.0, 1.0),
    ];
    let r_ica = [
        (pose.constraint_r[0] / 180.0).clamp(0.0, 1.0),
        (pose.constraint_r[1] / 180.0).clamp(0.0, 1.0),
        (pose.constraint_r[2] / 180.0).clamp(0.0, 1.0),
    ];

    let inv_t = [
        (orig_t[0] - anim_t[0]) * (1.0 - t_ica[0]) * weight,
        (orig_t[1] - anim_t[1]) * (1.0 - t_ica[1]) * weight,
        (orig_t[2] - anim_t[2]) * (1.0 - t_ica[2]) * weight,
    ];
    let inv_r = [
        (anim_r[0] - orig_r[0]) * (r_ica[0] - 1.0) * weight,
        (anim_r[1] - orig_r[1]) * (r_ica[1] - 1.0) * weight,
        (anim_r[2] - orig_r[2]) * (r_ica[2] - 1.0) * weight,
    ];

    if inv_t[0].abs() > 1e-5 || inv_t[1].abs() > 1e-5 || inv_t[2].abs() > 1e-5 {
        draw.translate(inv_t);
    }
    if inv_r[0].abs() > 1e-4 || inv_r[1].abs() > 1e-4 || inv_r[2].abs() > 1e-4 {
        let pivot = [anim_t[0], anim_t[1] + 1.5, anim_t[2]];
        draw.translate(pivot);
        if inv_r[0].abs() > 1e-4 {
            draw.rotate_about([1.0, 0.0, 0.0], inv_r[0].to_degrees(), [0.0; 3]);
        }
        if inv_r[1].abs() > 1e-4 {
            draw.rotate_about([0.0, 1.0, 0.0], inv_r[1].to_degrees(), [0.0; 3]);
        }
        if inv_r[2].abs() > 1e-4 {
            draw.rotate_about([0.0, 0.0, 1.0], inv_r[2].to_degrees(), [0.0; 3]);
        }
        draw.translate([-pivot[0], -pivot[1], -pivot[2]]);
    }
}

fn apply_rigid(draw: &mut dyn BlockEntityDrawContext, m: &Mat4) {
    let t = m.translation();
    if t[0].abs() > 1e-6 || t[1].abs() > 1e-6 || t[2].abs() > 1e-6 {
        draw.translate(t);
    }
    if let Some((axis, deg)) = q_axis_degrees(m.rotation()) {
        if deg.abs() > 1e-4 {
            draw.rotate_about(axis, deg, [0.0; 3]);
        }
    }
}

fn is_bone_visible(
    geo: &Geo,
    pose: &Pose,
    idx: usize,
    ammo: u32,
    bullet_in_barrel: bool,
) -> bool {
    let mut cur = Some(idx);
    while let Some(i) = cur {
        let name = geo.bones[i].name.as_str();
        let vis = match name {
            "mag_extended_1" | "mag_extended_2" | "mag_extended_3" => false,
            "additional_magazine" => pose.extra_mag_visible,
            "handguard_tactical" => false,
            "sight_folded" => false,
            "mount" => false,
            "bullet_in_barrel" => bullet_in_barrel,
            "bullet_in_mag" | "bullet_chain" => ammo > 0,
            _ => true,
        };
        if !vis {
            return false;
        }
        cur = geo.bones[i].parent;
    }
    true
}

/// Builds the posed `ModelPart` tree matching TACZ's `BedrockGunModel` bone visibility rules.
fn build_posed_root(
    assets: &GunAssets,
    pose: &Pose,
    ammo: u32,
    bullet_in_barrel: bool,
) -> ModelPart {
    build_posed_root_parts(
        &assets.geo,
        &assets.bone_polys,
        assets.magazine_idx,
        pose,
        ammo,
        bullet_in_barrel,
    )
}

fn build_posed_root_parts(
    geo: &Geo,
    bone_polys: &[Vec<ModelPolygon>],
    magazine_idx: Option<usize>,
    pose: &Pose,
    ammo: u32,
    bullet_in_barrel: bool,
) -> ModelPart {
    let children: Vec<(String, ModelPart)> = geo
        .roots
        .iter()
        .map(|&idx| {
            let name = geo.bones[idx].name.clone();
            (
                name,
                build_posed_bone(geo, bone_polys, magazine_idx, pose, idx, ammo, bullet_in_barrel),
            )
        })
        .collect();
    ModelPart::new(Vec::new(), children, PartPose::ZERO)
}

fn build_posed_bone(
    geo: &Geo,
    bone_polys: &[Vec<ModelPolygon>],
    magazine_idx: Option<usize>,
    pose: &Pose,
    idx: usize,
    ammo: u32,
    bullet_in_barrel: bool,
) -> ModelPart {
    let b = &geo.bones[idx];
    let name = b.name.as_str();

    // TACZ default attachment/magazine visibility (no attachments equipped yet).
    let visible = match name {
        "mag_extended_1" | "mag_extended_2" | "mag_extended_3" => false,
        "additional_magazine" => pose.extra_mag_visible,
        "handguard_tactical" => false,
        "sight_folded" => false,
        "mount" => false,
        "bullet_in_barrel" => bullet_in_barrel,
        "bullet_in_mag" | "bullet_chain" => ammo > 0,
        _ => true,
    };

    // Skip drawing placeholder helper/arm cubes (their children still render, arms are drawn with
    // the player's own skin, and `*_illuminated` bones are rendered fullbright in a separate pass).
    let skip_draw = name.ends_with("_illuminated")
        || matches!(
            name,
            "lefthand_pos"
                | "righthand_pos"
                | "muzzle_flash"
                | "flash_right"
                | "flash_left"
                | "shell"
                | "idle_view"
                | "iron_view"
                | "refit_view"
                | "scope_pos"
                | "camera"
                | "constraint"
                | "thirdperson_hand"
                | "ground"
                | "fixed"
        );

    let mut children: Vec<(String, ModelPart)> = if visible {
        b.children
            .iter()
            .map(|&c| {
                (
                    geo.bones[c].name.clone(),
                    build_posed_bone(geo, bone_polys, magazine_idx, pose, c, ammo, bullet_in_barrel),
                )
            })
            .collect()
    } else {
        Vec::new()
    };

    let mut polys = if visible && !skip_draw {
        bone_polys[idx].clone()
    } else {
        Vec::new()
    };

    // TACZ `BedrockGunModel.renderAdditionalMagazine`: when `additional_magazine` is visible and
    // has no custom child mesh of its own, mirror `magazine`'s geometry & children under it so
    // tactical reloads actually show the second magazine in the player's hand!
    if visible && name == "additional_magazine" && children.is_empty() && polys.is_empty() {
        if let Some(mag_idx) = magazine_idx {
            let mag_b = &geo.bones[mag_idx];
            polys = bone_polys[mag_idx].clone();
            for &mc in &mag_b.children {
                children.push((
                    geo.bones[mc].name.clone(),
                    build_posed_bone(geo, bone_polys, magazine_idx, pose, mc, ammo, bullet_in_barrel),
                ));
            }
        }
    }

    let off = pose.offset.get(idx).copied().unwrap_or([0.0; 3]);
    let anim_q = pose.rot.get(idx).copied().unwrap_or([0.0, 0.0, 0.0, 1.0]);
    let sc = pose.scale.get(idx).copied().unwrap_or([1.0; 3]);

    let combined_q = q_mul(q_euler(b.rot[0], b.rot[1], b.rot[2]), anim_q);
    let [rx, ry, rz] = q_to_euler(combined_q);

    let mut part = ModelPart::new(
        polys,
        children,
        PartPose::offset_and_rotation(
            b.pos[0] + off[0] * 16.0,
            b.pos[1] + off[1] * 16.0,
            b.pos[2] + off[2] * 16.0,
            rx,
            ry,
            rz,
        ),
    );
    part.x_scale = sc[0];
    part.y_scale = sc[1];
    part.z_scale = sc[2];
    part.visible = visible;
    part.skip_draw = skip_draw;
    part
}

struct PlayerArms {
    left: ModelPart,
    right: ModelPart,
}

fn player_arms(slim: bool) -> &'static PlayerArms {
    static CLASSIC: OnceLock<PlayerArms> = OnceLock::new();
    static SLIM: OnceLock<PlayerArms> = OnceLock::new();
    let cell = if slim { &SLIM } else { &CLASSIC };
    cell.get_or_init(|| build_player_arms(slim))
}

/// Vanilla Minecraft 64x64 player arms (base + outer sleeve layer) at `PlayerModel`'s exact
/// shoulder offsets (`(-5, 2/2.5, 0)` right, `(+5, 2/2.5, 0)` left), matching
/// `PlayerRenderer.renderLeftHand` / `renderRightHand` as TACZ's `LeftHandRender`/`RightHandRender`
/// invoke them!
fn build_player_arms(slim: bool) -> PlayerArms {
    let w = if slim { 3.0 } else { 4.0 };
    let right_x = if slim { -2.0 } else { -3.0 };
    let arm_y = if slim { 2.5 } else { 2.0 };

    let mut right_mesh = MeshDefinition::new();
    let rr = right_mesh.root();
    right_mesh.add_or_replace_child(
        rr,
        "right_arm",
        CubeListBuilder::create()
            .tex_offs(40, 16)
            .add_box([right_x, -2.0, -2.0], [w, 12.0, 4.0])
            .tex_offs(40, 32)
            .add_box_with(
                [right_x, -2.0, -2.0],
                [w, 12.0, 4.0],
                CubeDeformation::new(0.25),
            ),
        PartPose::offset(-5.0, arm_y, 0.0),
    );

    let mut left_mesh = MeshDefinition::new();
    let lr = left_mesh.root();
    left_mesh.add_or_replace_child(
        lr,
        "left_arm",
        CubeListBuilder::create()
            .tex_offs(32, 48)
            .add_box([-1.0, -2.0, -2.0], [w, 12.0, 4.0])
            .tex_offs(48, 48)
            .add_box_with(
                [-1.0, -2.0, -2.0],
                [w, 12.0, 4.0],
                CubeDeformation::new(0.25),
            ),
        PartPose::offset(5.0, arm_y, 0.0),
    );

    PlayerArms {
        right: LayerDefinition::create(right_mesh, 64, 64).bake_root(),
        left: LayerDefinition::create(left_mesh, 64, 64).bake_root(),
    }
}
