//! A gun's data, read from a TACZ gun pack's `data/<ns>/data/guns/<id>_data.json` as the pack wrote it.
//!
//! Field names and defaults follow TACZ's `GunData` so the pack's files work unchanged.

use crate::json::Json;

/// How a gun chambers its rounds (`bolt`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bolt {
    /// Fires from the open bolt: no round waits in the chamber, the magazine is everything.
    OpenBolt,
    /// A round waits in the chamber: a tactical reload holds one more than the magazine.
    ClosedBolt,
    /// Each shot needs the bolt worked by hand before the next (`bolt_action_time`).
    ManualAction,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FireMode {
    Semi,
    Auto,
    Burst,
}

impl FireMode {
    pub fn parse(s: &str) -> Option<FireMode> {
        match s.trim().to_ascii_lowercase().as_str() {
            "semi" => Some(FireMode::Semi),
            "auto" => Some(FireMode::Auto),
            "burst" => Some(FireMode::Burst),
            _ => None,
        }
    }

    /// The name TACZ saves in `GunFireMode`.
    pub fn name(self) -> &'static str {
        match self {
            FireMode::Semi => "SEMI",
            FireMode::Auto => "AUTO",
            FireMode::Burst => "BURST",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Burst {
    /// Holding the trigger fires burst after burst.
    pub continuous_shoot: bool,
    pub count: u32,
    /// Rounds per minute inside one burst.
    pub bpm: f64,
    /// Seconds between the end of one burst and the start of the next.
    pub min_interval: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Explosion {
    pub explode: bool,
    pub damage: f64,
    pub radius: f64,
    pub knockback: bool,
    pub destroy_block: bool,
    /// Seconds after the hit.
    pub delay: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Bullet {
    /// Seconds before an unspent bullet disappears.
    pub life: f64,
    /// Pellets per shot (a shotgun's 16).
    pub bullet_amount: u32,
    pub damage: f64,
    pub tracer_count_interval: i32,
    pub armor_ignore: f64,
    pub head_shot_multiplier: f64,
    /// `(up to distance, damage)`, nearest first; `f64::INFINITY` for "infinite".
    pub damage_adjust: Vec<(f64, f64)>,
    /// Blocks per second.
    pub speed: f64,
    /// Blocks per tick squared, taken off the vertical speed each tick.
    pub gravity: f64,
    pub knockback: f64,
    /// Fraction of the speed lost each tick.
    pub friction: f64,
    pub ignite: bool,
    /// Seconds an ignited entity burns.
    pub ignite_entity_time: f64,
    /// How many entities one bullet goes through (1: stops in the first).
    pub pierce: u32,
    pub explosion: Option<Explosion>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Reload {
    /// Seconds into a reload when the rounds go in: (empty, tactical).
    pub feed: (f64, f64),
    /// Seconds a reload lasts: (empty, tactical).
    pub cooldown: (f64, f64),
}

/// One recoil key frame: at `time` seconds the camera offset is a value drawn from `min..=max` degrees.
#[derive(Clone, Debug, PartialEq)]
pub struct RecoilKey {
    pub time: f64,
    pub min: f64,
    pub max: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Inaccuracy {
    pub stand: f64,
    pub moving: f64,
    pub sneak: f64,
    pub lie: f64,
    pub aim: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Melee {
    pub distance: f64,
    pub cooldown: f64,
    pub damage: f64,
    pub knockback: f64,
    pub range_angle: f64,
    pub prep: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct GunData {
    pub ammo: String,
    pub ammo_amount: u32,
    /// Magazine sizes with extended magazine levels 1, 2 and 3 fitted.
    pub extended_mag_ammo_amount: Vec<u32>,
    pub bolt: Bolt,
    pub rpm: f64,
    pub bullet: Bullet,
    pub reload: Reload,
    pub draw_time: f64,
    pub put_away_time: f64,
    pub aim_time: f64,
    pub sprint_time: f64,
    pub bolt_action_time: f64,
    pub fire_modes: Vec<FireMode>,
    pub burst: Burst,
    pub recoil_pitch: Vec<RecoilKey>,
    pub recoil_yaw: Vec<RecoilKey>,
    pub inaccuracy: Inaccuracy,
    pub melee: Option<Melee>,
    pub weight: f64,
    pub crawl_recoil_multiplier: f64,
    pub allow_aim_during_reload: bool,
    pub allow_attachment_types: Vec<String>,
    /// The pack's logic script (`elitex:pump_action_logic`), if any.
    pub script: Option<String>,
    pub script_param: Vec<(String, f64)>,
}

fn recoil_keys(v: &Json) -> Vec<RecoilKey> {
    let mut keys: Vec<RecoilKey> = v
        .arr()
        .iter()
        .filter_map(|k| {
            let time = k.get("time").f64()?;
            let value = k.get("value");
            let (min, max) = match value {
                Json::Arr(a) if a.len() >= 2 => (a[0].f64()?, a[1].f64()?),
                Json::Arr(a) if a.len() == 1 => (a[0].f64()?, a[0].f64()?),
                other => {
                    let x = other.f64()?;
                    (x, x)
                }
            };
            Some(RecoilKey { time, min: min.min(max), max: min.max(max) })
        })
        .collect();
    keys.sort_by(|a, b| a.time.total_cmp(&b.time));
    keys
}

fn distance(v: &Json) -> Option<f64> {
    match v {
        Json::Str(s) if s.eq_ignore_ascii_case("infinite") || s.eq_ignore_ascii_case("infinity") => Some(f64::INFINITY),
        other => other.f64(),
    }
}

impl GunData {
    pub fn from_json(v: &Json) -> Result<GunData, String> {
        if !matches!(v, Json::Obj(_)) {
            return Err("gun data is not an object".into());
        }
        let ammo = v.get("ammo").str().ok_or("gun data has no ammo")?.to_owned();
        let bolt = match v.get("bolt").str().unwrap_or("closed_bolt") {
            "open_bolt" => Bolt::OpenBolt,
            "manual_action" => Bolt::ManualAction,
            _ => Bolt::ClosedBolt,
        };
        let b = v.get("bullet");
        let extra = b.get("extra_damage");
        let mut damage_adjust: Vec<(f64, f64)> = extra
            .get("damage_adjust")
            .arr()
            .iter()
            .filter_map(|p| Some((distance(p.get("distance"))?, p.get("damage").f64()?)))
            .collect();
        damage_adjust.sort_by(|a, b| a.0.total_cmp(&b.0));
        let explosion = match b.get("explosion") {
            Json::Obj(_) => {
                let e = b.get("explosion");
                Some(Explosion {
                    explode: e.get("explode").bool_or(true),
                    damage: e.get("damage").f64_or(0.0),
                    radius: e.get("radius").f64_or(0.0),
                    knockback: e.get("knockback").bool_or(true),
                    destroy_block: e.get("destroy_block").bool_or(false),
                    delay: e.get("delay").f64_or(0.0),
                })
            }
            _ => None,
        };
        let bullet = Bullet {
            life: b.get("life").f64_or(10.0),
            bullet_amount: b.get("bullet_amount").f64_or(1.0).max(1.0) as u32,
            damage: b.get("damage").f64_or(5.0),
            tracer_count_interval: b.get("tracer_count_interval").f64_or(-1.0) as i32,
            armor_ignore: extra.get("armor_ignore").f64_or(0.0).clamp(0.0, 1.0),
            head_shot_multiplier: extra.get("head_shot_multiplier").f64_or(1.0),
            damage_adjust,
            speed: b.get("speed").f64_or(5.0).max(0.0),
            gravity: b.get("gravity").f64_or(0.0),
            knockback: b.get("knockback").f64_or(0.0),
            friction: b.get("friction").f64_or(0.01),
            ignite: b.get("ignite").bool_or(false),
            ignite_entity_time: b.get("ignite_entity_time").f64_or(2.0),
            pierce: b.get("pierce").f64_or(1.0).max(1.0) as u32,
            explosion,
        };
        let r = v.get("reload");
        let reload = Reload {
            feed: (r.get("feed").get("empty").f64_or(2.0), r.get("feed").get("tactical").f64_or(1.5)),
            cooldown: (r.get("cooldown").get("empty").f64_or(2.5), r.get("cooldown").get("tactical").f64_or(2.0)),
        };
        let mut fire_modes: Vec<FireMode> = v.get("fire_mode").arr().iter().filter_map(|m| m.str().and_then(FireMode::parse)).collect();
        fire_modes.dedup();
        if fire_modes.is_empty() {
            fire_modes.push(FireMode::Semi);
        }
        let bd = v.get("burst_data");
        let burst = Burst {
            continuous_shoot: bd.get("continuous_shoot").bool_or(false),
            count: bd.get("count").f64_or(3.0).max(1.0) as u32,
            bpm: bd.get("bpm").f64_or(200.0).max(1.0),
            min_interval: bd.get("min_interval").f64_or(1.0).max(0.0),
        };
        let inacc = v.get("inaccuracy");
        let inaccuracy = Inaccuracy {
            stand: inacc.get("stand").f64_or(5.0),
            moving: inacc.get("move").f64_or(5.75),
            sneak: inacc.get("sneak").f64_or(3.5),
            lie: inacc.get("lie").f64_or(2.5),
            aim: inacc.get("aim").f64_or(0.15),
        };
        let melee = match v.get("melee") {
            Json::Obj(_) => {
                let m = v.get("melee");
                let d = m.get("default");
                Some(Melee {
                    distance: d.get("distance").f64().or(m.get("distance").f64()).unwrap_or(1.0),
                    cooldown: m.get("cooldown").f64_or(0.7).max(d.get("cooldown").f64_or(0.0)),
                    damage: d.get("damage").f64_or(4.0),
                    knockback: d.get("knockback").f64_or(0.0),
                    range_angle: d.get("range_angle").f64_or(30.0),
                    prep: d.get("prep").f64_or(0.1),
                })
            }
            _ => None,
        };
        let allow_aim_during_reload = v.get("allow_aim_during_reload").bool_or(b.get("allow_aim_during_reload").bool_or(false));
        Ok(GunData {
            ammo,
            ammo_amount: v.get("ammo_amount").f64_or(30.0).max(0.0) as u32,
            extended_mag_ammo_amount: v.get("extended_mag_ammo_amount").arr().iter().filter_map(|n| n.f64().map(|x| x.max(0.0) as u32)).collect(),
            bolt,
            rpm: v.get("rpm").f64_or(300.0).max(1.0),
            bullet,
            reload,
            draw_time: v.get("draw_time").f64_or(0.35).max(0.0),
            put_away_time: v.get("put_away_time").f64_or(0.4).max(0.0),
            aim_time: v.get("aim_time").f64_or(0.2).max(0.0),
            sprint_time: v.get("sprint_time").f64_or(0.3).max(0.0),
            bolt_action_time: v.get("bolt_action_time").f64_or(0.0).max(0.0),
            fire_modes,
            burst,
            recoil_pitch: recoil_keys(v.get("recoil").get("pitch")),
            recoil_yaw: recoil_keys(v.get("recoil").get("yaw")),
            inaccuracy,
            melee,
            weight: v.get("weight").f64_or(0.0),
            crawl_recoil_multiplier: v.get("crawl_recoil_multiplier").f64_or(0.5),
            allow_aim_during_reload,
            allow_attachment_types: v.get("allow_attachment_types").arr().iter().filter_map(|s| s.str().map(str::to_owned)).collect(),
            script: v.get("script").str().map(str::to_owned),
            script_param: v.get("script_param").obj().iter().filter_map(|(k, x)| Some((k.clone(), x.f64()?))).collect(),
        })
    }

    /// Seconds between two shots at the gun's rpm.
    pub fn shoot_interval(&self) -> f64 {
        60.0 / self.rpm
    }

    /// Magazine size with an extended magazine of `level` (0 for none) fitted.
    pub fn magazine_size(&self, level: u32) -> u32 {
        if level == 0 {
            return self.ammo_amount;
        }
        self.extended_mag_ammo_amount.get(level as usize - 1).copied().unwrap_or(self.ammo_amount)
    }

    pub fn script_param(&self, name: &str) -> Option<f64> {
        self.script_param.iter().find(|(k, _)| k == name).map(|(_, v)| *v)
    }

    /// The damage a hit deals `distance` blocks from the muzzle, before the head shot multiplier:
    /// the first `damage_adjust` pair that reaches that far, or `damage` past them all.
    pub fn damage_at(&self, distance: f64) -> f64 {
        self.bullet.damage_adjust.iter().find(|(d, _)| distance <= *d).map(|(_, dmg)| *dmg).unwrap_or(self.bullet.damage)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const AK: &str = r#"{
      "ammo": "tacz:762x39", "ammo_amount": 30, "bolt": "closed_bolt", "rpm": 650,
      "bullet": { "life": 2.8, "bullet_amount": 1, "damage": 7 , "tracer_count_interval": 0,
        "extra_damage": { "armor_ignore": 0.3, "head_shot_multiplier": 1.5,
          "damage_adjust": [ {"distance": 25, "damage": 9}, {"distance": 50, "damage": 8.5},
            {"distance": "infinite", "damage": 5.5} ] },
        "speed": 340, "gravity": 0.0245, "knockback": 0, "friction": 0.01, "ignite": false, "pierce": 2 },
      "reload": { "type": "magazine", "feed": { "empty": 2.15, "tactical": 1.58 }, "cooldown": { "empty": 2.82, "tactical": 2.52 } },
      "draw_time": 0.7, "put_away_time": 0.5, "aim_time": 0.1, "sprint_time": 0.1,
      "fire_mode": [ "auto", "semi" ],
      "burst_data": { "continuous_shoot": true, "count": 3, "bpm": 900, "min_interval": 0.3 },
      "recoil": { "pitch": [ {"time": 0.15, "value": [0.72, 0.82]}, {"time": 0, "value": [0.7, 0.8]} ],
                  "yaw": [ {"time": 0, "value": [-0.28, 0.28]} ] },
      "inaccuracy": { "stand": 7, "move": 5.75, "sneak": 3.5, "lie": 2.5, "aim": 0.15 },
      "melee": { "distance": 1, "cooldown": 0.7, "default": { "distance": 3, "damage": 13, "knockback": 0.5, "range_angle": 40, "prep": 0.1 } },
    }"#;

    #[test]
    fn reads_an_ak() {
        let g = GunData::from_json(&Json::parse(AK).unwrap()).unwrap();
        assert_eq!(g.ammo, "tacz:762x39");
        assert_eq!(g.bolt, Bolt::ClosedBolt);
        assert_eq!(g.fire_modes, vec![FireMode::Auto, FireMode::Semi]);
        assert!((g.shoot_interval() - 60.0 / 650.0).abs() < 1e-12);
        assert_eq!(g.bullet.pierce, 2);
        assert_eq!(g.reload.feed, (2.15, 1.58));
        // Key frames come sorted by time.
        assert_eq!(g.recoil_pitch[0].time, 0.0);
        assert_eq!(g.melee.as_ref().unwrap().damage, 13.0);
    }

    #[test]
    fn damage_falls_off_by_distance() {
        let g = GunData::from_json(&Json::parse(AK).unwrap()).unwrap();
        assert_eq!(g.damage_at(10.0), 9.0);
        assert_eq!(g.damage_at(25.0), 9.0);
        assert_eq!(g.damage_at(25.1), 8.5);
        assert_eq!(g.damage_at(500.0), 5.5);
    }

    #[test]
    fn defaults_fill_missing_fields() {
        let g = GunData::from_json(&Json::parse(r#"{"ammo": "x:y"}"#).unwrap()).unwrap();
        assert_eq!(g.fire_modes, vec![FireMode::Semi]);
        assert_eq!(g.bullet.bullet_amount, 1);
        assert_eq!(g.damage_at(3.0), g.bullet.damage);
        assert!(g.melee.is_none());
    }

    #[test]
    fn extended_magazines() {
        let g = GunData::from_json(&Json::parse(r#"{"ammo": "x:y", "ammo_amount": 20, "extended_mag_ammo_amount": [30, 40, 60]}"#).unwrap()).unwrap();
        assert_eq!(g.magazine_size(0), 20);
        assert_eq!(g.magazine_size(2), 40);
        assert_eq!(g.magazine_size(9), 20);
    }
}

#[cfg(test)]
mod pack_tests {
    use super::*;

    /// Every gun of the Elite X pack parses, when the extracted pack is on this machine.
    #[test]
    fn every_pack_gun_parses() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../../unpacked/assets/elitex/custom/elitex_quality_guns/data/elitex/data/guns");
        let Ok(entries) = std::fs::read_dir(&dir) else {
            eprintln!("pack not extracted at {}: skipped", dir.display());
            return;
        };
        let mut n = 0;
        for e in entries {
            let path = e.unwrap().path();
            let text = std::fs::read_to_string(&path).unwrap();
            let json = Json::parse(&text).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
            let g = GunData::from_json(&json).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
            assert!(g.rpm > 0.0 && g.ammo_amount > 0, "{}", path.display());
            n += 1;
        }
        assert_eq!(n, 47);
    }
}
