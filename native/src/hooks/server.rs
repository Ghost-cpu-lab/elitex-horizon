//! The server's side: it holds the truth about every gun. A shot is checked (the gun in hand, its
//! rate, its rounds), flown through the level and turned into damage; a reload waits its feed time
//! and takes ammo from the inventory.

use std::collections::{HashMap, HashSet};
use std::sync::{LazyLock, Mutex, OnceLock};
use std::time::Instant;

use elitex_engine::ballistics::{self, Damage, EntityHit, Impact, World};
use elitex_engine::gun::Bolt;
use elitex_engine::math::{self, Rng, V3};
use elitex_engine::stack::{Fire, ReloadKind};
use elitex_engine::trigger::RateGuard;
use mod_api::item::item_stack::ItemStack;
use mod_api::{
    ActiveEffect, ClipBlock, ClipFluid, EffectKey, EntityRef, Hand, LevelRef, LivingRef,
    PlayerRef, Registrar, ServerHost, SoundSource,
};

use super::catalog::{catalog, Gun, VfxStyle};
use super::net::{self, HitMarker, Shoot};
use super::stack_nbt;

static SLOWNESS_KEY: OnceLock<EffectKey> = OnceLock::new();

pub fn register(r: &mut dyn Registrar) {
    let _ = SLOWNESS_KEY.set(r.effect_key("minecraft:slowness"));
}

const DAMAGE: &str = "elitex:bullet";
const DAMAGE_ARMOR_PIERCING: &str = "elitex:bullet_void";
/// Global kinetic bullet damage multiplier so firearms feel punchy against Minecraft mobs
/// (e.g. AK-47 ~13.5 body / ~20.2 headshot -> ~8 body shots for a 100 HP Iron Golem).
pub const DAMAGE_MULTIPLIER: f64 = 1.5;
/// Bullets are followed this far at most, whatever their life.
const MAX_DISTANCE: f64 = 400.0;

struct PendingReload {
    slot: u32,
    gun: &'static str,
    feed_at: f64,
}

#[derive(Default)]
struct PlayerGuns {
    guard: RateGuard,
    reload: Option<PendingReload>,
}

struct State {
    players: HashMap<u128, PlayerGuns>,
    rng: Rng,
}

static STATE: LazyLock<Mutex<State>> = LazyLock::new(|| {
    let seed = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos() as u64).unwrap_or(1);
    Mutex::new(State { players: HashMap::new(), rng: Rng::new(seed) })
});
static START: LazyLock<Instant> = LazyLock::new(Instant::now);

fn now() -> f64 {
    START.elapsed().as_secs_f64()
}

fn state() -> std::sync::MutexGuard<'static, State> {
    STATE.lock().unwrap_or_else(|e| e.into_inner())
}

/// The gun the player holds in `slot`, if that is the slot selected and the item is a gun.
fn held(host: &dyn ServerHost, player: PlayerRef, slot: u8) -> Option<(ItemStack, &'static Gun)> {
    if player.selected_slot(host)? != slot as usize {
        return None;
    }
    let stack = LivingRef::new(player.entity()).hand_item(host, Hand::Main)?;
    let gun = catalog().get(&stack.item().id(host))?;
    Some((stack, gun))
}

fn put_back(host: &mut dyn ServerHost, player: PlayerRef, slot: u8, stack: ItemStack) {
    if let Err(e) = player.set_inventory_slot(host, slot as u32, Some(stack)) {
        crate::elog!("could not put the gun back in slot {slot}: {e:?}");
    }
}

fn play(host: &mut dyn ServerHost, player: PlayerRef, gun: &Gun, key: &str, volume: f32) {
    let (Some(sound), Some(level), Some(at)) = (gun.sound(key), player.level(host), player.entity().eye_position(host)) else {
        return;
    };
    let sound = sound.to_owned();
    if !level.play_sound(host, &sound, at, SoundSource::Players, volume, 1.0) {
        static WARNED: std::sync::Once = std::sync::Once::new();
        WARNED.call_once(|| crate::elog!("the sound {sound} did not play (not registered?)"));
    }
}

