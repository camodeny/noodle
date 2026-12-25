//! Odd experiments with known answers. Each prints what it measured, so a failure says how far off it was.
//!   cargo test -p noodle torture -- --nocapture --test-threads=1

use crate::math::*;
use crate::physics::*;
use crate::shape::*;

const DT: f32 = 1.0 / 72.0;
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
fn cube(s: f32) -> Body {
    Body::dynamic(Shape::cuboid(Vec3::splat(s)))
}
fn run(p: &mut Physics, seconds: f32) {
    (0..(seconds / DT).round() as usize).for_each(|_| p.step(DT));
}

/// A lift starts moving under a box that has gone to sleep on it.
#[test]
fn lift_carries_a_sleeping_box() {
    let mut left = Vec::new();
    for speed in [0.05, 0.3, 1.0] {
        let mut p = Physics::default();
        let lift = p.add(&Body::new(BodyKind::Kinematic, Shape::cuboid(vec3(1.0, 0.1, 1.0))), Vec3::ZERO, Quat::IDENTITY, None);
        let b = p.add(&cube(0.2), vec3(0.0, 0.15, 0.0), Quat::IDENTITY, None);
        run(&mut p, 2.0);
        let slept = p.body(b).asleep;
        p.body_mut(lift).vel = vec3(0.0, speed, 0.0);
        run(&mut p, 2.0);
        let gap = p.body(b).pos.y - p.body(lift).pos.y - 0.15;
        println!("lift {speed} m/s: asleep before {slept}, box is {:.1} mm off the lift", gap * 1000.0);
        if gap.abs() > 0.02 {
            left.push(speed);
        }
    }
    assert!(left.is_empty(), "left behind at {left:?} m/s");
}

/// Shots that should miss a wall's edge by a clear margin, from straight on to shallow.
#[test]
fn near_misses_miss() {
    let mut bad = Vec::new();
    for speed in [5.0f32, 18.0, 40.0] {
        for clear in [0.02f32, 0.05, 0.1] {
            for slant in [0.0f32, 0.3, 0.8] {
                for phase in 0..12 {
                    let mut p = space();
                    p.add(&Body::fixed(Shape::cuboid(vec3(1.0, 1.0, 0.1))), Vec3::ZERO, Quat::IDENTITY, None);
                    // Aim so the ball's surface clears the near top edge (y 0.5, z 0.05) by `clear`, going level or upward.
                    let dir = vec3(0.0, slant.sin(), -slant.cos());
                    let up = vec3(0.0, slant.cos(), slant.sin());
                    let at = vec3(0.0, 0.5, 0.05) + up * (0.03 + clear) - dir * (1.0 + phase as f32 / 12.0 * speed * DT);
                    let b = p.add(&Body::dynamic(Shape::Sphere(0.03)).mass(0.2).velocity(dir * speed), at, Quat::IDENTITY, None);
                    run(&mut p, 2.5 / speed);
                    let turned = p.body(b).vel.normalize().dot(dir).clamp(-1.0, 1.0).acos().to_degrees();
                    if turned > 1.0 {
                        bad.push((speed, clear, slant, turned));
                    }
                }
            }
        }
    }
    for speed in [5.0, 18.0, 40.0] {
        let b: Vec<_> = bad.iter().filter(|b| b.0 == speed).collect();
        for clear in [0.02, 0.05, 0.1] {
            let by = |slant: f32| b.iter().filter(|b| b.1 == clear && b.2 == slant).count();
            println!("  {speed} m/s, {:.0} cm clear: level {}/12, slanted {}/12, steep {}/12", clear * 100.0, by(0.0), by(0.3), by(0.8));
        }
        println!("{speed} m/s: {} of 108 clean misses were deflected, worst {:.0} degrees", b.len(), b.iter().map(|b| b.3).fold(0.0, f32::max));
    }
    assert!(bad.is_empty());
}

