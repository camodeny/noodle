//! The engine object games work with, the frame loop, and what the browser runtime calls.

pub use crate::ecs::{Entity, World};
use crate::assets::Assets;
use crate::host;
use crate::input::*;
use crate::interact::*;
use crate::math::*;
use crate::particles::Particles;
use crate::physics::*;
use crate::player::Player;
use crate::render::*;
use crate::{error, info, scene};

/// A game: made once, then updated every frame before physics runs.
pub trait Game: 'static {
    fn new(engine: &mut Engine) -> Self
    where
        Self: Sized;
    fn update(&mut self, engine: &mut Engine);
    /// Every frame after physics, when the player and everything else is where it will be drawn. Draw what goes with the
    /// hands and head here (`Renderer::paint`, `stroke`), or it trails behind on a moving platform.
    fn after_physics(&mut self, _engine: &mut Engine) {}
}

/// Component: free-form label from the scene file.
#[derive(Clone, Debug, PartialEq)]
pub struct Tag(pub String);
#[derive(Clone, Debug)]
pub struct Name(pub String);
/// Component: links an entity to its physics body.
#[derive(Clone, Copy, Debug)]
pub struct Rigid(pub BodyId);
/// Component: belongs to the loaded scene and goes away with it.
/// Holds a number made from its name, by which a code change finds the same thing again.
pub struct FromScene(pub u32);
/// Component: can be pointed at and clicked with the trigger.
pub struct Clickable;
/// Component: hands can pick this up.
#[derive(Clone, Copy, Debug)]
pub struct Grabbable {
    /// Jump to the hand instead of keeping the offset it was grabbed with.
    pub snap: bool,
    pub throw_scale: f32,
}
impl Default for Grabbable {
    fn default() -> Self {
        Grabbable { snap: false, throw_scale: 1.0 }
    }
}

#[derive(Clone, Copy, Debug)]
pub enum Event {
    Grabbed { entity: Entity, side: Side },
    Released { entity: Entity, side: Side, velocity: Vec3 },
    /// Trigger pulled while holding something.
    Used { entity: Entity, side: Side },
    Clicked { entity: Entity, side: Side },
}

pub struct Engine {
    pub world: World,
    pub physics: Physics,
    pub render: Renderer,
    pub input: Input,
    pub particles: Particles,
    /// Files the game asked for.
    pub assets: Assets,
    /// Four numbers the page can set (`noodle.state.knobs`), for tools and tests.
    pub knobs: [f32; 4],
    /// What happened this frame.
    pub events: Vec<Event>,
    pub time: f64,
    pub dt: f32,
    pub walk_speed: f32,
    pub show_hands: bool,
    /// Pointing rays, in VR.
    pub show_lasers: bool,
    /// May each hand pick things up? For when the grip means something else for a while. A hand keeps what it holds.
    pub can_grab: [bool; 2],
    pub player: Player,
    pub(crate) focus: [Focus; 2],
    pub(crate) moving: Moving,
    /// Where the player was last frame.
    pub(crate) last_rig: Transform,
    pub(crate) scene_placed: bool,
    pub(crate) capsules: Vec<((u32, u32), MeshId)>,
    scene: Option<String>,
    restore: Option<Vec<f32>>,
}