pub fn shoot(host: &mut dyn ServerHost, player: PlayerRef, shot: &Shoot) {
    if !(shot.pitch.is_finite() && shot.yaw.is_finite()) {
        return;
    }
    let Some((mut stack, gun)) = held(host, player, shot.slot) else { return };
    let data = &gun.data;
    let pellets;
    {
        let mut st = state();
        let now = now();
        let entry = st.players.entry(player.uuid()).or_default();
        if entry.reload.is_some() || !entry.guard.allow(data, now) {
            return;
        }
        let mut gs = stack_nbt::read(&stack, gun);
        if gs.can_fire(data) == Fire::NeedsBolt {
            // The client waited the bolt's time before this shot.
            gs.work_bolt(data);
        }
        if gs.fire(data) != Fire::Fired {
            return;
        }
        if data.bolt == Bolt::ManualAction {
            gs.work_bolt(data);
        }
        stack_nbt::write(&mut stack, gun, &gs);
        let inaccuracy = inaccuracy(host, player, gun, shot.aiming);
        let look = math::view_vector(shot.pitch as f64, shot.yaw as f64);
        pellets = ballistics::pellet_directions(data, look, inaccuracy, &mut st.rng);
    }
    put_back(host, player, shot.slot, stack);
    play(host, player, gun, "shoot", 1.0);

    let (Some(level), Some(origin)) = (player.level(host), player.entity().eye_position(host)) else {
        return;
    };
    let max_ticks = (data.bullet.life * 20.0).ceil().clamp(1.0, 400.0) as u32;
    // In TaCZ JSONs, multi-pellet shotguns store total blast damage across all pellets.
    let pellet_damage_mod = DAMAGE_MULTIPLIER / (data.bullet.bullet_amount.max(1) as f64);
    let mut marker: Option<HitMarker> = None;
    for dir in pellets {
        let velocity = ballistics::muzzle_velocity(data, dir);
        let (entity_hits, end_point, hit_kind) = {
            let mut world = LevelWorld { host: &*host, level, shooter: player.entity(), seen: HashMap::new() };
            let impacts = ballistics::trace(data, origin, velocity, &mut world, max_ticks, MAX_DISTANCE, pellet_damage_mod);
            let mut end_point: Option<V3> = None;
            let mut hit_kind = super::vfx::HIT_AIR;
            let mut hits = Vec::new();
            for imp in impacts {
                match imp {
                    Impact::Entity { id, point, head, damage, .. } => {
                        end_point = Some(point);
                        hit_kind = if head { super::vfx::HIT_HEADSHOT } else { super::vfx::HIT_ENTITY };
                        if let Some(e) = world.seen.get(&id) {
                            hits.push((*e, head, damage));
                        }
                    }
                    Impact::Block { point } => {
                        end_point = Some(point);
                        if hit_kind == super::vfx::HIT_AIR {
                            hit_kind = super::vfx::HIT_BLOCK;
                        }
                    }
                }
            }
            let fallback_dist = (data.bullet.speed * data.bullet.life).clamp(24.0, 96.0);
            let final_to = end_point.unwrap_or_else(|| math::add(origin, math::scale(dir, fallback_dist)));
            (hits, final_to, hit_kind)
        };
        super::vfx::spawn_server_shot_vfx(host, level, origin, end_point, gun, hit_kind);
        let mut direct_hit_ids: HashSet<u32> = HashSet::new();
        let mut first_entity_hit: Option<(EntityRef, V3)> = None;
        for (target, head, damage) in entity_hits {
            direct_hit_ids.insert(target.id());
            if first_entity_hit.is_none() {
                if let Some(pos) = target.eye_position(host).or_else(|| target.position(host)) {
                    first_entity_hit = Some((target, pos));
                }
            }
            if let Some(hit) = hurt(host, player, gun, target, head, damage) {
                let m = marker.get_or_insert(HitMarker { head: false, kill: false });
                m.head |= hit.head;
                m.kill |= hit.kill;
                apply_elemental_debuff(host, target, gun.vfx);
            }
        }
        // Real AoE explosions & elemental blasts (Mustang & Sally, Ray Gun, Elemental Staffs, explosive rounds).
        if hit_kind != super::vfx::HIT_AIR {
            if let Some(exp) = &data.bullet.explosion {
                if exp.explode && exp.radius > 0.0 {
                    apply_aoe_blast(
                        host,
                        level,
                        player,
                        gun,
                        end_point,
                        exp.radius,
                        exp.damage,
                        exp.knockback,
                        &direct_hit_ids,
                        &mut marker,
                    );
                }
            }
            // Wunderwaffe DG-2 & Electric Staff: real chain lightning jumping across up to 4 nearby enemies!
            if matches!(gun.vfx, VfxStyle::Wunderwaffe | VfxStyle::ElectricStaff) {
                let anchor = first_entity_hit
                    .map(|(_, p)| p)
                    .unwrap_or(end_point);
                apply_chain_lightning(
                    host,
                    level,
                    player,
                    gun,
                    anchor,
                    &direct_hit_ids,
                    &mut marker,
                );
            }
        }
    }
    if let (Some(m), Some(ch)) = (marker, net::channels()) {
        let _ = ch.hit.send(host, player, &m);
    }
}

