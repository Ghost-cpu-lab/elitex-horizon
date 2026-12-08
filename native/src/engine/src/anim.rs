//! Bedrock animations as TACZ plays them: keyframes read as `Animations.createAnimationFromBedrock`
//! reads them, sampled as `CustomInterpolator` samples them, and run on tracks as
//! `AnimationController` and `ObjectAnimationRunner` run them, transitions included. Time is kept in
//! whole nanoseconds, as TACZ keeps it, so "holding" and "stopped" mean exactly what they mean there.

use std::collections::HashMap;
use std::sync::Arc;

use crate::geo::Geo;
use crate::json::Json;
use crate::mat::{q_blend, q_euler, q_slerp, q_to_euler, Quat, V3f, QUAT_ID};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Translation,
    Rotation,
    Scale,
}

/// What a channel moves once it is bound to a model.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    None,
    Bone(usize),
    /// The additional magazine: shown while an animation keys it.
    ExtraMag(usize),
    Camera,
    Constraint,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Key {
    time: f32,
    pre: V3f,
    post: V3f,
    catmull: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Channel {
    pub bone: String,
    pub kind: Kind,
    pub target: Target,
    keys: Vec<Key>,
}

impl Channel {
    pub fn end(&self) -> f32 {
        self.keys.last().map_or(0.0, |k| k.time)
    }

    /// `ObjectAnimationChannel.getResult` through `CustomInterpolator`: translation in blocks,
    /// rotation as Euler angles in radians, scale as factors.
    pub fn sample(&self, t: f32) -> V3f {
        let keys = &self.keys;
        let n = keys.len();
        if n == 0 {
            return if self.kind == Kind::Scale { [1.0; 3] } else { [0.0; 3] };
        }
        let from = match keys.binary_search_by(|k| k.time.partial_cmp(&t).unwrap_or(std::cmp::Ordering::Less)) {
            Ok(i) => i,
            Err(i) => i.saturating_sub(1),
        };
        let to = (from + 1).min(n - 1);
        let alpha = if t <= keys[0].time {
            0.0
        } else if t >= keys[n - 1].time {
            1.0
        } else {
            (t - keys[from].time) / (keys[from + 1].time - keys[from].time)
        };
        if keys[from].catmull || keys[to].catmull {
            if n == 1 {
                return if alpha > 0.0 { keys[0].post } else { keys[0].pre };
            }
            let prev = if from == 0 { 0 } else { from - 1 };
            let next = if to == n - 1 { n - 1 } else { to + 1 };
            // TACZ reads the previous key's post value and the other three keys' pre values.
            let y = [keys[prev].post, keys[from].pre, keys[to].pre, keys[next].pre];
            return [0, 1, 2].map(|i| spline([y[0][i], y[1][i], y[2][i], y[3][i]], alpha));
        }
        if from == to {
            return if alpha > 0.0 { keys[to].post } else { keys[to].pre };
        }
        let (a, b) = (keys[from].post, keys[to].pre);
        [0, 1, 2].map(|i| a[i] * (1.0 - alpha) + b[i] * alpha)
    }
}

/// `MathUtil.splineCurve` with TACZ's fixed tension.
fn spline(y: [f32; 4], alpha: f32) -> f32 {
    let v0 = (y[2] - y[0]) * 0.5;
    let v1 = (y[3] - y[1]) * 0.5;
    let t2 = alpha * alpha;
    let t3 = alpha * t2;
    let h1 = 2.0 * t3 - 3.0 * t2 + 1.0;
    let h2 = -2.0 * t3 + 3.0 * t2;
    let h3 = t3 - 2.0 * t2 + alpha;
    let h4 = t3 - t2;
    h1 * y[1] + h2 * y[2] + h3 * v0 + h4 * v1
}

#[derive(Clone, Debug, PartialEq)]
pub struct Clip {
    pub name: String,
    pub channels: Vec<Channel>,
    /// `ObjectAnimation.getMaxEndTimeS`: the last keyframe of any channel or sound.
    pub end: f32,
    pub sounds: Vec<(f32, String)>,
}

impl Clip {
    /// Every animation of a Bedrock animation file.
    pub fn parse_file(json: &Json) -> Vec<Clip> {
        json.get("animations").obj().iter().map(|(name, a)| Clip::parse(name, a)).collect()
    }

    fn parse(name: &str, a: &Json) -> Clip {
        let mut channels = Vec::new();
        for (bone, b) in a.get("bones").obj() {
            for (field, kind) in [("position", Kind::Translation), ("rotation", Kind::Rotation), ("scale", Kind::Scale)] {
                let v = b.get(field);
                if v.is_null() {
                    continue;
                }
                let keys = parse_keys(v, kind);
                if !keys.is_empty() {
                    channels.push(Channel { bone: bone.clone(), kind, target: Target::None, keys });
                }
            }
        }
        let mut sounds = Vec::new();
        for (time, s) in a.get("sound_effects").obj() {
            let Ok(t) = time.parse::<f32>() else { continue };
            let effect = s.get("effect").str().or_else(|| s.arr().first().and_then(|e| e.get("effect").str()));
            if let Some(e) = effect {
                sounds.push((t, e.to_owned()));
            }
        }
        sounds.sort_by(|a, b| a.0.total_cmp(&b.0));
        let end = channels.iter().map(Channel::end).chain(sounds.iter().map(|s| s.0)).fold(0.0f32, f32::max);
        Clip { name: name.to_owned(), channels, end, sounds }
    }

    /// Points each channel at what it moves in `geo`, as `BedrockGunModel.supplyListeners` does:
    /// bones the model lacks move nothing, `camera` and `constraint` feed their own objects.
    pub fn bind(&mut self, geo: &Geo) {
        for c in &mut self.channels {
            c.target = match geo.find(&c.bone) {
                None => Target::None,
                Some(i) if c.bone == "camera" => if c.kind == Kind::Rotation { Target::Camera } else { Target::Bone(i) },
                Some(i) if c.bone == "constraint" => if c.kind == Kind::Scale { Target::Bone(i) } else { Target::Constraint },
                Some(i) if c.bone == "additional_magazine" => Target::ExtraMag(i),
                Some(i) => Target::Bone(i),
            };
        }
    }
}

fn number(j: &Json) -> f32 {
    j.f64().unwrap_or(0.0) as f32
}

fn vector(j: &Json) -> Option<V3f> {
    let a = j.arr();
    if a.len() < 3 {
        return None;
    }
    // Molang strings read as zero, as TACZ reads them.
    Some([number(&a[0]), number(&a[1]), number(&a[2])])
}

fn parse_keys(v: &Json, kind: Kind) -> Vec<Key> {
    let convert = |x: V3f| -> V3f {
        match kind {
            Kind::Translation => x.map(|c| c / 16.0),
            Kind::Rotation => x.map(f32::to_radians),
            Kind::Scale => x,
        }
    };
    let single = |x: V3f| vec![Key { time: 0.0, pre: convert(x), post: convert(x), catmull: false }];
    if let Some(n) = v.f64() {
        let n = n as f32;
        return single([n; 3]);
    }
    if v.str().is_some() {
        return Vec::new();
    }
    if let Some(x) = vector(v) {
        return single(x);
    }
    let mut keys = Vec::new();
    for (time, k) in v.obj() {
        // A time that is Molang makes TACZ drop the whole channel.
        let Ok(t) = time.trim().parse::<f32>() else { return Vec::new() };
        let key = if let Some(x) = vector(k) {
            Key { time: t, pre: convert(x), post: convert(x), catmull: false }
        } else {
            let pre = vector(k.get("pre"));
            let post = vector(k.get("post"));
            let (pre, post) = match (pre, post) {
                (Some(a), Some(b)) => (a, b),
                (Some(a), None) | (None, Some(a)) => (a, a),
                (None, None) => match vector(k.get("vector")) {
                    Some(a) => (a, a),
                    None => continue,
                },
            };
            let catmull = k.get("lerp_mode").str().is_some_and(|m| m.eq_ignore_ascii_case("catmullrom"));
            Key { time: t, pre: convert(pre), post: convert(post), catmull }
        };
        keys.push(key);
    }
    keys.sort_by(|a, b| a.time.total_cmp(&b.time));
    keys
}

/// A gun's animations by name: its own file's, then the pack default's where the gun has none
/// (`providePrototypeIfAbsent`).
#[derive(Clone, Debug, Default)]
pub struct AnimSet {
    pub clips: HashMap<String, Arc<Clip>>,
}

impl AnimSet {
    pub fn new(own: Vec<Clip>, defaults: Vec<Clip>, geo: &Geo) -> AnimSet {
        let mut clips = HashMap::new();
        for mut c in own.into_iter().chain(defaults) {
            if clips.contains_key(&c.name) {
                continue;
            }
            c.bind(geo);
            clips.insert(c.name.clone(), Arc::new(c));
        }
        AnimSet { clips }
    }

    pub fn has(&self, name: &str) -> bool {
        self.clips.contains_key(name)
    }
}

/// What the animations did to the model this frame. Reset before every update.
#[derive(Clone, Debug, PartialEq)]
pub struct Pose {
    /// Per bone: added offset in blocks (y already flipped), added rotation, scale.
    pub offset: Vec<V3f>,
    pub rot: Vec<Quat>,
    pub scale: Vec<V3f>,
    pub extra_mag_visible: bool,
    pub camera: Quat,
    /// The constraint object's translation (texels) and rotation (degrees) limits.
    pub constraint_t: V3f,
    pub constraint_r: V3f,
}

impl Pose {
    pub fn new(bones: usize) -> Pose {
        Pose {
            offset: vec![[0.0; 3]; bones],
            rot: vec![QUAT_ID; bones],
            scale: vec![[1.0; 3]; bones],
            extra_mag_visible: false,
            camera: QUAT_ID,
            constraint_t: [0.0; 3],
            constraint_r: [0.0; 3],
        }
    }

    pub fn reset(&mut self) {
        let n = self.offset.len();
        *self = Pose::new(n);
    }

    /// One listener update: what `Model*Listener`, `CameraRotateListener` and the constraint
    /// listeners do with a channel's value.
    fn apply(&mut self, target: Target, kind: Kind, value: Value, blend: bool) {
        match target {
            Target::None => {}
            Target::Bone(i) | Target::ExtraMag(i) => {
                if matches!(target, Target::ExtraMag(_)) {
                    self.extra_mag_visible = true;
                }
                match kind {
                    Kind::Translation => {
                        let v = value.v3();
                        let o = [v[0], -v[1], v[2]];
                        self.offset[i] = if blend { [self.offset[i][0] + o[0], self.offset[i][1] + o[1], self.offset[i][2] + o[2]] } else { o };
                    }
                    Kind::Rotation => {
                        let mut e = value.euler();
                        if blend {
                            let cur = q_to_euler(self.rot[i]);
                            e = [e[0] + cur[0], e[1] + cur[1], e[2] + cur[2]];
                        }
                        self.rot[i] = q_euler(e[0], e[1], e[2]);
                    }
                    Kind::Scale => {
                        let v = value.v3();
                        self.scale[i] = if blend { [self.scale[i][0] * v[0], self.scale[i][1] * v[1], self.scale[i][2] * v[2]] } else { v };
                    }
                }
            }
            Target::Camera => {
                let e = value.euler();
                let q = q_euler(e[0], e[1], -e[2]);
                self.camera = if blend { q_blend(self.camera, q) } else { q };
            }
            Target::Constraint => match kind {
                Kind::Rotation => {
                    let e = value.euler().map(|a| a.to_degrees().abs());
                    self.constraint_r = if blend { max3(self.constraint_r, e) } else { e };
                }
                Kind::Translation => {
                    let v = value.v3().map(|a| (a * 16.0).abs());
                    self.constraint_t = if blend { max3(self.constraint_t, v) } else { v };
                }
                Kind::Scale => {}
            },
        }
    }
}

fn max3(a: V3f, b: V3f) -> V3f {
    [a[0].max(b[0]), a[1].max(b[1]), a[2].max(b[2])]
}

/// A channel's value: three numbers, or a quaternion while a rotation is mid-transition.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Value {
    V(V3f),
    Q(Quat),
}

