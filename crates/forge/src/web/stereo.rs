//! Stereo render layout for WebXR.
//!
//! Sharing one window-sized 4x MSAA target between two side-by-side eye cameras is expensive in
//! WebGL: wgpu's GLES backend resolves the *whole* attachment (both eyes) at the end of every render
//! pass, the second camera needs an MSAA writeback of the first one's output, and Bevy adds a third,
//! empty "reset viewport" pass per camera, which resolves again.
//!
//! Instead, each eye renders to its own eye-sized target (`RenderTarget::None`, so no output
//! texture is allocated) and draws opaque, alpha-masked and transparent items (gizmos included) in
//! **one** MSAA pass, so it resolves exactly once, only over its own pixels. Its MSAA color and depth
//! are then discarded. A third camera on the canvas draws both resolved eyes into their WebXR
//! viewports in a single pass; wgpu's present of the canvas stays the last draw of the frame.
//!
//! Bevy's own opaque/transparent pass systems still run for every other camera. They skip the eye
//! views because the eyes' [`ViewDepthTexture`] is moved into [`EyeDepth`] before rendering.

use bevy::camera::{CameraMainTextureUsages, CameraOutputMode, MsaaWriteback, RenderTarget};
use bevy::camera::visibility::RenderLayers;
use bevy::light::cluster::ClusterConfig;
use bevy::core_pipeline::blit::{BlitPipeline, BlitPipelineKey};
use bevy::core_pipeline::core_3d::{
    AlphaMask3d, Opaque3d, Transparent3d, main_opaque_pass_3d, main_transparent_pass_3d,
    prepare_core_3d_depth_textures,
};
use bevy::core_pipeline::schedule::Core3dSystems;
use bevy::core_pipeline::skybox::{SkyboxBindGroup, SkyboxPipelineId};
use bevy::core_pipeline::Core3d;
use bevy::ecs::schedule::ScheduleLabel;
use bevy::prelude::*;
use bevy::render::camera::{CameraRenderGraph, ExtractedCamera};
use bevy::render::extract_component::{ExtractComponent, ExtractComponentPlugin};
use bevy::render::render_phase::{ViewBinnedRenderPhases, ViewSortedRenderPhases};
use bevy::render::render_resource::{
    BindGroup, CachedRenderPipelineId, LoadOp, Operations, PipelineCache, RenderPassDepthStencilAttachment,
    RenderPassDescriptor, SpecializedRenderPipelines, StoreOp, TextureUsages, TextureView, TextureViewId,
};
use bevy::render::renderer::{RenderContext, ViewQuery};
use bevy::render::view::{ExtractedView, ViewDepthTexture, ViewTarget, ViewUniformOffset};
use bevy::render::{Render, RenderApp, RenderSystems};

/// Where an eye camera's image goes on the canvas: physical x, y (top-left origin), width, height.
/// Also marks the camera as a WebXR eye in the render world.
#[derive(Component, Clone, Copy, Default, ExtractComponent)]
pub struct EyeRect(pub UVec4);

/// Marks the camera that draws both eyes onto the canvas.
#[derive(Component, Clone, Copy, Default, ExtractComponent)]
pub struct EyeComposite;

/// The eye's depth buffer, moved out of [`ViewDepthTexture`] so Bevy's main passes skip the view.
#[derive(Component)]
struct EyeDepth(TextureView);

#[derive(Component)]
struct CompositePipeline(CachedRenderPipelineId, BlitPipelineKey);

/// Render schedule of the composite camera: nothing but [`composite_eyes`].
#[derive(ScheduleLabel, Debug, Clone, PartialEq, Eq, Hash, Default)]
struct EyeCompositeGraph;

pub struct StereoPlugin;

impl Plugin for StereoPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            ExtractComponentPlugin::<EyeRect>::default(),
            ExtractComponentPlugin::<EyeComposite>::default(),
        ));
        let Some(render_app) = app.get_sub_app_mut(RenderApp) else { return };
        render_app
            .add_schedule(Schedule::new(EyeCompositeGraph))
            .add_systems(EyeCompositeGraph, composite_eyes)
            .add_systems(
                Render,
                (
                    take_eye_depth
                        .in_set(RenderSystems::PrepareResources)
                        .after(prepare_core_3d_depth_textures),
                    prepare_composite_pipeline.in_set(RenderSystems::Prepare),
                ),
            )
            .add_systems(
                Core3d,
                eye_main_pass
                    .in_set(Core3dSystems::MainPass)
                    .after(main_opaque_pass_3d)
                    .before(main_transparent_pass_3d),
            );
    }
}

