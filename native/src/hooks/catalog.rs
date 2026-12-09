//! The pack's guns, parsed once from the files embedded in `pack_data.rs`.

use std::collections::HashMap;
use std::sync::OnceLock;

use elitex_engine::gun::GunData;
use elitex_engine::json::Json;

use super::pack_data::GUNS;

/// Shell casing ejection physics from a gun's `display.json` `shell` section.
#[derive(Clone, Copy, Debug)]
pub struct ShellConfig {
    pub initial_velocity: [f32; 3],
    pub random_velocity: [f32; 3],
    pub acceleration: [f32; 3],
    pub angular_velocity: [f32; 3],
    pub living_time: f32,
    pub tint: u32,
    pub geo_resource: &'static str,
    pub texture_sprite: &'static str,
}

/// Visual effect profile for tracers, muzzle smoke, flight trails, and impacts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VfxStyle {
    Bullet,
    Shotgun,
    Explosive,
    RayGun,
    RayGunMk2,
    Wunderwaffe,
    FireStaff,
    IceStaff,
    ElectricStaff,
    WindStaff,
}

/// One gun: its rules and what its display file says about sounds, aiming and 3D rendering.
pub struct Gun {
    pub id: &'static str,
    pub data: GunData,
    /// TACZ's gun type (`rifle`, `pistol`...): the hand renderer (phase 2) poses by it.
    #[allow(dead_code)]
    pub kind: String,
    /// Display sound key (`shoot`, `reload_empty`...) -> sound event id.
    sounds: HashMap<String, String>,
    /// Aiming zoom of the iron sights (`iron_zoom`), 1 for none.
    pub iron_zoom: f64,
    /// The item that feeds it.
    pub ammo_item: String,
    /// Client resource path for the Bedrock `.geo.json` (`tacz/geo/gun/ak47_geo.json`).
    pub geo_resource: Option<String>,
    /// Atlas sprite id for the gun's UV texture (`elitex:entity/tacz/gun/uv/ak47`).
    pub texture_sprite: Option<String>,
    /// Client resource path for the weapon's animation file (`tacz/animations/ak47.animation.json`).
    pub anim_resource: Option<String>,
    /// Client resource path for `default_animation` (`tacz/animations/elitex_default_walking.animation.json`).
    pub default_anim_resource: Option<String>,
    /// Atlas sprite id for the muzzle flash texture (`elitex:entity/tacz/flash/universal_flash`).
    pub flash_sprite: Option<String>,
    /// Scale of the muzzle flash quad.
    pub flash_scale: f32,
    /// Third-person held scale from `display.json` `transform.scale.thirdperson`.
    pub thirdperson_scale: [f32; 3],
    /// Shell casing ejection config (if this weapon ejects casings).
    pub shell: Option<ShellConfig>,
    /// Tracer/impact VFX profile.
    pub vfx: VfxStyle,
}

impl Gun {
    /// The sound event the display file names for `key`, as the content mod registers it.
    pub fn sound(&self, key: &str) -> Option<&str> {
        self.sounds.get(key).map(String::as_str)
    }
}

pub struct Catalog {
    guns: HashMap<&'static str, Gun>,
}

impl Catalog {
    pub fn get(&self, id: &str) -> Option<&Gun> {
        self.guns.get(id)
    }
}

/// The content mod's item for an ammo id of the pack, as its `tacz/remap.json` has it:
/// `tacz:762x39` -> `elitex:762x39`; the pack's own (`elitex:trs_bull_ammo`) stay.
pub fn ammo_item(ammo: &str) -> String {
    match ammo.split_once(':') {
        Some(("tacz", name)) => format!("elitex:{name}"),
        Some(_) => ammo.to_owned(),
        None => format!("elitex:{ammo}"),
    }
}

/// The sound event the content mod registers for a pack sound path: `elitex:a/b/c` ->
/// `elitex:tacz.a.b.c`. TACZ's own sounds (`tacz:...`) are not in the pack.
pub fn sound_event(path: &str) -> Option<String> {
    let (ns, p) = path.split_once(':').unwrap_or(("elitex", path));
    if ns != "elitex" {
        return None;
    }
    Some(format!("elitex:tacz.{}", p.replace('/', ".")))
}

/// Turns `elitex:gun/uv/ak47` into `elitex:entity/tacz/gun/uv/ak47`.
fn entity_sprite(path: &str) -> Option<String> {
    let (ns, p) = path.split_once(':').unwrap_or(("elitex", path));
    if ns != "elitex" || p.is_empty() {
        return None;
    }
    Some(format!("elitex:entity/tacz/{p}"))
}

/// Turns `elitex:gun/ak47_geo` into `tacz/geo/gun/ak47_geo.json`.
fn geo_res(path: &str) -> Option<String> {
    let (ns, p) = path.split_once(':').unwrap_or(("elitex", path));
    if ns != "elitex" || p.is_empty() {
        return None;
    }
    Some(format!("tacz/geo/{p}.json"))
}