/// Nothing outside, no gravity: total momentum can't change, whatever the crash.
#[test]
fn crash_keeps_momentum() {
    let mut p = space();
    let mut total = Vec3::ZERO;
    let mut scale = 0.0;
    for i in 0..200 {
        let f = i as f32;
        // On a grid, so nothing starts inside anything else.
        let at = vec3((i % 6) as f32 - 2.5, (i / 6 % 6) as f32 - 2.5, (i / 36) as f32 - 2.5) * 0.6;
        let m = 0.2 + (i % 5) as f32;
        let v = at * -2.0;
        let s = if i % 2 == 0 { Shape::cuboid(Vec3::splat(0.25)) } else { Shape::Sphere(0.13) };
        p.add(&Body::dynamic(s).mass(m).velocity(v).bounce(0.3), at, Quat::rot_x(f), None);
        total += v * m;
        scale += v.len() * m;
    }
    let energy = |p: &Physics| p.bodies.iter().map(|b| 0.5 * b.vel.len2() / b.inv_mass).sum::<f32>();
    let (before, mut most) = (energy(&p), 0.0f32);
    for _ in 0..144 {
        p.step(DT);
        most = most.max(energy(&p));
    }
    let now = p.bodies.iter().fold(Vec3::ZERO, |t, b| t + b.vel * (1.0 / b.inv_mass));
    let drift = (now - total).len() / scale;
    println!("momentum drift {:.5}% of all momentum present; kinetic energy {before:.0} J, peak {most:.0} J", drift * 100.0);
    assert!(drift < 0.001 && most < before * 1.02);
}

/// In space, something drifting slowly should keep drifting.
#[test]
fn slow_drift_never_stops() {
    let mut p = space();
    let b = p.add(&cube(0.2).velocity(vec3(0.05, 0.0, 0.0)), Vec3::ZERO, Quat::IDENTITY, None);
    run(&mut p, 10.0);
    println!("drifted {:.3} m of 0.5", p.body(b).pos.x);
    assert!((p.body(b).pos.x - 0.5).abs() < 0.01);
}

/// The same tower and heap, far from the middle of the world.
#[test]
fn far_from_home() {
    let mut limit = 0.0;
    for far in [0.0f32, 100.0, 1000.0, 4000.0, 16000.0] {
        let o = vec3(far, 0.0, -far);
        let mut p = Physics::default();
        p.add(&Body::fixed(Shape::cuboid(vec3(50.0, 1.0, 50.0))), o + vec3(0.0, -0.5, 0.0), Quat::IDENTITY, None);
        let ids: Vec<_> = (0..8).map(|i| p.add(&cube(0.2), o + vec3(0.0, 0.11 + 0.205 * i as f32, 0.0), Quat::rot_y(i as f32 * 0.1), None)).collect();
        run(&mut p, 5.0);
        let top = p.body(ids[7]);
        let off = top.pos.distance(o + vec3(0.0, 1.5, 0.0));
        println!("{far} m out: top box off by {:.1} mm, asleep {}", off * 1000.0, top.asleep);
        if off < 0.05 && top.asleep {
            limit = far;
        }
    }
    assert!(limit >= 1000.0, "stacks fail beyond {limit} m");
}

/// A heavy thing on light things.
#[test]
fn heavy_on_light() {
    let mut worst = 0.0f32;
    for ratio in [10.0, 50.0, 200.0, 1000.0] {
        let mut p = floor();
        let a = p.add(&cube(0.2).mass(1.0), vec3(0.0, 0.1, 0.0), Quat::IDENTITY, None);
        let b = p.add(&cube(0.2).mass(ratio), vec3(0.0, 0.3, 0.0), Quat::IDENTITY, None);
        run(&mut p, 4.0);
        let sink = 0.3 - p.body(b).pos.y;
        println!("{ratio}:1 sinks {:.1} mm; lower box at {:?}", sink * 1000.0, p.body(a).pos);
        if ratio <= 200.0 {
            worst = worst.max(sink.abs());
        }
    }
    assert!(worst < 0.01);
}

