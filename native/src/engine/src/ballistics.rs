//! Where a shot goes and what it hits: spread, TACZ's kinetic bullet flight (speed, gravity,
//! friction, life), piercing, head shots and the damage each hit deals.
//!
//! The server traces each bullet's whole flight the tick it is fired, segment by segment, against
//! the world it is given ([`World`]): a bullet at 340 blocks a second crosses 17 blocks a tick, so
//! what it would have hit tick by tick is what it hits here.

use crate::gun::GunData;
use crate::math::{self, Rng, V3};

/// Spread directions for one shot: one per pellet, each the look direction pushed off by
/// vanilla's `triangle(0, 0.0172275 * inaccuracy)` on every axis, as `Projectile.shoot` does.
pub fn pellet_directions(data: &GunData, look: V3, inaccuracy: f64, rng: &mut Rng) -> Vec<V3> {
    let look = math::normalize(look);
    let dev = 0.0172275 * inaccuracy.max(0.0);
    (0..data.bullet.bullet_amount)
        .map(|_| math::normalize([look[0] + rng.triangle(0.0, dev), look[1] + rng.triangle(0.0, dev), look[2] + rng.triangle(0.0, dev)]))
        .collect()
}

/// Blocks per tick along `dir` at the gun's bullet speed.
pub fn muzzle_velocity(data: &GunData, dir: V3) -> V3 {
    math::scale(math::normalize(dir), data.bullet.speed / 20.0)
}

/// One tick of a bullet's flight.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Segment {
    pub from: V3,
    pub to: V3,
    pub tick: u32,
}

/// The bullet's path, a segment a tick for its life (at most `max_ticks`, and never past
/// `max_distance` blocks from the muzzle): it moves, then loses `friction` of its speed and
/// `gravity` of its vertical speed.
pub fn flight(data: &GunData, origin: V3, velocity: V3, max_ticks: u32, max_distance: f64) -> Vec<Segment> {
    let life_ticks = ((data.bullet.life * 20.0).ceil().max(1.0) as u32).min(max_ticks);
    let mut out = Vec::with_capacity(life_ticks as usize);
    let mut pos = origin;
    let mut v = velocity;
    for tick in 0..life_ticks {
        let next = math::add(pos, v);
        out.push(Segment { from: pos, to: next, tick });
        if math::distance(next, origin) > max_distance || math::length(v) < 1e-4 {
            break;
        }
        pos = next;
        v = math::scale(v, 1.0 - data.bullet.friction.clamp(0.0, 1.0));
        // Scale gravity to 35% so ADS shots stay flat and predictable across normal Minecraft combat ranges (15-50m).
        v[1] -= data.bullet.gravity * 0.35;
    }
    out
}

/// An entity a segment passes through.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EntityHit {
    pub id: u32,
    /// Where the segment enters the entity's box.
    pub point: V3,
    pub head: bool,
}

/// What a bullet can hit, as the server's level answers it.
pub trait World {
    /// Where the segment first hits a block, if it does.
    fn clip_block(&mut self, from: V3, to: V3) -> Option<V3>;
    /// The entities the segment passes through, nearest first, the shooter left out.
    fn entities_on(&mut self, from: V3, to: V3) -> Vec<EntityHit>;
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Impact {
    Entity {
        id: u32,
        point: V3,
        /// Blocks from the muzzle.
        distance: f64,
        head: bool,
        damage: Damage,
    },
    Block {
        point: V3,
    },
}

/// A hit's damage, split as TACZ splits it: armour reduces `normal`, `armor_piercing` ignores it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Damage {
    pub normal: f64,
    pub armor_piercing: f64,
}

impl Damage {
    pub fn total(&self) -> f64 {
        self.normal + self.armor_piercing
    }
}

/// The damage of a hit `distance` blocks from the muzzle; `modifier` scales it (attachments).
pub fn hit_damage(data: &GunData, distance: f64, head: bool, modifier: f64) -> Damage {
    let mut d = data.damage_at(distance) * modifier;
    if head {
        d *= data.bullet.head_shot_multiplier;
    }
    let ap = d * data.bullet.armor_ignore;
    Damage { normal: d - ap, armor_piercing: ap }
}

