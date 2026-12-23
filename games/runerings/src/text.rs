//! Words in the world. Bevy UI is rendered into textures once (a label atlas for every rune name, the
//! spellbook) or on change (the message panel), and shown on quads so they work inside the headset.
//! On the desktop the same messages and spellbook also appear as screen UI.

use crate::spell::{FORM_SLOTS, RECIPES, VERBS, forms, verb_rgb};
use crate::{Notice, pale, srgb};
use forge::bevy::camera::{ImageRenderTarget, RenderTarget};
use forge::bevy::light::NotShadowCaster;
use forge::bevy::render::render_resource::TextureFormat;
use forge::bevy::text::FontSize;
use forge::bevy::ui::IsDefaultUiCamera;
use forge::prelude::*;
use std::collections::HashMap;

pub struct TextPlugin;

impl Plugin for TextPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<PanelPose>()
            .init_resource::<BookOpen>()
            .add_systems(Startup, (setup_atlas, setup_panel, setup_book))
            .add_systems(
                Update,
                (default_ui_camera, retire_bake_cameras, show_notices, place_panel, toggle_book, place_book).chain(),
            );
    }
}

const CELL_W: f32 = 256.0;
const CELL_H: f32 = 64.0;
const COLS: usize = 8;
const ATLAS_W: u32 = 2048;
const ATLAS_H: u32 = 512;

/// Every rune name baked into one texture, plus quads that show one word each.
#[derive(Resource)]
pub struct LabelAtlas {
    pub image: Handle<Image>,
    words: HashMap<&'static str, usize>,
    meshes: HashMap<&'static str, Handle<Mesh>>,
    materials: HashMap<u32, Handle<StandardMaterial>>,
}

impl LabelAtlas {
    /// A quad mesh (`height` metres tall) showing `word`.
    pub fn mesh(&mut self, meshes: &mut Assets<Mesh>, word: &'static str) -> Option<Handle<Mesh>> {
        if let Some(m) = self.meshes.get(word) {
            return Some(m.clone());
        }
        let i = *self.words.get(word)?;
        let (col, row) = (i % COLS, i / COLS);
        let (u0, v0) = (col as f32 * CELL_W / ATLAS_W as f32, row as f32 * CELL_H / ATLAS_H as f32);
        let (du, dv) = (CELL_W / ATLAS_W as f32, CELL_H / ATLAS_H as f32);
        let mut mesh = Rectangle::new(CELL_W / CELL_H, 1.0).mesh().build();
        let uvs: Vec<[f32; 2]> = [[1.0, 0.0], [0.0, 0.0], [0.0, 1.0], [1.0, 1.0]]
            .iter()
            .map(|[u, v]| [u0 + u * du, v0 + v * dv])
            .collect();
        mesh.insert_attribute(Mesh::ATTRIBUTE_UV_0, uvs);
        let h = meshes.add(mesh);
        self.meshes.insert(word, h.clone());
        Some(h)
    }
    pub fn material(&mut self, materials: &mut Assets<StandardMaterial>, color: Color) -> Handle<StandardMaterial> {
        let c = color.to_srgba();
        let key = ((c.red * 255.0) as u32) << 16 | ((c.green * 255.0) as u32) << 8 | (c.blue * 255.0) as u32;
        let image = self.image.clone();
        self.materials
            .entry(key)
            .or_insert_with(|| materials.add(overlay_material(Some(image), color)))
            .clone()
    }
}

/// Unlit, alpha-blended, always-legible material for floating text and runes.
pub fn overlay_material(texture: Option<Handle<Image>>, color: Color) -> StandardMaterial {
    StandardMaterial {
        base_color: color,
        base_color_texture: texture,
        unlit: true,
        alpha_mode: AlphaMode::Blend,
        cull_mode: None,
        fog_enabled: false,
        depth_bias: 50.0,
        ..default()
    }
}

/// Render-to-texture UI cameras that only need a few frames to bake.
#[derive(Component)]
struct BakeCamera(u32);