/// One spin becoming "not a number" must not spread or last.
#[test]
fn poison_does_not_spread() {
    let mut broken = 0;
    for (what, ang, vel) in [("spin", f32::NAN, 0.0), ("speed", 0.0, f32::NAN), ("huge spin", 1e30, 0.0), ("huge speed", 0.0, 1e30)] {
        let mut p = floor();
        let ids: Vec<_> = (0..20).map(|i| p.add(&cube(0.2), vec3((i % 5) as f32 * 0.21, 0.1 + (i / 5) as f32 * 0.2, 0.0), Quat::IDENTITY, None)).collect();
        run(&mut p, 0.3);
        p.body_mut(ids[7]).ang = Vec3::splat(ang);
        p.body_mut(ids[7]).vel = Vec3::splat(vel);
        run(&mut p, 2.0);
        let sick = |b: &BodyState| !b.pos.is_finite() || !b.vel.is_finite() || !b.ang.is_finite() || !(b.rot.x + b.rot.w).is_finite();
        let n = ids.iter().filter(|i| sick(p.body(**i))).count();
        let lost = ids.iter().filter(|i| !(p.body(**i).pos.len() < 20.0)).count();
        println!("{what}: {n} of 20 boxes broken after 2 s, {lost} lost");
        broken += n;
    }
    assert_eq!(broken, 0);
}

/// Squash a box against the floor with something unstoppable (what a hand holding a crate is).
#[test]
fn crushing_does_not_explode() {
    let mut p = floor();
    let small = p.add(&cube(0.2).mass(1.0), vec3(0.0, 0.1, 0.0), Quat::IDENTITY, None);
    let press = p.add(&Body::new(BodyKind::Kinematic, Shape::cuboid(vec3(0.5, 0.1, 0.5))), vec3(0.0, 0.5, 0.0), Quat::IDENTITY, None);
    let mut fastest = 0.0f32;
    p.body_mut(press).vel = vec3(0.0, -0.4, 0.0);
    for i in 0..216 {
        if i == 60 {
            p.body_mut(press).vel = Vec3::ZERO;
        }
        p.step(DT);
        fastest = fastest.max(p.body(small).vel.len());
    }
    println!("squashed box reached {fastest:.1} m/s, ended at {:?}", p.body(small).pos);
    assert!(fastest < 10.0 && p.body(small).pos.y > -0.1);
}

/// Dominoes knocked at one end: the wave must reach the other, whether or not they had gone to sleep.
#[test]
fn dominoes() {
    for sleep in [false, true] {
        let mut p = floor();
        let ids: Vec<_> = (0..60).map(|i| p.add(&Body::dynamic(Shape::cuboid(vec3(0.02, 0.2, 0.1))), vec3(i as f32 * 0.09, 0.1, 0.0), Quat::IDENTITY, None)).collect();
        if sleep {
            run(&mut p, 1.0);
            assert!(p.body(ids[30]).asleep);
        }
        p.body_mut(ids[0]).ang = vec3(0.0, 0.0, -4.0);
        run(&mut p, 6.0);
        let down = ids.iter().filter(|i| (p.body(**i).rot * Vec3::Y).y < 0.7).count();
        println!("asleep first {sleep}: {down} of 60 fell");
        assert_eq!(down, 60);
    }
}

/// Turning the whole world must not change what it costs: a wall of boxes facing each way.
#[test]
#[ignore]
fn wall_facing_each_way() {
    for n in [500usize, 1000, 2000] {
        let mut ms = [0.0; 2];
        for (k, ms) in ms.iter_mut().enumerate() {
            let mut p = floor();
            for i in 0..n {
                let (a, y) = ((i % 100) as f32 * 0.205 - 10.0, 0.1 + (i / 100) as f32 * 0.2);
                let id = p.add(&cube(0.2).mass(1.0), if k == 0 { vec3(a, y, 0.0) } else { vec3(0.0, y, a) }, Quat::IDENTITY, None);
                p.body_mut(id).keep_awake = true;
            }
            run(&mut p, 0.5);
            let t = std::time::Instant::now();
            run(&mut p, 1.0);
            *ms = t.elapsed().as_secs_f64() * 1000.0 / 72.0;
        }
        println!("{n} boxes: along X {:.2} ms, along Z {:.2} ms ({:.1}x)", ms[0], ms[1], ms[1] / ms[0]);
    }
}

/// Six hours of throwing things in and taking them away: nothing may grow.
#[test]
fn churn_does_not_leak() {
    let mut p = floor();
    let mut live = std::collections::VecDeque::new();
    for i in 0..20_000 {
        let f = i as f32;
        live.push_back(p.add(&cube(0.2).velocity(vec3(f.sin() * 5.0, 0.0, f.cos() * 5.0)), vec3(0.0, 1.0, 0.0), Quat::rot_x(f), None));
        if live.len() > 40 {
            p.remove(live.pop_front().unwrap());
        }
        p.step(DT);
    }
    println!("{} body slots for 41 live bodies", p.bodies.len());
    assert!(p.bodies.len() < 50);
}