/// Follows one bullet: every entity it passes through until it has pierced `pierce` of them, and
/// the block that stops it. Each entity is hit once.
pub fn trace(data: &GunData, origin: V3, velocity: V3, world: &mut dyn World, max_ticks: u32, max_distance: f64, damage_modifier: f64) -> Vec<Impact> {
    let mut impacts = Vec::new();
    let mut pierced = 0u32;
    let mut seen: Vec<u32> = Vec::new();
    for seg in flight(data, origin, velocity, max_ticks, max_distance) {
        let block = world.clip_block(seg.from, seg.to);
        let end = block.unwrap_or(seg.to);
        let reach = math::distance(seg.from, end);
        for hit in world.entities_on(seg.from, end) {
            if seen.contains(&hit.id) || math::distance(seg.from, hit.point) > reach + 1e-9 {
                continue;
            }
            seen.push(hit.id);
            let distance = math::distance(origin, hit.point);
            impacts.push(Impact::Entity { id: hit.id, point: hit.point, distance, head: hit.head, damage: hit_damage(data, distance, hit.head, damage_modifier) });
            pierced += 1;
            if pierced >= data.bullet.pierce {
                return impacts;
            }
        }
        if let Some(point) = block {
            impacts.push(Impact::Block { point });
            return impacts;
        }
    }
    impacts
}

/// Where the segment `from -> to` enters the box `min..max`, as a fraction of the segment.
pub fn segment_box(from: V3, to: V3, min: V3, max: V3) -> Option<f64> {
    let d = math::sub(to, from);
    let mut t0: f64 = 0.0;
    let mut t1: f64 = 1.0;
    for a in 0..3 {
        if d[a].abs() < 1e-12 {
            if from[a] < min[a] || from[a] > max[a] {
                return None;
            }
            continue;
        }
        let inv = 1.0 / d[a];
        let (mut near, mut far) = ((min[a] - from[a]) * inv, (max[a] - from[a]) * inv);
        if near > far {
            std::mem::swap(&mut near, &mut far);
        }
        t0 = t0.max(near);
        t1 = t1.min(far);
        if t0 > t1 {
            return None;
        }
    }
    Some(t0)
}

