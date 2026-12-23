//! The Forge sandbox, on the from-scratch engine: grab, throw, teleport, and a blaster that shoots balls.

use anvil::prelude::*;

anvil::game!(Sandbox);

struct Sandbox {
    balls: Vec<Entity>,
}

impl Game for Sandbox {
    fn new(engine: &mut Engine) -> Self {
        engine.load_scene("sandbox.scene.ron");
        Sandbox { balls: Vec::new() }
    }

    fn update(&mut self, engine: &mut Engine) {
        for event in engine.events.clone() {
            match event {
                Event::Used { entity, side } if engine.tag(entity) == "blaster" => self.fire(engine, entity, side),
                Event::Clicked { entity, .. } if engine.tag(entity) == "reset" => {
                    self.balls.drain(..).for_each(|b| engine.despawn(b));
                    engine.load_scene("sandbox.scene.ron");
                }
                _ => {}
            }
        }
        for hit in engine.physics.impacts.clone() {
            let v = (hit.speed / 8.0).min(1.0);
            engine.tone(hit.point, 180.0 + 120.0 * v, 70.0, 0.07, 0.35 * v, 0.6);
        }
    }
}

impl Sandbox {
    fn fire(&mut self, engine: &mut Engine, blaster: Entity, side: Side) {
        let Some(at) = engine.world.get::<Transform>(blaster).copied() else { return };
        let muzzle = at.pos + at.forward() * 0.16;
        let look = Material::rgb(1.0, 0.3, 0.1).emissive(4.0, 1.0, 0.2);
        let ball = Body::dynamic(Shape::Sphere(0.03)).mass(0.2).bounce(0.4).velocity(at.forward() * 18.0);
        let t = Transform::at(muzzle).scaled(Vec3::splat(0.03));
        let e = engine.spawn_solid(t, Model::new(engine.render.sphere, look), &ball);
        engine.world.insert(e, Grabbable::default());
        self.balls.push(e);
        engine.haptic(side, 0.8, 0.06);
        engine.tone(muzzle, 900.0, 120.0, 0.14, 0.5, 0.25);
    }
}