impl Value {
    fn v3(self) -> V3f {
        match self {
            Value::V(v) => v,
            Value::Q(q) => [q[0], q[1], q[2]],
        }
    }

    fn euler(self) -> V3f {
        match self {
            Value::V(v) => v,
            Value::Q(q) => q_to_euler(q),
        }
    }

    fn quat(self) -> Quat {
        match self {
            Value::V(v) => q_euler(v[0], v[1], v[2]),
            Value::Q(q) => q,
        }
    }
}

fn lerp_value(kind: Kind, from: Value, to: Value, p: f32) -> Value {
    match kind {
        Kind::Rotation => Value::Q(q_slerp(from.quat(), to.quat(), p)),
        _ => {
            let (a, b) = (from.v3(), to.v3());
            Value::V([0, 1, 2].map(|i| a[i] * (1.0 - p) + b[i] * p))
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Play {
    /// `PLAY_ONCE_HOLD`: stays on its last frame.
    Hold,
    /// `PLAY_ONCE_STOP`: lets go of the model at its end.
    Stop,
    Loop,
}

fn ease(x: f64) -> f32 {
    (1.0 - (1.0 - x).powi(4)) as f32
}

#[derive(Clone, Debug)]
struct TransFrom {
    bone: String,
    target: Target,
    kind: Kind,
    to_channel: usize,
    start: Value,
}

#[derive(Clone, Debug)]
struct TransRecover {
    bone: String,
    target: Target,
    kind: Kind,
    start: Value,
}

/// `ObjectAnimationRunner`.
#[derive(Clone, Debug)]
pub struct Runner {
    clip: Arc<Clip>,
    play: Play,
    end_ns: i64,
    running: bool,
    pausing: bool,
    last_ns: i64,
    progress_ns: i64,
    /// Channels a transition into this runner is easing in: they wait for it.
    skip: Vec<bool>,
    transitioning: bool,
    transition_to: Option<Box<Runner>>,
    transition_ns: i64,
    transition_progress_ns: i64,
    /// Channels transitioning into `transition_to`.
    from: Vec<TransFrom>,
    /// Channels the new animation lacks, easing smoothly back to rest.
    recover: Vec<TransRecover>,
}

impl Runner {
    fn new(clip: Arc<Clip>, play: Play, now_ns: i64) -> Runner {
        let end_ns = (clip.end as f64 * 1e9) as i64;
        let n = clip.channels.len();
        Runner {
            clip,
            play,
            end_ns,
            running: true,
            pausing: false,
            last_ns: now_ns,
            progress_ns: 0,
            skip: vec![false; n],
            transitioning: false,
            transition_to: None,
            transition_ns: 0,
            transition_progress_ns: 0,
            from: Vec::new(),
            recover: Vec::new(),
        }
    }

    pub fn clip(&self) -> &Clip {
        &self.clip
    }

    pub fn is_holding(&self) -> bool {
        self.progress_ns == self.end_ns + 1
    }

    pub fn is_stopped(&self) -> bool {
        self.progress_ns == self.end_ns + 2
    }

    pub fn is_running(&self) -> bool {
        self.running
    }

    pub fn progress(&self) -> f32 {
        self.progress_ns as f32 / 1e9
    }

    fn hold(&mut self) {
        self.progress_ns = self.end_ns + 1;
        self.running = false;
    }

    fn stop(&mut self) {
        self.progress_ns = self.end_ns + 2;
        self.running = false;
    }

    fn value(&self, channel: usize) -> Value {
        let c = &self.clip.channels[channel];
        let v = c.sample(self.progress_ns as f32 / 1e9);
        if c.kind == Kind::Rotation {
            Value::Q(q_euler(v[0], v[1], v[2]))
        } else {
            Value::V(v)
        }
    }

    fn find_channel(to: &Runner, bone: &str, kind: Kind) -> Option<usize> {
        to.clip.channels.iter().position(|o| o.bone == bone && o.kind == kind)
    }

    fn rest_value(kind: Kind) -> Value {
        match kind {
            Kind::Translation => Value::V([0.0; 3]),
            Kind::Rotation => Value::Q(QUAT_ID),
            Kind::Scale => Value::V([1.0; 3]),
        }
    }

    fn transition(&mut self, mut to: Runner, ns: i64, now_ns: i64) {
        self.last_ns = now_ns;
        if self.transition_to.is_none() {
            self.running = false;
            self.from.clear();
            self.recover.clear();
            for i in 0..self.clip.channels.len() {
                let c = &self.clip.channels[i];
                let v = self.value(i);
                match Self::find_channel(&to, &c.bone, c.kind) {
                    Some(j) => {
                        self.from.push(TransFrom { bone: c.bone.clone(), target: c.target, kind: c.kind, to_channel: j, start: v });
                        to.skip[j] = true;
                    }
                    None => self.recover.push(TransRecover { bone: c.bone.clone(), target: c.target, kind: c.kind, start: v }),
                }
            }
            self.transition_to = Some(Box::new(to));
        } else if self.transitioning {
            let mid = self.transition_to.take().expect("transitioning without a target");
            let p = ease(self.transition_progress_ns as f64 / self.transition_ns.max(1) as f64);
            let mut from = Vec::new();
            let mut recover = Vec::new();
            for f in &self.from {
                let now = mid.value(f.to_channel);
                let v = lerp_value(f.kind, f.start, now, p);
                match Self::find_channel(&to, &f.bone, f.kind) {
                    Some(k) => {
                        from.push(TransFrom { bone: f.bone.clone(), target: f.target, kind: f.kind, to_channel: k, start: v });
                        to.skip[k] = true;
                    }
                    None => recover.push(TransRecover { bone: f.bone.clone(), target: f.target, kind: f.kind, start: v }),
                }
            }
            if self.play != Play::Stop {
                for r in &self.recover {
                    let v = lerp_value(r.kind, r.start, Self::rest_value(r.kind), p);
                    match Self::find_channel(&to, &r.bone, r.kind) {
                        Some(k) if !to.skip[k] => {
                            from.push(TransFrom { bone: r.bone.clone(), target: r.target, kind: r.kind, to_channel: k, start: v });
                            to.skip[k] = true;
                        }
                        None => recover.push(TransRecover { bone: r.bone.clone(), target: r.target, kind: r.kind, start: v }),
                        _ => {}
                    }
                }
            }
            // Also carry over active non-skipped channels from `mid` so they don't snap!
            for (j, mc) in mid.clip.channels.iter().enumerate() {
                if mid.skip[j] {
                    continue;
                }
                let v = mid.value(j);
                match Self::find_channel(&to, &mc.bone, mc.kind) {
                    Some(k) if !to.skip[k] => {
                        from.push(TransFrom { bone: mc.bone.clone(), target: mc.target, kind: mc.kind, to_channel: k, start: v });
                        to.skip[k] = true;
                    }
                    None => recover.push(TransRecover { bone: mc.bone.clone(), target: mc.target, kind: mc.kind, start: v }),
                    _ => {}
                }
            }
            self.from = from;
            self.recover = recover;
            self.transition_to = Some(Box::new(to));
        } else {
            self.transition_to = Some(Box::new(to));
        }
        self.transition_ns = ns;
        self.transition_progress_ns = 0;
        self.transitioning = true;
    }

    fn stop_transition(&mut self) {
        self.transitioning = false;
        if let Some(to) = self.transition_to.as_mut() {
            for f in &self.from {
                to.skip[f.to_channel] = false;
            }
        }
        self.transition_ns = 0;
        self.transition_progress_ns = 0;
        self.from.clear();
        self.recover.clear();
    }

    fn elapsed(&mut self, now_ns: i64) -> i64 {
        let e = (now_ns - self.last_ns).max(0);
        self.last_ns = now_ns;
        e
    }

    fn update_progress(&mut self, dt: i64) {
        if self.running {
            self.progress_ns += dt;
        }
        let past = self.progress_ns as f64 / 1e9 > self.clip.end as f64;
        match self.play {
            Play::Hold if past => self.hold(),
            Play::Stop if past => self.stop(),
            Play::Loop if past => {
                self.progress_ns = if self.end_ns == 0 { 0 } else { self.progress_ns % self.end_ns };
            }
            _ => {}
        }
    }

    fn update(&mut self, now_ns: i64, blend: bool, pose: &mut Pose, sounds: &mut Vec<String>) {
        let from_ns = self.progress_ns;
        let dt = self.elapsed(now_ns);
        self.update_progress(dt);
        if self.transitioning {
            self.transition_progress_ns += dt;
            if self.transition_progress_ns >= self.transition_ns {
                self.stop_transition();
            } else {
                let p = ease(self.transition_progress_ns as f64 / self.transition_ns as f64);
                self.update_transition(p, blend, pose);
            }
        } else {
            for (i, c) in self.clip.channels.iter().enumerate() {
                if self.skip[i] {
                    continue;
                }
                let v = c.sample(self.progress_ns as f32 / 1e9);
                pose.apply(c.target, c.kind, Value::V(v), blend);
            }
            self.collect_sounds(from_ns, sounds);
        }
    }

    fn collect_sounds(&self, from_ns: i64, out: &mut Vec<String>) {
        if self.clip.sounds.is_empty() {
            return;
        }
        let (a, b) = (from_ns as f64 / 1e9, self.progress_ns.min(self.end_ns + 1) as f64 / 1e9);
        for (t, s) in &self.clip.sounds {
            let t = *t as f64;
            let hit = if b >= a { t > a && t <= b || (a == 0.0 && t == 0.0 && b > 0.0) } else { t > a || t <= b };
            if hit {
                out.push(s.clone());
            }
        }
    }

    fn update_transition(&mut self, p: f32, blend: bool, pose: &mut Pose) {
        let Some(to) = self.transition_to.as_ref() else { return };
        for f in &self.from {
            let v = lerp_value(f.kind, f.start, to.value(f.to_channel), p);
            pose.apply(f.target, f.kind, v, blend);
        }
        if self.play != Play::Stop {
            for r in &self.recover {
                let rest = Self::rest_value(r.kind);
                pose.apply(r.target, r.kind, lerp_value(r.kind, r.start, rest, p), blend);
            }
        }
    }
}

/// `AnimationController`: a runner per track, updated in track order every frame.
#[derive(Clone, Debug, Default)]
pub struct Controller {
    pub set: AnimSet,
    runners: Vec<Option<Runner>>,
    blending: Vec<bool>,
    order: Vec<usize>,
}

impl Controller {
    pub fn new(set: AnimSet) -> Controller {
        Controller { set, runners: Vec::new(), blending: Vec::new(), order: Vec::new() }
    }

    /// The order tracks update in (`updatingTrackArray`); tracks not listed update after, by index.
    pub fn set_order(&mut self, order: Vec<usize>) {
        self.order = order;
    }

    fn grow(&mut self, track: usize) {
        if self.runners.len() <= track {
            self.runners.resize_with(track + 1, || None);
        }
        if self.blending.len() <= track {
            self.blending.resize(track + 1, false);
        }
    }

    /// `runAnimation` with the state machine's `blending` flag. Unknown names change nothing.
    pub fn run(&mut self, track: usize, name: &str, play: Play, transition_s: f32, blending: bool, now_ns: i64) {
        self.grow(track);
        self.blending[track] = blending;
        let Some(clip) = self.set.clips.get(name).cloned() else { return };
        let runner = Runner::new(clip, play, now_ns);
        if transition_s > 0.0 {
            if let Some(old) = self.runners[track].as_mut() {
                // Only transition from a runner that is still posing the model (not an already-stopped Play::Stop clip).
                if !old.is_stopped() || old.transitioning {
                    old.transition(runner, (transition_s as f64 * 1e9) as i64, now_ns);
                    return;
                }
            }
        }
        self.runners[track] = Some(runner);
    }

    pub fn runner(&self, track: usize) -> Option<&Runner> {
        self.runners.get(track).and_then(Option::as_ref)
    }

    fn current(&self, track: usize) -> Option<&Runner> {
        let r = self.runner(track)?;
        Some(r.transition_to.as_deref().unwrap_or(r))
    }

    /// `isStopped` as the state machine asks it: of the animation being transitioned to, if any.
    pub fn is_stopped(&self, track: usize) -> bool {
        self.current(track).is_none_or(Runner::is_stopped)
    }

    pub fn is_holding(&self, track: usize) -> bool {
        self.current(track).is_some_and(Runner::is_holding)
    }

    pub fn stop(&mut self, track: usize) {
        if let Some(Some(r)) = self.runners.get_mut(track) {
            r.stop();
        }
    }

    pub fn playing(&self, track: usize) -> Option<&str> {
        self.current(track).map(|r| r.clip.name.as_str())
    }

    pub fn has(&self, name: &str) -> bool {
        self.set.clips.contains_key(name)
    }

    /// `setAnimationProgress`: seconds, or a fraction of the animation when `normalized`.
    pub fn set_progress(&mut self, track: usize, progress: f32, normalized: bool) {
        let Some(Some(r)) = self.runners.get_mut(track) else { return };
        let target: &mut Runner = if r.running || r.pausing {
            r
        } else if let Some(to) = r.transition_to.as_deref_mut() {
            to
        } else {
            return;
        };
        let p = if normalized { target.clip.end * progress } else { progress };
        target.progress_ns = (p as f64 * 1e9) as i64;
    }

    /// `adjustAnimationProgress`.
    pub fn adjust_progress(&mut self, track: usize, by: f32, normalized: bool) {
        let Some(Some(r)) = self.runners.get_mut(track) else { return };
        let target: &mut Runner = if r.running {
            r
        } else if let Some(to) = r.transition_to.as_deref_mut() {
            to
        } else {
            return;
        };
        let p = if normalized { target.clip.end * by } else { by };
        target.progress_ns += (p as f64 * 1e9) as i64;
    }

    pub fn track_count(&self) -> usize {
        self.runners.len()
    }

    /// Every track once, in order, onto a pose that was reset first. Returns the sounds keyed in
    /// the time that passed.
    pub fn update(&mut self, now_ns: i64, pose: &mut Pose) -> Vec<String> {
        let mut sounds = Vec::new();
        let mut order: Vec<usize> = self.order.iter().copied().filter(|t| *t < self.runners.len()).collect();
        for t in 0..self.runners.len() {
            if !order.contains(&t) {
                order.push(t);
            }
        }
        for track in order {
            let blend = self.blending.get(track).copied().unwrap_or(false);
            let Some(runner) = self.runners[track].as_mut() else { continue };
            if runner.running || runner.is_holding() || runner.pausing || runner.transitioning {
                runner.update(now_ns, blend, pose, &mut sounds);
            }
            if let Some(to) = runner.transition_to.as_mut() {
                to.update(now_ns, blend, pose, &mut sounds);
                if !runner.transitioning {
                    let next = runner.transition_to.take().map(|b| *b);
                    self.runners[track] = next;
                }
            }
        }
        sounds
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GEO: &str = r#"{"minecraft:geometry":[{"description":{"texture_width":16,"texture_height":16},
      "bones":[{"name":"root","pivot":[0,0,0]},{"name":"gun","parent":"root","pivot":[0,0,0]},{"name":"camera","parent":"root","pivot":[0,0,0]}]}]}"#;

    const ANIMS: &str = r#"{"format_version":"1.8.0","animations":{
      "lin":{"bones":{"gun":{"position":{"0.0":[0,0,0],"1.0":[16,32,0]}}}},
      "cat":{"bones":{"gun":{"rotation":{"0.0":{"post":[0,0,0],"lerp_mode":"catmullrom"},"0.5":{"post":[90,0,0],"lerp_mode":"catmullrom"},"1.0":{"post":[0,0,0],"lerp_mode":"catmullrom"}}}}},
      "step":{"bones":{"gun":{"position":{"0.0":[0,0,0],"0.5":{"pre":[0,0,0],"post":[16,0,0]},"1.0":[16,0,0]}}}},
      "still":{"bones":{"gun":{"position":[0,16,0],"rotation":[0,0,"math.sin(q.anim_time)"]},"camera":{"rotation":{"0.0":[0,0,0],"1.0":[0,0,10]}}},
        "sound_effects":{"0.25":{"effect":"elitex:click"}}}}}"#;

    fn setup() -> (Geo, AnimSet) {
        let geo = Geo::parse(&Json::parse(GEO).unwrap()).unwrap();
        let clips = Clip::parse_file(&Json::parse(ANIMS).unwrap());
        let set = AnimSet::new(clips, Vec::new(), &geo);
        (geo, set)
    }

    const S: i64 = 1_000_000_000;

    #[test]
    fn linear_keys_scale_to_blocks() {
        let (_, set) = setup();
        let c = &set.clips["lin"].channels[0];
        assert_eq!(c.sample(0.5), [0.5, 1.0, 0.0]);
        assert_eq!(c.sample(2.0), [1.0, 2.0, 0.0]);
        assert_eq!(c.target, Target::Bone(1));
    }

    #[test]
    fn pre_and_post_make_a_step() {
        let (_, set) = setup();
        let c = &set.clips["step"].channels[0];
        assert_eq!(c.sample(0.49)[0], 0.0);
        assert_eq!(c.sample(0.5)[0], 1.0);
    }

    #[test]
    fn catmull_rom_passes_through_keys() {
        let (_, set) = setup();
        let c = &set.clips["cat"].channels[0];
        assert!((c.sample(0.5)[0] - std::f32::consts::FRAC_PI_2).abs() < 1e-5);
        let mid = c.sample(0.25)[0];
        assert!(mid > 0.6 && mid < 1.0, "{mid}");
    }

    #[test]
    fn a_bare_vector_and_molang_and_sounds() {
        let (_, set) = setup();
        let c = &set.clips["still"];
        let pos = c.channels.iter().find(|c| c.kind == Kind::Translation).unwrap();
        assert_eq!(pos.sample(3.0), [0.0, 1.0, 0.0]);
        let rot = c.channels.iter().find(|c| c.bone == "gun" && c.kind == Kind::Rotation).unwrap();
        assert_eq!(rot.sample(0.0), [0.0, 0.0, 0.0]);
        assert_eq!(c.channels.iter().find(|c| c.bone == "camera").unwrap().target, Target::Camera);
        assert_eq!(c.end, 1.0);
        assert_eq!(c.sounds, vec![(0.25, "elitex:click".to_owned())]);
    }

    #[test]
    fn play_once_stop_lets_go_and_hold_stays() {
        let (geo, set) = setup();
        let mut ctl = Controller::new(set);
        let mut pose = Pose::new(geo.bones.len());
        ctl.run(0, "lin", Play::Stop, 0.0, false, 0);
        ctl.run(1, "lin", Play::Hold, 0.0, false, 0);
        ctl.update(S / 2, &mut pose);
        assert_eq!(pose.offset[1], [0.5, -1.0, 0.0]);
        pose.reset();
        ctl.update(2 * S, &mut pose);
        assert!(ctl.is_stopped(0));
        assert!(ctl.is_holding(1));
        // The holding track still poses the gun at its last frame.
        assert_eq!(pose.offset[1], [1.0, -2.0, 0.0]);
    }

    #[test]
    fn a_transition_eases_from_the_old_value() {
        let (geo, set) = setup();
        let mut ctl = Controller::new(set);
        let mut pose = Pose::new(geo.bones.len());
        ctl.run(0, "still", Play::Loop, 0.0, false, 0);
        ctl.update(S / 10, &mut pose);
        assert_eq!(pose.offset[1], [0.0, -1.0, 0.0]);
        ctl.run(0, "lin", Play::Loop, 0.2, false, S / 10);
        pose.reset();
        ctl.update(S / 10 + S / 10, &mut pose);
        // Halfway through the transition, eased: 1 - 0.5^4 of the way.
        let p = 1.0 - 0.5f32.powi(4);
        // The new animation is sampled before its own clock moves this frame: still at 0.
        let want = -1.0 * (1.0 - p);
        assert!((pose.offset[1][1] - want).abs() < 1e-3, "{:?} {want}", pose.offset[1]);
        pose.reset();
        ctl.update(S, &mut pose);
        assert_eq!(ctl.playing(0), Some("lin"));
    }

    #[test]
    fn blended_tracks_add_to_static_ones() {
        let (geo, set) = setup();
        let mut ctl = Controller::new(set);
        let mut pose = Pose::new(geo.bones.len());
        ctl.run(0, "still", Play::Loop, 0.0, false, 0);
        ctl.run(1, "lin", Play::Loop, 0.0, true, 0);
        ctl.update(S / 2, &mut pose);
        assert_eq!(pose.offset[1], [0.5, -2.0, 0.0]);
    }

    #[test]
    fn sounds_fire_once_when_their_time_passes() {
        let (geo, set) = setup();
        let mut ctl = Controller::new(set);
        let mut pose = Pose::new(geo.bones.len());
        ctl.run(0, "still", Play::Stop, 0.0, false, 0);
        assert!(ctl.update(S / 5, &mut pose).is_empty());
        assert_eq!(ctl.update(S * 3 / 10, &mut pose), vec!["elitex:click".to_owned()]);
        assert!(ctl.update(S * 4 / 10, &mut pose).is_empty());
    }
}

#[cfg(test)]
mod pack_tests {
    use super::*;

    #[test]
    fn every_pack_animation_file_parses() {
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../../unpacked/assets/elitex/custom/elitex_quality_guns/assets/elitex/animations");
        let Ok(entries) = std::fs::read_dir(dir) else { return };
        let mut n = 0;
        for e in entries.flatten() {
            if e.path().extension().is_none_or(|x| x != "json") {
                continue;
            }
            let text = std::fs::read_to_string(e.path()).unwrap();
            let Ok(json) = Json::parse(&text) else { panic!("{:?} is not JSON", e.path()) };
            let clips = Clip::parse_file(&json);
            assert!(!clips.is_empty(), "{:?}", e.path());
            n += 1;
        }
        assert!(n >= 40, "{n}");
    }
}