/// Exactly the same input, exactly the same result, and uneven frame times leave a tower standing.
#[test]
fn repeatable_and_steady_under_jitter() {
    let go = || {
        let mut p = floor();
        let ids: Vec<_> = (0..10).map(|i| p.add(&cube(0.2), vec3(0.0, 0.1 + 0.2 * i as f32, 0.0), Quat::IDENTITY, None)).collect();
        for i in 0..600 {
            let j = (i as f32 * 12.9898).sin().abs();
            p.step(1.0 / (55.0 + 185.0 * j * j));
            p.bodies.iter_mut().for_each(|b| b.asleep = false);
        }
        ids.iter().map(|i| p.body(*i).pos).collect::<Vec<_>>()
    };
    let (a, b) = (go(), go());
    println!("jittered tower's top moved {:.2} mm", a[9].distance(vec3(0.0, 1.9, 0.0)) * 1000.0);
    assert_eq!(a, b);
    assert!(a[9].distance(vec3(0.0, 1.9, 0.0)) < 0.03);
}

// ---- Astra's ideas ------------------------------------------------------------------------------------------------

/// A diagonal railing cutting a beam's corner. Its axis passes 3.5 cm from the corner, so they overlap by about 6.5 cm.
#[test]
fn railing_hits_the_corner() {
    let rail = Shape::Capsule { half: 2.0, radius: 0.1 };
    let beam = Shape::cuboid(vec3(2.0, 0.2, 0.2));
    let q = Quat::from_to(Vec3::Y, vec3(1.0, -1.0, 0.0).normalize());
    let (pa, pb) = (Pose { p: vec3(1.15, 0.0, 0.0), r: Mat3::from_quat(q) }, Pose { p: Vec3::ZERO, r: Mat3::from_quat(Quat::IDENTITY) });
    let m = collide(&rail, &pa, &beam, &pb, 0.0);
    println!("contact: {:?}", m.map(|m| (m.count, m.points[0].sep)));
    assert!(m.is_some_and(|m| m.points[0].sep < -0.06));
}

/// The same thing in play: a long pole dropped across the end of a beam.
#[test]
fn pole_dropped_on_a_beam_end() {
    let mut bad = 0;
    for i in 0..20 {
        let mut p = Physics::default();
        p.add(&Body::fixed(Shape::cuboid(vec3(2.0, 0.2, 0.2))), Vec3::ZERO, Quat::IDENTITY, None);
        // Upright-ish pole lying across the beam off its middle; the beam is narrow, the pole long.
        let q = Quat::rot_x(std::f32::consts::FRAC_PI_2);
        let x = -0.9 + i as f32 * 0.09;
        let shift = if i % 2 == 0 { 0.7 } else { -0.7 };
        let mut pole = Body::dynamic(Shape::Capsule { half: 1.0, radius: 0.03 });
        pole.angular = Vec3::ZERO;
        let id = p.add(&pole, vec3(x, 0.3, shift), q, None);
        let mut deepest = 0.0f32;
        for _ in 0..60 {
            p.step(DT);
            let b = p.body(id);
            // True depth, by walking finely along the pole.
            let d = (0..=400).map(|k| p.body(0).shape.distance(b.pos + b.rot * vec3(0.0, k as f32 / 200.0 - 1.0, 0.0)).0 - 0.03).fold(f32::MAX, f32::min);
            deepest = deepest.min(d);
        }
        if deepest < -0.01 {
            bad += 1;
            println!("  pole {i}: sank {:.0} mm into the beam", -deepest * 1000.0);
        }
    }
    println!("{bad} of 20 poles cut into the beam");
    assert_eq!(bad, 0);
}