fn inaccuracy(host: &dyn ServerHost, player: PlayerRef, gun: &Gun, aiming: bool) -> f64 {
    let e = player.entity();
    let acc = &gun.data.inaccuracy;
    let is_shotgun = gun.data.bullet.bullet_amount > 1;
    if aiming {
        return if is_shotgun {
            acc.aim * 0.65
        } else {
            // Crisp ADS precision so shots aimed cleanly on iron sights hit reliably.
            (acc.aim * 0.20).min(0.03)
        };
    }
    let hip = if e.pose(host) == Some("swimming") && e.on_ground(host) == Some(true) {
        acc.lie
    } else if e.is_crouching(host) == Some(true) {
        acc.sneak
    } else {
        let v = e.velocity(host).unwrap_or([0.0; 3]);
        if v[0] * v[0] + v[2] * v[2] > 0.0025 {
            acc.moving
        } else {
            acc.stand
        }
    };
    if is_shotgun { hip * 0.85 } else { hip * 0.70 }
}

struct Hit {
    head: bool,
    kill: bool,
}

fn hurt(host: &mut dyn ServerHost, player: PlayerRef, gun: &Gun, target: EntityRef, head: bool, damage: ballistics::Damage) -> Option<Hit> {
    let living = LivingRef::new(target);
    living.health(host).filter(|h| *h > 0.0)?;
    let shooter = player.entity();
    let mut landed = false;
    let mut missing_damage_type = false;
    for (kind, amount) in [(DAMAGE, damage.normal), (DAMAGE_ARMOR_PIERCING, damage.armor_piercing)] {
        if amount <= 0.0 {
            continue;
        }
        // Clear the hurt cooldown before each bullet hit so rapid full-auto & multi-pellet rounds never drop.
        target.set_invulnerable_time(host, 0);
        match target.hurt(host, kind, amount as f32, Some(shooter), Some(shooter)) {
            Some(true) => landed = true,
            Some(false) => {}
            None => {
                missing_damage_type = true;
                break;
            }
        }
    }
    if missing_damage_type {
        // Fallback if custom damage types are missing: apply the full combined damage in one call.
        target.set_invulnerable_time(host, 0);
        landed |= target.hurt(host, "minecraft:player_attack", damage.total() as f32, Some(shooter), Some(shooter)) == Some(true);
    }
    target.set_invulnerable_time(host, 0);
    if !landed {
        return None;
    }
    if gun.data.bullet.ignite && gun.data.bullet.ignite_entity_time > 0.0 {
        target.set_remaining_fire_ticks(host, (gun.data.bullet.ignite_entity_time * 20.0) as i32);
    }
    let kill = living.health(host).is_none_or(|h| h <= 0.0);
    Some(Hit { head, kill })
}

