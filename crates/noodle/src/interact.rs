//! Hands on things: grab, throw, grab from afar, use, click; and getting around: walk, snap turn, teleport.

use crate::app::*;
use crate::host;
use crate::input::*;
use crate::math::*;
use crate::physics::*;
use crate::render::*;

const NEAR: f32 = 0.08;
const RAY: f32 = 8.0;
const TURN: f32 = std::f32::consts::PI / 6.0;

/// What a hand is touching, pointing at and holding.
#[derive(Clone, Copy, Debug, Default)]
pub struct Focus {
    pub hover: Option<Entity>,
    pub holding: Option<Holding>,
    pub ray_hit: Option<(Vec3, Option<Entity>)>,
}
#[derive(Clone, Copy, Debug)]
pub struct Holding {
    pub entity: Entity,
    /// Follow the pointing ray (picked up from afar) rather than the grip.
    by_ray: bool,
    offset: Transform,
}

#[derive(Default)]
pub struct Moving {
    aiming: bool,
    target: Option<Vec3>,
    snap_ready: bool,
}

impl Engine {
    /// The entity this hand is holding.
    pub fn held(&self, side: Side) -> Option<Entity> {
        self.focus[side as usize].holding.map(|h| h.entity)
    }
    /// What this hand is touching, pointing at and holding.
    pub fn focus(&self, side: Side) -> &Focus {
        &self.focus[side as usize]
    }

    pub(crate) fn interact(&mut self) {
        for side in Side::BOTH {
            let i = side as usize;
            let hand = self.input.hands[i];
            // A despawned object can't stay in the hand.
            if self.focus[i].holding.is_some_and(|h| !self.world.contains(h.entity)) {
                self.focus[i].holding = None;
            }
            let may_grab = self.can_grab[i];
            if let Some(old) = self.focus[i].hover.take()
                && let Some(m) = self.world.get_mut::<Model>(old)
            {
                m.highlight = 0.0;
            }

            if let Some(h) = self.focus[i].holding {
                if hand.squeeze.pressed && hand.tracked {
                    if hand.trigger.just_pressed {
                        self.emit(Event::Used { entity: h.entity, side });
                    }
                    self.focus[i].ray_hit = None;
                    continue;
                }
                self.release(side);
            }
            if !hand.tracked {
                self.focus[i].ray_hit = None;
                continue;
            }

            let grabs = |b: &BodyState| b.entity.is_some_and(|e| self.world.has::<Grabbable>(e));
            let clicks = |b: &BodyState| b.entity.is_some_and(|e| self.world.has::<Clickable>(e));
            let near = if may_grab { self.physics.near(hand.grip.pos, NEAR, grabs) } else { Vec::new() };
            // Sensors are see-through unless a hand can do something with them.
            let hit = self.physics.raycast_where(hand.aim.pos, hand.aim.forward(), RAY, |b| !b.is_sensor() || grabs(b) || clicks(b));
            let pointed = hit.filter(|h| {
                let b = self.physics.body(h.body);
                may_grab && grabs(b) || clicks(b)
            });
            let hover = near.first().copied().or(pointed).and_then(|h| h.entity);
            self.focus[i].ray_hit = hit.map(|h| (h.point, h.entity));
            self.focus[i].hover = hover;
            let Some(e) = hover else { continue };
            if let Some(m) = self.world.get_mut::<Model>(e) {
                m.highlight = 1.0;
            }
            if hand.trigger.just_pressed && self.world.has::<Clickable>(e) {
                self.emit(Event::Clicked { entity: e, side });
                self.haptic(side, 0.25, 0.02);
            }
            if may_grab && hand.squeeze.just_pressed && self.world.has::<Grabbable>(e) {
                self.grab(side, e);
            }
        }
    }

    /// Pick something up. Fixed things can't be, and a full hand lets go of what it had first.
    pub fn grab(&mut self, side: Side, e: Entity) {
        let (Some(grab), Some(rigid)) = (self.world.get::<Grabbable>(e).copied(), self.world.get::<Rigid>(e).copied()) else { return };
        if self.physics.body(rigid.0).kind == BodyKind::Static || self.held(side) == Some(e) {
            return;
        }
        self.release(side);
        // Taking it from the other hand.
        for f in &mut self.focus {
            if f.holding.is_some_and(|h| h.entity == e) {
                f.holding = None;
            }
        }
        let hand = self.input.hands[side as usize];
        let b = self.physics.body_mut(rigid.0);
        b.held = true;
        let at = Transform::new(b.pos, b.rot);
        let by_ray = !grab.snap && b.pos.distance(hand.grip.pos) > 0.35;
        let holder = if by_ray { hand.aim } else { hand.grip };
        let offset = if grab.snap { Transform::default() } else { holder.relative(&at) };
        self.focus[side as usize].holding = Some(Holding { entity: e, by_ray, offset });
        self.emit(Event::Grabbed { entity: e, side });
        self.haptic(side, 0.4, 0.03);
    }