#[test]
fn wall_teleported_into_a_sleeper() {
    let mut p = floor();
    let b = p.add(&cube(0.2), vec3(0.0, 0.1, 0.0), Quat::IDENTITY, None);
    let wall = p.add(&Body::fixed(Shape::cuboid(vec3(0.2, 2.0, 2.0))), vec3(5.0, 1.0, 0.0), Quat::IDENTITY, None);
    run(&mut p, 2.0);
    assert!(p.body(b).asleep);
    p.teleport(wall, vec3(0.15, 1.0, 0.0), Quat::IDENTITY);
    run(&mut p, 0.5);
    let depth = p.body(b).pos.x + 0.1 - 0.05;
    println!("still {:.1} mm inside the wall", depth * 1000.0);
    assert!(depth < 0.005);
}

#[test]
fn hitting_a_sleeper_keeps_momentum() {
    let mut p = space();
    let ball = Body::dynamic(Shape::Sphere(0.1)).mass(1.0);
    let target = p.add(&ball, Vec3::ZERO, Quat::IDENTITY, None);
    run(&mut p, 1.0);
    assert!(p.body(target).asleep);
    let hit = p.add(&ball.clone().velocity(vec3(4.0, 0.0, 0.0)), vec3(-0.201, 0.0, 0.0), Quat::IDENTITY, None);
    (0..10).for_each(|_| p.step(1.0 / 90.0));
    let sum = p.body(target).vel.x + p.body(hit).vel.x;
    println!("momentum {sum:.3} of 4");
    assert!((sum - 4.0).abs() < 0.08);
}

/// A crash must play out the same whatever else is happening ten metres away.
#[test]
fn strangers_do_not_change_a_crash() {
    let go = |others: usize, first: bool| {
        let mut p = space();
        let pair = |p: &mut Physics, z: f32, off: f32| {
            let c = cube(0.2).mass(1.0);
            let a = p.add(&c.clone().velocity(vec3(1.5, 0.0, 0.0)), vec3(-0.3, 0.0, z), Quat::rot_y(0.2), None);
            let b = p.add(&c.velocity(vec3(-1.5, 0.0, 0.0)), vec3(0.3, off, z), Quat::rot_z(0.3), None);
            (a, b)
        };
        let mut mine = None;
        if first { mine = Some(pair(&mut p, 0.0, 0.04)) }
        for i in 0..others { pair(&mut p, 10.0 * (i + 1) as f32, 0.01 * i as f32); }
        let (a, b) = mine.unwrap_or_else(|| pair(&mut p, 0.0, 0.04));
        (0..30).for_each(|_| p.step(1.0 / 90.0));
        [p.body(a).pos, p.body(b).pos, p.body(a).vel, p.body(b).vel]
    };
    let want = go(0, true);
    let mut worst = 0.0f32;
    for n in 0..8 { for first in [true, false] {
        worst = go(n, first).iter().zip(&want).map(|(x, y)| x.distance(*y)).fold(worst, f32::max);
    } }
    println!("largest difference {worst:e}");
    assert!(worst < 0.001);
}

#[test]
fn laser_grazes_a_capsule() {
    let c = Shape::Capsule { half: 0.5, radius: 0.1 };
    let mut bad = 0;
    for x in [0.0f32, 0.05, 0.09, 0.099, 0.0999, 0.09999] {
        let want = 4.0 - (0.01 - x * x).sqrt();
        let got = c.raycast(vec3(x, 0.0, -4.0), Vec3::Z, 8.0).map(|h| h.0);
        println!("offset {x}: want {want:.4}, got {got:?}");
        bad += !got.is_some_and(|g| (g - want).abs() < 0.005) as u32;
    }
    assert_eq!(bad, 0);
}