fn apply_elemental_debuff(host: &mut dyn ServerHost, target: EntityRef, style: VfxStyle) {
    match style {
        VfxStyle::FireStaff => {
            target.set_remaining_fire_ticks(host, 100);
        }
        VfxStyle::IceStaff => {
            target.set_ticks_frozen(host, 200);
            if let Some(&key) = SLOWNESS_KEY.get() {
                let effect = ActiveEffect::new(key, 80, 2, false, true, true);
                LivingRef::new(target).add_effect(host, &effect);
            }
        }
        _ => {}
    }
}

/// Deals real AoE splash damage + radial knockback for explosive & elemental weapons (Mustang & Sally,
/// Ray Gun, Elemental Staffs, etc.) without destroying player-built terrain.
#[allow(clippy::too_many_arguments)]
fn apply_aoe_blast(
    host: &mut dyn ServerHost,
    level: LevelRef,
    player: PlayerRef,
    gun: &Gun,
    center: V3,
    radius: f64,
    base_damage: f64,
    knockback: bool,
    already_hit: &HashSet<u32>,
    marker: &mut Option<HitMarker>,
) {
    let r = radius.clamp(1.0, 6.0);
    let min = [center[0] - r, center[1] - r, center[2] - r];
    let max = [center[0] + r, center[1] + r, center[2] + r];
    let shooter_id = player.entity().id();

    let blast_sound = match gun.vfx {
        VfxStyle::IceStaff => "minecraft:block.glass.break",
        VfxStyle::WindStaff => "minecraft:entity.wind_charge.wind_burst",
        VfxStyle::Wunderwaffe | VfxStyle::ElectricStaff => "minecraft:entity.lightning_bolt.impact",
        _ => "minecraft:entity.generic.explode",
    };
    let _ = level.play_sound(host, blast_sound, center, SoundSource::Players, 0.85, 1.05);

    let Some(entities) = level.entities_in(host, min, max) else {
        return;
    };
    // Cap splash damage sensibly relative to gun base damage so Pack-a-Punch weapons feel awesome without bugs.
    let peak_dmg = (base_damage * 0.45).clamp(6.0, 60.0);

    for target in entities {
        if target.id() == shooter_id {
            continue;
        }
        let living = LivingRef::new(target);
        if living.health(host).is_none_or(|h| h <= 0.0) {
            continue;
        }
        let Some(pos) = target.eye_position(host).or_else(|| target.position(host)) else {
            continue;
        };
        let dx = pos[0] - center[0];
        let dy = pos[1] - center[1];
        let dz = pos[2] - center[2];
        let dist = (dx * dx + dy * dy + dz * dz).sqrt();
        if dist > r {
            continue;
        }
        let falloff = (1.0 - (dist / r) * 0.72).clamp(0.28, 1.0);
        // Avoid double-hitting the direct-impact target at full damage; apply secondary splash/knockback cleanly.
        let dmg_scale = if already_hit.contains(&target.id()) { 0.35 } else { 1.0 };
        let dmg = peak_dmg * falloff * dmg_scale;
        let ap = dmg * gun.data.bullet.armor_ignore;
        if let Some(hit) = hurt(
            host,
            player,
            gun,
            target,
            false,
            Damage { normal: dmg - ap, armor_piercing: ap },
        ) {
            let m = marker.get_or_insert(HitMarker { head: false, kill: false });
            m.kill |= hit.kill;
            apply_elemental_debuff(host, target, gun.vfx);
        }
        if knockback {
            let push_str = match gun.vfx {
                VfxStyle::WindStaff => 1.35 * falloff,
                _ => 0.55 * falloff,
            };
            let inv = 1.0 / dist.max(0.25);
            let vy = if gun.vfx == VfxStyle::WindStaff { 0.48 * falloff } else { 0.25 * falloff };
            target.push(host, [dx * inv * push_str, vy, dz * inv * push_str]);
        }
    }
}