impl Engine {
    pub(crate) fn new() -> Engine {
        Engine {
            world: World::default(),
            physics: Physics::default(),
            render: Renderer::default(),
            input: Input::default(),
            particles: Particles::default(),
            assets: Assets::default(),
            knobs: [0.0; 4],
            events: Vec::new(),
            time: 0.0,
            dt: 1.0 / 72.0,
            walk_speed: 2.5,
            show_hands: true,
            show_lasers: true,
            can_grab: [true; 2],
            player: Player::default(),
            focus: Default::default(),
            moving: Default::default(),
            last_rig: Transform::default(),
            scene_placed: false,
            capsules: Vec::new(),
            scene: None,
            restore: None,
        }
    }
    pub(crate) fn emit(&mut self, e: Event) {
        info!("event: {e:?}");
        self.events.push(e);
    }
    /// Load a level from the game's assets. Saving the file later rebuilds it in place.
    pub fn load_scene(&mut self, path: &str) {
        self.scene = Some(path.to_string());
        host::request_asset(path.as_ptr(), path.len());
    }
    /// Is everything asked for here: files, levels and textures?
    pub fn loaded(&self) -> bool {
        self.assets.loaded() && host::waiting() == 0
    }
    pub(crate) fn asset(&mut self, path: &str, data: &[u8]) {
        if self.scene.as_deref() == Some(path) {
            match scene::build(self, &String::from_utf8_lossy(data)) {
                Ok(n) => info!("scene {path}: {n} entities"),
                Err(e) => error!("{path}: {e}"),
            }
            if let Some(r) = self.restore.take() {
                self.apply_snapshot(&r);
            }
        } else if !self.render.painter.source_arrived(path, data) {
            self.assets.deliver(path, data);
        }
    }
    /// Give an entity a physics body at its current transform.
    pub fn attach_body(&mut self, e: Entity, body: &Body) {
        let t = self.world.get::<Transform>(e).copied().unwrap_or_default();
        let id = self.physics.add(body, t.pos, t.rot, Some(e));
        self.world.insert(e, Rigid(id));
    }
    /// An entity's physics body.
    pub fn body(&self, e: Entity) -> Option<&BodyState> {
        self.physics.get(self.world.get::<Rigid>(e)?.0)
    }
    /// The same, to change. Wakes it up.
    pub fn body_mut(&mut self, e: Entity) -> Option<&mut BodyState> {
        let id = self.world.get::<Rigid>(e)?.0;
        self.physics.get(id)?;
        Some(self.physics.body_mut(id))
    }
    /// Put an entity somewhere else at once, with its body.
    pub fn teleport(&mut self, e: Entity, pos: Vec3, rot: Quat) {
        if let Some(r) = self.world.get::<Rigid>(e).copied() {
            self.physics.teleport(r.0, pos, rot);
        }
        if let Some(t) = self.world.get_mut::<Transform>(e) {
            (t.pos, t.rot) = (pos, rot);
        }
    }
    /// Make an entity this many times bigger, looks and body alike. Its mass stays the same.
    pub fn resize(&mut self, e: Entity, by: Vec3) {
        if let Some(t) = self.world.get_mut::<Transform>(e) {
            t.scale *= by;
        }
        if let Some(r) = self.world.get::<Rigid>(e).copied() {
            let shape = self.physics.body(r.0).shape.scaled(by);
            self.physics.set_shape(r.0, shape);
        }
    }
    /// Spawn something visible and solid in one go.
    pub fn spawn_solid(&mut self, t: Transform, model: Model, body: &Body) -> Entity {
        let e = self.world.spawn((t, model));
        self.attach_body(e, body);
        e
    }
    pub fn despawn(&mut self, e: Entity) {
        if let Some(r) = self.world.get::<Rigid>(e).copied() {
            self.physics.remove(r.0);
        }
        self.render.rebake |= self.world.get::<Model>(e).is_some_and(|m| m.fixed);
        self.world.despawn(e);
    }
    pub fn tag(&self, e: Entity) -> &str {
        self.world.get::<Tag>(e).map_or("", |t| &t.0)
    }
    /// A short synthesised sound at a place: sweeps between two pitches, with some noise mixed in.
    pub fn tone(&self, at: Vec3, from: f32, to: f32, seconds: f32, volume: f32, noise: f32) {
        // The browser's listener stays at the origin, so hand it the position relative to the head.
        let p = self.input.head.rot.conj() * (at - self.input.head.pos);
        host::tone(from, to, seconds, volume, noise, p.x, p.y, p.z);
    }