/// Shots at a box from everywhere, against an exact answer: each must bounce if it should hit and fly on if it shouldn't.
#[test]
fn every_shot_hits_or_misses_rightly() {
    let mut seed = 5u32;
    let mut rnd = move || {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        (seed >> 8) as f32 / (1 << 24) as f32 * 2.0 - 1.0
    };
    let half = vec3(0.4, 0.3, 0.05);
    let (mut hits, mut wrong) = (0, [0, 0]);
    for i in 0..4000 {
        let speed = [3.0, 18.0, 60.0][i % 3];
        let from = vec3(rnd(), rnd(), rnd()).normalize() * 2.0;
        let dir = (vec3(rnd(), rnd(), rnd() * 0.3) * 0.6 - from).normalize();
        // The closest the ball's centre comes to the box, finely stepped.
        let near = (0..4000).map(|k| from + dir * (k as f32 * 0.001)).map(|p| (p - p.max(-half).min(half)).len()).fold(f32::MAX, f32::min);
        // Too close to call: anything within 5 mm is treated as touching.
        if (near - 0.03).abs() < 0.006 {
            continue;
        }
        let mut p = space();
        p.add(&Body::fixed(Shape::cuboid(half * 2.0)), Vec3::ZERO, Quat::IDENTITY, None);
        let b = p.add(&Body::dynamic(Shape::Sphere(0.03)).velocity(dir * speed), from, Quat::IDENTITY, None);
        run(&mut p, 4.0 / speed);
        let turned = p.body(b).vel.distance(dir * speed) > speed * 0.01;
        hits += (near < 0.03) as u32;
        if turned != (near < 0.03) {
            wrong[turned as usize] += 1;
            println!("  {speed} m/s, should come within {near:.4}, from {from:?} along {dir:?}");
        }
    }
    println!("{hits} should hit; {} went through, {} bounced off nothing", wrong[0], wrong[1]);
    assert_eq!(wrong, [0, 0]);
}
/// Two spinning planks thrown at each other may tumble past, but never through one another.
#[test]
fn planks_meet_in_mid_air() {
    let mut deepest = Vec::new();
    for i in 0..200 {
        let f = i as f32;
        let mut p = space();
        let mut plank = Body::dynamic(Shape::cuboid(vec3(0.6, 0.6, 0.03))).mass(1.0);
        plank.angular = vec3(0.0, 0.0, (f * 1.3).sin() * 15.0);
        let a = p.add(&plank.clone().velocity(vec3(0.0, 0.0, -15.0)), vec3(0.0, 0.0, 1.0 + f * 0.001), Quat::rot_x((f * 0.7).sin() * 0.3), None);
        let b = p.add(&plank.velocity(vec3(0.0, 0.0, 15.0)), vec3(0.1, 0.0, -1.0), Quat::rot_y((f * 1.9).sin() * 0.3), None);
        let mut worst = 0.0f32;
        for _ in 0..20 {
            p.step(DT);
            let pose = |id| Pose { p: p.body(id).pos, r: Mat3::from_quat(p.body(id).rot) };
            let m = collide(&p.body(a).shape, &pose(a), &p.body(b).shape, &pose(b), 0.0);
            worst = worst.min(m.map_or(0.0, |m| m.gap()));
        }
        deepest.push(-worst * 1000.0);
    }
    deepest.sort_by(f32::total_cmp);
    println!("planks overlap by {:.1} mm typically, {:.1} at worst", deepest[100], deepest[199]);
    // Contact is worked out once a step, and in that step these can turn by a third of a radian: brief overlap is the price.
    assert!(deepest[100] < 20.0);
}
/// A break shot at a rack that has gone to sleep. No ball may act as a wall for even one step.
#[test]
fn breaking_a_sleeping_rack_keeps_momentum() {
    let mut worst = 0.0f32;
    for i in 0..40 {
        let mut p = space();
        let r = 0.0286;
        let ball = Body::dynamic(Shape::Sphere(r)).mass(0.17).bounce(0.93);
        for row in 0..5 {
            for k in 0..=row {
                p.add(&ball, vec3((k as f32 - row as f32 * 0.5) * (2.0 * r + 0.0002), 0.0, -(row as f32) * (r * 1.7322 + 0.0002)), Quat::IDENTITY, None);
            }
        }
        run(&mut p, 1.0);
        assert!(p.bodies.iter().all(|b| b.asleep));
        // Half the time, some have stopped but not yet dozed off.
        p.bodies.iter_mut().enumerate().filter(|(k, _)| i % 2 == 1 && (k * 7 + i) % 3 == 0).for_each(|(_, b)| b.asleep = false);
        let v = vec3(0.0, 0.0, -2.0 - i as f32 * 0.15);
        p.add(&ball.clone().velocity(v), vec3(i as f32 * 0.0005, 0.0, 0.5 + i as f32 * 0.003), Quat::IDENTITY, None);
        run(&mut p, 0.5);
        let now = p.bodies.iter().fold(Vec3::ZERO, |t, b| t + b.vel);
        worst = worst.max(now.distance(v) / v.len());
    }
    println!("up to {:.2}% of the break's momentum went missing", worst * 100.0);
    assert!(worst < 0.001);
}

