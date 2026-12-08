//! The gun rules of the Elite X Quality Guns port: TACZ gun pack data, the trigger, the magazine
//! and chamber, recoil, spread and the bullet's flight. Plain Rust with no game types, so every rule
//! is tested on its own; the mod's hooks feed it what the game knows.

pub mod anim;
pub mod ballistics;
pub mod geo;
pub mod gun;
pub mod json;
pub mod machine;
pub mod mat;
pub mod math;
pub mod recoil;
pub mod stack;
pub mod trigger;
