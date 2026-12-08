//! What a gun stack holds (its rounds, chamber and fire mode) and how shooting, working the bolt
//! and reloading change it. The same rules run on the server, which owns the stack, and on the
//! client, which predicts it.

use crate::gun::{Bolt, FireMode, GunData};

/// The stack's state, as TACZ saves it in the item's custom data.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GunStack {
    /// Rounds in the magazine (`GunCurrentAmmoCount`).
    pub ammo: u32,
    /// A round in the chamber (`HasBulletInBarrel`); always false for an open bolt.
    pub barrel: bool,
    /// `GunFireMode`.
    pub fire_mode: FireMode,
    /// Extended magazine level, 0 for none.
    pub ext_mag: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReloadKind {
    /// Nothing left: the longer reload that also chambers a round.
    Empty,
    /// Rounds left: swap the magazine.
    Tactical,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fire {
    Fired,
    /// A manual action needs its bolt worked first.
    NeedsBolt,
    Empty,
}

impl GunStack {
    /// A fresh gun as crafted: a full magazine and, for a closed or manual bolt, a chambered round.
    pub fn new_full(data: &GunData) -> GunStack {
        let mut s = GunStack { ammo: data.ammo_amount, barrel: false, fire_mode: data.fire_modes[0], ext_mag: 0 };
        if data.bolt != Bolt::OpenBolt && s.ammo > 0 {
            s.ammo -= 1;
            s.barrel = true;
        }
        s
    }

    pub fn empty(data: &GunData) -> GunStack {
        GunStack { ammo: 0, barrel: false, fire_mode: data.fire_modes[0], ext_mag: 0 }
    }

    /// Rounds the gun holds, chamber included: what the HUD shows.
    pub fn total(&self) -> u32 {
        self.ammo + self.barrel as u32
    }

    pub fn can_fire(&self, data: &GunData) -> Fire {
        match data.bolt {
            Bolt::OpenBolt if self.ammo > 0 => Fire::Fired,
            Bolt::OpenBolt => Fire::Empty,
            _ if self.barrel => Fire::Fired,
            Bolt::ManualAction if self.ammo > 0 => Fire::NeedsBolt,
            _ => Fire::Empty,
        }
    }

    /// Fires one round if the gun can: the open bolt takes it from the magazine, the closed bolt
    /// fires the chamber and chambers the next, a manual action leaves its chamber empty.
    pub fn fire(&mut self, data: &GunData) -> Fire {
        let answer = self.can_fire(data);
        if answer != Fire::Fired {
            return answer;
        }
        match data.bolt {
            Bolt::OpenBolt => self.ammo -= 1,
            Bolt::ClosedBolt => {
                self.barrel = false;
                if self.ammo > 0 {
                    self.ammo -= 1;
                    self.barrel = true;
                }
            }
            Bolt::ManualAction => self.barrel = false,
        }
        Fire::Fired
    }

    /// Works a manual action's bolt: chambers a round from the magazine. False if there was nothing
    /// to do.
    pub fn work_bolt(&mut self, data: &GunData) -> bool {
        if data.bolt == Bolt::OpenBolt || self.barrel || self.ammo == 0 {
            return false;
        }
        self.ammo -= 1;
        self.barrel = true;
        true
    }

    pub fn magazine_size(&self, data: &GunData) -> u32 {
        data.magazine_size(self.ext_mag)
    }

    pub fn reload_kind(&self, data: &GunData) -> ReloadKind {
        let empty = match data.bolt {
            Bolt::OpenBolt => self.ammo == 0,
            _ => !self.barrel,
        };
        if empty { ReloadKind::Empty } else { ReloadKind::Tactical }
    }

    /// Rounds a reload would put in the magazine.
    pub fn needed(&self, data: &GunData) -> u32 {
        self.magazine_size(data).saturating_sub(self.ammo)
    }

    pub fn can_reload(&self, data: &GunData) -> bool {
        self.needed(data) > 0 || (data.bolt != Bolt::OpenBolt && !self.barrel && self.ammo > 0)
    }

    /// The feed moment of a reload: puts up to `available` rounds in and, for a closed or manual
    /// bolt with an empty chamber, chambers one. Returns how many rounds it took from `available`.
    pub fn feed(&mut self, data: &GunData, available: u32) -> u32 {
        let take = self.needed(data).min(available);
        self.ammo += take;
        if data.bolt != Bolt::OpenBolt && !self.barrel && self.ammo > 0 {
            self.ammo -= 1;
            self.barrel = true;
        }
        take
    }

    /// Puts one round in, as a tube or a stripper clip loads round by round. Returns whether it did.
    pub fn feed_one(&mut self, data: &GunData) -> bool {
        if self.needed(data) == 0 {
            return false;
        }
        self.ammo += 1;
        if data.bolt != Bolt::OpenBolt && !self.barrel {
            self.ammo -= 1;
            self.barrel = true;
        }
        true
    }

    /// The next fire mode the gun allows, after the current one.
    pub fn next_fire_mode(&mut self, data: &GunData) -> FireMode {
        let modes = &data.fire_modes;
        let i = modes.iter().position(|m| *m == self.fire_mode).map_or(0, |i| (i + 1) % modes.len());
        self.fire_mode = modes[i];
        self.fire_mode
    }

    /// Keeps the stack within what the gun allows, as a stack from another version or a hacked
    /// client could break: a fire mode the gun lacks, more rounds than the magazine.
    pub fn sanitize(&mut self, data: &GunData) {
        if !data.fire_modes.contains(&self.fire_mode) {
            self.fire_mode = data.fire_modes[0];
        }
        self.ammo = self.ammo.min(self.magazine_size(data));
        if data.bolt == Bolt::OpenBolt && self.barrel {
            self.barrel = false;
            self.ammo = (self.ammo + 1).min(self.magazine_size(data));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::json::Json;

    fn gun(bolt: &str) -> GunData {
        GunData::from_json(&Json::parse(&format!(r#"{{"ammo": "x:y", "ammo_amount": 5, "bolt": "{bolt}", "fire_mode": ["semi", "auto", "burst"]}}"#)).unwrap()).unwrap()
    }

    #[test]
    fn closed_bolt_holds_one_more_after_a_tactical_reload() {
        let g = gun("closed_bolt");
        let mut s = GunStack::new_full(&g);
        assert_eq!((s.ammo, s.barrel, s.total()), (4, true, 5));
        assert_eq!(s.fire(&g), Fire::Fired);
        assert_eq!(s.total(), 4);
        assert_eq!(s.reload_kind(&g), ReloadKind::Tactical);
        assert_eq!(s.feed(&g, 100), 2);
        assert_eq!(s.total(), 6);
    }

    #[test]
    fn closed_bolt_empty_reload_chambers_a_round() {
        let g = gun("closed_bolt");
        let mut s = GunStack::new_full(&g);
        while s.fire(&g) == Fire::Fired {}
        assert_eq!(s.total(), 0);
        assert_eq!(s.reload_kind(&g), ReloadKind::Empty);
        assert_eq!(s.feed(&g, 100), 5);
        assert_eq!((s.ammo, s.barrel), (4, true));
    }

    #[test]
    fn reload_takes_only_what_is_available() {
        let g = gun("closed_bolt");
        let mut s = GunStack::empty(&g);
        assert_eq!(s.feed(&g, 2), 2);
        assert_eq!(s.total(), 2);
        assert_eq!(s.feed(&g, 0), 0);
    }

    #[test]
    fn open_bolt_never_chambers() {
        let g = gun("open_bolt");
        let mut s = GunStack::new_full(&g);
        assert_eq!((s.ammo, s.barrel), (5, false));
        for _ in 0..5 {
            assert_eq!(s.fire(&g), Fire::Fired);
        }
        assert_eq!(s.fire(&g), Fire::Empty);
        assert_eq!(s.feed(&g, 9), 5);
        assert_eq!(s.total(), 5);
    }

    #[test]
    fn manual_action_needs_the_bolt_between_shots() {
        let g = gun("manual_action");
        let mut s = GunStack::new_full(&g);
        assert_eq!(s.fire(&g), Fire::Fired);
        assert_eq!(s.fire(&g), Fire::NeedsBolt);
        assert!(s.work_bolt(&g));
        assert!(!s.work_bolt(&g));
        assert_eq!(s.fire(&g), Fire::Fired);
    }

    #[test]
    fn round_by_round_loading() {
        let g = gun("closed_bolt");
        let mut s = GunStack::empty(&g);
        assert!(s.feed_one(&g));
        assert_eq!((s.ammo, s.barrel), (0, true));
        for _ in 0..5 {
            assert!(s.feed_one(&g));
        }
        assert!(!s.feed_one(&g));
        assert_eq!(s.total(), 6);
    }

    #[test]
    fn fire_modes_cycle_and_sanitize() {
        let g = gun("closed_bolt");
        let mut s = GunStack::new_full(&g);
        assert_eq!(s.next_fire_mode(&g), FireMode::Auto);
        assert_eq!(s.next_fire_mode(&g), FireMode::Burst);
        assert_eq!(s.next_fire_mode(&g), FireMode::Semi);
        s.ammo = 99;
        s.sanitize(&g);
        assert_eq!(s.ammo, 5);
    }
}
