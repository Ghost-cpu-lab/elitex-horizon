//! TACZ's `default_state_machine.lua`, ported: which animation plays on which track when the gun is
//! drawn, fired, reloaded, inspected, aimed, walked or run with. The overheat and slide states are
//! left out (no Elite X gun overheats or slides); melee and put-away are left for later.

use crate::anim::{Controller, Play};

// Track layout of the Lua script: the static line, then the blending line; gun-kick tracks are
// added on demand after them.
const STATIC_TRACKS: usize = 16;
const BASE: usize = 5;
const BOLT_CAUGHT: usize = 6;
const ADS: usize = 8;
pub const MAIN: usize = 9;
const FIRE_MODE_TRACK: usize = 10;
const SWITCH_MODE_TRACK: usize = 11;
const BLENDING_FIRST: usize = STATIC_TRACKS;
const MOVEMENT: usize = BLENDING_FIRST;
const BLENDING_TRACKS: usize = 10;
const KICK_FIRST: usize = BLENDING_FIRST + BLENDING_TRACKS;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Input {
    Draw,
    Shoot,
    Reload,
    Inspect,
    Bolt,
    FireMode,
    Idle,
    Walk,
    Run,
}

/// What the state machine reads from the game every frame (`GunAnimationStateContext`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Context {
    pub now_ns: i64,
    pub ammo: u32,
    pub max_ammo: u32,
    pub bullet_in_barrel: bool,
    /// Fire mode: 0 = Semi, 1 = Auto, 2 = Burst.
    pub fire_mode: u8,
    /// 0 to 1, as the client's aiming progress.
    pub aim: f32,
    pub on_ground: bool,
    pub input_up: bool,
    pub input_down: bool,
    pub input_side: bool,
    /// Blocks walked, `walkDist` with the partial tick.
    pub walk_dist: f32,
    /// The time left before the gun may fire again, as `getShootCoolDown`.
    pub shoot_cooldown: bool,
    /// True while a reload timer is actively running on the client.
    pub reloading: bool,
    /// True for manual bolt/pump-action guns (shell ejects on bolt instead of shoot).
    pub manual_bolt: bool,
}

