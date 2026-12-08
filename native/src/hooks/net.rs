//! The mod's packets. The client asks (a shot, a reload, the next fire mode); the server checks the
//! gun in the player's hand and decides. The server tells the shooter what the shot hit.

use std::sync::OnceLock;

use mod_api::{PayloadCodec, PayloadId, Registrar, ToClient, ToServer};

/// One shot. `slot` is the hotbar slot the client fired from: a shot that arrives after the player
/// switched items is dropped. The view angles are the client's, which already carry the recoil.
#[derive(Debug, Clone, PayloadCodec)]
pub struct Shoot {
    pub slot: u8,
    pub pitch: f32,
    pub yaw: f32,
    pub aiming: bool,
}

/// Start reloading the gun in `slot`.
#[derive(Debug, Clone, PayloadCodec)]
pub struct Reload {
    pub slot: u8,
}

/// Move the gun in `slot` to its next fire mode.
#[derive(Debug, Clone, PayloadCodec)]
pub struct NextFireMode {
    pub slot: u8,
}

/// A shot of this player's hit a living thing: `head` for a head shot, `kill` when it died.
#[derive(Debug, Clone, PayloadCodec)]
pub struct HitMarker {
    pub head: bool,
    pub kill: bool,
}

/// World-space shot tracer & impact VFX broadcast to clients in the same level.
#[derive(Debug, Clone, PayloadCodec)]
pub struct ShotVfx {
    pub from_x: f32,
    pub from_y: f32,
    pub from_z: f32,
    pub to_x: f32,
    pub to_y: f32,
    pub to_z: f32,
    pub style: u8,
    pub hit_kind: u8,
}

/// Request from client to craft recipe index `recipe_idx` at the Gun Smith Table.
#[derive(Debug, Clone, PayloadCodec)]
pub struct CraftBench {
    pub recipe_idx: u16,
}

pub struct Channels {
    pub shoot: ToServer<Shoot>,
    pub reload: ToServer<Reload>,
    pub fire_mode: ToServer<NextFireMode>,
    pub craft_bench: ToServer<CraftBench>,
    pub hit: ToClient<HitMarker>,
    pub shot_vfx: ToClient<ShotVfx>,
}

static CHANNELS: OnceLock<Channels> = OnceLock::new();

pub fn channels() -> Option<&'static Channels> {
    CHANNELS.get()
}

pub fn register(r: &mut dyn Registrar) {
    let mut payloads = r.payload_handlers();
    let mut view = payloads.registrar("1");
    let hit = view.play_to_client_typed::<HitMarker>(PayloadId("elitex_core:hit".into()), |value, _cx| {
        super::client::on_hit(value.head, value.kill);
        Ok(())
    });
    let shot_vfx = view.play_to_client_typed::<ShotVfx>(PayloadId("elitex_core:shot_vfx".into()), |value, _cx| {
        super::vfx::on_shot_vfx(&value);
        Ok(())
    });
    let shoot = view.play_to_server_typed::<Shoot>(PayloadId("elitex_core:shoot".into()), |value, cx| {
        let player = cx.player().map_err(|e| format!("{e:?}"))?;
        let host = cx.server_host().map_err(|e| format!("{e:?}"))?;
        super::server::shoot(host, player, &value);
        Ok(())
    });
    let reload = view.play_to_server_typed::<Reload>(PayloadId("elitex_core:reload".into()), |value, cx| {
        let player = cx.player().map_err(|e| format!("{e:?}"))?;
        let host = cx.server_host().map_err(|e| format!("{e:?}"))?;
        super::server::start_reload(host, player, value.slot);
        Ok(())
    });
    let fire_mode = view.play_to_server_typed::<NextFireMode>(PayloadId("elitex_core:fire_mode".into()), |value, cx| {
        let player = cx.player().map_err(|e| format!("{e:?}"))?;
        let host = cx.server_host().map_err(|e| format!("{e:?}"))?;
        super::server::next_fire_mode(host, player, value.slot);
        Ok(())
    });
    let craft_bench = view.play_to_server_typed::<CraftBench>(PayloadId("elitex_core:craft_bench".into()), |value, cx| {
        let player = cx.player().map_err(|e| format!("{e:?}"))?;
        let host = cx.server_host().map_err(|e| format!("{e:?}"))?;
        super::bench::craft_on_server(host, player, value.recipe_idx);
        Ok(())
    });
    let _ = CHANNELS.set(Channels { shoot, reload, fire_mode, craft_bench, hit, shot_vfx });
}