fn rtt_camera(images: &mut Assets<Image>, w: u32, h: u32, order: isize) -> (Handle<Image>, impl Bundle) {
    let image = images.add(Image::new_target_texture(w, h, TextureFormat::Rgba8UnormSrgb, None));
    let bundle = (
        Camera2d,
        Camera { order, clear_color: ClearColorConfig::Custom(Color::NONE), ..default() },
        RenderTarget::Image(ImageRenderTarget { handle: image.clone(), scale_factor: 1.0 }),
        Msaa::Off,
    );
    (image, bundle)
}

fn words() -> Vec<&'static str> {
    let mut w: Vec<&'static str> = VERBS.to_vec();
    for v in VERBS {
        for f in forms(v) {
            if !w.contains(f) {
                w.push(f);
            }
        }
    }
    w
}

fn setup_atlas(mut commands: Commands, mut images: ResMut<Assets<Image>>) {
    let (image, cam) = rtt_camera(&mut images, ATLAS_W, ATLAS_H, -20);
    let cam = commands.spawn((cam, BakeCamera(12), Name::new("LabelAtlasCamera"))).id();
    let list = words();
    let mut map = HashMap::new();
    commands
        .spawn((
            Node { width: px(ATLAS_W as f32), height: px(ATLAS_H as f32), position_type: PositionType::Absolute, ..default() },
            UiTargetCamera(cam),
        ))
        .with_children(|root| {
            for (i, word) in list.iter().enumerate() {
                map.insert(*word, i);
                let (col, row) = (i % COLS, i / COLS);
                root.spawn(Node {
                    position_type: PositionType::Absolute,
                    left: px(col as f32 * CELL_W),
                    top: px(row as f32 * CELL_H),
                    width: px(CELL_W),
                    height: px(CELL_H),
                    justify_content: JustifyContent::Center,
                    align_items: AlignItems::Center,
                    ..default()
                })
                .with_child((
                    // A dark pill behind each word keeps it legible against the bright meadow.
                    Node {
                        padding: UiRect::axes(px(14.0), px(2.0)),
                        border_radius: BorderRadius::all(px(26.0)),
                        ..default()
                    },
                    BackgroundColor(Color::srgba(0.07, 0.13, 0.11, 0.78)),
                    children![(
                        Text::new(*word),
                        TextFont { font_size: FontSize::Px(42.0), ..default() },
                        TextColor(Color::WHITE),
                    )],
                ));
            }
        });
    commands.insert_resource(LabelAtlas { image, words: map, meshes: HashMap::new(), materials: HashMap::new() });
}

/// Once baked, a one-off texture (label atlas, spellbook) keeps nothing alive: its UI tree and camera are despawned,
/// because Bevy lays out, extracts and prepares every UI node every frame whether or not its camera renders.
/// The message panel re-renders on change, so it keeps its tree and camera.
#[allow(clippy::type_complexity)]
fn retire_bake_cameras(
    mut commands: Commands,
    mut q: Query<(Entity, &mut BakeCamera, &mut Camera, Has<PanelCamera>)>,
    roots: Query<(Entity, &UiTargetCamera)>,
) {
    for (e, mut bake, mut cam, panel) in &mut q {
        if bake.0 == 0 {
            if panel {
                cam.is_active = false;
                commands.entity(e).remove::<BakeCamera>();
            } else {
                for (root, target) in &roots {
                    if target.0 == e {
                        commands.entity(root).despawn();
                    }
                }
                commands.entity(e).despawn();
            }
        } else {
            bake.0 -= 1;
            cam.is_active = true;
        }
    }
}

fn default_ui_camera(mut commands: Commands, cams: Query<Entity, (Added<forge::flat::FlatCamera>, Without<IsDefaultUiCamera>)>) {
    for e in &cams {
        commands.entity(e).insert(IsDefaultUiCamera);
    }
}

// ---------- message panel

/// Where the floating message panel sits in VR (set by casting).
#[derive(Resource, Default)]
pub struct PanelPose {
    pub pos: Vec3,
    pub look_from: Vec3,
}