/// Chain lightning for Wunderwaffe DG-2 & Electric Staff: jumps across up to 4 nearby living enemies.
fn apply_chain_lightning(
    host: &mut dyn ServerHost,
    level: LevelRef,
    player: PlayerRef,
    gun: &Gun,
    start: V3,
    already_hit: &HashSet<u32>,
    marker: &mut Option<HitMarker>,
) {
    const CHAIN_RADIUS: f64 = 5.5;
    const MAX_JUMPS: usize = 4;

    let shooter_id = player.entity().id();
    let mut visited: HashSet<u32> = already_hit.clone();
    visited.insert(shooter_id);

    let mut cur_pos = start;
    let mut chain_dmg = (gun.data.bullet.damage * 0.75).clamp(10.0, 48.0);

    for _ in 0..MAX_JUMPS {
        let min = [cur_pos[0] - CHAIN_RADIUS, cur_pos[1] - CHAIN_RADIUS, cur_pos[2] - CHAIN_RADIUS];
        let max = [cur_pos[0] + CHAIN_RADIUS, cur_pos[1] + CHAIN_RADIUS, cur_pos[2] + CHAIN_RADIUS];
        let Some(cands) = level.entities_in(host, min, max) else {
            break;
        };
        let mut best: Option<(f64, EntityRef, V3)> = None;
        for e in cands {
            if visited.contains(&e.id()) {
                continue;
            }
            if LivingRef::new(e).health(host).is_none_or(|h| h <= 0.0) {
                continue;
            }
            let Some(pos) = e.eye_position(host).or_else(|| e.position(host)) else {
                continue;
            };
            let dist = math::distance(cur_pos, pos);
            if dist <= CHAIN_RADIUS && best.as_ref().is_none_or(|b| dist < b.0) {
                best = Some((dist, e, pos));
            }
        }
        let Some((_, target, target_pos)) = best else {
            break;
        };
        visited.insert(target.id());
        super::vfx::spawn_chain_lightning_vfx(host, level, cur_pos, target_pos, gun);
        let ap = chain_dmg * gun.data.bullet.armor_ignore;
        if let Some(hit) = hurt(
            host,
            player,
            gun,
            target,
            false,
            Damage { normal: chain_dmg - ap, armor_piercing: ap },
        ) {
            let m = marker.get_or_insert(HitMarker { head: false, kill: false });
            m.kill |= hit.kill;
        }
        cur_pos = target_pos;
        chain_dmg *= 0.80;
    }
}

/// The level as the bullet sees it.
struct LevelWorld<'a> {
    host: &'a dyn ServerHost,
    level: LevelRef,
    shooter: EntityRef,
    /// Every entity met, by id, to hurt them afterwards.
    seen: HashMap<u32, EntityRef>,
}

impl World for LevelWorld<'_> {
    fn clip_block(&mut self, from: V3, to: V3) -> Option<V3> {
        let hit = self.level.clip(self.host, from, to, ClipBlock::Collider, ClipFluid::None)?;
        (!hit.miss).then_some(hit.location)
    }

    fn entities_on(&mut self, from: V3, to: V3) -> Vec<EntityHit> {
        // 0.22-block margin matches vanilla projectile hit detection so aimed shots don't graze-miss.
        let Some(hits) = self.level.ray_trace_entities(self.host, from, to, 0.22, Some(self.shooter)) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for h in hits {
            let e = h.entity;
            if LivingRef::new(e).health(self.host).is_none_or(|v| v <= 0.0) {
                continue;
            }
            let head = match (e.bounding_box(self.host), e.eye_height(self.host)) {
                (Some([min, max]), Some(eye)) => ballistics::is_head_shot(h.location[1], min[1], eye, max[1] - min[1]),
                _ => false,
            };
            let id = e.id();
            self.seen.insert(id, e);
            out.push(EntityHit { id, point: h.location, head });
        }
        out
    }
}

