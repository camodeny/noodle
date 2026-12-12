use forge::prelude::*;

fn main() -> AppExit {
    let mut app = forge::app(ForgeSettings::new("Forge Sandbox"));
    app.add_systems(Startup, |mut commands: Commands, assets: Res<AssetServer>| {
        commands.spawn(ForgeSceneRoot(assets.load("sandbox.scene.ron")));
    });
    forge::run(app)
}