#[derive(Component)]
struct PanelQuad;
#[derive(Component)]
struct PanelTitle;
#[derive(Component)]
struct PanelSub;
#[derive(Component)]
struct PanelCamera;
#[derive(Component)]
struct Toast;

#[derive(Default)]
struct NoticeTimer {
    left: f32,
    sticky: bool,
    /// Frames left to re-render the panel texture after a change (text layout can lag a frame).
    render: u32,
}

fn setup_panel(
    mut commands: Commands,
    mut images: ResMut<Assets<Image>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    let (image, cam) = rtt_camera(&mut images, 1024, 232, -19);
    let cam = commands.spawn((cam, PanelCamera, BakeCamera(3), Name::new("PanelCamera"))).id();
    commands
        .spawn((
            Node {
                width: px(1008.0),
                height: px(216.0),
                left: px(8.0),
                top: px(8.0),
                position_type: PositionType::Absolute,
                flex_direction: FlexDirection::Column,
                justify_content: JustifyContent::Center,
                align_items: AlignItems::Center,
                border_radius: BorderRadius::all(px(40.0)),
                ..default()
            },
            BackgroundColor(Color::srgba(0.09, 0.16, 0.13, 0.88)),
            UiTargetCamera(cam),
        ))
        .with_children(|p| {
            p.spawn((PanelTitle, Text::new(""), TextFont { font_size: FontSize::Px(62.0), ..default() }, TextColor(Color::WHITE)));
            p.spawn((PanelSub, Text::new(""), TextFont { font_size: FontSize::Px(40.0), ..default() }, TextColor(Color::srgb(1.0, 0.95, 0.81))));
        });
    commands.spawn((
        PanelQuad,
        Mesh3d(meshes.add(Rectangle::new(0.44, 0.1))),
        MeshMaterial3d(materials.add(overlay_material(Some(image), Color::WHITE))),
        Transform::default(),
        Visibility::Hidden,
        NotShadowCaster,
    ));
    // Desktop toast.
    commands
        .spawn((
            Toast,
            Node {
                position_type: PositionType::Absolute,
                bottom: px(70.0),
                width: percent(100.0),
                justify_content: JustifyContent::Center,
                ..default()
            },
            Visibility::Hidden,
        ))
        .with_child((
            Node { padding: UiRect::axes(px(22.0), px(10.0)), border_radius: BorderRadius::all(px(18.0)), flex_direction: FlexDirection::Column, align_items: AlignItems::Center, ..default() },
            BackgroundColor(Color::srgba(0.09, 0.16, 0.13, 0.85)),
            children![
                (PanelTitle, Text::new(""), TextFont { font_size: FontSize::Px(26.0), ..default() }, TextColor(Color::WHITE)),
                (PanelSub, Text::new(""), TextFont { font_size: FontSize::Px(17.0), ..default() }, TextColor(Color::srgb(1.0, 0.95, 0.81))),
            ],
        ));
    // Desktop control hints.
    commands.spawn((
        Text::new(
            "Click to capture mouse  -  Hold LMB: open the rings, drag into a rune, then a form  -  RMB while casting: adjust \
              -  Release: cast\nWASD move  -  Space float  -  Arrows turn while casting  -  RMB grab  -  B spellbook  -  Tab reset meadow",
        ),
        TextFont { font_size: FontSize::Px(13.0), ..default() },
        TextColor(Color::srgba(1.0, 1.0, 1.0, 0.85)),
        Node { position_type: PositionType::Absolute, bottom: px(8.0), left: px(10.0), ..default() },
        DesktopOnly,
    ));
}

/// Screen UI that only makes sense on the desktop.
#[derive(Component)]
pub struct DesktopOnly;