    pub fn release(&mut self, side: Side) {
        let Some(h) = self.focus[side as usize].holding.take() else { return };
        let Some(rigid) = self.world.get::<Rigid>(h.entity).copied() else { return };
        let scale = self.world.get::<Grabbable>(h.entity).map_or(1.0, |g| g.throw_scale);
        let hand = self.input.hands[side as usize];
        // It keeps the speed of whatever the player is riding, too.
        let along = self.player.velocity;
        let b = self.physics.body_mut(rigid.0);
        b.held = false;
        // The thing sits at the end of a lever, so a flick of the wrist counts too.
        let arm = b.pos - hand.grip.pos;
        b.vel = (hand.velocity + hand.angular.cross(arm)) * scale + along;
        b.ang = hand.angular;
        if b.kind != BodyKind::Dynamic {
            // Nothing would ever slow it down again.
            (b.vel, b.ang) = (Vec3::ZERO, Vec3::ZERO);
        }
        let velocity = b.vel;
        self.emit(Event::Released { entity: h.entity, side, velocity });
    }

    fn hold_target(&self, side: Side) -> Option<(Entity, Transform)> {
        let h = self.focus[side as usize].holding?;
        let hand = self.input.hand(side);
        Some((h.entity, if h.by_ray { hand.aim } else { hand.grip }.compose(&h.offset)))
    }

    /// When the player teleports or snap-turns, held things jump with them instead of flying there through the scenery.
    pub(crate) fn bring_along(&mut self) {
        let (was, now) = (self.last_rig, self.input.rig);
        self.last_rig = now;
        if !self.note_travel(&was) {
            return;
        }
        for side in Side::BOTH {
            let Some(rigid) = self.held(side).and_then(|e| self.world.get::<Rigid>(e).copied()) else { continue };
            let b = self.physics.body(rigid.0);
            let to = now.compose(&was.relative(&Transform::new(b.pos, b.rot)));
            self.physics.teleport(rigid.0, to.pos, to.rot);
        }
    }

    /// Steer held objects by velocity, so they still bump into the world.
    pub(crate) fn drive_held(&mut self, time_left: f32) {
        // A platform is about to take the player along, much as it did last frame, and the hand with them.
        let along = if self.player.carried.len() < 0.3 { self.player.carried } else { Vec3::ZERO };
        for side in Side::BOTH {
            let Some((e, target)) = self.hold_target(side) else { continue };
            let Some(rigid) = self.world.get::<Rigid>(e).copied() else { continue };
            let b = self.physics.body_mut(rigid.0);
            b.vel = ((target.pos + along - b.pos) / time_left).clamp_len(40.0);
            b.ang = ((target.rot * b.rot.conj()).to_rotation_vector() / time_left).clamp_len(60.0);
        }
    }

    pub(crate) fn locomotion(&mut self) {
        let (left, right) = (self.input.hands[0], self.input.hands[1]);
        let look = self.input.head.forward();
        let fwd = if look.y.abs() > 0.98 { (self.input.head.rot * Vec3::Y).flat() * -look.y.signum() } else { look.flat() }.normalize();
        let side = fwd.cross(Vec3::Y);
        if self.player.walk && !self.player.gliding() && left.stick_x.hypot(left.stick_y) > 0.15 {
            self.input.rig.pos += (fwd * left.stick_y + side * left.stick_x) * (self.walk_speed * self.dt);
        }
        self.input.rig.pos.y += self.input.fly * self.walk_speed * self.dt;

        if right.stick_x.abs() < 0.3 {
            self.moving.snap_ready = true;
        }
        if self.player.turn && self.moving.snap_ready && right.stick_x.abs() > 0.75 && !self.moving.aiming {
            self.moving.snap_ready = false;
            // Turn about the head, not the middle of the play space.
            let q = Quat::rot_y(-right.stick_x.signum() * TURN);
            let pivot = self.input.head.pos;
            let rig = &mut self.input.rig;
            rig.pos = pivot + q * (rig.pos - pivot);
            rig.rot = (q * rig.rot).normalize();
        }

        if right.stick_y > 0.7 {
            self.moving.aiming = true;
        }
        self.moving.aiming &= self.player.teleport;
        if self.moving.aiming {
            self.input.place();
            self.aim_teleport();
            if right.stick_x.hypot(right.stick_y) < 0.3 {
                self.moving.aiming = false;
                if let Some(t) = self.moving.target.take() {
                    let head = self.input.head.pos - self.input.rig.pos;
                    self.input.rig.pos = t - head.flat();
                    self.player.halt();
                }
            }
        }
        self.input.place();
    }

