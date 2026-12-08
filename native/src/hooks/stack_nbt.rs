//! A gun stack's state in the item's `minecraft:custom_data`, under TACZ's own keys.

use elitex_engine::gun::FireMode;
use elitex_engine::stack::GunStack;
use mod_api::item::item_stack::{Component, ItemStack};
use mod_api::{Compound, Tag};

use super::catalog::Gun;

const AMMO: &str = "GunCurrentAmmoCount";
const BARREL: &str = "HasBulletInBarrel";
const MODE: &str = "GunFireMode";
const EXT_MAG: &str = "ElitexExtMag";

struct CustomData;

impl Component for CustomData {
    type Value = Compound;
    fn id(&self) -> &str {
        "minecraft:custom_data"
    }
    fn decode(&self, value: &Tag) -> Option<Compound> {
        match value {
            Tag::Compound(c) => Some(c.clone()),
            _ => None,
        }
    }
    fn encode(&self, value: Compound) -> Tag {
        Tag::Compound(value)
    }
}

fn int(c: &Compound, key: &str) -> Option<i64> {
    match c.get(&key.into())? {
        Tag::Byte(v) => Some(*v as i64),
        Tag::Short(v) => Some(*v as i64),
        Tag::Int(v) => Some(*v as i64),
        Tag::Long(v) => Some(*v),
        _ => None,
    }
}

/// The stack's gun state; a gun with none yet (fresh from the creative tab or a recipe) is full.
pub fn read(stack: &ItemStack, gun: &Gun) -> GunStack {
    let data = stack.get(&CustomData);
    let Some(c) = data.as_ref().filter(|c| c.get(&AMMO.into()).is_some()) else {
        return GunStack::new_full(&gun.data);
    };
    let fire_mode = match c.get(&MODE.into()) {
        Some(Tag::String(s)) => FireMode::parse(&s.to_string_lossy()).unwrap_or(gun.data.fire_modes[0]),
        _ => gun.data.fire_modes[0],
    };
    let mut s = GunStack {
        ammo: int(c, AMMO).unwrap_or(0).max(0) as u32,
        barrel: int(c, BARREL).unwrap_or(0) != 0,
        fire_mode,
        ext_mag: int(c, EXT_MAG).unwrap_or(0).clamp(0, 3) as u32,
    };
    s.sanitize(&gun.data);
    s
}

/// Writes `state` into the stack's custom data, keeping whatever else is there.
pub fn write(stack: &mut ItemStack, gun: &Gun, state: &GunStack) {
    let mut c = stack.get(&CustomData).unwrap_or_default();
    c.insert(AMMO.into(), Tag::Int(state.ammo as i32));
    c.insert(BARREL.into(), Tag::Byte(state.barrel as i8));
    c.insert(MODE.into(), Tag::String(state.fire_mode.name().into()));
    if state.ext_mag > 0 {
        c.insert(EXT_MAG.into(), Tag::Int(state.ext_mag as i32));
    }
    if let Err(e) = stack.set(&CustomData, c) {
        crate::elog!("could not write the gun state of {}: {e:?}", gun.id);
    }
}