#[allow(clippy::too_many_arguments)]
fn show_notices(
    time: Res<Time>,
    mode: Res<XrMode>,
    mut notices: MessageReader<Notice>,
    mut timer: Local<NoticeTimer>,
    mut titles: Query<(&mut Text, &mut TextColor), (With<PanelTitle>, Without<PanelSub>)>,
    mut subs: Query<&mut Text, (With<PanelSub>, Without<PanelTitle>)>,
    mut panel_cam: Query<&mut Camera, With<PanelCamera>>,
    mut quad: Query<&mut Visibility, (With<PanelQuad>, Without<Toast>, Without<DesktopOnly>)>,
    mut toast: Query<&mut Visibility, (With<Toast>, Without<PanelQuad>, Without<DesktopOnly>)>,
    mut desktop: Query<&mut Visibility, (With<DesktopOnly>, Without<PanelQuad>, Without<Toast>)>,
) {
    let mut changed = false;
    for n in notices.read() {
        for (mut t, mut c) in &mut titles {
            t.0 = n.title.clone();
            c.0 = pale(n.color, 0.4);
        }
        for mut t in &mut subs {
            t.0 = n.sub.clone();
        }
        timer.left = 2.8;
        timer.sticky = n.sticky;
        changed = true;
    }
    if changed {
        timer.render = 3;
    }
    for mut cam in &mut panel_cam {
        cam.is_active = timer.render > 0;
    }
    timer.render = timer.render.saturating_sub(1);
    if !timer.sticky {
        timer.left -= time.delta_secs();
    }
    let show = timer.left > 0.0;
    let immersive = *mode == XrMode::Immersive;
    for mut v in &mut quad {
        *v = if show && immersive { Visibility::Inherited } else { Visibility::Hidden };
    }
    for mut v in &mut toast {
        *v = if show && !immersive { Visibility::Inherited } else { Visibility::Hidden };
    }
    if mode.is_changed() {
        for mut v in &mut desktop {
            *v = if immersive { Visibility::Hidden } else { Visibility::Inherited };
        }
    }
}

fn place_panel(pose: Res<PanelPose>, mut quad: Query<&mut Transform, With<PanelQuad>>) {
    for mut t in &mut quad {
        t.translation = pose.pos;
        // Face the viewer (Rectangle faces +Z).
        let to_eye = (pose.look_from - pose.pos).with_y(0.0);
        if to_eye.length_squared() > 1e-4 {
            t.rotation = Quat::from_rotation_arc(Vec3::Z, to_eye.normalize());
        }
    }
}

// ---------- spellbook

#[derive(Resource, Default)]
pub struct BookOpen(pub bool);

#[derive(Component)]
struct BookQuad;
#[derive(Component)]
struct BookScreen;

const BOOK_W: u32 = 1024;
const BOOK_H: u32 = 1500;

/// The baked spellbook page (BOOK_W x BOOK_H), also shown on the lectern board in the practice yard (world/yard.rs).
#[derive(Resource, Clone)]
pub struct BookImage(pub Handle<Image>, pub Vec2);