    /// Player position, which level this is, and every moving body with its key, so a code change can pick up where the
    /// old build left off. Keys are split in two because not every pattern of 32 bits survives being a float.
    fn snapshot(&self) -> Vec<f32> {
        let r = &self.input.rig;
        let split = |k: u32| [(k >> 16) as f32, (k & 0xffff) as f32];
        let mut out = vec![r.pos.x, r.pos.y, r.pos.z, r.rot.x, r.rot.y, r.rot.z, r.rot.w];
        out.extend(split(self.scene_key()));
        for (key, b) in self.scene_bodies() {
            let b = self.physics.body(b);
            out.extend(split(key));
            for v in [b.pos, b.vel, b.ang] {
                out.extend([v.x, v.y, v.z]);
            }
            out.extend([b.rot.x, b.rot.y, b.rot.z, b.rot.w]);
        }
        out
    }
    fn scene_key(&self) -> u32 {
        scene::key(self.scene.as_deref().unwrap_or(""), 0)
    }
    fn scene_bodies(&self) -> Vec<(u32, BodyId)> {
        let key = |b: &BodyState| {
            let e = b.entity.filter(|_| b.kind == BodyKind::Dynamic)?;
            self.world.get::<FromScene>(e).map(|s| s.0)
        };
        self.physics.bodies.iter().enumerate().filter_map(|(i, b)| Some((key(b)?, i as BodyId))).collect()
    }
    fn apply_snapshot(&mut self, s: &[f32]) {
        const HEAD: usize = 9;
        if s.len() < HEAD || !s.iter().all(|v| v.is_finite()) {
            return;
        }
        let v = |i: usize| vec3(s[i], s[i + 1], s[i + 2]);
        let q = |i: usize| Quat { x: s[i], y: s[i + 1], z: s[i + 2], w: s[i + 3] };
        let key = |i: usize| (s[i] as u32) << 16 | s[i + 1] as u32;
        self.input.rig = Transform::new(v(0), q(3));
        self.scene_placed = true;
        if key(7) != self.scene_key() {
            return;
        }
        let saved: std::collections::HashMap<u32, usize> = (HEAD..s.len()).step_by(15).filter(|i| i + 15 <= s.len()).map(|i| (key(i), i + 2)).collect();
        // Things the new level doesn't have are dropped; things the old one didn't have stay where the level puts them.
        for (key, id) in self.scene_bodies() {
            let Some(&i) = saved.get(&key) else { continue };
            self.physics.teleport(id, v(i), q(i + 9));
            let b = self.physics.body_mut(id);
            (b.vel, b.ang) = (v(i + 3), v(i + 6));
        }
    }

    fn read_input(&mut self, f: &[f32; FRAME]) {
        let v = |i: usize| vec3(f[i], f[i + 1], f[i + 2]);
        let pose = |i: usize| Transform::new(v(i), Quat { x: f[i + 3], y: f[i + 4], z: f[i + 5], w: f[i + 6] }.normalize());
        self.input.flat = f[1] != 0.0;
        self.input.fly = f[2];
        self.input.mouse = Mouse { dx: f[MOUSE], dy: f[MOUSE + 1], wheel: f[MOUSE + 2] };
        self.knobs.copy_from_slice(&f[4..8]);
        self.input.head_local = pose(HEAD);
        for (i, h) in self.input.hands.iter_mut().enumerate() {
            let o = HANDS + i * 32;
            h.tracked = f[o] != 0.0;
            if h.tracked {
                h.grip_local = pose(o + 1);
                h.aim_local = pose(o + 8);
            }
            let on = |k: usize| if h.tracked { f[o + k] } else { 0.0 };
            h.trigger.set(on(15));
            h.squeeze.set(on(16));
            (h.stick_x, h.stick_y) = (on(17), on(18));
            h.stick_click.set(on(19));
            h.primary.set(on(20));
            h.secondary.set(on(21));
            h.menu.set(on(22));
        }
        self.input.place();
    }

    fn step_physics(&mut self) {
        self.physics.impacts.clear();
        if self.physics.track_outside {
            self.physics.bodies.iter_mut().for_each(|b| b.outside = Vec3::ZERO);
        }
        // Normally one step per displayed frame; more only if frames are long.
        // Never more than two: if physics is what made the frame long, extra steps would only make the next one longer.
        // Past that point the world runs in slow motion instead of locking up.
        let steps = (self.dt * 60.0 - 0.05).ceil().clamp(1.0, 2.0);
        let h = (self.dt / steps).min(1.0 / 55.0);
        let footing = self.mark_footing();
        self.physics.begin_frame();
        for i in 0..steps as u32 {
            let left = h * (steps - i as f32);
            self.physics.steer(left);
            self.drive_held(left);
            self.physics.step(h);
        }
        self.physics.end_frame();
        for b in &self.physics.bodies {
            if b.asleep || b.kind == BodyKind::Static {
                continue;
            }
            if let Some(t) = b.entity.and_then(|e| self.world.get_mut::<Transform>(e)) {
                (t.pos, t.rot) = (b.pos, b.rot);
            }
        }
        self.stand(footing);
    }
}

