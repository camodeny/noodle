//! Landscapes and welds, and bodies whose size, weight or kind changes while they are in play. See `torture.rs`.

use crate::math::*;
use crate::physics::*;
use crate::shape::*;

const DT: f32 = 1.0 / 72.0;
fn run(p: &mut Physics, seconds: f32) {
    (0..(seconds / DT).round() as usize).for_each(|_| p.step(DT));
}
fn space() -> Physics {
    let mut p = Physics::default();
    p.gravity = Vec3::ZERO;
    p
}
fn floor() -> Physics {
    let mut p = Physics::default();
    p.add(&Body::fixed(Shape::cuboid(vec3(50.0, 1.0, 50.0))), vec3(0.0, -0.5, 0.0), Quat::IDENTITY, None);
    p
}
fn land(at: impl Fn(f32, f32) -> f32) -> Physics {
    let mut p = Physics::default();
    let n = 41;
    let h = (0..n * n).map(|k| at((k % n) as f32 - 20.0, (k / n) as f32 - 20.0)).collect();
    p.add(&Body::fixed(Shape::heights(h, n, 1.0)), Vec3::ZERO, Quat::IDENTITY, None);
    p
}
fn hills(x: f32, z: f32) -> f32 {
    (x * 0.37 + z * 0.19).sin() * 0.45 + (z * 0.46).cos() * 0.48
}
fn cube(s: f32) -> Body {
    Body::dynamic(Shape::cuboid(Vec3::splat(s)))
}
fn shapes() -> [(&'static str, Shape); 5] {
    [
        ("box", Shape::cuboid(vec3(0.6, 0.4, 0.5))),
        ("ball", Shape::Sphere(0.27)),
        ("drum", Shape::cylinder(0.345, 0.58)),
        ("capsule", Shape::Capsule { half: 0.35, radius: 0.2 }),
        ("egg", Shape::ellipsoid(vec3(0.6, 0.3, 0.5))),
    ]
}
/// How deep a body is in the ground, by feeling all over its surface.
fn sunk(p: &Physics, id: BodyId) -> f32 {
    let (g, b) = (&p.body(0).shape, p.body(id));
    let Shape::Heights(g) = g else { panic!() };
    let mut deep = f32::MIN;
    let mut feel = |v: Vec3| {
        let v = b.pos + b.rot * v;
        if let Some((h, n)) = g.height(v.x, v.z) {
            deep = deep.max((h - v.y) * n.y);
        }
    };
    match &b.shape {
        Shape::Hull(h) => h.faces.iter().for_each(|f| {
            for i in 0..f.loop_.len() {
                let v = |k: usize| h.verts[f.loop_[k % f.loop_.len()] as usize];
                (0..8).for_each(|k| feel(v(i).lerp(v(i + 1), k as f32 / 8.0)));
            }
        }),
        s => {
            let (half, r) = if let Shape::Capsule { half, radius } = s { (*half, *radius) } else { (0.0, s.roundness()) };
            for k in 0..=16 {
                let c = b.pos + b.rot * vec3(0.0, (k as f32 / 8.0 - 1.0) * half, 0.0);
                deep = deep.max(r - g.distance(c, 2.0).map_or(f32::MAX, |d| d.0));
            }
        }
    }
    deep
}

/// Drop everything everywhere on rolling hills: it must lie on the ground, not in it, and go to sleep.
#[test]
fn things_settle_on_hills() {
    let mut bad = 0;
    for (name, shape) in shapes() {
        let (mut deepest, mut fastest, mut awake) = (0.0f32, 0.0f32, 0);
        for i in 0..40 {
            let f = i as f32;
            let mut p = land(hills);
            let at = vec3((f * 1.7).sin() * 12.0, 2.0, (f * 2.9).cos() * 12.0);
            let round = matches!(name, "ball" | "capsule" | "egg" | "drum");
            let id = p.add(&Body::dynamic(shape.clone()).friction(0.7).drag(0.0, if round { 3.0 } else { 0.5 }), at, Quat::rot_x(f) * Quat::rot_z(f * 1.3), None);
            for _ in 0..72 * 14 {
                p.step(DT);
                deepest = deepest.max(sunk(&p, id));
            }
            awake += !p.body(id).asleep as u32;
            fastest = fastest.max(p.body(id).vel.len());
        }
        println!("{name}: sank {:.1} mm at worst; {awake} of 40 still roll, at up to {fastest:.2} m/s", deepest * 1000.0);
        // Round things take their time in a hollow; the rest must be done.
        let rolls = matches!(name, "ball" | "capsule" | "drum");
        bad += (deepest > 0.02) as u32 + (awake > 0 && !rolls) as u32 + (fastest > 0.6) as u32;
    }
    assert_eq!(bad, 0);
}

/// Flat ground is hundreds of triangles, but nothing may notice.
#[test]
fn flat_ground_is_smooth() {
    let mut worst = 0.0f32;
    for (name, shape) in shapes() {
        let up = if let Shape::Capsule { radius, .. } = shape { radius } else { shape.world_half(&Mat3::from_quat(Quat::IDENTITY)).y };
        let lying = if name == "capsule" { Quat::rot_x(std::f32::consts::FRAC_PI_2) } else { Quat::IDENTITY };
        let (mut lost, mut hop) = (0.0f32, 0.0f32);
        for i in 0..24 {
            let mut p = land(|_, _| 0.0);
            p.bodies[0].friction = 0.0;
            let (a, speed) = (i as f32 / 24.0 * std::f32::consts::TAU, [0.5, 2.0, 6.0][i % 3]);
            let v = vec3(a.cos(), 0.0, a.sin()) * speed;
            let id = p.add(&Body::dynamic(shape.clone()), vec3(0.13, up, 0.21), Quat::rot_y(i as f32) * lying, None);
            run(&mut p, 0.3);
            p.body_mut(id).vel = v;
            for _ in 0..(5.0 / speed / DT) as usize {
                p.step(DT);
                hop = hop.max((p.body(id).pos.y - up).abs());
            }
            lost = lost.max(p.body(id).vel.distance(v) / speed);
        }
        println!("{name}: speed changed by up to {:.2}%, hopped {:.2} mm", lost * 100.0, hop * 1000.0);
        worst = worst.max(lost).max(hop * 10.0);
    }
    assert!(worst < 0.02);
}

/// A slope made of triangles slides and holds exactly like a solid ramp.
#[test]
fn slopes_obey_friction() {
    let mut worst = 0.0f32;
    for turn in 0..8 {
        let a = turn as f32 * std::f32::consts::FRAC_PI_4;
        let steep = 0.4f32;
        let mut p = land(|x, z| (x * a.cos() + z * a.sin()) * steep.tan());
        p.bodies[0].friction = 0.2;
        let n = vec3(-a.cos() * steep.sin(), steep.cos(), -a.sin() * steep.sin());
        let id = p.add(&cube(0.3).friction(0.2), n * 0.15, Quat::from_to(Vec3::Y, n), None);
        run(&mut p, 1.0);
        let want = 9.81 * (steep.sin() - 0.2 * steep.cos());
        worst = worst.max((p.body(id).vel.len() / want - 1.0).abs());
    }
    println!("sliding speed off by up to {:.1}%", worst * 100.0);
    assert!(worst < 0.03);
}

/// Shots at the ground from all angles: none may pass through, and shots over a crest must not touch it.
#[test]
fn shots_at_the_ground() {
    let (mut through, mut clipped) = (0, 0);
    for i in 0..600 {
        let f = i as f32;
        let speed = [5.0, 20.0, 60.0, 120.0][i % 4];
        let mut p = land(hills);
        let shape = shapes()[i % 5].1.clone();
        let from = vec3((f * 1.7).sin() * 9.0, 3.0, (f * 2.3).cos() * 9.0);
        let dir = vec3((f * 0.7).sin(), -0.3 - (f * 0.37).sin().abs(), (f * 1.1).cos()).normalize();
        let mut b = Body::dynamic(shape).velocity(dir * speed);
        b.angular = vec3((f * 0.3).sin(), (f * 0.9).cos(), 0.3) * 20.0;
        let id = p.add(&b, from, Quat::rot_x(f), None);
        let mut under = 0;
        for _ in 0..144 {
            p.step(DT);
            let at = p.body(id).pos;
            let Shape::Heights(g) = &p.body(0).shape else { panic!() };
            // A corner may dig in for a moment, but it must come out again.
            under = if g.height(at.x, at.z).is_some_and(|h| at.y < h.0 - 0.05) { under + 1 } else { 0 };
            if under > 10 {
                through += 1;
                println!("  {speed} m/s shot {i} got through at {at:?}");
                break;
            }
        }
    }
    // A long ridge, 2 m high: skim over the top at a clear 5 cm.
    for i in 0..96 {
        let mut p = land(|x, _| 2.0 - x.abs() * 0.8);
        p.gravity = Vec3::ZERO;
        let (speed, rise) = ([5.0, 20.0, 60.0][i % 3], (i % 5) as f32 * 0.15);
        let dir = vec3(1.0, rise, 0.1).normalize();
        let up = vec3(-rise, 1.0, 0.0).normalize();
        let id = p.add(&Body::dynamic(Shape::Sphere(0.1)).velocity(dir * speed), vec3(0.0, 2.0, 0.3) + up * 0.15 - dir * (2.0 + i as f32 / 96.0 * speed * DT), Quat::IDENTITY, None);
        run(&mut p, 4.0 / speed);
        clipped += (p.body(id).vel.distance(dir * speed) > speed * 0.01) as u32;
    }
    println!("{through} of 600 shots went through the ground; {clipped} of 96 bounced off the air above a ridge");
    assert_eq!((through, clipped), (0, 0));
}

/// A plank over a roof's ridge touches it nowhere near any corner. It must lie there, not sink.
#[test]
fn ridges_hold_things_up() {
    let mut p = land(|x, _| -x.abs() * 0.5);
    let plank = p.add(&Body::dynamic(Shape::cuboid(vec3(1.6, 0.1, 0.5))).friction(0.8), vec3(0.0, 0.06, 0.3), Quat::IDENTITY, None);
    let pole = p.add(&Body::dynamic(Shape::Capsule { half: 0.8, radius: 0.05 }).friction(0.8), vec3(0.0, 0.06, 4.3), Quat::rot_z(std::f32::consts::FRAC_PI_2), None);
    let mut low = 1.0f32;
    for _ in 0..36 {
        p.step(DT);
        low = low.min(p.body(plank).pos.y - 0.05).min(p.body(pole).pos.y - 0.05);
    }
    println!("lowest either got: {:.1} mm", low * 1000.0);
    assert!(low > -0.01);
}

/// Two things welded together, thrown spinning: they must stay put against each other, and nothing may be made or lost.
#[test]
fn welds_hold_when_thrown() {
    let mut worst = 0.0f32;
    for (what, ma, mb, spin) in [("alike", 3.0, 3.0, 8.0), ("fast", 3.0, 3.0, 25.0), ("40 kg to 1 kg", 40.0, 1.0, 10.0), ("1 kg to 40 kg", 1.0, 40.0, 10.0)] {
        let mut p = space();
        let v = vec3(4.0, 3.0, -2.0);
        let a = p.add(&cube(0.6).mass(ma).velocity(v).drag(0.0, 0.0), Vec3::ZERO, Quat::rot_x(0.3), None);
        let b = p.add(&cube(0.4).mass(mb).velocity(v).drag(0.0, 0.0), vec3(1.4, 0.3, 0.0), Quat::rot_y(1.0), None);
        p.weld(a, b);
        let see = |p: &Physics| Transform::new(p.body(a).pos, p.body(a).rot).relative(&Transform::new(p.body(b).pos, p.body(b).rot));
        let was = see(&p);
        // Set the pair turning about its shared middle, not each about its own.
        let middle = p.body(a).pos.lerp(p.body(b).pos, mb / (ma + mb));
        let w = vec3(0.2, 1.0, 0.4).normalize() * spin;
        for id in [a, b] {
            let arm = p.body(id).pos - middle;
            let b = p.body_mut(id);
            (b.vel, b.ang) = (v + w.cross(arm), w);
        }
        let (mut off, mut turned) = (0.0f32, 0.0f32);
        for _ in 0..216 {
            p.step(DT);
            let now = see(&p);
            off = off.max(now.pos.distance(was.pos));
            turned = turned.max((now.rot * was.rot.conj()).to_rotation_vector().len());
        }
        let total = p.body(a).vel * ma + p.body(b).vel * mb;
        let lost = total.distance(v * (ma + mb)) / (v.len() * (ma + mb));
        let kept = p.body(a).ang.len() / spin;
        println!("{what}: slipped {:.2} mm and {:.2} degrees; momentum off by {:.4}%; still turning at {:.0}%", off * 1000.0, turned.to_degrees(), lost * 100.0, kept * 100.0);
        worst = worst.max(off * 100.0).max(turned * 20.0).max(lost * 1000.0);
    }
    assert!(worst < 1.0);
}

/// Eight crates in a row, welded end to end, dropped, thrown about, and cut in the middle.
#[test]
fn a_welded_chain() {
    let mut p = floor();
    let ids: Vec<_> = (0..8).map(|i| p.add(&cube(0.3).mass(3.0), vec3(i as f32 * 0.32, 1.5, 0.0), Quat::IDENTITY, None)).collect();
    let welds: Vec<_> = ids.windows(2).map(|w| p.weld(w[0], w[1])).collect();
    p.body_mut(ids[0]).vel = vec3(0.0, 6.0, 5.0);
    let mut bend = 0.0f32;
    for _ in 0..72 * 8 {
        p.step(DT);
        for (i, id) in ids.iter().enumerate() {
            let (a, b) = (p.body(ids[0]), p.body(*id));
            bend = bend.max((a.pos + a.rot * vec3(i as f32 * 0.32, 0.0, 0.0)).distance(b.pos));
        }
    }
    let slept = ids.iter().all(|i| p.body(*i).asleep);
    println!("bent {:.1} mm out of line at worst; asleep {slept}", bend * 1000.0);
    assert!(slept && bend < 0.05);
    // Lift one end: all of it wakes and follows, but only as far as the cut.
    assert!(p.unweld(welds[3]) && !p.unweld(welds[3]));
    run(&mut p, 2.0);
    let far = p.body(ids[7]).pos;
    p.body_mut(ids[0]).vel = vec3(0.0, 4.0, 0.0);
    p.step(DT);
    assert!(!p.body(ids[3]).asleep && p.body(ids[7]).asleep);
    run(&mut p, 1.0);
    assert!(p.body(ids[7]).pos.distance(far) < 0.01);
    p.remove(ids[1]);
    run(&mut p, 0.1);
    assert_eq!(p.joints().len(), 4);
}

/// Hang a heavy thing from a frozen one, then swing the frozen one about.
#[test]
fn hanging_from_something_frozen() {
    let mut p = Physics::default();
    let hook = p.add(&cube(0.4).mass(3.0), vec3(0.0, 3.0, 0.0), Quat::IDENTITY, None);
    p.set_kind(hook, BodyKind::Kinematic);
    let load = p.add(&cube(0.5).mass(48.0), vec3(1.0, 2.6, 0.0), Quat::IDENTITY, None);
    p.weld(hook, load);
    run(&mut p, 2.0);
    let sag = p.body(load).pos.distance(vec3(1.0, 2.6, 0.0));
    let mut off = 0.0f32;
    for i in 0..216 {
        let a = i as f32 * DT * 2.0;
        let (pos, rot) = (vec3(a.sin(), 3.0, 1.0 - a.cos()), Quat::rot_y(a));
        p.move_to(hook, pos, rot);
        p.begin_frame();
        p.steer(DT);
        p.step(DT);
        p.end_frame();
        let hook = p.body(hook);
        assert!(hook.pos.distance(pos) < 1e-3);
        off = off.max((hook.pos + hook.rot * vec3(1.0, -0.4, 0.0)).distance(p.body(load).pos));
    }
    println!("sags {:.1} mm; swung about it strays {:.1} mm", sag * 1000.0, off * 1000.0);
    assert!(sag < 0.005 && off < 0.02);
}

/// A platform flown in a circle, a box on it, told where to be each frame. It stops when nobody drives it.
#[test]
fn platforms_carry() {
    let mut p = Physics::default();
    let lift = p.add(&Body::kinematic(Shape::cuboid(vec3(1.85, 0.21, 1.85))), Vec3::ZERO, Quat::IDENTITY, None);
    let b = p.add(&cube(0.4).friction(0.7), vec3(0.3, 0.31, 0.2), Quat::IDENTITY, None);
    let frame = |p: &mut Physics, to: Option<(Vec3, Quat)>| {
        if let Some((pos, rot)) = to {
            p.move_to(lift, pos, rot);
        }
        p.begin_frame();
        p.steer(DT);
        p.step(DT);
        p.end_frame();
    };
    let mut worst = 0.0f32;
    let mut end = Vec3::ZERO;
    for i in 0..360 {
        // Setting off gently.
        let t = i as f32 * DT;
        let t = t - 1.0 + (-t).exp();
        end = vec3((t * 1.2).sin() * 1.5, t * 0.6, (t * 1.2).cos() * 1.5 - 1.5);
        frame(&mut p, Some((end, Quat::rot_y(t * 0.8))));
        let l = p.body(lift);
        worst = worst.max((l.pos + l.rot * vec3(0.3, 0.305, 0.2)).distance(p.body(b).pos));
        assert!(!p.body(b).asleep);
    }
    (0..72 * 2).for_each(|_| frame(&mut p, None));
    println!("box slid {:.0} mm on the way; platform stopped {:.2} mm from where it was sent", worst * 1000.0, p.body(lift).pos.distance(end) * 1000.0);
    assert!(worst < 0.1 && p.body(lift).pos.distance(end) < 1e-3 && p.body(b).asleep);
}

/// Grow and shrink things where they lie, in a stack and against a wall.
#[test]
fn growing_and_shrinking() {
    let mut p = floor();
    let ids: Vec<_> = (0..3).map(|i| p.add(&cube(0.6).mass(3.0), vec3(0.0, 0.3 + 0.6 * i as f32, 0.0), Quat::IDENTITY, None)).collect();
    run(&mut p, 2.0);
    assert!(ids.iter().all(|i| p.body(*i).asleep));
    let mut fastest = 0.0f32;
    let mut size = 0.6;
    for (k, _) in [1.4f32, 1.4, 1.0 / 1.4, 1.0 / 1.4, 1.0 / 1.4, 1.4].iter().zip(0..) {
        let shape = p.body(ids[1]).shape.scaled(Vec3::splat(*k));
        size *= k;
        p.set_shape(ids[1], shape);
        for _ in 0..144 {
            p.step(DT);
            fastest = ids.iter().map(|i| p.body(*i).vel.len()).fold(fastest, f32::max);
        }
        let (mid, top) = (p.body(ids[1]).pos, p.body(ids[2]).pos);
        println!("at {size:.2} m: middle {:.3} m up, top {:.3}", mid.y, top.y);
        assert!((mid.y - 0.6 - size / 2.0).abs() < 0.01 && (top.y - 0.9 - size).abs() < 0.01);
    }
    // Beside a wall, it has to make room.
    let mut p = floor();
    p.add(&Body::fixed(Shape::cuboid(vec3(0.2, 3.0, 3.0))), vec3(-0.41, 1.5, 0.0), Quat::IDENTITY, None);
    let id = p.add(&cube(0.6), vec3(0.0, 0.3, 0.0), Quat::IDENTITY, None);
    run(&mut p, 1.0);
    p.set_shape(id, Shape::cuboid(Vec3::splat(1.2)));
    run(&mut p, 2.0);
    let at = p.body(id).pos;
    println!("grown beside a wall: {:.1} mm from it", (at.x - 0.6 + 0.31) * 1000.0);
    assert!(at.x - 0.6 + 0.31 > -0.005 && at.x < 0.6 && (at.y - 0.6).abs() < 0.005 && p.body(id).asleep);
    println!("fastest anything moved: {fastest:.2} m/s");
    assert!(fastest < 4.0 && (size - 0.6).abs() < 1e-3);
}

/// Shapes at other sizes weigh and measure what they should.
#[test]
fn scaled_shapes() {
    let by = vec3(1.5, 0.5, 2.0);
    let at = |s: &Shape| s.world_half(&Mat3::from_quat(Quat::IDENTITY));
    for (name, s) in shapes() {
        let t = s.scaled(by);
        let even = s.scaled(Vec3::splat(2.0));
        println!("{name}: {:?} -> {:?}", at(&s), at(&t));
        assert!((even.volume() / s.volume() - 8.0).abs() < 1e-3 && at(&even).distance(at(&s) * 2.0) < 1e-4);
        assert!((even.unit_inertia() - s.unit_inertia() * 4.0).len() < 1e-3);
        if name != "capsule" {
            assert!((t.volume() / s.volume() - 1.5).abs() < 1e-3 && at(&t).distance(at(&s) * by) < 0.03);
        }
    }
}

/// Freeze things as they fall, thaw them, change their weight, bounce and pull.
#[test]
fn freeze_thaw_float_bounce() {
    let mut p = floor();
    let b = p.add(&cube(0.3).mass(2.0), vec3(0.0, 3.0, 0.0), Quat::IDENTITY, None);
    run(&mut p, 0.3);
    p.set_kind(b, BodyKind::Kinematic);
    let at = p.body(b).pos;
    run(&mut p, 1.0);
    assert_eq!(p.body(b).pos, at);
    // Frozen, it is a stepping stone.
    let rider = p.add(&cube(0.2), at + vec3(0.0, 0.25, 0.0), Quat::IDENTITY, None);
    run(&mut p, 2.0);
    assert!(p.body(rider).asleep && p.body(rider).pos.y > at.y + 0.24);
    p.remove(rider);
    p.set_kind(b, BodyKind::Dynamic);
    run(&mut p, 3.0);
    assert!((p.body(b).pos.y - 0.15).abs() < 0.01, "thawed things fall: {:?}", p.body(b).pos);

    p.set_mass(b, 8.0);
    assert!((p.body(b).inv_mass - 0.125).abs() < 1e-6 && p.body(b).mass() == 8.0);
    // No pull: a nudge sends it up for good. Drag brings it to rest in the air.
    (p.body_mut(b).gravity, p.body_mut(b).vel) = (0.0, vec3(0.0, 1.0, 0.0));
    run(&mut p, 1.0);
    assert!((p.body(b).pos.y - 1.15).abs() < 0.02);
    p.body_mut(b).drag = 2.0;
    run(&mut p, 4.0);
    println!("drifts to a stop {:.2} m up, at {:.4} m/s", p.body(b).pos.y, p.body(b).vel.len());
    assert!((p.body(b).pos.y - 1.65).abs() < 0.03);
    // Bouncy: comes back most of the way.
    let s = p.body_mut(b);
    (s.gravity, s.drag, s.restitution) = (1.0, 0.0, 0.95);
    let (mut low, mut top) = (false, 0.0f32);
    for _ in 0..100 {
        p.step(DT);
        low |= p.body(b).pos.y < 0.2;
        top = if low { top.max(p.body(b).pos.y) } else { 0.0 };
    }
    assert!(top > 1.2, "bounced to {top}");
}

/// Ghosts: seen by rays and overlap tests, felt by nothing, and solid again on request.
#[test]
fn sensors() {
    let mut p = floor();
    let ghost = p.add(&Body::kinematic(Shape::cuboid(Vec3::ONE)).sensor(), vec3(0.0, 1.0, 0.0), Quat::IDENTITY, None);
    let ball = p.add(&Body::dynamic(Shape::Sphere(0.1)), vec3(0.0, 2.5, 0.0), Quat::IDENTITY, None);
    let mut inside = 0;
    for _ in 0..72 {
        p.step(DT);
        let hits = p.touching(ghost, |b| b.kind == BodyKind::Dynamic);
        inside += (hits.len() == 1 && hits[0].body == ball) as u32;
    }
    assert!((p.body(ball).pos.y - 0.1).abs() < 0.01 && inside > 5, "fell through, seen for {inside} frames");
    assert_eq!(p.raycast(vec3(0.0, 1.0, 5.0), -Vec3::Z, 9.0, None).unwrap().body, ghost);
    assert!(p.raycast_where(vec3(0.0, 1.0, 5.0), -Vec3::Z, 9.0, |b| !b.is_sensor()).is_none());
    let boulder = p.add(&Body::dynamic(Shape::Sphere(0.1)), vec3(0.0, 2.5, 0.0), Quat::IDENTITY, None);
    p.set_sensor(ghost, false);
    run(&mut p, 2.0);
    assert!((p.body(boulder).pos.y - 1.6).abs() < 0.01);
    // Turning it back into a ghost drops what slept on it.
    p.set_sensor(ghost, true);
    run(&mut p, 2.0);
    assert!(p.body(boulder).pos.y < 0.6);
}

/// Push a ball about with `sweep` and check it against rays from its middle at a box grown by the ball's size.
#[test]
fn sweeps_find_the_first_thing() {
    let mut p = space();
    let half = vec3(0.5, 0.3, 0.2);
    p.add(&Body::fixed(Shape::cuboid(half * 2.0)), Vec3::ZERO, Quat::IDENTITY, None);
    let (mut hits, mut wrong) = (0, 0);
    for i in 0..3000 {
        let f = i as f32;
        let from = vec3((f * 1.3).sin(), (f * 2.7).cos(), (f * 0.9).sin()).normalize() * 3.0;
        let dir = (vec3((f * 3.1).sin(), (f * 1.9).cos(), (f * 2.3).sin()) * 0.7 - from).normalize();
        let near = |t: f32| { let c = from + dir * t; (c - c.max(-half).min(half)).len() - 0.15 };
        let want = (0..5000).map(|k| k as f32 * 0.001).find(|t| near(*t) <= 0.0);
        if want.is_none() && (0..5000).any(|k| near(k as f32 * 0.001) < 0.003) {
            continue;
        }
        let got = p.sweep(&Shape::Sphere(0.15), from, Quat::IDENTITY, dir, 5.0, |_| true);
        hits += want.is_some() as u32;
        let ok = match (want, &got) {
            (Some(w), Some(g)) => (w - g.distance).abs() < 0.03 && g.normal.dot(dir) < 0.0 && near(g.distance).abs() < 0.003,
            (None, None) => true,
            _ => false,
        };
        if !ok {
            wrong += 1;
            println!("  {i}: want {want:?}, got {:?}", got.map(|g| (g.distance, near(g.distance))));
        }
    }
    println!("{wrong} of 3000 sweeps wrong ({hits} should hit)");
    assert!(wrong == 0 && hits > 500);
    let q = land(hills);
    for i in 0..200 {
        let f = i as f32;
        let from = vec3((f * 1.7).sin() * 9.0, 4.0, (f * 2.3).cos() * 9.0);
        let h = q.sweep(&Shape::cuboid(vec3(0.4, 0.2, 0.3)), from, Quat::rot_y(f), vec3(0.3, -1.0, 0.1).normalize(), 20.0, |_| true).expect("ground below");
        assert!(h.normal.y > 0.4, "{h:?}");
        assert!((q.near(h.point, 0.05, |_| true)[0].distance).abs() < 0.01);
    }
}

/// Every kind of change at random to a crowd of things, for a while. Numbers must stay numbers and nothing may leave through the ground.
#[test]
fn everything_changes_at_once() {
    let mut seed = 3u32;
    let mut rnd = move || {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        (seed >> 8) as f32 / (1 << 24) as f32
    };
    let mut p = land(|x, z| hills(x, z) + ((x.abs().max(z.abs()) - 15.0).max(0.0) * 1.5));
    let mut ids: Vec<BodyId> = Vec::new();
    let (mut fell, mut fastest, mut most) = (0, 0.0f32, 0);
    for i in 0..20_000 {
        if ids.len() < 25 {
            let s = shapes()[(rnd() * 4.99) as usize].1.clone();
            ids.push(p.add(&Body::dynamic(s).mass(0.5 + rnd() * 40.0).friction(0.7), vec3(rnd() * 16.0 - 8.0, 3.0 + rnd() * 4.0, rnd() * 16.0 - 8.0), Quat::rot_x(rnd() * 6.0), None));
        }
        let id = ids[(rnd() * ids.len() as f32) as usize];
        let other = ids[(rnd() * ids.len() as f32) as usize];
        match (rnd() * 90.0) as u32 {
            0 => p.set_kind(id, BodyKind::Kinematic),
            1..=3 => p.set_kind(id, BodyKind::Dynamic),
            4 => {
                let k = [1.4, 1.0 / 1.4, 0.7, 1.2][(rnd() * 3.99) as usize];
                let shape = p.body(id).shape.scaled(vec3(k, if rnd() < 0.2 { 0.6 } else { k }, k));
                let size = shape.world_half(&Mat3::from_quat(Quat::IDENTITY));
                if size.max_element() < 1.0 && size.x.min(size.y).min(size.z) > 0.05 {
                    p.set_shape(id, shape);
                }
            }
            5 if id != other && p.joints().len() < 12 && p.body(id).pos.distance(p.body(other).pos) < 2.5 => {
                p.weld(id, other);
            }
            6 => {
                p.unweld_all(id);
            }
            7 => p.set_sensor(id, rnd() < 0.15 && p.body(id).kind != BodyKind::Dynamic),
            8 => p.set_mass(id, 0.3 + rnd() * 50.0),
            9 => p.body_mut(id).vel = vec3(rnd() * 20.0 - 10.0, rnd() * 10.0, rnd() * 20.0 - 10.0),
            10 => p.body_mut(id).ang = vec3(rnd(), rnd(), rnd()) * 30.0,
            11 => {
                p.remove(id);
                ids.retain(|i| *i != id);
            }
            12 => p.body_mut(id).gravity = (rnd() * 3.0).floor() * 0.5,
            13 => {
                // A wild platform.
                p.set_kind(id, BodyKind::Kinematic);
                let at = p.body(id).pos + vec3(rnd() - 0.5, rnd() * 0.5, rnd() - 0.5);
                let turned = Quat::rot_y(rnd() * 0.4 - 0.2) * p.body(id).rot;
                p.move_to(id, at, turned);
            }
            _ => {}
        }
        p.begin_frame();
        p.steer(1.0 / 90.0);
        p.step(1.0 / 90.0);
        p.end_frame();
        most = most.max(p.contacts());
        for id in ids.clone() {
            let b = p.body(id);
            assert!(b.pos.is_finite() && b.vel.is_finite() && b.ang.is_finite() && b.rot.is_finite(), "frame {i}");
            fastest = fastest.max(b.vel.len());
            let Shape::Heights(g) = &p.body(0).shape else { panic!() };
            let under = g.height(b.pos.x, b.pos.z).is_none_or(|h| b.pos.y < h.0 - 0.3) && !b.is_sensor();
            if under || b.pos.y > 60.0 || b.is_sensor() && b.kind == BodyKind::Dynamic {
                fell += (under && g.height(b.pos.x, b.pos.z).is_some() && b.kind == BodyKind::Dynamic) as u32;
                p.remove(id);
                ids.retain(|i| *i != id);
            }
        }
    }
    println!("{fell} went through the ground in 20,000 frames; fastest thing {fastest:.0} m/s; at most {most} contacts; {} slots", p.bodies.len());
    assert!(fell <= 2 && fastest < 80.0 && p.bodies.len() < 60);
}

/// `cargo test -p noodle --release changes_cost -- --ignored --nocapture`
#[test]
#[ignore]
fn changes_cost() {
    let n = 201;
    let h: Vec<_> = (0..n * n).map(|k| hills((k % n) as f32, (k / n) as f32)).collect();
    let ground = Body::fixed(Shape::heights(h, n, 1.0));
    let time = |what: &str, times: usize, f: &mut dyn FnMut(f32)| {
        let t = std::time::Instant::now();
        (0..times).for_each(|i| f(i as f32));
        println!("{what}: {:.2} us", t.elapsed().as_secs_f64() * 1e6 / times as f64);
    };
    let mut p = Physics::default();
    p.add(&ground, Vec3::ZERO, Quat::IDENTITY, None);
    let mut sum = 0.0;
    time("ray, 70 m level", 20000, &mut |f| sum += p.raycast(vec3(-35.0, 1.5, f.sin() * 30.0), vec3(1.0, -0.001, 0.1).normalize(), 70.0, None).map_or(0.0, |h| h.distance));
    time("ray, straight down", 100000, &mut |f| sum += p.raycast(vec3(f.sin() * 30.0, 5.0, f.cos() * 30.0), -Vec3::Y, 80.0, None).unwrap().distance);
    time("hand probe near the ground", 100000, &mut |f| sum += p.near(vec3(f.sin() * 30.0, 0.3, f.cos() * 30.0), 0.08, |_| true).len() as f32);
    time("box swept down 4 m", 20000, &mut |f| sum += p.sweep(&Shape::Sphere(0.2), vec3(f.sin() * 30.0, 4.0, 0.0), Quat::IDENTITY, -Vec3::Y, 8.0, |_| true).unwrap().distance);
    for (name, shape) in shapes() {
        let mut p = Physics::default();
        p.add(&ground, Vec3::ZERO, Quat::IDENTITY, None);
        for i in 0..100 {
            let id = p.add(&Body::dynamic(shape.clone()).friction(0.7), vec3((i % 10) as f32 * 1.5 - 7.0, 1.4, (i / 10) as f32 * 1.5 - 7.0), Quat::IDENTITY, None);
            p.body_mut(id).keep_awake = true;
        }
        run(&mut p, 3.0);
        time(&format!("step, 100 awake on hills, {name}"), 300, &mut |_| p.step(DT));
    }
    let mut p = floor();
    let ids: Vec<_> = (0..16).map(|i| p.add(&cube(0.3), vec3(i as f32 * 0.5, 0.15, 0.0), Quat::IDENTITY, None)).collect();
    ids.iter().for_each(|i| p.body_mut(*i).keep_awake = true);
    run(&mut p, 0.5);
    time("step, 16 awake boxes", 2000, &mut |_| p.step(DT));
    ids.chunks(2).for_each(|c| { p.weld(c[0], c[1]); });
    time("step, the same with 8 welds", 2000, &mut |_| p.step(DT));
    assert!(sum != 0.5);
}

/// Nothing turns a loose body into ground.
#[test]
fn a_loose_body_cannot_become_ground() {
    let mut p = Physics::default();
    let id = p.add(&Body::dynamic(Shape::Sphere(0.5)), vec3(0.0, 5.0, 0.0), Quat::IDENTITY, None);
    let ground = || Shape::heights(vec![0.0; 9], 3, 1.0);
    p.set_shape(id, ground());
    assert!(matches!(p.body(id).shape, Shape::Sphere(_)));
    p.set_kind(id, BodyKind::Static);
    p.set_shape(id, ground());
    assert!(matches!(p.body(id).shape, Shape::Heights(_)));
}