    fn aim_teleport(&mut self) {
        self.moving.target = None;
        let aim = self.input.hands[1].aim;
        let (mut p, mut v) = (aim.pos, aim.forward() * 8.0);
        let mut path = vec![p];
        for _ in 0..80 {
            let step = v * 0.03;
            let hit = self.physics.raycast_where(p, step.normalize(), step.len(), |b| !b.is_sensor());
            if let Some(h) = hit {
                path.push(h.point);
                let b = self.physics.body(h.body);
                if h.normal.y > 0.7 && b.kind != BodyKind::Dynamic && !b.is_held() && b.footing != Footing::None {
                    self.moving.target = Some(h.point);
                }
                break;
            }
            p += step;
            v.y -= 9.8 * 0.03;
            path.push(p);
        }
        let m = if self.moving.target.is_some() { Material::glow(0.2, 1.2, 2.4) } else { Material::glow(2.2, 0.3, 0.2) };
        for s in path.windows(2) {
            self.render.line(s[0], s[1], 0.012, &m);
        }
        if let Some(t) = self.moving.target {
            let ring = |i: i32| {
                let (s, c) = (i as f32 / 24.0 * std::f32::consts::TAU).sin_cos();
                t + vec3(c * 0.3, 0.02, s * 0.3)
            };
            (0..24).for_each(|i| self.render.line(ring(i), ring(i + 1), 0.015, &m));
        }
    }

    pub(crate) fn draw_hands(&mut self) {
        for side in Side::BOTH {
            let i = side as usize;
            let hand = self.input.hands[i];
            if !hand.tracked || !self.show_hands {
                continue;
            }
            let body = Material::rgb(0.16, 0.17, 0.2).metal(0.2, 0.45);
            let accent = if side == Side::Left { Material::glow(0.1, 0.7, 1.6) } else { Material::glow(1.8, 0.5, 0.1) };
            let at = |p: Vec3, pitch: f32, s: Vec3| Transform { pos: hand.grip.point(p), rot: hand.grip.rot * Quat::rot_x(pitch), scale: s };
            // Grip, head, trigger, and a ring that glows with the squeeze.
            self.render.draw(self.render.cylinder, &at(vec3(0.0, -0.005, 0.03), 1.25, vec3(0.017, 0.1, 0.017)), &body);
            self.render.draw(self.render.cylinder, &at(vec3(0.0, 0.012, -0.03), 0.35, vec3(0.027, 0.022, 0.027)), &body);
            let pull = hand.trigger.value * 0.006;
            self.render.draw(self.render.cube, &at(vec3(0.0, -0.012, -0.045 + pull), 0.3, vec3(0.014, 0.022, 0.012)), &accent);
            let mut ring = accent;
            ring.emissive *= 0.4 + hand.squeeze.value;
            self.render.draw(self.render.cylinder, &at(vec3(0.0, 0.0235, -0.034), 0.35, vec3(0.02, 0.003, 0.02)), &ring);

            // Pointing ray; on the desktop the crosshair does this job.
            let f = self.focus[i];
            if self.show_lasers && !self.input.flat && f.holding.is_none() && !(side == Side::Right && self.moving.aiming) {
                let end = f.ray_hit.map_or(hand.aim.pos + hand.aim.forward() * 1.5, |h| h.0);
                let hot = f.hover.is_some();
                let m = if hot { Material::glow(1.8, 1.2, 0.2) } else { Material::glow(0.25, 0.28, 0.32) };
                self.render.line(hand.aim.pos + hand.aim.forward() * 0.05, end, if hot { 0.004 } else { 0.002 }, &m);
                if f.ray_hit.is_some() {
                    self.render.draw(self.render.sphere, &Transform::at(end).scaled(Vec3::splat(0.008)), &m);
                }
            }
        }
    }

    pub fn haptic(&self, side: Side, amplitude: f32, seconds: f32) {
        host::haptic(side as u32, amplitude, seconds);
    }
}