/// The ammo for `gun` in the player's inventory: (slot, count) of each stack.
fn ammo_stacks(host: &dyn ServerHost, player: PlayerRef, gun: &Gun) -> Vec<(u32, ItemStack)> {
    player
        .inventory_slots(host)
        .unwrap_or_default()
        .into_iter()
        .filter(|(_, s)| s.item().id(host) == gun.ammo_item)
        .collect()
}

pub fn start_reload(host: &mut dyn ServerHost, player: PlayerRef, slot: u8) {
    let Some((stack, gun)) = held(host, player, slot) else { return };
    let gs = stack_nbt::read(&stack, gun);
    if !gs.can_reload(&gun.data) {
        return;
    }
    let creative = player.is_creative(host) == Some(true);
    if !creative && ammo_stacks(host, player, gun).is_empty() {
        return;
    }
    let kind = gs.reload_kind(&gun.data);
    let feed = match kind {
        ReloadKind::Empty => gun.data.reload.feed.0,
        ReloadKind::Tactical => gun.data.reload.feed.1,
    };
    {
        let mut st = state();
        let entry = st.players.entry(player.uuid()).or_default();
        if entry.reload.is_some() {
            return;
        }
        entry.reload = Some(PendingReload { slot: slot as u32, gun: gun.id, feed_at: now() + feed });
    }
    play(host, player, gun, if kind == ReloadKind::Empty { "reload_empty" } else { "reload_tactical" }, 1.0);
}

/// Feeds the reloads whose time has come. A player who switched items loses the reload.
pub fn tick(host: &mut dyn ServerHost) {
    let now = now();
    let due: Vec<(u128, PendingReload)> = {
        let mut st = state();
        let mut due = Vec::new();
        for (uuid, p) in st.players.iter_mut() {
            if p.reload.as_ref().is_some_and(|r| now >= r.feed_at) {
                due.push((*uuid, p.reload.take().unwrap()));
            }
        }
        due
    };
    for (uuid, r) in due {
        let Some(player) = host.player(uuid) else { continue };
        let Some((mut stack, gun)) = held(host, player, r.slot as u8) else { continue };
        if gun.id != r.gun {
            continue;
        }
        let mut gs = stack_nbt::read(&stack, gun);
        if player.is_creative(host) == Some(true) {
            gs.feed(&gun.data, u32::MAX);
        } else {
            let stacks = ammo_stacks(host, player, gun);
            let available: u32 = stacks.iter().map(|(_, s)| s.count()).sum();
            let mut taken = gs.feed(&gun.data, available);
            for (slot, s) in stacks {
                if taken == 0 {
                    break;
                }
                let n = s.count().min(taken);
                taken -= n;
                let rest = s.shrink(n);
                if let Err(e) = player.set_inventory_slot(host, slot, rest) {
                    crate::elog!("could not take ammo from slot {slot}: {e:?}");
                }
            }
        }
        stack_nbt::write(&mut stack, gun, &gs);
        put_back(host, player, r.slot as u8, stack);
    }
}

pub fn next_fire_mode(host: &mut dyn ServerHost, player: PlayerRef, slot: u8) {
    let Some((mut stack, gun)) = held(host, player, slot) else { return };
    if gun.data.fire_modes.len() < 2 {
        return;
    }
    let mut gs = stack_nbt::read(&stack, gun);
    gs.next_fire_mode(&gun.data);
    stack_nbt::write(&mut stack, gun, &gs);
    put_back(host, player, slot, stack);
    play(host, player, gun, "fire_select", 0.6);
}

pub fn logged_out(uuid: u128) {
    state().players.remove(&uuid);
}