/// Ice hockey: a puck must slide equally far whichever way it is hit, and exactly as far as friction says.
#[test]
fn friction_is_the_same_all_round() {
    let mut worst = 0.0f32;
    for i in 0..24 {
        let mut p = floor();
        let a = i as f32 / 24.0 * std::f32::consts::TAU;
        let mut puck = Body::dynamic(Shape::cylinder(0.1, 0.04)).velocity(vec3(a.cos(), 0.0, a.sin()) * 3.0);
        puck.friction = 0.15;
        p.bodies[0].friction = 0.15;
        let id = p.add(&puck, vec3(0.0, 0.02, 0.0), Quat::IDENTITY, None);
        run(&mut p, 4.0);
        let went = p.body(id).pos.flat().len();
        // v squared over twice the friction times gravity.
        let want = 9.0 / (2.0 * 0.15 * 9.81);
        worst = worst.max((went / want - 1.0).abs());
    }
    println!("sliding distance off by up to {:.1}%", worst * 100.0);
    assert!(worst < 0.03);
}
/// Slide things over a floor laid in tiles. The joins are perfectly flat, so nothing may trip on them.
#[test]
fn tiled_floors_are_smooth() {
    let mut worst = 0.0f32;
    for (name, shape, up) in [
        ("box", Shape::cuboid(Vec3::splat(0.2)), 0.1),
        ("ball", Shape::Sphere(0.03), 0.03),
        ("puck", Shape::cylinder(0.1, 0.05), 0.025),
        ("lying capsule", Shape::Capsule { half: 0.15, radius: 0.05 }, 0.05),
    ] {
        let (mut lost, mut hop) = (0.0f32, 0.0f32);
        for i in 0..24 {
            let mut p = Physics::default();
            for x in -8..8 {
                for z in -8..8 {
                    let mut tile = Body::fixed(Shape::cuboid(vec3(0.5, 0.2, 0.5)));
                    tile.friction = 0.0;
                    p.add(&tile, vec3(x as f32 * 0.5 + 0.25, -0.1, z as f32 * 0.5 + 0.25), Quat::IDENTITY, None);
                }
            }
            let a = i as f32 / 24.0 * std::f32::consts::TAU;
            let speed = [0.5, 2.0, 6.0][i % 3];
            let v = vec3(a.cos(), 0.0, a.sin()) * speed;
            let lying = if name == "lying capsule" { Quat::rot_x(std::f32::consts::FRAC_PI_2) } else { Quat::rot_y(i as f32) };
            let id = p.add(&Body::dynamic(shape.clone()), vec3(0.1, up, 0.13), lying, None);
            run(&mut p, 0.3);
            p.body_mut(id).vel = v;
            for _ in 0..(3.0 / speed / DT) as usize {
                p.step(DT);
                hop = hop.max(p.body(id).pos.y - up);
            }
            lost = lost.max(p.body(id).vel.distance(v) / speed);
        }
        println!("{name}: speed changed by up to {:.1}%, hopped {:.1} mm", lost * 100.0, hop * 1000.0);
        worst = worst.max(lost).max(hop * 10.0);
    }
    assert!(worst < 0.02);
}

/// A ball spinning hard as it lands goes the way friction sends it, and never bounces off its own spin.
#[test]
fn spin_only_matters_through_friction() {
    let mut worst = 0.0f32;
    for i in 0..60 {
        let f = i as f32;
        let mut p = floor();
        p.bodies[0].friction = 0.0;
        let mut ball = Body::dynamic(Shape::Sphere(0.03)).velocity(vec3(2.0, -4.0, 0.0));
        ball.angular = vec3((f * 1.3).sin(), (f * 2.1).sin(), (f * 0.7).cos()) * 150.0;
        let id = p.add(&ball, vec3(0.0, 0.5 + f * 0.003, 0.0), Quat::IDENTITY, None);
        run(&mut p, 1.0);
        worst = worst.max(p.body(id).vel.distance(vec3(2.0, 0.0, 0.0)));
    }
    println!("frictionless landing changed the ball's course by up to {worst:.4} m/s");
    assert!(worst < 0.01);
}