/// Eye cameras (inactive until immersive mode) and the composite camera.
pub fn spawn_eye_cameras(p: &mut ChildSpawnerCommands) {
    for i in 0..2 {
        p.spawn((
            super::WebXrEye(i),
            Name::new(format!("WebXrEye{i}")),
            Camera3d::default(),
            Camera {
                is_active: false,
                order: 10 + i as isize,
                // Cleared by `eye_main_pass`; `None` keeps Bevy from dropping a view that has no output
                // texture, and the writeback is pointless because nothing else draws to this target.
                clear_color: ClearColorConfig::None,
                msaa_writeback: MsaaWriteback::Off,
                output_mode: CameraOutputMode::Skip,
                ..default()
            },
            // Resized to the WebXR viewport every frame.
            RenderTarget::None { size: UVec2::ONE },
            // Bevy shares main textures between cameras with equal size, usage, format and MSAA; each eye
            // needs its own until the composite. (The depth buffer is still shared: eyes render in turn.)
            CameraMainTextureUsages::default().with(if i == 0 { TextureUsages::empty() } else { TextureUsages::COPY_DST }),
            EyeRect::default(),
            Projection::custom(bevy_mod_xr::camera::XrProjection::default()),
            // One light cluster instead of Bevy's 4,096: CPU clustering (assign, extract, and the cluster buffers
            // written every frame) is a fixed per-eye cost, while the few point lights a VR scene has can simply
            // all be tested per fragment (only StandardMaterial reads them; the paint material does not). Light
            // output is the same: clusters only cull lights by range. Replace it on the eye entities to opt out.
            ClusterConfig::Single,
        ));
    }
}

pub fn composite_camera() -> impl Bundle {
    (
        EyeComposite,
        Name::new("WebXrComposite"),
        Camera {
            is_active: false,
            order: 12,
            msaa_writeback: MsaaWriteback::Off,
            ..default()
        },
        CameraRenderGraph::new(EyeCompositeGraph),
        // Bevy still allocates this camera's (unused) main textures; keep them single-sampled.
        Msaa::Off,
        // `camera_system` only computes target sizes for cameras with a projection.
        Projection::default(),
        RenderLayers::none(),
    )
}

fn take_eye_depth(mut commands: Commands, eyes: Query<(Entity, &ViewDepthTexture), With<EyeRect>>) {
    for (entity, depth) in &eyes {
        commands
            .entity(entity)
            .insert(EyeDepth(depth.view().clone()))
            .remove::<ViewDepthTexture>();
    }
}

/// Bevy's `main_opaque_pass_3d` + `main_transparent_pass_3d` in one render pass, so the MSAA target is
/// resolved once. Safe for the eyes because Forge gives them no transmission, OIT or atmosphere, which
/// would need to run between the two.
#[allow(clippy::too_many_arguments)]
fn eye_main_pass(
    world: &World,
    view: ViewQuery<(
        &ExtractedView,
        &ViewTarget,
        &EyeDepth,
        Option<&SkyboxPipelineId>,
        Option<&SkyboxBindGroup>,
        &ViewUniformOffset,
    )>,
    opaque_phases: Res<ViewBinnedRenderPhases<Opaque3d>>,
    alpha_mask_phases: Res<ViewBinnedRenderPhases<AlphaMask3d>>,
    transparent_phases: Res<ViewSortedRenderPhases<Transparent3d>>,
    pipeline_cache: Res<PipelineCache>,
    clear_color: Res<ClearColor>,
    mut ctx: RenderContext,
) {
    let view_entity = view.entity();
    let (extracted_view, target, depth, skybox_pipeline, skybox_bind_group, view_uniform_offset) = view.into_inner();
    let retained = &extracted_view.retained_view_entity;
    let (Some(opaque), Some(alpha_mask)) = (opaque_phases.get(retained), alpha_mask_phases.get(retained)) else {
        return;
    };
    let transparent = transparent_phases.get(retained);

    // MSAA color, resolved into the main texture at the end of the pass. Nothing reads the MSAA
    // samples or the depth afterwards, so both are discarded (glInvalidateFramebuffer on WebGL).
    // Without MSAA the attachment is the main texture itself and must be stored.
    let mut color = target.get_color_attachment();
    let store = if color.resolve_target.is_some() { StoreOp::Discard } else { StoreOp::Store };
    color.ops = Operations { load: LoadOp::Clear(LinearRgba::from(clear_color.0).into()), store };
    let mut pass = ctx.begin_tracked_render_pass(RenderPassDescriptor {
        label: Some("forge_eye_main_pass"),
        color_attachments: &[Some(color)],
        depth_stencil_attachment: Some(RenderPassDepthStencilAttachment {
            view: &depth.0,
            // Bevy's reverse-Z far plane, as `Camera3dDepthLoadOp::Clear(0.0)`.
            depth_ops: Some(Operations { load: LoadOp::Clear(0.0), store: StoreOp::Discard }),
            stencil_ops: None,
        }),
        timestamp_writes: None,
        occlusion_query_set: None,
        multiview_mask: None,
    });

    if !opaque.is_empty()
        && let Err(err) = opaque.render(&mut pass, world, view_entity)
    {
        error!("forge: opaque phase: {err:?}");
    }
    if !alpha_mask.is_empty()
        && let Err(err) = alpha_mask.render(&mut pass, world, view_entity)
    {
        error!("forge: alpha mask phase: {err:?}");
    }
    if let (Some(skybox_pipeline), Some(SkyboxBindGroup(skybox_bind_group))) = (skybox_pipeline, skybox_bind_group)
        && let Some(pipeline) = pipeline_cache.get_render_pipeline(skybox_pipeline.0)
    {
        pass.set_render_pipeline(pipeline);
        pass.set_bind_group(0, &skybox_bind_group.0, &[view_uniform_offset.offset, skybox_bind_group.1]);
        pass.draw(0..3, 0..1);
    }
    if let Some(transparent) = transparent
        && !transparent.items.is_empty()
        && let Err(err) = transparent.render(&mut pass, world, view_entity)
    {
        error!("forge: transparent phase: {err:?}");
    }
}