fn setup_book(
    mut commands: Commands,
    mut images: ResMut<Assets<Image>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    let (image, cam) = rtt_camera(&mut images, BOOK_W, BOOK_H, -18);
    commands.insert_resource(BookImage(image.clone(), Vec2::new(BOOK_W as f32, BOOK_H as f32)));
    let cam = commands.spawn((cam, BakeCamera(12), Name::new("BookCamera"))).id();
    let gold = Color::srgb(1.0, 0.85, 0.52);
    let ink = Color::srgb(1.0, 0.95, 0.83);
    let font = |s: f32| TextFont { font_size: FontSize::Px(s), ..default() };
    commands
        .spawn((
            Node {
                width: px(BOOK_W as f32 - 44.0),
                height: px(BOOK_H as f32 - 44.0),
                left: px(22.0),
                top: px(22.0),
                position_type: PositionType::Absolute,
                flex_direction: FlexDirection::Column,
                padding: UiRect::all(px(36.0)),
                row_gap: px(8.0),
                border: UiRect::all(px(3.0)),
                border_radius: BorderRadius::all(px(26.0)),
                ..default()
            },
            BorderColor::all(Color::srgb(0.9, 0.74, 0.47)),
            BackgroundColor(Color::srgb(0.08, 0.22, 0.18)),
            UiTargetCamera(cam),
        ))
        .with_children(|b| {
            b.spawn((Text::new("Rune Rings: spell weaving"), font(50.0), TextColor(gold)));
            b.spawn((Text::new("Choose a verb, then a form. Keep weaving pairs or release to cast."), font(28.0), TextColor(ink)));
            b.spawn((Text::new("Aim at a creation to edit it. Pause on Duplicate to count copies."), font(28.0), TextColor(ink)));
            for (i, v) in VERBS.iter().enumerate() {
                let row_color = srgb(verb_rgb(v));
                let fs = forms(v);
                let mut ordered = vec![""; 6];
                for (k, f) in fs.iter().enumerate() {
                    ordered[FORM_SLOTS[k]] = f;
                }
                b.spawn(Node {
                    flex_direction: FlexDirection::Row,
                    margin: UiRect::top(px(if i == 0 { 18.0 } else { 4.0 })),
                    ..default()
                })
                .with_children(|r| {
                    r.spawn((Node { width: px(230.0), flex_shrink: 0.0, ..default() }, children![(Text::new(*v), font(32.0), TextColor(row_color))]));
                    r.spawn((Text::new(fs.join(", ")), font(28.0), TextColor(ink)));
                });
            }
            b.spawn((Text::new("Recipes"), font(38.0), TextColor(gold), Node { margin: UiRect::top(px(18.0)), ..default() }));
            for (name, how) in RECIPES {
                b.spawn((Text::new(format!("{name}: {how}")), font(23.0), TextColor(ink)));
            }
            b.spawn((
                Text::new("Grip while a form is chosen (trigger still held) to set its strength: spread hands, twist, flick, raise or draw."),
                font(24.0),
                TextColor(Color::srgb(0.75, 0.9, 0.85)),
                Node { margin: UiRect::top(px(18.0)), ..default() },
            ));
        });
    commands.spawn((
        BookQuad,
        Mesh3d(meshes.add(Rectangle::new(0.62, 0.62 * BOOK_H as f32 / BOOK_W as f32))),
        MeshMaterial3d(materials.add(overlay_material(Some(image.clone()), Color::WHITE))),
        Transform::default(),
        Visibility::Hidden,
        NotShadowCaster,
    ));
    commands.spawn((
        BookScreen,
        ImageNode::new(image),
        Node {
            position_type: PositionType::Absolute,
            top: px(16.0),
            right: px(16.0),
            height: percent(86.0),
            aspect_ratio: Some(BOOK_W as f32 / BOOK_H as f32),
            ..default()
        },
        Visibility::Hidden,
    ));
}

fn toggle_book(input: XrInput, keys: Res<ButtonInput<KeyCode>>, mut open: ResMut<BookOpen>, cast: Res<crate::cast::Cast>) {
    let pressed = Side::BOTH.iter().any(|s| input.state(*s).secondary.just_pressed)
        || keys.just_pressed(KeyCode::KeyB);
    if pressed && !cast.active() {
        open.0 = !open.0;
    }
}

#[allow(clippy::type_complexity)]
fn place_book(
    open: Res<BookOpen>,
    mode: Res<XrMode>,
    input: XrInput,
    mut quad: Query<(&mut Transform, &mut Visibility), (With<BookQuad>, Without<BookScreen>)>,
    mut screen: Query<&mut Visibility, (With<BookScreen>, Without<BookQuad>)>,
) {
    let immersive = *mode == XrMode::Immersive;
    for (mut t, mut v) in &mut quad {
        let was = *v != Visibility::Hidden;
        *v = if open.0 && immersive { Visibility::Inherited } else { Visibility::Hidden };
        if open.0 && immersive && (!was || open.is_changed()) {
            // Summon it in front of you, a little below eye level.
            let head = input.head();
            let f = head.forward().with_y(0.0).normalize_or(Vec3::NEG_Z);
            t.translation = head.translation() + f * 0.8 - Vec3::Y * 0.12;
            t.rotation = Quat::from_rotation_arc(Vec3::Z, -f);
        }
    }
    for mut v in &mut screen {
        *v = if open.0 && !immersive { Visibility::Inherited } else { Visibility::Hidden };
    }
}
