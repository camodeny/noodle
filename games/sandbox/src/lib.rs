//! Forge sandbox: grab, throw, teleport, and a blaster that shoots balls.

use forge::prelude::*;

pub fn main() -> AppExit {
    let mut app = forge::app(ForgeSettings::new("Forge Sandbox"));
    app.add_systems(Startup, setup).add_systems(Update, (blaster, reset_button));
    forge::run(app)
}

fn setup(mut commands: Commands, assets: Res<AssetServer>) {
    commands.spawn(ForgeSceneRoot(assets.load("sandbox.scene.ron")));
}

/// Anything tagged "blaster" in the scene fires a ball when you pull the trigger while holding it.
fn blaster(
    mut commands: Commands,
    mut activated: MessageReader<Activated>,
    tags: Query<(&SceneTag, &GlobalTransform)>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut haptics: MessageWriter<HapticPulse>,
) {
    for ev in activated.read() {
        let Ok((tag, tf)) = tags.get(ev.entity) else { continue };
        if tag.0 != "blaster" {
            continue;
        }
        let muzzle = tf.translation() + tf.forward() * 0.15;
        commands.spawn((
            Mesh3d(meshes.add(Sphere::new(0.03))),
            MeshMaterial3d(materials.add(StandardMaterial {
                base_color: Color::srgb(1.0, 0.3, 0.1),
                emissive: LinearRgba::rgb(4.0, 1.0, 0.2),
                ..default()
            })),
            Transform::from_translation(muzzle),
            RigidBody::Dynamic,
            Collider::sphere(0.03),
            Mass(0.2),
            LinearVelocity(tf.forward() * 18.0),
            Grabbable::default(),
        ));
        haptics.write(HapticPulse { side: ev.side, amplitude: 0.8, seconds: 0.06 });
    }
}

/// Clicking anything tagged "reset" rebuilds the level from its scene file.
fn reset_button(
    mut commands: Commands,
    mut clicked: MessageReader<Clicked>,
    tags: Query<&SceneTag>,
    roots: Query<(Entity, &ForgeSceneRoot)>,
    stray: Query<Entity, (With<RigidBody>, Without<ChildOf>)>,
) {
    for ev in clicked.read() {
        if tags.get(ev.entity).is_ok_and(|t| t.0 == "reset") {
            for (e, root) in &roots {
                let root = root.clone();
                commands.entity(e).remove::<ForgeSceneRoot>().insert(root);
            }
            // Blaster balls etc. aren't part of the scene.
            for e in &stray {
                commands.entity(e).despawn();
            }
        }
    }
}