// ---- the browser runtime's side ----------------------------------------------------------------------------------

/// Layout of the per-frame block `web/noodle.js` fills in:
/// `[0]` view count, `[1]` 1 on the desktop, `[2]` fly up/down, `[3]` 1 when the target is multiview, `[4..8]` knobs,
/// `[8..]` two views of 24 (position 3, rotation 4, projection 16), `[56..]` head pose 7,
/// `[64..]` two hands of 32 (tracked, grip 7, aim 7, trigger, squeeze, stick x/y, stick click, A/X, B/Y, menu),
/// `[88..91]` mouse movement and wheel on the desktop, and `[91]`, written by the engine: 1 while the game has the mouse.
pub const FRAME: usize = 128;
pub(crate) const VIEWS: usize = 8;
pub(crate) const HEAD: usize = 56;
pub(crate) const HANDS: usize = 64;
pub(crate) const MOUSE: usize = 88;

pub struct Runtime {
    pub frame: [f32; FRAME],
    pub(crate) engine: Engine,
    game: Box<dyn Game>,
    last: f64,
    stats: [f32; 10],
    blob: Vec<u8>,
}

impl Runtime {
    pub fn new<G: Game>() -> Runtime {
        std::panic::set_hook(Box::new(|p| host::log_str(1, &p.to_string())));
        let mut engine = Engine::new();
        let game = Box::new(G::new(&mut engine));
        Runtime::with(engine, game)
    }
    pub(crate) fn with(engine: Engine, game: Box<dyn Game>) -> Runtime {
        Runtime { frame: [0.0; FRAME], engine, game, last: 0.0, stats: [0.0; 10], blob: Vec::new() }
    }

    /// One frame at `now` seconds.
    pub fn tick(&mut self, now: f64) {
        let e = &mut self.engine;
        e.dt = if self.last == 0.0 { 1.0 / 72.0 } else { (now - self.last).clamp(1.0 / 240.0, 1.0 / 15.0) as f32 };
        self.last = now;
        e.time = now;
        e.read_input(&self.frame);
        e.locomotion();
        e.bring_along();
        let rig = e.input.rig;
        for h in &mut e.input.hands {
            h.track(now, &rig);
        }
        e.events.clear();
        e.assets.next_frame();
        e.render.time = now;
        e.interact();
        self.game.update(e);
        self.frame[MOUSE + 3] = e.input.take_mouse as u32 as f32;
        let t0 = host::now();
        e.step_physics();
        let t1 = host::now();
        self.game.after_physics(e);
        e.particles.update(e.dt);
        let t2 = host::now();
        e.draw_hands();

        let f = &self.frame;
        let count = (f[0] as usize).clamp(1, 2);
        let mut views = [View::default(); 2];
        for (i, v) in views[..count].iter_mut().enumerate() {
            let o = VIEWS + i * 24;
            let local =
                Transform::new(vec3(f[o], f[o + 1], f[o + 2]), Quat { x: f[o + 3], y: f[o + 4], z: f[o + 5], w: f[o + 6] });
            let t = e.input.rig.compose(&local);
            let mut proj = Mat4::default();
            proj.0.copy_from_slice(&f[o + 7..o + 23]);
            *v = View { pos: t.pos, rot: t.rot, proj };
        }
        let focus = e.input.head.pos;
        e.render.render(&mut e.world, &views[..count], focus, f[3] != 0.0, &e.particles.sprites);
        let t3 = host::now();
        let s = e.render.stats;
        let (bodies, awake) = e.physics.count();
        self.stats = [
            s.draws as f32,
            s.instances as f32,
            s.triangles as f32,
            s.shadow_redrawn as u32 as f32,
            bodies as f32,
            awake as f32,
            (t1 - t0) as f32,
            (t2 - t1) as f32,
            (t3 - t2) as f32,
            e.particles.len() as f32,
        ];
    }
    pub fn stats(&self) -> *const f32 {
        self.stats.as_ptr()
    }
    pub fn alloc(&mut self, len: usize) -> *mut u8 {
        self.blob.clear();
        self.blob.resize(len, 0);
        self.blob.as_mut_ptr()
    }
    /// The blob holds the path followed by the file.
    pub fn asset(&mut self, path_len: usize) {
        let blob = std::mem::take(&mut self.blob);
        let (path, data) = blob.split_at(path_len);
        self.engine.asset(&String::from_utf8_lossy(path), data);
    }
    /// The blob holds the simpler versions of a mesh that `Renderer` asked for.
    pub fn levels(&mut self, job: u32) {
        let blob = std::mem::take(&mut self.blob);
        self.engine.render.detail_arrived(job, crate::detail::read(&blob));
    }
    /// Fill the blob with the state to carry over; returns its length.
    pub fn save(&mut self) -> usize {
        self.blob = host::bytes(&self.engine.snapshot()).to_vec();
        self.blob.len()
    }
    pub fn blob(&self) -> *const u8 {
        self.blob.as_ptr()
    }
    pub fn load(&mut self) {
        let s: Vec<f32> = self.blob.chunks_exact(4).map(|c| f32::from_le_bytes(c.try_into().unwrap())).collect();
        self.engine.restore = Some(s);
    }
}