impl Context {
    fn no_ammo(&self) -> bool {
        !self.bullet_in_barrel && self.ammo == 0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Main {
    Start,
    Idle,
    Inspect,
    ReloadLoop,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Movement {
    Idle,
    Run,
    Walk,
}

#[derive(Clone, Debug)]
pub struct Machine {
    pub ctl: Controller,
    main: Main,
    bolt_caught: u8,
    movement: Movement,
    run_mode: i32,
    walk_mode: i32,
    walk_anchor: f32,
    aiming: bool,
    aim_seen: f32,
    kick_tracks: usize,
    pending: Vec<Input>,
    reload_loop_empty: bool,
    reload_loop_step: u32,
    pending_shells: u32,
    /// The crosshair hides while inspecting.
    pub hide_crosshair: bool,
}

impl Machine {
    /// `M:initialize` and the entry actions of the starting states.
    pub fn new(mut ctl: Controller, cx: &Context) -> Machine {
        ctl.set_order((0..STATIC_TRACKS).chain(BLENDING_FIRST..BLENDING_FIRST + BLENDING_TRACKS).collect());
        let mut m = Machine {
            ctl,
            main: Main::Start,
            bolt_caught: 0,
            movement: Movement::Idle,
            run_mode: -1,
            walk_mode: -1,
            walk_anchor: 0.0,
            aiming: false,
            aim_seen: 0.0,
            kick_tracks: 0,
            pending: Vec::new(),
            reload_loop_empty: false,
            reload_loop_step: 0,
            pending_shells: 0,
            hide_crosshair: false,
        };
        // base_track_state.entry
        m.run(BASE, "static_idle", false, Play::Loop, 0.0, cx);
        m.ctl.stop(BOLT_CAUGHT);
        // bolt_caught_states.normal.entry
        m.update_bolt_caught(cx);
        m.process(cx);
        m
    }

    /// Drains shell-ejection events triggered since the last frame.
    pub fn take_shells(&mut self) -> u32 {
        std::mem::take(&mut self.pending_shells)
    }

    fn run(&mut self, track: usize, name: &str, blending: bool, play: Play, transition: f32, cx: &Context) {
        self.ctl.run(track, name, play, transition, blending, cx.now_ns);
    }

    pub fn trigger(&mut self, input: Input, cx: &Context) {
        self.pending.push(input);
        self.process(cx);
    }

    fn process(&mut self, cx: &Context) {
        let mut guard = 0;
        while !self.pending.is_empty() && guard < 32 {
            guard += 1;
            let input = self.pending.remove(0);
            self.transition_main(input, cx);
            if input == Input::Shoot {
                self.gun_kick(cx);
            }
            self.transition_movement(input, cx);
        }
    }

    fn reload(&mut self, cx: &Context) -> Main {
        let total = cx.ammo + u32::from(cx.bullet_in_barrel);
        // 1. Exact bullet-count reload (sp_m1903, trs_bull) — not lee (which uses shell/clip loop)
        if !cx.no_ammo() && self.ctl.has("reload_1") && !self.ctl.has("reload_loop_clip") {
            let name = match total {
                0 => "reload_empty",
                1 => "reload_4",
                2 => "reload_3",
                3 => "reload_2",
                4 => "reload_1",
                _ => "gun_check",
            };
            if self.ctl.has(name) {
                self.run(MAIN, name, false, Play::Stop, 0.2, cx);
                return Main::Idle;
            }
        }
        // 2. Dual-wield single-empty reload (`reload_left` when 1 round left)
        if cx.ammo == 1 && self.ctl.has("reload_left") {
            self.run(MAIN, "reload_left", false, Play::Stop, 0.2, cx);
            return Main::Idle;
        }
        // 3. Shell-by-shell / clip-loop reload (benelli_super, eb800, spaz12, lee)
        let is_shell_loop = (!self.ctl.has("reload_empty") && !self.ctl.has("reload_tactical"))
            || self.ctl.has("reload_loop_clip");
        if is_shell_loop {
            let candidates: &[&str] = if cx.no_ammo() {
                &["reload_intro_empty", "reload_start_empty", "reload_loop"]
            } else if cx.bullet_in_barrel && cx.ammo == 0 && self.ctl.has("reload_start_1round") {
                &["reload_start_1round", "reload_start", "reload_intro"]
            } else {
                &["reload_intro", "reload_start", "reload_loop"]
            };
            for &name in candidates {
                if self.ctl.has(name) {
                    self.reload_loop_empty = cx.no_ammo();
                    self.reload_loop_step = 0;
                    if cx.no_ammo() {
                        self.pending_shells = self.pending_shells.saturating_add(1);
                    }
                    self.run(MAIN, name, false, Play::Hold, 0.2, cx);
                    return Main::ReloadLoop;
                }
            }
        }
        // 4. Standard TACZ tactical / empty reload
        let name = if cx.no_ammo() { "reload_empty" } else { "reload_tactical" };
        self.run(MAIN, name, false, Play::Stop, 0.2, cx);
        Main::Idle
    }

    fn apply_static_fire_mode(&mut self, cx: &Context) {
        let static_name = match cx.fire_mode {
            1 => "static_auto",
            2 => "static_burst",
            _ => "static_semi",
        };
        if self.ctl.has(static_name) {
            self.run(FIRE_MODE_TRACK, static_name, true, Play::Hold, 0.0, cx);
        }
    }

    fn switch_fire_mode(&mut self, cx: &Context) {
        let switch_candidates: &[&str] = match cx.fire_mode {
            1 => &["switch_auto", "swtich_auto", "select_auto"],
            2 => &["switch_burst", "swtich_burst"],
            _ => &["switch_semi", "swtich_semi", "select_semi"],
        };
        for &name in switch_candidates {
            if self.ctl.has(name) {
                self.run(SWITCH_MODE_TRACK, name, false, Play::Stop, 0.0, cx);
                break;
            }
        }
        self.apply_static_fire_mode(cx);
    }

    /// The main track's transition: the side effects run first, then the old state's exit
    /// action, then the new state's entry action, as TACZ's state machine orders them.
    fn transition_main(&mut self, input: Input, cx: &Context) {
        let next = match self.main {
            Main::Start => {
                if input == Input::Draw {
                    self.run(MAIN, "draw", false, Play::Stop, 0.0, cx);
                    self.apply_static_fire_mode(cx);
                    Some(Main::Idle)
                } else {
                    None
                }
            }
            Main::Idle => self.idle_next(input, cx),
            Main::Inspect => {
                if input == Input::Shoot || input == Input::FireMode || cx.aim > 0.0 {
                    self.ctl.stop(MAIN);
                    Some(Main::Idle)
                } else {
                    self.idle_next(input, cx)
                }
            }
            Main::ReloadLoop => {
                if input == Input::Shoot {
                    self.finish_reload_loop(cx);
                    Some(Main::Idle)
                } else {
                    None
                }
            }
        };
        if let Some(n) = next {
            if self.main == Main::Inspect {
                self.exit_inspect();
            }
            if n == Main::Inspect {
                self.hide_crosshair = true;
            }
            self.main = n;
        }
    }

    fn finish_reload_loop(&mut self, cx: &Context) {
        for name in ["reload_end", "reload_finish"] {
            if self.ctl.has(name) {
                self.run(MAIN, name, false, Play::Stop, 0.2, cx);
                return;
            }
        }
        self.ctl.stop(MAIN);
    }

    /// `main_track_states.idle.transition`.
    fn idle_next(&mut self, input: Input, cx: &Context) -> Option<Main> {
        match input {
            Input::Reload => {
                self.ctl.stop(SWITCH_MODE_TRACK);
                Some(self.reload(cx))
            }
            Input::Shoot => {
                self.ctl.stop(SWITCH_MODE_TRACK);
                Some(Main::Idle)
            }
            Input::Bolt => {
                let clip = if cx.aim < 0.5 && self.ctl.has("rapid_bolt") { "rapid_bolt" } else { "bolt" };
                self.run(MAIN, clip, false, Play::Stop, 0.2, cx);
                self.pending_shells = self.pending_shells.saturating_add(1);
                Some(Main::Idle)
            }
            Input::FireMode => {
                self.switch_fire_mode(cx);
                Some(Main::Idle)
            }
            Input::Inspect if cx.aim < 1.0 => {
                self.ctl.stop(SWITCH_MODE_TRACK);
                let name = if cx.no_ammo() {
                    "inspect_empty"
                } else if cx.bullet_in_barrel && cx.ammo == 0 && self.ctl.has("inspect_01") {
                    "inspect_01"
                } else {
                    "inspect"
                };
                self.run(MAIN, name, false, Play::Stop, 0.2, cx);
                Some(Main::Inspect)
            }
            _ => None,
        }
    }

    fn exit_inspect(&mut self) {
        self.ctl.stop(MAIN);
        self.hide_crosshair = false;
    }

    fn gun_kick(&mut self, cx: &Context) {
        let mut track = None;
        for k in 0..self.kick_tracks {
            let t = KICK_FIRST + k;
            if self.ctl.runner(t).is_none_or(|r| r.is_stopped()) {
                track = Some(t);
                break;
            }
        }
        let track = track.unwrap_or_else(|| {
            let t = KICK_FIRST + self.kick_tracks;
            self.kick_tracks += 1;
            // Gun kick updates between the static and the blending lines.
            let mut order: Vec<usize> = (0..STATIC_TRACKS).collect();
            order.extend(KICK_FIRST..KICK_FIRST + self.kick_tracks);
            order.extend(BLENDING_FIRST..BLENDING_FIRST + BLENDING_TRACKS);
            self.ctl.set_order(order);
            t
        });
        let total = cx.ammo + u32::from(cx.bullet_in_barrel);
        let clip = if self.ctl.has("shoot_left") && self.ctl.has("shoot_right") {
            if cx.fire_mode == 2 {
                if cx.ammo == 1 { "shoot_right" } else { "shoot" }
            } else if cx.ammo % 2 == 0 {
                "shoot_left"
            } else {
                "shoot_right"
            }
        } else if total <= 1 && self.ctl.has("shoot_last") {
            "shoot_last"
        } else {
            "shoot"
        };
        self.run(track, clip, true, Play::Stop, 0.0, cx);
        if !cx.manual_bolt || cx.fire_mode == 2 {
            self.pending_shells = self.pending_shells.saturating_add(1);
        }
    }

    fn enter_movement(&mut self, next: Movement, cx: &Context) {
        // exit actions
        match self.movement {
            Movement::Run => self.run(MOVEMENT, "run_end", true, Play::Hold, 0.3, cx),
            Movement::Walk => self.run(MOVEMENT, "idle", true, Play::Hold, 0.4, cx),
            Movement::Idle => {}
        }
        self.movement = next;
        // entry actions
        match next {
            Movement::Run => {
                self.run_mode = -1;
                self.run(MOVEMENT, "run_start", true, Play::Hold, 0.2, cx);
            }
            Movement::Walk => self.walk_mode = -1,
            Movement::Idle => {}
        }
    }

    fn transition_movement(&mut self, input: Input, cx: &Context) {
        let main_stopped = self.ctl.is_stopped(MAIN);
        let next = match (self.movement, input) {
            (Movement::Idle, Input::Run) => Some(if main_stopped { Movement::Run } else { Movement::Walk }),
            (Movement::Idle, Input::Walk) => Some(Movement::Walk),
            (Movement::Run, Input::Idle) => Some(Movement::Idle),
            (Movement::Run, _) if input == Input::Walk || !main_stopped => Some(Movement::Walk),
            (Movement::Walk, Input::Idle) => Some(Movement::Idle),
            (Movement::Walk, Input::Run) if main_stopped => Some(Movement::Run),
            _ => None,
        };
        if let Some(n) = next {
            self.enter_movement(n, cx);
        }
    }

    fn update_bolt_caught(&mut self, cx: &Context) {
        let desired: u8 = if cx.no_ammo() {
            2
        } else if cx.ammo == 1 && self.ctl.has("static_bolt_caught_left") {
            1
        } else {
            0
        };
        if desired != self.bolt_caught {
            self.bolt_caught = desired;
            match desired {
                2 => self.run(BOLT_CAUGHT, "static_bolt_caught", false, Play::Loop, 0.0, cx),
                1 => self.run(BOLT_CAUGHT, "static_bolt_caught_left", false, Play::Loop, 0.0, cx),
                _ => {
                    self.ctl.stop(BOLT_CAUGHT);
                    if self.ctl.has("static_ammo_display") {
                        self.run(BOLT_CAUGHT, "static_ammo_display", false, Play::Stop, 0.0, cx);
                    }
                }
            }
        }
        // LMG ammo belt display (m249x, mgr338): scrub `static_ammo_display` by remaining rounds
        if self.bolt_caught == 0 && self.ctl.has("static_ammo_display") {
            if self.ctl.playing(BOLT_CAUGHT) != Some("static_ammo_display") {
                self.run(BOLT_CAUGHT, "static_ammo_display", false, Play::Stop, 0.0, cx);
            }
            let p = if cx.ammo < 9 {
                0.1 + (8u32.saturating_sub(cx.ammo)) as f32 * 0.5
            } else {
                0.1
            };
            self.ctl.set_progress(BOLT_CAUGHT, p, false);
        }
    }

    fn walk_dist(&self, cx: &Context) -> f32 {
        cx.walk_dist - self.walk_anchor
    }

    /// The states' update actions, once a frame before the animations update.
    pub fn update(&mut self, cx: &Context) {
        self.update_bolt_caught(cx);
        // main_track_states.inspect.update
        if self.main == Main::Inspect && self.ctl.is_stopped(MAIN) {
            self.exit_inspect();
            self.main = Main::Idle;
        }
        // main_track_states.reload (shell-by-shell / clip loop)
        if self.main == Main::ReloadLoop {
            if !cx.reloading {
                self.finish_reload_loop(cx);
                self.main = Main::Idle;
            } else if self.ctl.is_holding(MAIN) || self.ctl.is_stopped(MAIN) {
                let clip = if self.ctl.has("reload_loop_clip") {
                    let missing = cx.max_ammo.saturating_sub(cx.ammo);
                    if missing >= 5 && self.reload_loop_step == 0 {
                        if self.reload_loop_empty && self.ctl.has("reload_loop_clip_empty") {
                            "reload_loop_clip_empty"
                        } else {
                            "reload_loop_clip"
                        }
                    } else if self.reload_loop_empty && self.ctl.has("reload_loop_empty") {
                        "reload_loop_empty"
                    } else {
                        "reload_loop"
                    }
                } else if self.ctl.has("reload_loop2") {
                    match self.reload_loop_step % 3 {
                        1 => "reload_loop2",
                        2 if self.ctl.has("reload_loop3") => "reload_loop3",
                        _ => "reload_loop",
                    }
                } else {
                    "reload_loop"
                };
                self.reload_loop_step = self.reload_loop_step.wrapping_add(1);
                self.run(MAIN, clip, false, Play::Hold, 0.0, cx);
            }
        }
        match self.movement {
            Movement::Idle => {
                if self.ctl.is_stopped(MOVEMENT) || self.ctl.is_holding(MOVEMENT) {
                    self.run(MOVEMENT, "idle", true, Play::Loop, 0.0, cx);
                }
            }
            Movement::Run => {
                if self.ctl.is_holding(MOVEMENT) {
                    self.run(MOVEMENT, "run", true, Play::Loop, 0.2, cx);
                    self.run_mode = 0;
                    self.walk_anchor = cx.walk_dist;
                }
                if self.run_mode != -1 {
                    if !cx.on_ground {
                        if self.run_mode != 1 {
                            self.run_mode = 1;
                            self.run(MOVEMENT, "run_hold", true, Play::Loop, 0.6, cx);
                        }
                    } else {
                        if self.run_mode != 0 {
                            self.run_mode = 0;
                            self.run(MOVEMENT, "run", true, Play::Loop, 0.2, cx);
                        }
                        self.ctl.set_progress(MOVEMENT, self.walk_dist(cx).rem_euclid(2.0) / 2.0, true);
                    }
                }
            }
            Movement::Walk => {
                let (mode, name, transition) = if cx.shoot_cooldown {
                    (0, "idle", 0.3)
                } else if !cx.on_ground {
                    (0, "idle", 0.6)
                } else if cx.aim > 0.5 {
                    (1, "walk_aiming", 0.3)
                } else if cx.input_up {
                    (2, "walk_forward", 0.4)
                } else if cx.input_down {
                    (3, "walk_backward", 0.4)
                } else if cx.input_side {
                    (4, "walk_sideway", 0.4)
                } else {
                    (self.walk_mode, "", 0.0)
                };
                if mode != self.walk_mode {
                    self.walk_mode = mode;
                    self.run(MOVEMENT, name, true, Play::Loop, transition, cx);
                    if mode >= 2 {
                        self.walk_anchor = cx.walk_dist;
                    }
                }
                if (1..=4).contains(&self.walk_mode) {
                    self.ctl.set_progress(MOVEMENT, self.walk_dist(cx).rem_euclid(2.0) / 2.0, true);
                }
            }
        }
        self.update_ads(cx);
        self.process(cx);
    }

    /// `ADS_states`: aim_start, aim and aim_end, for the guns that have them.
    fn update_ads(&mut self, cx: &Context) {
        let main_stopped = self.ctl.is_stopped(MAIN);
        if !self.aiming {
            if (cx.aim > self.aim_seen || cx.aim == 1.0) && main_stopped {
                self.aiming = true;
                self.run(ADS, "aim_start", false, Play::Hold, 0.2, cx);
            } else {
                self.aim_seen = cx.aim;
            }
        } else {
            if self.ctl.is_holding(ADS) && self.ctl.playing(ADS) == Some("aim_start") {
                self.run(ADS, "aim", false, Play::Hold, 0.2, cx);
            }
            if cx.aim < self.aim_seen || !main_stopped {
                self.aiming = false;
                self.run(ADS, "aim_end", false, Play::Stop, 0.2, cx);
                self.ctl.set_progress(ADS, 1.0 - cx.aim, true);
            } else {
                self.aim_seen = cx.aim;
            }
        }
    }

    pub fn is_inspecting(&self) -> bool {
        self.main == Main::Inspect
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::anim::{AnimSet, Clip, Pose};
    use crate::geo::Geo;
    use crate::json::Json;

    const GEO: &str = r#"{"minecraft:geometry":[{"description":{"texture_width":16,"texture_height":16},
      "bones":[{"name":"root","pivot":[0,0,0]},{"name":"gun","parent":"root","pivot":[0,0,0]}]}]}"#;

    fn clip(name: &str, len: f32) -> String {
        format!(r#""{name}":{{"bones":{{"gun":{{"position":{{"0.0":[0,0,0],"{len}":[0,0,0]}}}}}}}}"#)
    }

    fn machine() -> (Machine, Context) {
        let geo = Geo::parse(&Json::parse(GEO).unwrap()).unwrap();
        let names = [("static_idle", 1.0), ("draw", 0.5), ("shoot", 0.2), ("reload_empty", 2.0), ("reload_tactical", 1.5), ("inspect", 3.0), ("idle", 1.0), ("walk_forward", 1.0), ("run_start", 0.3), ("run", 1.0), ("run_end", 0.3)];
        let body: Vec<String> = names.iter().map(|(n, l)| clip(n, *l)).collect();
        let text = format!(r#"{{"animations":{{{}}}}}"#, body.join(","));
        let set = AnimSet::new(Clip::parse_file(&Json::parse(&text).unwrap()), Vec::new(), &geo);
        let cx = Context { ammo: 30, bullet_in_barrel: true, on_ground: true, ..Context::default() };
        (Machine::new(Controller::new(set), &cx), cx)
    }

    fn step(m: &mut Machine, cx: &mut Context, ms: i64) {
        cx.now_ns += ms * 1_000_000;
        m.update(cx);
        let mut pose = Pose::new(2);
        m.ctl.update(cx.now_ns, &mut pose);
    }

    #[test]
    fn draw_then_reload_picks_the_kind() {
        let (mut m, mut cx) = machine();
        m.trigger(Input::Draw, &cx);
        assert_eq!(m.ctl.playing(MAIN), Some("draw"));
        step(&mut m, &mut cx, 600);
        assert!(m.ctl.is_stopped(MAIN));
        cx.ammo = 0;
        cx.bullet_in_barrel = false;
        m.trigger(Input::Reload, &cx);
        assert_eq!(m.ctl.playing(MAIN), Some("reload_empty"));
    }

    #[test]
    fn shooting_kicks_on_a_fresh_blended_track() {
        let (mut m, mut cx) = machine();
        m.trigger(Input::Draw, &cx);
        m.trigger(Input::Shoot, &cx);
        m.trigger(Input::Shoot, &cx);
        assert_eq!(m.ctl.playing(KICK_FIRST), Some("shoot"));
        assert_eq!(m.ctl.playing(KICK_FIRST + 1), Some("shoot"));
        step(&mut m, &mut cx, 300);
        step(&mut m, &mut cx, 10);
        m.trigger(Input::Shoot, &cx);
        assert_eq!(m.kick_tracks, 2);
    }

    #[test]
    fn walking_and_running() {
        let (mut m, mut cx) = machine();
        m.trigger(Input::Draw, &cx);
        step(&mut m, &mut cx, 600);
        assert_eq!(m.ctl.playing(MOVEMENT), Some("idle"));
        cx.input_up = true;
        m.trigger(Input::Walk, &cx);
        step(&mut m, &mut cx, 16);
        assert_eq!(m.ctl.playing(MOVEMENT), Some("walk_forward"));
        m.trigger(Input::Run, &cx);
        assert_eq!(m.ctl.playing(MOVEMENT), Some("run_start"));
        step(&mut m, &mut cx, 400);
        step(&mut m, &mut cx, 16);
        assert_eq!(m.ctl.playing(MOVEMENT), Some("run"));
        m.trigger(Input::Idle, &cx);
        assert_eq!(m.ctl.playing(MOVEMENT), Some("run_end"));
    }

    #[test]
    fn inspect_stops_when_aiming() {
        let (mut m, mut cx) = machine();
        m.trigger(Input::Draw, &cx);
        step(&mut m, &mut cx, 600);
        m.trigger(Input::Inspect, &cx);
        assert!(m.is_inspecting());
        cx.aim = 0.3;
        m.trigger(Input::Idle, &cx);
        assert!(!m.is_inspecting());
        assert!(m.ctl.is_stopped(MAIN) || m.ctl.runner(MAIN).is_some_and(|r| r.is_stopped()));
    }
}