/// Turns `elitex:ak47` into `tacz/animations/ak47.animation.json`.
fn anim_res(path: &str) -> Option<String> {
    let (ns, p) = path.split_once(':').unwrap_or(("elitex", path));
    if ns != "elitex" || p.is_empty() {
        return None;
    }
    Some(format!("tacz/animations/{p}.animation.json"))
}

fn vec3_or(j: &Json, default: [f32; 3]) -> [f32; 3] {
    j.vec3().map(|v| [v[0] as f32, v[1] as f32, v[2] as f32]).unwrap_or(default)
}

fn parse_shell(display: &Json, ammo_item: &str) -> Option<ShellConfig> {
    let sh = display.get("shell");
    if sh.is_null() {
        return None;
    }
    let is_shotgun = ammo_item.ends_with(":12g");
    let is_fury = ammo_item.ends_with(":sig_fury_ammo");
    Some(ShellConfig {
        initial_velocity: vec3_or(sh.get("initial_velocity"), [5.0, 2.0, 1.0]),
        random_velocity: vec3_or(sh.get("random_velocity"), [1.0, 1.0, 0.25]),
        acceleration: vec3_or(sh.get("acceleration"), [0.0, -10.0, 0.0]),
        angular_velocity: vec3_or(sh.get("angular_velocity"), [360.0, -1200.0, 90.0]),
        living_time: (sh.get("living_time").f64_or(1.5) as f32).clamp(0.2, 3.0),
        tint: if is_shotgun { 0xDD3333 } else { 0xFFFFFF },
        geo_resource: if is_fury {
            "tacz/geo/shell/sig_fury_ammo_shell.json"
        } else {
            "tacz/geo/shell/dmr_rifles_shell.json"
        },
        texture_sprite: if is_fury {
            "elitex:entity/tacz/shell/sig_fury_ammo_shell"
        } else {
            "elitex:entity/tacz/shell/dmr_rifles_shell"
        },
    })
}

fn classify_vfx(gun_id: &str, data: &GunData) -> VfxStyle {
    match gun_id {
        "elitex:raygun_bo6" => VfxStyle::RayGun,
        "elitex:ray_gun_mk2" => VfxStyle::RayGunMk2,
        "elitex:wonder_waffle" => VfxStyle::Wunderwaffe,
        "elitex:origin_fire_staff" => VfxStyle::FireStaff,
        "elitex:origin_ice_staff" => VfxStyle::IceStaff,
        "elitex:origin_electric_staff" => VfxStyle::ElectricStaff,
        "elitex:origin_wind_staff" => VfxStyle::WindStaff,
        _ if data.bullet.explosion.is_some() => VfxStyle::Explosive,
        _ if data.bullet.bullet_amount > 1 => VfxStyle::Shotgun,
        _ => VfxStyle::Bullet,
    }
}

pub fn catalog() -> &'static Catalog {
    static CATALOG: OnceLock<Catalog> = OnceLock::new();
    CATALOG.get_or_init(|| {
        let mut guns = HashMap::new();
        for files in GUNS {
            let data = match Json::parse(files.data).map_err(|e| e.to_string()).and_then(|j| GunData::from_json(&j)) {
                Ok(d) => d,
                Err(e) => {
                    crate::elog!("gun {} left out: {e}", files.id);
                    continue;
                }
            };
            let index = Json::parse(files.index).unwrap_or(Json::Null);
            let display = Json::parse(files.display).unwrap_or(Json::Null);
            let sounds = display
                .get("sounds")
                .obj()
                .iter()
                .filter_map(|(k, v)| Some((k.clone(), sound_event(v.str()?)?)))
                .collect();
            let ammo_item = ammo_item(&data.ammo);
            let geo_resource = display.get("model").str().and_then(geo_res);
            let texture_sprite = display.get("texture").str().and_then(entity_sprite);
            let anim_resource = display.get("animation").str().and_then(anim_res);
            let default_anim_resource = display.get("default_animation").str().and_then(anim_res);
            let mf = display.get("muzzle_flash");
            let flash_sprite = mf.get("texture").str().and_then(entity_sprite);
            let flash_scale = mf.get("scale").f64_or(1.0) as f32;
            let thirdperson_scale = vec3_or(
                display.get("transform").get("scale").get("thirdperson"),
                [0.6, 0.6, 0.6],
            );
            let shell = parse_shell(&display, &ammo_item);
            let vfx = classify_vfx(files.id, &data);
            guns.insert(
                files.id,
                Gun {
                    id: files.id,
                    kind: index.get("type").str().unwrap_or("rifle").to_owned(),
                    sounds,
                    iron_zoom: display.get("iron_zoom").f64_or(1.25).max(1.22),
                    ammo_item,
                    geo_resource,
                    texture_sprite,
                    anim_resource,
                    default_anim_resource,
                    flash_sprite,
                    flash_scale,
                    thirdperson_scale,
                    shell,
                    vfx,
                    data,
                },
            );
        }
        crate::elog!("{} guns loaded", guns.len());
        Catalog { guns }
    })
}