/// Export a game to the browser: `noodle::game!(MyGame);`
#[macro_export]
macro_rules! game {
    ($game:ty) => {
        mod noodle_exports {
            use super::*;
            use $crate::app::Runtime;
            // The browser runs one thread and never calls in while a call is running.
            static mut RUNTIME: Option<Runtime> = None;
            #[allow(static_mut_refs)]
            fn rt() -> &'static mut Runtime {
                unsafe { RUNTIME.as_mut().expect("noodle_init first") }
            }
            #[unsafe(no_mangle)]
            extern "C" fn noodle_init() -> *mut f32 {
                unsafe { RUNTIME = Some(Runtime::new::<$game>()) };
                rt().frame.as_mut_ptr()
            }
            #[unsafe(no_mangle)]
            extern "C" fn noodle_frame(now: f64) {
                rt().tick(now)
            }
            #[unsafe(no_mangle)]
            extern "C" fn noodle_stats() -> *const f32 {
                rt().stats()
            }
            #[unsafe(no_mangle)]
            extern "C" fn noodle_alloc(len: usize) -> *mut u8 {
                rt().alloc(len)
            }
            #[unsafe(no_mangle)]
            extern "C" fn noodle_asset(path_len: usize) {
                rt().asset(path_len)
            }
            #[unsafe(no_mangle)]
            extern "C" fn noodle_levels(job: u32) {
                rt().levels(job)
            }
            // The page runs a second copy of the game in a worker, which never calls anything but these two.
            static mut WORK: Vec<u8> = Vec::new();
            #[unsafe(no_mangle)]
            #[allow(static_mut_refs)]
            extern "C" fn noodle_work(len: usize) -> *mut u8 {
                unsafe {
                    if len > 0 {
                        WORK = vec![0; len];
                    }
                    WORK.as_mut_ptr()
                }
            }
            #[unsafe(no_mangle)]
            #[allow(static_mut_refs)]
            extern "C" fn noodle_simplify() -> usize {
                unsafe {
                    WORK = $crate::detail::work(&WORK);
                    WORK.len()
                }
            }
            #[unsafe(no_mangle)]
            extern "C" fn noodle_save() -> usize {
                rt().save()
            }
            #[unsafe(no_mangle)]
            extern "C" fn noodle_blob() -> *const u8 {
                rt().blob()
            }
            #[unsafe(no_mangle)]
            extern "C" fn noodle_load() {
                rt().load()
            }
        }
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Empty;
    impl Game for Empty {
        fn new(e: &mut Engine) -> Self {
            e.load_scene("s");
            Empty
        }
        fn update(&mut self, _: &mut Engine) {}
    }
    const SCENE: &str = "(spawn: (0, 0, 1), entities: [
        (name: \"floor\", shape: Box((20, 1, 20)), pos: (0, -0.5, 0), body: Static),
        (name: \"cube\", shape: Box((0.1, 0.1, 0.1)), pos: (0, 1, 0), body: Dynamic, grabbable: true, mass: 0.5),
        (name: \"shelf\", shape: Box((1, 0.1, 1)), pos: (0, 0.9, 0), body: Static),
    ])";

    fn runtime() -> Runtime {
        let mut r = Runtime::new::<Empty>();
        r.engine.asset("s", SCENE.as_bytes());
        r.frame[0] = 1.0;
        for o in [VIEWS, HEAD, HANDS + 1, HANDS + 8, HANDS + 33, HANDS + 40] {
            r.frame[o + 6] = 1.0;
        }
        r.frame[HEAD + 1] = 1.6;
        r
    }
    fn hand(r: &mut Runtime, p: Vec3, squeeze: f32) {
        let o = HANDS + 32;
        r.frame[o] = 1.0;
        for k in [1, 8] {
            (r.frame[o + k], r.frame[o + k + 1], r.frame[o + k + 2]) = (p.x, p.y, p.z);
        }
        r.frame[o + 16] = squeeze;
    }
    fn cube(r: &mut Runtime) -> Vec3 {
        let mut q = r.engine.world.query::<(&Name, &Transform)>();
        q.find(|(_, (n, _))| n.0 == "cube").unwrap().1.1.pos
    }

    #[test]
    fn grab_carry_throw() {
        let mut r = runtime();
        let mut now = 1.0;
        let mut go = |r: &mut Runtime, n: usize, f: &mut dyn FnMut(&mut Runtime, usize)| {
            for i in 0..n {
                f(r, i);
                now += 1.0 / 72.0;
                r.tick(now);
            }
        };
        // The rig spawned at z = 1, so the cube is 1 m ahead in tracking space.
        go(&mut r, 20, &mut |r, _| hand(r, vec3(0.0, 1.0, -1.0), 0.0));
        go(&mut r, 5, &mut |r, _| hand(r, vec3(0.0, 1.0, -1.0), 1.0));
        assert!(r.engine.held(Side::Right).is_some());
        go(&mut r, 30, &mut |r, i| hand(r, vec3(0.0, 1.0 + i as f32 * 0.02, -1.0), 1.0));
        let p = cube(&mut r);
        assert!((p.y - 1.58).abs() < 0.03, "cube should follow the hand: {p:?}");
        go(&mut r, 10, &mut |r, i| hand(r, vec3(0.0, 1.58, -1.0 - i as f32 * 0.05), 1.0));
        go(&mut r, 36, &mut |r, _| hand(r, vec3(0.0, 1.58, -1.45), 0.0));
        assert!(r.engine.held(Side::Right).is_none());
        let p = cube(&mut r);
        assert!(p.z < -1.5, "thrown at about 3.6 m/s, it should be well ahead: {p:?}");
    }

    #[test]
    fn snapshot_survives_a_rebuild() {
        let mut a = runtime();
        (1..100).for_each(|i| a.tick(1.0 + i as f64 / 72.0));
        a.engine.input.rig.pos = vec3(3.0, 0.0, 4.0);
        let snap = a.engine.snapshot();
        let mut b = Runtime::new::<Empty>();
        b.engine.restore = Some(snap);
        b.engine.asset("s", SCENE.as_bytes());
        assert_eq!(b.engine.input.rig.pos, vec3(3.0, 0.0, 4.0));
        b.engine.step_physics();
        assert!((cube(&mut a) - cube(&mut b)).len() < 0.01);
    }

    #[test]
    fn broken_scene_keeps_the_old_one() {
        let mut r = runtime();
        r.engine.asset("s", b"(entities: [(shap: Box((1,1,1)))])");
        r.engine.asset("s", b"(entities: [");
        assert_eq!(r.engine.world.query::<(&FromScene,)>().count(), 3);
    }

    /// `cargo test -p noodle --release stress -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn stress() {
        let mut r = runtime();
        r.engine.asset("s", &std::fs::read(std::env::var("SCENE").unwrap()).unwrap());
        for s in 0..12 {
            let t = std::time::Instant::now();
            for i in 0..72 {
                r.tick(1.0 + (s * 72 + i) as f64 / 72.0);
            }
            let ms = t.elapsed().as_secs_f64() * 1000.0 / 72.0;
            let fastest = r.engine.physics.bodies.iter().map(|b| b.vel.len()).fold(0.0, f32::max);
            println!("{s}s: {ms:.3} ms/frame, awake {:?}, contacts {}, fastest {fastest:.4}", r.engine.physics.count(), r.engine.physics.contacts());
        }
    }
}

#[cfg(test)]
#[path = "torture_player.rs"]
mod torture_player;