/// Whether a hit at height `y` is a head shot on an entity whose feet are at `feet_y`, eyes
/// `eye_height` above them and box `height` tall: the band from a little under the eyes to the top.
pub fn is_head_shot(y: f64, feet_y: f64, eye_height: f64, height: f64) -> bool {
    let size = (height / 1.8).clamp(0.4, 3.0);
    y >= feet_y + eye_height - 0.25 * size && y <= feet_y + height.max(eye_height) + 0.05
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::json::Json;

    fn gun(extra: &str) -> GunData {
        GunData::from_json(&Json::parse(&format!(r#"{{"ammo": "x:y", "bullet": {{ {extra} }} }}"#)).unwrap()).unwrap()
    }

    /// A flat world: a wall at x = `wall`, boxes for entities.
    struct Test {
        wall: f64,
        boxes: Vec<(u32, V3, V3)>,
    }

    impl World for Test {
        fn clip_block(&mut self, from: V3, to: V3) -> Option<V3> {
            if to[0] >= self.wall && from[0] < self.wall {
                let t = (self.wall - from[0]) / (to[0] - from[0]);
                Some(math::add(from, math::scale(math::sub(to, from), t)))
            } else {
                None
            }
        }
        fn entities_on(&mut self, from: V3, to: V3) -> Vec<EntityHit> {
            let mut hits: Vec<(f64, EntityHit)> = self
                .boxes
                .iter()
                .filter_map(|&(id, min, max)| {
                    let t = segment_box(from, to, min, max)?;
                    let point = math::add(from, math::scale(math::sub(to, from), t));
                    Some((t, EntityHit { id, point, head: is_head_shot(point[1], min[1], 1.62, max[1] - min[1]) }))
                })
                .collect();
            hits.sort_by(|a, b| a.0.total_cmp(&b.0));
            hits.into_iter().map(|(_, h)| h).collect()
        }
    }

    fn zombie(id: u32, x: f64) -> (u32, V3, V3) {
        (id, [x - 0.3, 0.0, -0.3], [x + 0.3, 1.95, 0.3])
    }

    #[test]
    fn a_bullet_flies_drops_and_slows() {
        let g = gun(r#""speed": 340, "gravity": 0.05, "friction": 0.01, "life": 1"#);
        let segs = flight(&g, [0.0; 3], muzzle_velocity(&g, [1.0, 0.0, 0.0]), 1000, 1e9);
        assert_eq!(segs.len(), 20);
        assert!((segs[0].to[0] - 17.0).abs() < 1e-9);
        // It falls and each tick covers less ground.
        assert!(segs[19].to[1] < segs[5].to[1]);
        assert!(segs[19].to[0] - segs[19].from[0] < 17.0);
    }

    #[test]
    fn pierce_goes_through_that_many() {
        let g = gun(r#""speed": 340, "pierce": 2, "damage": 5"#);
        let mut w = Test { wall: 100.0, boxes: vec![zombie(1, 5.0), zombie(2, 8.0), zombie(3, 11.0)] };
        let hits = trace(&g, [0.0, 1.0, 0.0], muzzle_velocity(&g, [1.0, 0.0, 0.0]), &mut w, 100, 300.0, 1.0);
        let ids: Vec<u32> = hits.iter().filter_map(|h| if let Impact::Entity { id, .. } = h { Some(*id) } else { None }).collect();
        assert_eq!(ids, vec![1, 2]);
    }

    #[test]
    fn a_wall_stops_it_before_what_is_behind() {
        let g = gun(r#""speed": 340, "pierce": 5"#);
        let mut w = Test { wall: 6.0, boxes: vec![zombie(1, 5.0), zombie(2, 8.0)] };
        let hits = trace(&g, [0.0, 1.0, 0.0], muzzle_velocity(&g, [1.0, 0.0, 0.0]), &mut w, 100, 300.0, 1.0);
        assert_eq!(hits.len(), 2);
        assert!(matches!(hits[0], Impact::Entity { id: 1, .. }));
        assert!(matches!(hits[1], Impact::Block { point } if (point[0] - 6.0).abs() < 1e-9));
    }

    #[test]
    fn head_shots_and_armour_split() {
        let g = gun(r#""damage": 10, "extra_damage": {"armor_ignore": 0.3, "head_shot_multiplier": 2}"#);
        let body = hit_damage(&g, 5.0, false, 1.0);
        assert!((body.normal - 7.0).abs() < 1e-9 && (body.armor_piercing - 3.0).abs() < 1e-9);
        assert!((hit_damage(&g, 5.0, true, 1.0).total() - 20.0).abs() < 1e-9);
        // Eyes at 1.62 on a 1.95 zombie: 1.8 is the head, 1.0 the body.
        assert!(is_head_shot(1.8, 0.0, 1.62, 1.95));
        assert!(!is_head_shot(1.0, 0.0, 1.62, 1.95));
    }

    #[test]
    fn spread_grows_with_inaccuracy_and_pellets_count() {
        let g = GunData::from_json(&Json::parse(r#"{"ammo": "x:y", "bullet": {"bullet_amount": 16}}"#).unwrap()).unwrap();
        let mut rng = Rng::new(5);
        let tight = pellet_directions(&g, [0.0, 0.0, 1.0], 0.15, &mut rng);
        let wide = pellet_directions(&g, [0.0, 0.0, 1.0], 7.0, &mut rng);
        assert_eq!(tight.len(), 16);
        let angle = |v: &Vec<V3>| v.iter().map(|d| d[2].clamp(-1.0, 1.0).acos()).fold(0.0, f64::max);
        assert!(angle(&tight) < angle(&wide));
        assert!(angle(&wide) < 0.3);
    }

    #[test]
    fn segment_box_entry() {
        let t = segment_box([0.0, 0.5, 0.5], [10.0, 0.5, 0.5], [4.0, 0.0, 0.0], [5.0, 1.0, 1.0]).unwrap();
        assert!((t - 0.4).abs() < 1e-12);
        assert!(segment_box([0.0, 2.0, 0.5], [10.0, 2.0, 0.5], [4.0, 0.0, 0.0], [5.0, 1.0, 1.0]).is_none());
    }
}