fn prepare_composite_pipeline(
    mut commands: Commands,
    pipeline_cache: Res<PipelineCache>,
    mut pipelines: ResMut<SpecializedRenderPipelines<BlitPipeline>>,
    blit: Res<BlitPipeline>,
    views: Query<(Entity, &ViewTarget, Option<&CompositePipeline>), With<EyeComposite>>,
) {
    for (entity, target, cached) in &views {
        let Some(target_format) = target.out_texture_view_format() else { continue };
        // Same key Bevy's upscaling used for the first eye: the eyes' main textures are linear-space
        // sRGB, written as-is into the canvas's sRGB view.
        let key = BlitPipelineKey { target_format, blend_state: None, samples: 1, source_space: None };
        if cached.is_none_or(|c| c.1 != key) {
            let id = pipelines.specialize(&pipeline_cache, &blit, key);
            commands.entity(entity).insert(CompositePipeline(id, key));
        }
    }
}

/// Draws each eye's resolved image into its viewport on the canvas: one single-sample pass.
fn composite_eyes(
    view: ViewQuery<(&ViewTarget, &CompositePipeline)>,
    eyes: Query<(&ViewTarget, &EyeRect), With<ExtractedCamera>>,
    pipeline_cache: Res<PipelineCache>,
    blit: Res<BlitPipeline>,
    clear_color: Res<ClearColor>,
    mut cache: Local<Vec<(TextureViewId, BindGroup)>>,
    mut ctx: RenderContext,
) {
    let (target, pipeline) = view.into_inner();
    let Some(pipeline) = pipeline_cache.get_render_pipeline(pipeline.0) else {
        // Still clear (and so present) the canvas while the pipeline compiles.
        if let Some(out) = target.out_texture_color_attachment(Some(clear_color.0.into())) {
            ctx.command_encoder().begin_render_pass(&RenderPassDescriptor {
                label: Some("forge_eye_composite"),
                color_attachments: &[Some(out)],
                ..default()
            });
        }
        return;
    };
    // Bind groups for this frame's eye textures; the main textures only change on resize.
    let mut sources = Vec::new();
    for (eye, rect) in &eyes {
        let source = eye.main_texture_view();
        let bind_group = match cache.iter().find(|(id, _)| *id == source.id()) {
            Some((_, bg)) => bg.clone(),
            None => blit.create_bind_group(ctx.render_device(), source, &pipeline_cache),
        };
        sources.push((source.id(), bind_group, rect.0));
    }
    cache.clear();
    cache.extend(sources.iter().map(|(id, bg, _)| (*id, bg.clone())));

    let Some(out) = target.out_texture_color_attachment(Some(clear_color.0.into())) else { return };
    let mut pass = ctx.command_encoder().begin_render_pass(&RenderPassDescriptor {
        label: Some("forge_eye_composite"),
        color_attachments: &[Some(out)],
        ..default()
    });
    pass.set_pipeline(pipeline);
    for (_, bind_group, rect) in &sources {
        if rect.z == 0 || rect.w == 0 {
            continue;
        }
        pass.set_viewport(rect.x as f32, rect.y as f32, rect.z as f32, rect.w as f32, 0.0, 1.0);
        pass.set_bind_group(0, bind_group, &[]);
        pass.draw(0..3, 0..1);
    }
}
