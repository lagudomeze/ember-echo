//! 渲染：相机、体素地面、树/水、单位 sprite、阴影、y-sort、telegraph、投射物、命中环。
//!
//! ## 分工（`docs/design/M1-可玩切片-v1.md` §2/§6）
//!
//! - **本文件只做表现**：不写 `Health`/`Footprint`/`CastState` 等玩法状态，
//!   只读取它们并把结果画成 sprite/gizmo；本地组件（`UnitVisual`/`SmoothPos`/
//!   `ImpactRing`）**只影响显示**。
//! - 层排序（等距）：`z = -world_y * 0.001`，`world_y = -(x+y)*16`，即 `x+y` 越大越靠前；
//!   地面固定 `GROUND_Z`；树冠/道具/单位用 `layer_z`；投射物/命中环/飘字用高 z。
//! - 坐标：等距投影 `world = ((x-y)*32, -(x+y)*16)`（`app_core::tile_to_world`）。
//! - 相机：`Camera2d` + `OrthographicProjection`，按地图等距包围盒取景；
//!   `CameraBase` 保存基准中心，screen shake 在它上面加偏移。
//!
//! ## 体素 → 精灵（外部素材优先，程序化兜底）
//!
//! 森林空地资产由**本文件自己** `AssetServer::load(voxel/forest_clearing.voxel.scn.json)`
//! （资产服务器按路径去重，和 `scene.rs` 的 `VoxelSource` 是同一个资产）：
//! 1. `cells[]` 每格一个地面 sprite（材质色来自 `materials[].color`，噪点变体由格 hash 选）；
//! 2. `volumes[]` 展开成格子：`tree`/`rock` **优先用 `data/visuals/props/*.png` 真素材**
//!    （native 像素 1:1、底边中点锚在格中心、z 按 y-sort），素材 2s 内没到就回退程序化；
//! 3. 水材质画蓝色波纹纹理（材质名映射，不 match 体素领域私有 enum）。
//!
//! ## 单位
//!
//! `RenderUnit` + `Footprint` 就绪后挂 body + 阴影，素材**三级回退**：
//! 待机动画（`data/visuals/animations/<unit>/sheet.png` + `TextureAtlasLayout`）
//! → 静态立绘（`data/visuals/units/*.png`）→ 程序化 token。
//! 任意一级未就绪都先画低一级，由 [`upgrade_unit_art`] 在素材到达后原地升级（不重建实体）；
//! [`animate_idle_units`] 按本地累计时间循环推进图集帧（移动/施法时继续播放）。
//! 身体始终 `Anchor::BOTTOM_CENTER` 锚脚底、native 像素 1:1；每帧把 sprite 从
//! `SmoothPos.current` 平滑插值到 `Footprint.origin` 对应世界坐标（表现层本地状态）。
//! 敌人施法（`CastState` 前摇 + `Faction::Hostile`）用 `Gizmos` 在脚下画黄→红进度圆环。
//!
//! ## 特效
//!
//! 火球（`data/visuals/fx/fireball.png`，等比缩到约 30×21、随飞行方向镜像）与命中环
//! （`fx/impact_ring.png`，约 72×60、0.25s 淡出）在真素材未就绪时回退程序化纹理。

use std::collections::HashMap;

use bevy::prelude::*;
use bevy::sprite::Anchor;
use bevy::time::Fixed;

use combat_rules::action::ActionOf;
use combat_rules::combat::cast::{CastPhase, CastState};
use combat_rules::combat::projectile::{Projectile, ProjectileImpact};
use combat_rules::components::{Facing, Faction};
use combat_rules::effects::{EffectInstance, Effects};
use content_asset::voxel_path;
use content_data::loaders::effect_loader::EffectAsset;
use content_data::loaders::scenario_loader::{ScenarioAsset, scenario_path};
use spatial::{Footprint, TilePos};
use voxel::loader::VoxelAsset;
use voxel::systems::VoxelSource;

use app_visuals::{
    self, FALLBACK_GRAY, HD_FRAME, HD_SCALE, HdAnimKind, IdleAnim, RenderUnit, UnitLook,
    VisualAssets, direction_row, hd_frame_index, hd_loop_column, hd_once_column,
};
use iso_terrain::IsoKind;

pub use app_core::{TILE, tile_to_world};

/// 窗口逻辑尺寸：iso 取景用 `viewport * scale` 覆盖地图包围盒。
const VIEWPORT_WIDTH: f32 = 1280.0;
const VIEWPORT_HEIGHT: f32 = 720.0;

/// 地面地面层的固定 z（地面格之间互不重叠，不需要 y-sort）。
const GROUND_Z: f32 = -10.0;
/// 地面垫层（树/岩石脚下）比地面略高，避免与地面 z-fighting。
const UNDERLAY_Z: f32 = -9.9;
/// 命中环 z（盖在单位上）。
const IMPACT_Z: f32 = 4.0;
/// 火球 z（最高的一层）。
const PROJECTILE_Z: f32 = 5.0;

/// 首帧相机取景用的占位场景尺寸（真实尺寸在体素资产加载后由 `render_terrain` 重算）。
const DEFAULT_ARENA_TILES: (u32, u32) = (24, 16);

pub mod ambient_fx;
pub mod cast_fx;
pub mod danger;
pub mod feedback;
mod iso_terrain;
pub mod skill_fx;
pub mod status_glyphs;
pub mod surface_fx;
pub mod targeting;
pub mod windup;

/// 渲染插件（只挂窗口版 App；headless 不加载）。
pub struct RenderPlugin;

impl Plugin for RenderPlugin {
    fn build(&self, app: &mut App) {
        app.insert_resource(ClearColor(Color::srgb(0.035, 0.075, 0.045)))
            .add_plugins((
                ambient_fx::AmbientFxPlugin,
                feedback::FeedbackPlugin,
                skill_fx::SkillFxPlugin,
                status_glyphs::StatusGlyphsPlugin,
                surface_fx::SurfaceFxPlugin,
            ))
            .add_message::<app_core::TriadApotheosis>()
            .init_resource::<VisualAssets>()
            .init_resource::<app_core::Selection>()
            .init_resource::<TerrainState>()
            .init_resource::<app_core::MapChoice>()
            .add_systems(Startup, (setup_camera, app_visuals::setup_visuals).chain())
            .add_systems(
                Update,
                (
                    (capture_terrain_handle, render_terrain).chain(),
                    (
                        spawn_unit_visuals,
                        upgrade_unit_art,
                        update_unit_visuals,
                        animate_idle_units,
                        animate_hd_units,
                        spawn_death_ghosts,
                        cleanup_orphan_unit_visuals,
                    )
                        .chain(),
                    (attach_projectile_visuals, update_projectiles).chain(),
                    spawn_impact_rings,
                    update_impact_rings,
                    update_death_ghosts,
                    update_familiar_orbs,
                    sync_snare_trap_glyphs,
                    spawn_elite_affix_auras,
                    update_elite_affix_auras,
                    spawn_apotheosis_fx,
                    update_apotheosis_fx,
                    draw_cast_telegraphs,
                    cast_fx::draw_player_cast_charge,
                    danger::sync_danger_tiles,
                    targeting::draw_target_ring,
                    windup::sync_cast_countdowns,
                ),
            );
    }
}

// ---------------------------------------------------------------------------
// 坐标/层
// ---------------------------------------------------------------------------

/// 2.5D 画家排序：越靠下（世界 y 越小）z 越大，盖住后面的单位/树。
pub fn layer_z(world_y: f32) -> f32 {
    -world_y * 0.001
}

/// 等距地面上的圆：压扁成 2:1 椭圆（`Gizmos::circle_2d` 是世界圆，不适合等距地面）。
pub(crate) fn ellipse_2d(gizmos: &mut Gizmos, center: Vec2, radius: f32, color: Color) {
    const SEGMENTS: usize = 48;
    let points = (0..=SEGMENTS).map(|index| {
        let angle = std::f32::consts::TAU * index as f32 / SEGMENTS as f32;
        center + Vec2::new(angle.cos() * radius, angle.sin() * radius * 0.5)
    });
    gizmos.linestrip_2d(points, color);
}

/// 初始相机中心（场景加载前；之后由 [`render_terrain`] 按体素尺寸重新取景）。
pub(crate) fn camera_center() -> Vec2 {
    // 24×16 地图的等距包围盒中心：x 取 (max_x - max_y)/2，y 取 -(max_x + max_y)/2。
    let max = TilePos::new(
        DEFAULT_ARENA_TILES.0 as i32 - 1,
        DEFAULT_ARENA_TILES.1 as i32 - 1,
    );
    let min_world = tile_to_world(TilePos::new(0, max.y));
    let max_world = tile_to_world(TilePos::new(max.x, 0));
    (min_world + max_world) * 0.5
}

// ---------------------------------------------------------------------------
// 相机
// ---------------------------------------------------------------------------

fn setup_camera(mut commands: Commands) {
    let center = camera_center();
    commands.insert_resource(CameraBase(center));
    commands.spawn((
        Camera2d,
        Projection::Orthographic(OrthographicProjection {
            scale: 1.0,
            ..OrthographicProjection::default_2d()
        }),
        Transform::from_xyz(center.x, center.y, 0.0),
        Msaa::Off,
        Name::new("main_camera"),
    ));
}

// ---------------------------------------------------------------------------
// 地面 / 树 / 岩石
// ---------------------------------------------------------------------------

/// 地形渲染状态：当前体素资产 + 是否需要重建。
#[derive(Resource, Default)]
struct TerrainState {
    /// 场景配置句柄（没有装配层时的兜底加载）。
    scenario: Option<Handle<ScenarioAsset>>,
    /// 当前体素资产；换幕/重开时会换成新 handle。
    handle: Option<Handle<VoxelAsset>>,
    /// 已经渲染过至少一次。
    rendered: bool,
    /// handle 变了，需要清掉旧地形并重建。
    rebuild: bool,
}

/// 相机基准中心：screen shake 在它上面加偏移，而不是每帧写死旧地图中心。
#[derive(Resource, Default)]
pub(crate) struct CameraBase(pub Vec2);

/// 地形实体标记：换幕/重建时按标记整体清理。
#[derive(Component)]
struct TerrainEntity;

/// 记录最近一次成功 install 的体素 handle（`VoxelSource::installed`）。
///
/// `VoxelSource.handles` 是 one-shot 队列，install 后会被清空；表现层改读
/// `installed`，避免依赖系统注册顺序。
fn capture_terrain_handle(voxel_source: Option<Res<VoxelSource>>, mut state: ResMut<TerrainState>) {
    let Some(source) = voxel_source else {
        return;
    };
    let Some(handle) = source.installed.last() else {
        return;
    };
    if state.handle.as_ref() != Some(handle) {
        state.handle = Some(handle.clone());
        state.rebuild = true;
    }
}

/// 体素资产加载完成后，把地图画成等距图块（换幕/重开时重建）。
#[expect(
    clippy::too_many_arguments,
    reason = "地形渲染一次性要读资产/图像/时间/相机，参数显式展开便于核对初始化顺序"
)]
fn render_terrain(
    mut commands: Commands,
    asset_server: Res<AssetServer>,
    images: Res<Assets<Image>>,
    voxel_assets: Res<Assets<VoxelAsset>>,
    voxel_source: Option<Res<VoxelSource>>,
    visuals: Res<VisualAssets>,
    mut state: ResMut<TerrainState>,
    choice: Res<app_core::MapChoice>,
    scenarios: Res<Assets<ScenarioAsset>>,
    mut cameras: Query<(&mut Transform, &mut Projection, &Camera), With<Camera2d>>,
    mut camera_base: ResMut<CameraBase>,
    terrain_entities: Query<Entity, With<TerrainEntity>>,
    mut clear: ResMut<ClearColor>,
) {
    if state.rendered && !state.rebuild {
        return;
    }
    // 0) 装配层（app-sim）已经把本局体素 handle 放进 `VoxelSource`：数据场景与程序化
    //    场景都走这条；直接用，避免渲染层自己再猜路径（程序化地图没有文件）。
    if state.handle.is_none()
        && let Some(source) = voxel_source.as_deref()
        && let Some(handle) = source.handles.last().or_else(|| source.installed.last())
    {
        state.handle = Some(handle.clone());
    }
    // 1) 兜底（没有装配层，例如渲染 smoke 测试）：按场景配置加载体素地图。
    //    程序化地图没有数据场景文件，等装配层放进 `installed` 即可，不要尝试 load 不存在的路径。
    if state.handle.is_none() {
        if choice.id() == "gen" || choice.id().starts_with("gen:") {
            return;
        }
        let scenario_handle = match &state.scenario {
            Some(handle) => handle.clone(),
            None => {
                let handle: Handle<ScenarioAsset> = asset_server.load(scenario_path(choice.id()));
                state.scenario = Some(handle.clone());
                handle
            }
        };
        let Some(scenario) = scenarios.get(&scenario_handle) else {
            return;
        };
        let handle = asset_server.load::<VoxelAsset>(voxel_path(&scenario.voxel));
        state.handle = Some(handle);
        state.rebuild = true;
    }

    let Some(handle) = state.handle.clone() else {
        return;
    };
    let Some(asset) = voxel_assets.get(&handle) else {
        // 资产还没加载完 / 加载失败：下一帧再试，不 panic。
        return;
    };

    // 清掉上一张地图的地形实体。
    for entity in &terrain_entities {
        commands.entity(entity).despawn();
    }

    // 树/岩石脚下垫一层草地（没有草地材质就用第一块地面材质）。
    let ground_name = asset
        .materials
        .keys()
        .find(|name| {
            matches!(
                iso_terrain::material_kind(name),
                IsoKind::Grass | IsoKind::Dirt
            )
        })
        .cloned();

    let mut ground_tiles = 0usize;
    let mut decorations = 0usize;
    for piece in iso_terrain::plan_iso_terrain(asset) {
        let world = tile_to_world(piece.tile);
        match piece.kind {
            IsoKind::Tree => {
                // 树：A 档美术回归真素材，高度压到约 2 格（32px 格 ≈ 64–72px），
                // 只做前景遮挡，不挡住中心单位；素材未就绪时退回脚下地面。
                if let Some(size) = app_visuals::loaded_size(&images, &visuals.art_tree) {
                    // 统一比例：树高 ≤ 2 格（72px），宽按原图比例。
                    let target_h = 72.0_f32;
                    let scale = target_h / size.y.max(1.0);
                    let mut sprite = Sprite::from_image(visuals.art_tree.clone());
                    sprite.custom_size = Some(Vec2::new(size.x * scale, size.y * scale));
                    commands.spawn((
                        sprite,
                        Transform::from_xyz(world.x, world.y, layer_z(world.y) + 0.006),
                        TerrainEntity,
                        Name::new("terrain_tree"),
                    ));
                    decorations += 1;
                }
                if let Some(name) = ground_name.as_deref() {
                    let tile_id = iso_terrain::ground_tile_id(name, piece.tile);
                    spawn_iso_tile(
                        &mut commands,
                        &visuals,
                        piece.tile,
                        tile_id,
                        theme_tint(asset, &piece.material),
                        UNDERLAY_Z,
                        "terrain_tree_ground",
                    );
                }
                ground_tiles += 1;
            }
            IsoKind::Rock => {
                if let Some(name) = ground_name.as_deref() {
                    let tile_id = iso_terrain::ground_tile_id(name, piece.tile);
                    spawn_iso_tile(
                        &mut commands,
                        &visuals,
                        piece.tile,
                        tile_id,
                        theme_tint(asset, &piece.material),
                        UNDERLAY_Z,
                        "terrain_underlay",
                    );
                }
                // 岩石也用 scrabling 图块集的 prop 图块（53–67）。
                spawn_iso_tile(
                    &mut commands,
                    &visuals,
                    piece.tile,
                    piece.tile_id,
                    theme_tint(asset, &piece.material),
                    layer_z(world.y) + 0.004,
                    "terrain_rock",
                );
                decorations += 1;
            }
            IsoKind::Block => {
                let color = material_color(asset, &piece.material);
                spawn_iso_tile(
                    &mut commands,
                    &visuals,
                    piece.tile,
                    piece.tile_id,
                    color,
                    GROUND_Z,
                    "terrain_block",
                );
                ground_tiles += 1;
            }
            IsoKind::DryGrass => {
                spawn_iso_tile(
                    &mut commands,
                    &visuals,
                    piece.tile,
                    piece.tile_id,
                    Color::srgb(0.74, 0.80, 0.54),
                    GROUND_Z,
                    "terrain_ground",
                );
                ground_tiles += 1;
            }
            _ => {
                spawn_iso_tile(
                    &mut commands,
                    &visuals,
                    piece.tile,
                    piece.tile_id,
                    theme_tint(asset, &piece.material),
                    GROUND_Z,
                    "terrain_ground",
                );
                ground_tiles += 1;
            }
        }
    }

    // 相机按等距包围盒取景（手写/程序化地图尺寸不同）。
    let (min, max) = iso_map_bounds(asset);
    let center = (min + max) * 0.5;
    let size = max - min;
    let mut scale = 1.0;
    for (mut transform, mut projection, camera) in &mut cameras {
        // 用实际视口而不是写死 1280×720：高 DPI / 窗口缩放时地图不会被缩成一小块。
        let viewport = camera
            .logical_viewport_size()
            .unwrap_or(Vec2::new(VIEWPORT_WIDTH, VIEWPORT_HEIGHT));
        scale = (size.x / viewport.x.max(1.0))
            .max(size.y / viewport.y.max(1.0))
            .max(0.5)
            * 1.08;
        transform.translation.x = center.x;
        transform.translation.y = center.y;
        if let Projection::Orthographic(ortho) = &mut *projection {
            ortho.scale = scale;
        }
    }
    camera_base.0 = center;
    // 主题色罩：统一图块集下用一层半透明色罩强化主题辨识（Void 紫 / Frost 蓝 / Ember 橙）。
    // 放在地面之上、岩石/单位之下，不遮挡玩法信息。
    let accent = dominant_material_color(asset);
    let overlay = Sprite::from_color(
        Color::srgba(
            accent.to_srgba().red,
            accent.to_srgba().green,
            accent.to_srgba().blue,
            0.18,
        ),
        size,
    );
    commands.spawn((
        overlay,
        Transform::from_xyz(center.x, center.y, UNDERLAY_Z + 0.4),
        TerrainEntity,
        Name::new("terrain_theme_overlay"),
    ));
    // 背景色取主材质：等距图块的透明角会露出背景，颜色接近主材质时接缝不明显。
    clear.0 = lighten(dominant_material_color(asset), 0.45);

    state.rendered = true;
    state.rebuild = false;
    info!(
        "render: 等距地形已渲染（{ground_tiles} 地面格 + {decorations} 装饰格，scale {scale:.2}）"
    );
}

/// 出现次数最多的材质颜色（背景色用；没有材质时给灰）。
fn dominant_material_color(asset: &VoxelAsset) -> Color {
    let mut counts: HashMap<&str, usize> = HashMap::new();
    for cell in &asset.cells {
        *counts.entry(cell.material.as_str()).or_default() += 1;
    }
    for volume in &asset.volumes {
        *counts.entry(volume.material.as_str()).or_default() +=
            (volume.size[0] * volume.size[1]) as usize;
    }
    counts
        .into_iter()
        .max_by_key(|(_, count)| *count)
        .map_or(FALLBACK_GRAY, |(name, _)| material_color(asset, name))
}

/// 等距地图的世界包围盒（四个角的最小/最大值）。
fn iso_map_bounds(asset: &VoxelAsset) -> (Vec2, Vec2) {
    let min_x = asset.origin[0];
    let min_y = asset.origin[1];
    let max_x = asset.origin[0] + asset.size[0] as i32 - 1;
    let max_y = asset.origin[1] + asset.size[1] as i32 - 1;
    let corners = [
        tile_to_world(TilePos::new(min_x, min_y)),
        tile_to_world(TilePos::new(max_x, min_y)),
        tile_to_world(TilePos::new(min_x, max_y)),
        tile_to_world(TilePos::new(max_x, max_y)),
    ];
    let mut min = Vec2::splat(f32::INFINITY);
    let mut max = Vec2::splat(f32::NEG_INFINITY);
    for corner in corners {
        min = min.min(corner);
        max = max.max(corner);
    }
    (min, max)
}

/// 单个等距图块：32×32 美术单元，世界缩放 2× → 64×32 菱形。
fn spawn_iso_tile(
    commands: &mut Commands,
    visuals: &VisualAssets,
    tile: TilePos,
    tile_id: u32,
    color: Color,
    z: f32,
    name: &'static str,
) {
    debug_assert!(
        (tile_id as usize) < iso_terrain::TILE_COUNT as usize,
        "等距图块 id {tile_id} 越界"
    );
    let world = tile_to_world(tile);
    // 等距地面也必须按 x+y 做 y-sort：图块侧面要盖住后排图块的顶面，
    // 否则会看到一格一格的菱形接缝（bevy_ecs_tiled 的 y_sort 在做同一件事）。
    let sort_z = z + (tile.x + tile.y) as f32 * 0.0005;
    commands.spawn((
        Sprite {
            image: visuals.iso_sheet.clone(),
            texture_atlas: Some(TextureAtlas {
                layout: visuals.iso_layout.clone(),
                index: tile_id as usize,
            }),
            color,
            ..default()
        },
        Transform::from_xyz(world.x, world.y, sort_z).with_scale(Vec3::splat(2.0)),
        TerrainEntity,
        Name::new(name),
    ));
}

/// 主题 tint：材质色混白，既保留图块纹理又染上主题色相。
fn theme_tint(asset: &VoxelAsset, name: &str) -> Color {
    material_color(asset, name).mix(&Color::WHITE, 0.10)
}
/// 取材质的调色板颜色（未知材质给灰）。
fn material_color(asset: &VoxelAsset, name: &str) -> Color {
    asset.materials.get(name).map_or(FALLBACK_GRAY, |material| {
        app_visuals::hex_color(&material.color)
    })
}

/// sRGB 明度缩放（背景色/通用提亮）。
fn lighten(color: Color, factor: f32) -> Color {
    let srgb = color.to_srgba();
    Color::srgba(
        (srgb.red * factor).clamp(0.0, 1.0),
        (srgb.green * factor).clamp(0.0, 1.0),
        (srgb.blue * factor).clamp(0.0, 1.0),
        srgb.alpha,
    )
}

// ---------------------------------------------------------------------------
// 单位 sprite + 平滑 + y-sort
// ---------------------------------------------------------------------------

/// 挂在单位实体上：这个单位的表现实体已经生成。
#[derive(Component, Debug, Clone, Copy)]
struct UnitVisualized;

/// 单位表现素材等级（升级只允许 低→高，避免来回抖动）。
///
/// 顺序即回退顺序：`Procedural`（程序化 token）→ `Static`（`visuals/units/*.png`）
/// → `Animated`（`visuals/animations/*/sheet.png` + `TextureAtlasLayout`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum UnitArtLevel {
    Procedural,
    Static,
    Animated,
    /// HD 8 方向角色（三张 sheet；当前只有玩家有素材）。
    Hd,
}

/// 某个单位当前**可用**的最好素材（每帧按 `Assets` 现查；纯函数，便于推理/测试）。
#[derive(Debug, Clone)]
enum UnitArtTarget {
    /// 三级回退：程序化 16×16 token（32×32 显示）。
    Procedural,
    /// 二级：静态立绘 `visuals/units/*.png`（native 1:1）。
    Static { image: Handle<Image>, size: Vec2 },
    /// 一级：待机动画 sheet + 图集（native 1:1 单帧）。
    Animated {
        sheet: Handle<Image>,
        layout: Handle<TextureAtlasLayout>,
        anim: IdleAnim,
    },
    /// 特级：HD 8 方向角色（三张 sheet：Idle / Walk / Cast）。
    Hd {
        sheets: [Handle<Image>; 3],
        layout: Handle<TextureAtlasLayout>,
    },
}

impl UnitArtTarget {
    fn level(&self) -> UnitArtLevel {
        match self {
            UnitArtTarget::Procedural => UnitArtLevel::Procedural,
            UnitArtTarget::Static { .. } => UnitArtLevel::Static,
            UnitArtTarget::Animated { .. } => UnitArtLevel::Animated,
            UnitArtTarget::Hd { .. } => UnitArtLevel::Hd,
        }
    }

    /// 身体/阴影共用的基准尺寸（程序化没有真素材尺寸）。
    fn base_size(&self) -> Option<Vec2> {
        match self {
            UnitArtTarget::Procedural => None,
            UnitArtTarget::Static { size, .. } => Some(*size),
            UnitArtTarget::Animated { anim, .. } => Some(anim.cell.as_vec2()),
            UnitArtTarget::Hd { .. } => Some(Vec2::splat(HD_FRAME as f32 * HD_SCALE)),
        }
    }
}

/// 当前可用素材：动画 > 静态立绘 > 程序化 token（三级回退，不 panic）。
fn resolve_unit_art(
    visuals: &VisualAssets,
    images: &Assets<Image>,
    layouts: &Assets<TextureAtlasLayout>,
    look: UnitLook,
) -> UnitArtTarget {
    // 特级：HD 8 方向角色（三张 sheet + 图集都就绪才算；缺一张不进入，避免动作切换显示错图）。
    if look.hd_character().is_some() {
        let layout = visuals.hd_layout(look);
        if visuals.hd_ready(images, look) && layouts.get(layout.id()).is_some() {
            return UnitArtTarget::Hd {
                sheets: [
                    visuals.hd_sheet(look, HdAnimKind::Idle).clone(),
                    visuals.hd_sheet(look, HdAnimKind::Walk).clone(),
                    visuals.hd_sheet(look, HdAnimKind::Cast).clone(),
                ],
                layout: layout.clone(),
            };
        }
    }
    // 一级：待机动画（sheet 图片 + 图集布局都就绪才算）。
    if let Some(anim) = look.idle_anim() {
        let sheet = visuals.idle_sheet(look);
        let layout = visuals.idle_layout(look);
        if images.get(sheet.id()).is_some() && layouts.get(layout.id()).is_some() {
            return UnitArtTarget::Animated {
                sheet: sheet.clone(),
                layout: layout.clone(),
                anim,
            };
        }
    }
    // 二级：静态立绘。
    let art = visuals.art_unit(look);
    if let Some(size) = app_visuals::loaded_size(images, art) {
        return UnitArtTarget::Static {
            image: art.clone(),
            size,
        };
    }
    // 三级：程序化 token。
    UnitArtTarget::Procedural
}

/// body sprite 的组装结果（spawn 与升级共用）。
struct BodyParts {
    level: UnitArtLevel,
    image: Handle<Image>,
    texture_atlas: Option<TextureAtlas>,
    custom_size: Vec2,
    anim_state: Option<IdleAnimState>,
    /// sprite 锚点：普通单位锚脚底（`BOTTOM_CENTER`），HD 帧锚帧内脚底点。
    anchor: Anchor,
    /// HD 角色动作状态（只有 HD 素材有）。
    hd: Option<HdVisualState>,
}

fn body_parts(target: &UnitArtTarget, procedural: Handle<Image>) -> BodyParts {
    match target {
        UnitArtTarget::Animated {
            sheet,
            layout,
            anim,
        } => BodyParts {
            level: UnitArtLevel::Animated,
            image: sheet.clone(),
            texture_atlas: Some(TextureAtlas {
                layout: layout.clone(),
                index: 0,
            }),
            custom_size: anim.cell.as_vec2(),
            anim_state: Some(IdleAnimState {
                frames: anim.frames,
                frame_ms: anim.frame_ms,
                elapsed: 0.0,
            }),
            anchor: Anchor::BOTTOM_CENTER,
            hd: None,
        },
        UnitArtTarget::Static { image, size } => BodyParts {
            level: UnitArtLevel::Static,
            image: image.clone(),
            texture_atlas: None,
            custom_size: *size,
            anim_state: None,
            anchor: Anchor::BOTTOM_CENTER,
            hd: None,
        },
        UnitArtTarget::Hd { sheets, layout } => BodyParts {
            level: UnitArtLevel::Hd,
            image: sheets[0].clone(),
            texture_atlas: Some(TextureAtlas {
                layout: layout.clone(),
                index: hd_frame_index(HD_DEFAULT_ROW, 0),
            }),
            custom_size: Vec2::splat(HD_FRAME as f32 * HD_SCALE),
            anim_state: None,
            anchor: HD_ANCHOR,
            hd: Some(HdVisualState::new()),
        },
        UnitArtTarget::Procedural => BodyParts {
            level: UnitArtLevel::Procedural,
            image: procedural,
            texture_atlas: None,
            custom_size: Vec2::splat(TILE),
            anim_state: None,
            anchor: Anchor::BOTTOM_CENTER,
            hd: None,
        },
    }
}

/// 阴影尺寸：程序化兜底固定小椭圆；真素材按宽度缩放；动画用单帧 cell 尺寸。
fn shadow_size_for(target: &UnitArtTarget) -> Vec2 {
    target
        .base_size()
        .map_or(Vec2::new(24.0, 11.0), unit_shadow_size)
}

/// 表现实体（不是玩法实体）：跟随哪个单位、是身体还是阴影、当前素材等级。
#[derive(Component, Debug, Clone, Copy)]
pub(crate) struct UnitVisual {
    unit: Entity,
    kind: UnitVisualKind,
    /// 当前已用上的素材等级（升级只升不降）。
    level: UnitArtLevel,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum UnitVisualKind {
    Body,
    Shadow,
}

/// 表现层平滑位置（**只影响显示**，不写回玩法的 `Footprint`）。
#[derive(Component, Debug, Clone, Copy)]
pub struct SmoothPos {
    pub current: Vec2,
}

/// HD 帧内脚底点：帧坐标 (64, 80)，相对帧中心向下 16px → 归一化 -16/128。
const HD_ANCHOR: Anchor = Anchor(Vec2::new(0.0, -0.125));
/// HD 默认朝向：图集第 2 行 = 南。
const HD_DEFAULT_ROW: usize = 2;

/// HD 角色当前动作（挂在 body 表现实体上，只影响显示）。
#[derive(Component, Debug, Clone, Copy)]
struct HdVisualState {
    kind: HdAnimKind,
    elapsed: f32,
    /// 图集行（8 方向，0=东 / 2=南 / 4=西 / 6=北）。
    row: usize,
}

impl HdVisualState {
    fn new() -> Self {
        Self {
            kind: HdAnimKind::Idle,
            elapsed: 0.0,
            row: HD_DEFAULT_ROW,
        }
    }
}

/// 动作选择（纯函数）：施法 > 行走 > 待机（施法期间不播走路）。
fn select_hd_kind(casting: bool, moving: bool) -> HdAnimKind {
    if casting {
        HdAnimKind::Cast
    } else if moving {
        HdAnimKind::Walk
    } else {
        HdAnimKind::Idle
    }
}

/// 待机动画播放状态（挂在 body 表现实体上，只影响显示）。
#[derive(Component, Debug, Clone, Copy)]
struct IdleAnimState {
    frames: u32,
    frame_ms: u32,
    elapsed: f32,
}

/// 余烬精灵（随从）的环绕光点：玩家身上有 `familiar_bond` 效果时显示。
#[derive(Component, Debug)]
pub(crate) struct FamiliarOrb;

/// 精灵环绕玩家脚底的偏移（等距压扁 + 轻微上下浮动）。
fn familiar_offset(time: f32) -> Vec2 {
    let angle = time * 2.1;
    Vec2::new(angle.cos() * 15.0, angle.sin() * 7.5 - 20.0)
}

/// 是否拥有"余烬契约"效果（按 effect 资产 id 判定，不依赖资源路径）。
fn has_familiar_bond(
    effects: Option<&Effects>,
    instances: &Query<&EffectInstance>,
    assets: &Assets<EffectAsset>,
) -> bool {
    let Some(effects) = effects else {
        return false;
    };
    effects.collection().iter().any(|entity| {
        instances
            .get(*entity)
            .ok()
            .and_then(|instance| assets.get(&instance.effect))
            .is_some_and(|asset| asset.id == "familiar_bond")
    })
}

/// 随从光点：契约到期/角色死亡时移除。
fn update_familiar_orbs(
    mut commands: Commands,
    time: Res<Time>,
    players: Query<(&Footprint, Option<&Effects>), With<app_core::Player>>,
    instances: Query<&EffectInstance>,
    assets: Res<Assets<EffectAsset>>,
    mut orbs: Query<(Entity, &mut Transform, &mut Sprite), With<FamiliarOrb>>,
) {
    let Some((footprint, effects)) = players.iter().next() else {
        return;
    };
    let active = has_familiar_bond(effects, &instances, assets.as_ref());
    let base = tile_to_world(footprint.origin);
    let elapsed = time.elapsed_secs();
    let offset = familiar_offset(elapsed);
    let alpha = 0.65 + (elapsed * 6.0).sin() * 0.2;
    if !active {
        for (entity, _, _) in &mut orbs {
            commands.entity(entity).try_despawn();
        }
        return;
    }
    if let Some((_, mut transform, mut sprite)) = orbs.iter_mut().next() {
        transform.translation = Vec3::new(base.x + offset.x, base.y + offset.y, 900.0);
        sprite.color.set_alpha(alpha.clamp(0.2, 0.95));
        return;
    }
    let mut sprite = Sprite::from_color(
        Color::srgba(1.0, 0.92, 0.55, alpha.clamp(0.2, 0.95)),
        Vec2::splat(10.0),
    );
    sprite.custom_size = Some(Vec2::splat(10.0));
    commands.spawn((
        FamiliarOrb,
        sprite,
        Transform::from_xyz(base.x + offset.x, base.y + offset.y, 900.0),
        Name::new("familiar_orb"),
    ));
}
/// 击杀残影：复制阵亡单位最后一帧立绘，向上飘并快速淡出（纯表现，不参与玩法）。
#[derive(Component, Debug)]
pub(crate) struct DeathGhost {
    age: f32,
}

/// 残影寿命（秒）与上飘速度（px/s）。
const GHOST_LIFETIME: f32 = 0.45;
const GHOST_RISE_SPEED: f32 = 26.0;
const GHOST_START_ALPHA: f32 = 0.55;

/// 残影当前透明度（寿命末尾线性淡出到 0）。
fn ghost_alpha(age: f32) -> f32 {
    let remaining = (1.0 - age / GHOST_LIFETIME).clamp(0.0, 1.0);
    GHOST_START_ALPHA * remaining
}

/// 敌人阵亡时在阵亡位置生成残影（复制身体 Sprite；阴影不复制）。
fn spawn_death_ghosts(
    mut commands: Commands,
    mut defeated: MessageReader<app_core::UnitDefeated>,
    visuals: Query<(&UnitVisual, &Sprite, &Transform, Option<&Anchor>)>,
) {
    for event in defeated.read() {
        if !event.hostile {
            continue;
        }
        let Some((_, sprite, transform, anchor)) = visuals.iter().find(|(visual, _, _, _)| {
            visual.unit == event.unit && visual.kind == UnitVisualKind::Body
        }) else {
            continue;
        };
        let mut ghost = sprite.clone();
        ghost.color = Color::srgba(0.82, 0.94, 1.0, GHOST_START_ALPHA);
        let mut entity = commands.spawn((
            ghost,
            DeathGhost { age: 0.0 },
            Transform::from_xyz(
                transform.translation.x,
                transform.translation.y + 2.0,
                transform.translation.z + 0.05,
            ),
            Name::new("death_ghost"),
        ));
        if let Some(anchor) = anchor {
            entity.insert(*anchor);
        }
    }
}

/// 残影动画：上飘 + 淡出，寿命结束销毁。
fn update_death_ghosts(
    mut commands: Commands,
    time: Res<Time>,
    mut ghosts: Query<(Entity, &mut DeathGhost, &mut Sprite, &mut Transform)>,
) {
    let dt = time.delta_secs().max(0.0);
    for (entity, mut ghost, mut sprite, mut transform) in &mut ghosts {
        ghost.age += dt;
        if ghost.age >= GHOST_LIFETIME {
            commands.entity(entity).try_despawn();
            continue;
        }
        transform.translation.y += GHOST_RISE_SPEED * dt;
        sprite.color.set_alpha(ghost_alpha(ghost.age));
    }
}
/// 捕网陷阱标记：每个 `SnareTrap` 画一个小金色菱形（无状态，每帧重建，数量 ≤3）。
fn sync_snare_trap_glyphs(
    mut commands: Commands,
    traps: Query<&Footprint, With<app_core::SnareTrap>>,
    glyphs: Query<Entity, With<app_core::SnareTrapGlyph>>,
) {
    for entity in &glyphs {
        commands.entity(entity).try_despawn();
    }
    for footprint in &traps {
        let base = tile_to_world(footprint.origin);
        let mut sprite = Sprite::from_color(Color::srgba(1.0, 0.86, 0.32, 0.85), Vec2::splat(9.0));
        sprite.custom_size = Some(Vec2::splat(9.0));
        commands.spawn((
            app_core::SnareTrapGlyph,
            sprite,
            Transform::from_xyz(base.x, base.y - 4.0, 240.0),
            Name::new("snare_trap_glyph"),
        ));
    }
}

/// 词缀光环半径（世界像素）。
const AFFIX_AURA_SIZE: f32 = 32.0;
/// 词缀光环透明度。
const AFFIX_AURA_ALPHA: f32 = 0.5;

/// 词缀光环实体（独立 sprite，跟随宿主单位）。
#[derive(Component, Debug, Clone, Copy)]
struct AffixAura {
    owner: Entity,
    /// 第二词缀光环（更深层精英；画得略小一圈）。
    inner: bool,
}

/// 光环半径与偏移（第二环略小、更靠脚下）。
fn aura_size(inner: bool) -> f32 {
    if inner {
        AFFIX_AURA_SIZE * 0.62
    } else {
        AFFIX_AURA_SIZE
    }
}

fn aura_offset_y(inner: bool) -> f32 {
    if inner { -4.0 } else { -6.0 }
}

/// 精英词缀光环：给带 `EliteAffixVisual` 的敌人挂一圈词缀色小方块（独立实体，跟随宿主）。
///
/// 独立实体而不是子实体：单位位置由 y-sort 系统直接写 `Transform`，
/// 子实体会继承错误的世界坐标；跟随式改由 `update_elite_affix_auras` 每帧同步。
fn spawn_elite_affix_auras(
    mut commands: Commands,
    fresh: Query<
        (
            Entity,
            &app_core::EliteAffixVisual,
            &Transform,
            Option<&app_core::EliteAffixVisualSecond>,
        ),
        Without<AffixAuraHost>,
    >,
) {
    for (entity, visual, transform, second) in &fresh {
        let spawn_ring = |affix: app_core::EliteAffix, inner: bool| {
            let (r, g, b) = affix.aura_rgb();
            let sprite = Sprite::from_color(
                Color::srgba(r, g, b, AFFIX_AURA_ALPHA),
                Vec2::splat(aura_size(inner)),
            );
            let mut aura = *transform;
            aura.translation.y -= aura_offset_y(inner);
            aura.translation.z += if inner { 0.45 } else { 0.5 };
            (
                sprite,
                aura,
                AffixAura {
                    owner: entity,
                    inner,
                },
            )
        };
        commands.spawn(spawn_ring(visual.0, false));
        if let Some(second) = second {
            commands.spawn(spawn_ring(second.0, true));
        }
        commands.entity(entity).try_insert(AffixAuraHost);
    }
}

/// 已挂词缀光环的宿主标记（避免重复生成）。
#[derive(Component)]
struct AffixAuraHost;

/// 跟随宿主位置；宿主被销毁后光环也销毁。
fn update_elite_affix_auras(
    mut commands: Commands,
    mut auras: Query<(Entity, &AffixAura, &mut Transform)>,
    hosts: Query<&Transform, (With<AffixAuraHost>, Without<AffixAura>)>,
) {
    for (aura_entity, aura, mut transform) in &mut auras {
        let Ok(host) = hosts.get(aura.owner) else {
            commands.entity(aura_entity).try_despawn();
            continue;
        };
        transform.translation.x = host.translation.x;
        transform.translation.y = host.translation.y - aura_offset_y(aura.inner);
        transform.translation.z = host.translation.z + if aura.inner { 0.45 } else { 0.5 };
    }
}

/// 三王终焉扩散环（表现层；寿命/透明度由纯函数控制）。
#[derive(Component, Debug)]
pub(crate) struct ApotheosisRing {
    age: f32,
}

/// 三王终焉全屏警示（一闪而过）。
#[derive(Component, Debug)]
pub(crate) struct ApotheosisFlash {
    age: f32,
}

/// 扩散环寿命（秒）与最大半径（px）。
const APOTHEOSIS_RING_LIFETIME: f32 = 0.9;
const APOTHEOSIS_RING_MAX_RADIUS: f32 = 260.0;
/// 全屏警示寿命（秒）。
const APOTHEOSIS_FLASH_LIFETIME: f32 = 0.35;

/// 扩散环在某时刻的半径（线性扩张）。
fn apotheosis_ring_radius(age: f32) -> f32 {
    let progress = (age / APOTHEOSIS_RING_LIFETIME).clamp(0.0, 1.0);
    12.0 + (APOTHEOSIS_RING_MAX_RADIUS - 12.0) * progress
}

/// 扩散环在某时刻的透明度（线性淡出）。
fn apotheosis_ring_alpha(age: f32) -> f32 {
    (1.0 - age / APOTHEOSIS_RING_LIFETIME).clamp(0.0, 1.0) * 0.85
}

/// 全屏警示在某时刻的透明度。
fn apotheosis_flash_alpha(age: f32) -> f32 {
    (1.0 - age / APOTHEOSIS_FLASH_LIFETIME).clamp(0.0, 1.0) * 0.32
}

/// 收到「三王终焉」：在玩家位置生成扩散环 + 全屏红色警示。
fn spawn_apotheosis_fx(
    mut commands: Commands,
    mut events: MessageReader<app_core::TriadApotheosis>,
    players: Query<&Footprint, With<app_core::Player>>,
    camera: Query<&Transform, With<Camera>>,
) {
    for _ in events.read() {
        let origin = players
            .iter()
            .next()
            .map(|footprint| tile_to_world(footprint.origin))
            .unwrap_or(Vec2::ZERO);
        commands.spawn((
            ApotheosisRing { age: 0.0 },
            Sprite::from_color(Color::srgba(1.0, 0.32, 0.24, 0.85), Vec2::splat(24.0)),
            Transform::from_xyz(origin.x, origin.y, 950.0),
            Name::new("apotheosis_ring"),
        ));
        let screen = camera
            .iter()
            .next()
            .map_or(Vec2::new(1280.0, 720.0), |transform| {
                Vec2::new(transform.translation.x.abs() * 2.0, 24.0)
            });
        commands.spawn((
            ApotheosisFlash { age: 0.0 },
            Sprite::from_color(Color::srgba(0.85, 0.12, 0.1, 0.32), screen),
            Transform::from_xyz(0.0, 0.0, 1500.0),
            Name::new("apotheosis_flash"),
        ));
    }
}

/// 扩散环 / 全屏警示的动画与清理。
fn update_apotheosis_fx(
    mut commands: Commands,
    time: Res<Time>,
    mut rings: Query<(Entity, &mut ApotheosisRing, &mut Sprite, &mut Transform)>,
    mut flashes: Query<(Entity, &mut ApotheosisFlash, &mut Sprite), Without<ApotheosisRing>>,
) {
    let dt = time.delta_secs().max(0.0);
    for (entity, mut ring, mut sprite, mut transform) in &mut rings {
        ring.age += dt;
        if ring.age >= APOTHEOSIS_RING_LIFETIME {
            commands.entity(entity).try_despawn();
            continue;
        }
        let radius = apotheosis_ring_radius(ring.age);
        sprite.custom_size = Some(Vec2::splat(radius * 2.0));
        sprite.color.set_alpha(apotheosis_ring_alpha(ring.age));
        transform.scale = Vec3::splat(1.0);
    }
    for (entity, mut flash, mut sprite) in &mut flashes {
        flash.age += dt;
        if flash.age >= APOTHEOSIS_FLASH_LIFETIME {
            commands.entity(entity).try_despawn();
            continue;
        }
        sprite.color.set_alpha(apotheosis_flash_alpha(flash.age));
    }
}

/// 外部单位立绘的阴影尺寸（按立绘宽度缩放；真素材没有地台阴影，需要补一个）。
fn unit_shadow_size(art_size: Vec2) -> Vec2 {
    Vec2::new(
        (art_size.x * 0.62).clamp(20.0, 44.0),
        (art_size.y * 0.16).clamp(9.0, 12.0),
    )
}

/// 为每个"有 RenderUnit + Footprint 但还没表现实体"的单位生成 body + 阴影。
///
/// 优先待机动画；动画未就绪 → 静态立绘；再没有 → 程序化 token。
/// 之后素材到达由 [`upgrade_unit_art`] 原地升级（无需重生成实体）。
fn spawn_unit_visuals(
    mut commands: Commands,
    units: Query<(Entity, &RenderUnit, &Footprint), Without<UnitVisualized>>,
    visuals: Res<VisualAssets>,
    images: Res<Assets<Image>>,
    layouts: Res<Assets<TextureAtlasLayout>>,
) {
    for (unit, look, footprint) in &units {
        let world = tile_to_world(footprint.origin);
        // 等距格的中心就是角色脚底；HD 帧的脚底锚点/普通 sprite 的底边都对齐这里。
        let feet = world;
        let z = layer_z(feet.y);
        let target = resolve_unit_art(&visuals, &images, &layouts, look.0);

        // 阴影（贴地）
        commands.spawn((
            UnitVisual {
                unit,
                kind: UnitVisualKind::Shadow,
                level: target.level(),
            },
            SmoothPos { current: feet },
            Sprite {
                image: visuals.shadow.clone(),
                custom_size: Some(shadow_size_for(&target)),
                ..default()
            },
            Transform::from_xyz(feet.x, feet.y - 1.0, z - 0.002),
            Name::new("unit_shadow"),
        ));
        // 身体（脚底对齐；动画/静态都 native 1:1，兜底 token 32×32）
        let parts = body_parts(&target, visuals.unit(look.0).clone());
        let mut body = commands.spawn((
            UnitVisual {
                unit,
                kind: UnitVisualKind::Body,
                level: parts.level,
            },
            SmoothPos { current: feet },
            Sprite {
                image: parts.image,
                texture_atlas: parts.texture_atlas,
                custom_size: Some(parts.custom_size),
                ..default()
            },
            parts.anchor,
            Transform::from_xyz(feet.x, feet.y, z),
            Name::new("unit_body"),
        ));
        if let Some(state) = parts.anim_state {
            body.insert(state);
        }
        if let Some(state) = parts.hd {
            body.insert(state);
        }
        commands.entity(unit).insert(UnitVisualized);
    }
}

/// 素材到达后把表现实体原地升级（token → 静态立绘 → 待机动画），尺寸/图集同步换。
fn upgrade_unit_art(
    mut commands: Commands,
    units: Query<&RenderUnit>,
    images: Res<Assets<Image>>,
    layouts: Res<Assets<TextureAtlasLayout>>,
    visuals: Res<VisualAssets>,
    mut visuals_q: Query<(Entity, &mut UnitVisual, &mut Sprite)>,
) {
    for (entity, mut visual, mut sprite) in &mut visuals_q {
        let Ok(look) = units.get(visual.unit) else {
            continue;
        };
        let target = resolve_unit_art(&visuals, &images, &layouts, look.0);
        if target.level() <= visual.level {
            continue;
        }
        match visual.kind {
            UnitVisualKind::Body => {
                let parts = body_parts(&target, visuals.unit(look.0).clone());
                sprite.image = parts.image;
                sprite.texture_atlas = parts.texture_atlas;
                sprite.custom_size = Some(parts.custom_size);
                // 锚点随素材等级切换（HD 帧要锚帧内脚底点，普通素材锚 sprite 底边）。
                commands.entity(entity).insert(parts.anchor);
                if let Some(state) = parts.anim_state {
                    commands.entity(entity).insert(state);
                }
                if let Some(state) = parts.hd {
                    // HD 用自己的动画状态机；旧的待机动画状态要移除，否则两套系统抢图集下标。
                    commands.entity(entity).remove::<IdleAnimState>();
                    commands.entity(entity).insert(state);
                }
            }
            UnitVisualKind::Shadow => {
                sprite.custom_size = Some(shadow_size_for(&target));
            }
        }
        visual.level = target.level();
    }
}

/// 推进待机动画：按本地累计时间循环取帧，只改图集下标（位置/尺寸/z-sort 不变）。
///
/// 用 `Time`（虚拟时间）：游戏暂停（反应窗口）时动画也暂停，M1 够用。
fn animate_idle_units(time: Res<Time>, mut query: Query<(&mut IdleAnimState, &mut Sprite)>) {
    let dt = time.delta_secs().max(0.0);
    for (mut state, mut sprite) in &mut query {
        state.elapsed += dt;
        let index = app_visuals::idle_frame(state.elapsed, state.frames, state.frame_ms);
        if let Some(atlas) = sprite.texture_atlas.as_mut()
            && atlas.index != index
        {
            atlas.index = index;
        }
    }
}

/// 推进 HD 角色动画：按玩法状态选 Idle/Walk/Cast，按朝向选 8 方向行。
///
/// - 施法：该单位有 `CastState` 的 action；
/// - 行走：表现位置还没追上逻辑格（`SmoothPos` 与目标格中心有距离）；
/// - 待机：其余。
fn animate_hd_units(
    time: Res<Time>,
    visuals: Res<VisualAssets>,
    mut bodies: Query<(
        &UnitVisual,
        &mut HdVisualState,
        &mut Sprite,
        Option<&SmoothPos>,
    )>,
    units: Query<(&RenderUnit, Option<&Facing>, &Footprint)>,
    casting: Query<&ActionOf, With<CastState>>,
) {
    let dt = time.delta_secs().max(0.0);
    for (visual, mut state, mut sprite, smooth) in &mut bodies {
        let Ok((look, facing, footprint)) = units.get(visual.unit) else {
            continue;
        };
        // 只有配了 HD 素材的单位才走这套动画（目前是玩家）。
        if look.0.hd_character().is_none() {
            continue;
        }
        let is_casting = casting.iter().any(|action| action.0 == visual.unit);
        let target = tile_to_world(footprint.origin);
        let moving = smooth.is_some_and(|smooth| smooth.current.distance_squared(target) > 4.0);
        if let Some(facing) = facing {
            // 逻辑朝向是 tile-space；先投影到等距屏幕方向，再选 8 方向图集行。
            let heading = tile_to_world(TilePos::new(facing.dx, facing.dy));
            state.row = direction_row(heading.x.signum() as i32, (-heading.y).signum() as i32);
        }
        let want = select_hd_kind(is_casting, moving);
        if want != state.kind {
            state.kind = want;
            state.elapsed = 0.0;
            sprite.image = visuals.hd_sheet(look.0, want).clone();
        }
        state.elapsed += dt;
        let column = match state.kind {
            HdAnimKind::Cast => hd_once_column(state.elapsed, state.kind),
            other => hd_loop_column(state.elapsed, other),
        };
        if let Some(atlas) = sprite.texture_atlas.as_mut() {
            let index = hd_frame_index(state.row, column);
            if atlas.index != index {
                atlas.index = index;
            }
        }
    }
}

/// 每帧：表现位置向 `Footprint` 平滑插值，z 按 y 重算（画家排序），朝向翻转身体 sprite。
fn update_unit_visuals(
    time: Res<Time>,
    units: Query<(&Footprint, Option<&Facing>)>,
    mut visuals: Query<(
        &UnitVisual,
        &mut SmoothPos,
        &mut Transform,
        &mut Sprite,
        Option<&HdVisualState>,
    )>,
) {
    // 帧率无关的指数平滑（大 dt 也不会突跳太多）。
    let factor = 1.0 - (-time.delta_secs() * 16.0).exp();
    for (visual, mut smooth, mut transform, mut sprite, hd) in &mut visuals {
        let Ok((footprint, facing)) = units.get(visual.unit) else {
            continue;
        };
        let target = tile_to_world(footprint.origin);
        smooth.current = smooth.current.lerp(target, factor.clamp(0.0, 1.0));
        let z = layer_z(smooth.current.y);
        match visual.kind {
            UnitVisualKind::Body => {
                // 待机微浮动：给等距单位一点呼吸感（幅度 ~1.2px，不影响碰撞/层排序）。
                let bob = (time.elapsed_secs() * 2.4 + smooth.current.x * 0.05).sin() * 1.2;
                transform.translation = Vec3::new(smooth.current.x, smooth.current.y + bob, z);
                // HD 角色按 8 方向行切换，不再做左右翻转（否则西向会被翻成东向）。
                if hd.is_none()
                    && let Some(facing) = facing
                    && facing.dx != 0
                {
                    sprite.flip_x = facing.dx < 0;
                }
            }
            UnitVisualKind::Shadow => {
                transform.translation =
                    Vec3::new(smooth.current.x, smooth.current.y - 1.0, z - 0.002);
            }
        }
    }
}

/// 单位死亡/despawn 后回收它的表现实体（表现层被动清理，不改玩法）。
fn cleanup_orphan_unit_visuals(
    mut commands: Commands,
    visuals: Query<(Entity, &UnitVisual)>,
    units: Query<&Footprint>,
) {
    for (entity, visual) in &visuals {
        if units.get(visual.unit).is_err() {
            commands.entity(entity).despawn();
        }
    }
}

// ---------------------------------------------------------------------------
// 投射物（火球）
// ---------------------------------------------------------------------------

/// 火球表现：记录基准尺寸（真素材 -> 约 30×21；程序化兜底 18×18），脉动缩放时用。
#[derive(Component, Debug, Clone, Copy)]
struct ProjectileVisual {
    base_size: Vec2,
}

/// `Added<Projectile>`：给投射物实体挂火球 sprite（content 只给数据，不给表现）。
///
/// 优先 `visuals/fx/fireball.png`（PixelForge，94×66）缩放成约 30×21；
/// 素材未就绪时回退程序化 16×16 火球纹理。
fn attach_projectile_visuals(
    mut commands: Commands,
    added: Query<(Entity, &Projectile), Added<Projectile>>,
    visuals: Res<VisualAssets>,
    images: Res<Assets<Image>>,
) {
    for (entity, projectile) in &added {
        let world = tile_to_world(projectile.from);
        let (image, base_size) = match app_visuals::loaded_size(&images, &visuals.art_fireball) {
            Some(art_size) => {
                // 等比缩小到最高 21px / 最宽 30px（小投射物；nearest 采样保持像素质感）。
                let scale = (30.0 / art_size.x).min(21.0 / art_size.y);
                (visuals.art_fireball.clone(), art_size * scale)
            }
            None => (visuals.fireball.clone(), Vec2::splat(18.0)),
        };
        commands.entity(entity).insert((
            Sprite {
                image,
                custom_size: Some(base_size),
                ..default()
            },
            ProjectileVisual { base_size },
            Transform::from_xyz(world.x, world.y, PROJECTILE_Z),
            Name::new("fireball"),
        ));
    }
}

/// 每帧按 `progress` 在 `from → to` 之间插值画火球（带一点抛物线弧度 + 呼吸缩放）。
fn update_projectiles(
    time: Res<Time>,
    mut projectiles: Query<(&Projectile, &ProjectileVisual, &mut Transform, &mut Sprite)>,
) {
    let pulse = (time.elapsed_secs() * 18.0).sin() * 0.12 + 1.0;
    for (projectile, visual, mut transform, mut sprite) in &mut projectiles {
        let t = projectile.progress.clamp(0.0, 1.0);
        let from = tile_to_world(projectile.from);
        let to = tile_to_world(projectile.to);
        let mut world = from.lerp(to, t);
        // 抛物线：飞行中段抬高，落地为 0（纯表现；命中点仍是 to）。
        world.y += (t * std::f32::consts::PI).sin() * 10.0;
        transform.translation = Vec3::new(world.x, world.y, PROJECTILE_Z);
        // 真素材默认尾巴朝右（= 向左飞）；向右飞时镜像。
        sprite.flip_x = projectile.to.x > projectile.from.x;
        sprite.custom_size = Some(visual.base_size * pulse);
    }
}

// ---------------------------------------------------------------------------
// 命中环
// ---------------------------------------------------------------------------

/// 命中扩散环（表现实体；TTL 后 despawn）。
#[derive(Component, Debug, Clone, Copy)]
pub struct ImpactRing {
    pub age: f32,
    pub ttl: f32,
    /// 环的基准尺寸（真素材 ~72×60；程序化按目标半径）。
    pub base_size: Vec2,
    /// 是否用 PixelForge 真素材（真素材自带颜色，只做 alpha 淡出）。
    pub external: bool,
}

/// `ProjectileImpact` 消息 → 在命中格播一个扩散环。
fn spawn_impact_rings(
    mut commands: Commands,
    mut impacts: MessageReader<ProjectileImpact>,
    visuals: Res<VisualAssets>,
    images: Res<Assets<Image>>,
) {
    for impact in impacts.read() {
        let world = tile_to_world(impact.pos);
        let external = app_visuals::loaded_size(&images, &visuals.art_impact_ring);
        let (image, base_size, color) = match external {
            Some(art_size) => {
                // 真素材 79×66 → 基准约 72×60；AoE 半径越大环越大。
                let scale = (72.0 / art_size.x).min(60.0 / art_size.y)
                    * (1.0 + impact.radius as f32 * 0.35);
                (
                    visuals.art_impact_ring.clone(),
                    art_size * scale,
                    Color::WHITE,
                )
            }
            None => {
                let base = (impact.radius as f32 * 2.0 + 1.0) * TILE * 0.75;
                (
                    visuals.impact_ring.clone(),
                    Vec2::splat(base),
                    Color::srgb(1.0, 0.78, 0.28),
                )
            }
        };
        // 等距地面是 2:1 菱形：圆形命中环压扁成椭圆。
        let base_size = Vec2::new(base_size.x, base_size.y * 0.5);
        commands.spawn((
            ImpactRing {
                age: 0.0,
                ttl: 0.25,
                base_size,
                external: external.is_some(),
            },
            Sprite {
                image,
                custom_size: Some(base_size * 0.35),
                color,
                ..default()
            },
            Transform::from_xyz(world.x, world.y, IMPACT_Z),
            Name::new("impact_ring"),
        ));
    }
}

/// 扩散 + 淡出；TTL 到点 despawn。
fn update_impact_rings(
    mut commands: Commands,
    time: Res<Time>,
    mut rings: Query<(Entity, &mut ImpactRing, &mut Sprite)>,
) {
    let dt = time.delta_secs();
    for (entity, mut ring, mut sprite) in &mut rings {
        ring.age += dt;
        let t = (ring.age / ring.ttl).clamp(0.0, 1.0);
        sprite.custom_size = Some(ring.base_size * (0.35 + 0.75 * t));
        sprite.color = if ring.external {
            // 真素材自带火焰配色，只淡出 alpha。
            Color::srgba(1.0, 1.0, 1.0, 1.0 - t)
        } else {
            Color::srgba(1.0, 0.78 - 0.45 * t, 0.22, 1.0 - t)
        };
        if ring.age >= ring.ttl {
            commands.entity(entity).despawn();
        }
    }
}

// ---------------------------------------------------------------------------
// Telegraph：敌人前摇 / 玩家地面目标
// ---------------------------------------------------------------------------

/// 敌人吟唱时在脚下画进度圆环（黄 → 红）；玩家地面目标画一个准星圈。
fn draw_cast_telegraphs(
    mut gizmos: Gizmos,
    time: Res<Time<Fixed>>,
    casts: Query<(&ActionOf, &CastState)>,
    factions: Query<&Faction>,
    footprints: Query<&Footprint>,
) {
    let now = time.elapsed();
    for (action_of, cast) in &casts {
        if cast.phase != CastPhase::Windup {
            continue;
        }
        // 位置/阵营属于执行者（action 实体只装执行状态）。
        let (Ok(faction), Ok(footprint)) = (factions.get(action_of.0), footprints.get(action_of.0))
        else {
            continue;
        };
        let progress = if cast.windup.is_zero() {
            1.0
        } else {
            cast.windup_progress(now)
        };
        let feet = tile_to_world(footprint.origin);

        if matches!(*faction, Faction::Hostile) {
            // 外层圆环：黄 → 红
            let color = Color::srgba(1.0, 1.0 - progress, 0.08, 0.9);
            let radius = TILE * (0.30 + 0.20 * progress);
            ellipse_2d(&mut gizmos, feet, radius, color);
            // 内层收缩圈：提示"还有多久出招"
            let inner = TILE * (0.28 * (1.0 - progress)).max(0.06);
            ellipse_2d(
                &mut gizmos,
                feet,
                inner,
                Color::srgba(1.0, 0.55, 0.15, 0.55),
            );
        } else if matches!(*faction, Faction::Player)
            && let Some(target_pos) = cast.target_pos
        {
            // 玩家地面技能的目标格准星（前摇期间显示）。
            let target = tile_to_world(target_pos);
            ellipse_2d(
                &mut gizmos,
                target,
                TILE * 0.42,
                Color::srgba(1.0, 0.62, 0.20, 0.85),
            );
            ellipse_2d(
                &mut gizmos,
                target,
                TILE * (0.20 + 0.22 * progress),
                Color::srgba(1.0, 0.85, 0.35, 0.5),
            );
        }
    }
}

// ---------------------------------------------------------------------------
// 测试（无窗口）：坐标/层排序/地形规划（体素资产 → 绘制计划）
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use combat_rules::combat::systems::DamageApplied;
    use combat_rules::combat::talent_instance::spawn_talent_instance;
    use talent::{TalentId, TalentName};
    use voxel::loader::{
        VoxelCellSpec, VoxelMaterial, VoxelMaterialClass, VoxelShape, VoxelVolumeSpec,
    };

    use super::*;

    #[test]
    fn familiar_orb_orbits_below_player() {
        // 光点绕玩家脚底下方 20px 左右画扁椭圆，保证不遮挡角色本体。
        for step in 0..12 {
            let offset = familiar_offset(step as f32 * 0.37);
            assert!(offset.x.abs() <= 16.0, "水平半径受限: {offset:?}");
            assert!(
                offset.y <= -12.0 && offset.y >= -28.0,
                "始终在脚下方: {offset:?}"
            );
        }
        let a = familiar_offset(0.0);
        let b = familiar_offset(std::f32::consts::PI / 2.1);
        assert!((a - b).length() > 4.0, "随时间移动，形成环绕感");
    }

    #[test]
    fn death_ghost_fades_out_within_lifetime() {
        assert!((ghost_alpha(0.0) - GHOST_START_ALPHA).abs() < 1e-6);
        assert!(ghost_alpha(0.2) < ghost_alpha(0.0));
        assert_eq!(ghost_alpha(GHOST_LIFETIME), 0.0, "寿命末尾完全透明");
        assert_eq!(ghost_alpha(GHOST_LIFETIME + 1.0), 0.0, "超时后保持 0");
    }
    fn material(class: VoxelMaterialClass, color: &str) -> VoxelMaterial {
        VoxelMaterial {
            class,
            color: color.to_string(),
            occluder: matches!(class, VoxelMaterialClass::Solid),
            cover: 0.0,
            structure_hp: 10,
        }
    }

    /// 合成一个 4×3 的小 chunk（原点 (1,2)）：3 个显式格 + 树/岩石体积各一块。
    fn probe_asset() -> VoxelAsset {
        let mut materials = BTreeMap::new();
        materials.insert(
            "grass".to_string(),
            material(VoxelMaterialClass::Passable, "#4a7c3f"),
        );
        materials.insert(
            "water".to_string(),
            material(VoxelMaterialClass::Liquid, "#2f6f8f"),
        );
        materials.insert(
            "tree".to_string(),
            material(VoxelMaterialClass::Solid, "#2f5d2f"),
        );
        materials.insert(
            "rock".to_string(),
            material(VoxelMaterialClass::Solid, "#7a7a7a"),
        );
        materials.insert(
            "mystery".to_string(),
            material(VoxelMaterialClass::Solid, "#123456"),
        );
        VoxelAsset {
            id: "probe".into(),
            shape: VoxelShape::Chunk,
            origin: [1, 2],
            size: [4, 3],
            materials,
            cells: vec![
                VoxelCellSpec {
                    pos: [0, 0],
                    material: "grass".into(),
                },
                VoxelCellSpec {
                    pos: [1, 0],
                    material: "water".into(),
                },
                VoxelCellSpec {
                    pos: [2, 1],
                    material: "grass".into(),
                },
            ],
            volumes: vec![
                VoxelVolumeSpec {
                    origin: [0, 1],
                    size: [2, 1],
                    material: "tree".into(),
                    destructible: None,
                },
                VoxelVolumeSpec {
                    origin: [3, 2],
                    size: [1, 1],
                    material: "rock".into(),
                    destructible: None,
                },
                VoxelVolumeSpec {
                    origin: [2, 2],
                    size: [1, 1],
                    material: "mystery".into(),
                    destructible: None,
                },
            ],
        }
    }

    #[test]
    fn apotheosis_fx_curves_decay_to_zero() {
        assert!(apotheosis_ring_radius(0.0) <= 12.0);
        assert!(
            apotheosis_ring_radius(APOTHEOSIS_RING_LIFETIME) >= APOTHEOSIS_RING_MAX_RADIUS - 1.0
        );
        assert!((apotheosis_ring_alpha(0.0) - 0.85).abs() < 1e-6);
        assert_eq!(apotheosis_ring_alpha(APOTHEOSIS_RING_LIFETIME), 0.0);
        assert!(apotheosis_flash_alpha(0.0) > 0.0);
        assert_eq!(apotheosis_flash_alpha(APOTHEOSIS_FLASH_LIFETIME), 0.0);
        // 半径单调递增、透明度单调递减。
        assert!(apotheosis_ring_radius(0.2) < apotheosis_ring_radius(0.6));
        assert!(apotheosis_ring_alpha(0.2) > apotheosis_ring_alpha(0.6));
    }

    #[test]
    fn tile_to_world_is_iso_diamond() {
        use app_core::{ISO_TILE_H, ISO_TILE_W};
        assert_eq!(tile_to_world(TilePos::new(0, 0)), Vec2::ZERO);
        assert_eq!(
            tile_to_world(TilePos::new(1, 0)),
            Vec2::new(ISO_TILE_W * 0.5, -ISO_TILE_H * 0.5)
        );
        assert_eq!(
            tile_to_world(TilePos::new(0, 1)),
            Vec2::new(-ISO_TILE_W * 0.5, -ISO_TILE_H * 0.5)
        );
        assert_eq!(tile_to_world(TilePos::new(3, 4)), Vec2::new(-32.0, -112.0));
    }

    #[test]
    fn painter_order_sorts_larger_x_plus_y_on_top() {
        let back = layer_z(tile_to_world(TilePos::new(1, 1)).y);
        let front = layer_z(tile_to_world(TilePos::new(2, 2)).y);
        assert!(front > back, "x+y 越大越靠前");
        assert!(GROUND_Z < back && GROUND_Z < front);
    }

    #[test]
    fn plan_iso_terrain_expands_cells_and_volumes_to_world_tiles() {
        let plan = iso_terrain::plan_iso_terrain(&probe_asset());

        // 3 显式格 + 2 树 + 1 岩石 + 1 色块 = 7
        assert_eq!(plan.len(), 7);
        let count = |kind: IsoKind| plan.iter().filter(|piece| piece.kind == kind).count();
        assert_eq!(count(IsoKind::Grass), 2);
        assert_eq!(count(IsoKind::Water), 1);
        assert_eq!(count(IsoKind::Tree), 2);
        assert_eq!(count(IsoKind::Rock), 1);
        assert_eq!(
            count(IsoKind::Block),
            1,
            "不认识的 solid 材质要退化成色块而不是消失"
        );
    }

    #[test]
    fn plan_iso_terrain_applies_asset_origin() {
        let plan = iso_terrain::plan_iso_terrain(&probe_asset());
        assert!(
            plan.iter()
                .any(|p| p.kind == IsoKind::Grass && p.tile == TilePos::new(1, 2))
        );
        assert!(
            plan.iter()
                .any(|p| p.kind == IsoKind::Water && p.tile == TilePos::new(2, 2))
        );
        assert!(
            plan.iter()
                .any(|p| p.kind == IsoKind::Tree && p.tile == TilePos::new(1, 3))
        );
        assert!(
            plan.iter()
                .any(|p| p.kind == IsoKind::Tree && p.tile == TilePos::new(2, 3))
        );
        assert!(
            plan.iter()
                .any(|p| p.kind == IsoKind::Rock && p.tile == TilePos::new(4, 4))
        );
        assert!(
            plan.iter()
                .any(|p| p.kind == IsoKind::Block && p.tile == TilePos::new(3, 4))
        );
    }

    #[test]
    fn hd_animation_follows_gameplay_state() {
        assert_eq!(select_hd_kind(false, false), HdAnimKind::Idle);
        assert_eq!(select_hd_kind(false, true), HdAnimKind::Walk);
        assert_eq!(select_hd_kind(true, false), HdAnimKind::Cast);
        assert_eq!(
            select_hd_kind(true, true),
            HdAnimKind::Cast,
            "施法优先于行走"
        );
    }

    #[test]
    fn plan_iso_terrain_keeps_material_names() {
        let plan = iso_terrain::plan_iso_terrain(&probe_asset());
        assert!(plan.iter().any(|piece| piece.material == "water"));
        assert!(plan.iter().any(|piece| piece.material == "tree"));
        assert!(plan.iter().any(|piece| piece.material == "rock"));
        assert!(plan.iter().any(|piece| piece.material == "mystery"));
    }

    /// 无窗口冒烟：把 RenderPlugin + HudPlugin 挂到最小 App 上跑几帧，
    /// 验证系统参数/查询不冲突、Startup 不 panic（窗口版无法在本环境人工验收）。
    #[test]
    fn render_and_hud_plugins_run_headless_without_panicking() {
        use bevy::asset::AssetApp;
        use bevy::gizmos::config::{DefaultGizmoConfigGroup, GizmoConfig, GizmoConfigStore};

        let mut app = App::new();
        app.add_plugins((
            TaskPoolPlugin::default(),
            bevy::time::TimePlugin,
            AssetPlugin {
                file_path: app_core::data_dir_string(),
                ..default()
            },
            // PixelForge 真素材是 PNG，需要 ImageLoader（窗口版由 DefaultPlugins 的
            // `ImagePlugin::default_nearest()` 提供；headless 测试自己挂一个）。
            ImagePlugin::default_nearest(),
            // 天赋定义实体靠 `ScenePlugin` 应用 resolved 场景；headless 也要挂，
            // 否则 HUD 读不到 `TalentName`，技能栏只会显示占位符。
            bevy::scene::ScenePlugin,
            content_bootstrap::ContentPlugin,
        ));
        // 窗口版真正的 `ImageLoader` 由 bevy_render 的 `RenderPlugin::finish` 注册；
        // headless 测试没有渲染后端，这里手动补上（否则 PNG 会永远停在 Loading）。
        app.register_asset_loader(bevy::image::ImageLoader::new(
            bevy::image::CompressedImageFormats::NONE,
        ));
        // `Assets<TextureAtlasLayout>` 在窗口版由 bevy_sprite/SpritePlugin 的 TextureAtlasPlugin
        // 初始化；headless 测试手动初始化，供待机动画图集使用。
        app.init_asset::<TextureAtlasLayout>();
        // `Gizmos` 系统参数只要求 `GizmoConfigStore` 里有默认组（窗口版由 GizmoPlugin 注册）。
        // 这里不挂完整 GizmoPlugin：它的 skinned-mesh 调试系统需要渲染侧资源，headless 不适用。
        app.init_resource::<GizmoConfigStore>();
        app.world_mut()
            .resource_mut::<GizmoConfigStore>()
            .insert::<DefaultGizmoConfigGroup>(GizmoConfig::default(), DefaultGizmoConfigGroup);
        app.add_plugins((RenderPlugin, app_hud::HudPlugin));
        app.finish();
        app.cleanup();

        // 单位在真素材加载前就 spawn：应先得到程序化 token，素材到达后由
        // `upgrade_unit_art` 原地升级成真素材（这里同时覆盖"先兜底后升级"路径）。
        let unit = app
            .world_mut()
            .spawn((
                RenderUnit(UnitLook::Player),
                Footprint::single(TilePos::new(3, 12)),
            ))
            .id();
        app.update();
        {
            let world = app.world_mut();
            let mut cameras = world.query::<&Camera2d>();
            assert_eq!(cameras.iter(world).count(), 1, "相机应该只建一次");
            let mut visuals = world.query::<&UnitVisual>();
            assert_eq!(
                visuals.iter(world).count(),
                2,
                "单位应先得到程序化 body/阴影兜底"
            );
        }

        // 等森林空地 + 外部树/岩素材都加载并渲染（限时，不死循环）。
        // 真素材是异步 PNG 解码：每帧睡 1ms 让 IO/解码线程有机会完成，再 poll 结果。
        // 地形 sprite 数量先到齐时，单位待机 sheet 可能仍在解码，所以两者都就绪才退出。
        let started = std::time::Instant::now();
        let mut rendered = false;
        while started.elapsed() < std::time::Duration::from_secs(15) {
            app.update();
            let sprite_count = {
                let world = app.world_mut();
                let mut sprites = world.query::<&Sprite>();
                sprites.iter(world).count()
            };
            let idle_sheets_ready = {
                let visuals = app.world().resource::<VisualAssets>();
                let images = app.world().resource::<Assets<Image>>();
                [
                    UnitLook::Player,
                    UnitLook::Wolf,
                    UnitLook::GoblinArcher,
                    UnitLook::ShieldGuard,
                ]
                .into_iter()
                .all(|look| app_visuals::loaded_size(images, visuals.idle_sheet(look)).is_some())
            };
            // 玩家要升到 HD 角色：等三张 3wizard sheet 全部就绪再断言（异步加载顺序不保证）。
            let hd_ready = {
                let visuals = app.world().resource::<VisualAssets>();
                let images = app.world().resource::<Assets<Image>>();
                visuals.hd_ready(images, UnitLook::Player)
            };
            if sprite_count >= 384 && idle_sheets_ready && hd_ready {
                rendered = true;
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        assert!(
            rendered,
            "森林空地应渲染出 >=384 个 sprite（含 PixelForge 树/岩素材）"
        );

        // HD 素材就绪后玩家表现实体应原地升级为 Hd 级（不是停在兜底 token）。
        {
            let world = app.world_mut();
            let mut visuals = world.query::<&UnitVisual>();
            let levels: Vec<UnitArtLevel> = visuals
                .iter(world)
                .filter(|visual| visual.kind == UnitVisualKind::Body)
                .map(|visual| visual.level)
                .collect();
            assert_eq!(
                levels,
                vec![UnitArtLevel::Hd],
                "玩家 body 应升级为 HD 角色（实际 {levels:?}）"
            );
        }

        // ---- PixelForge 真素材全部加载，尺寸与 manifest 一致 ----
        {
            let visuals = app.world().resource::<VisualAssets>();
            let images = app.world().resource::<Assets<Image>>();
            let expect = |handle: &Handle<Image>, size: Vec2, name: &str| {
                assert_eq!(
                    app_visuals::loaded_size(images, handle),
                    Some(size),
                    "{name} 真素材尺寸不对"
                );
            };
            expect(&visuals.art_tree, Vec2::new(97.0, 114.0), "tree");
            expect(&visuals.art_rock, Vec2::new(58.0, 66.0), "rock");
            expect(&visuals.art_fireball, Vec2::new(94.0, 66.0), "fireball");
            expect(
                &visuals.art_impact_ring,
                Vec2::new(79.0, 66.0),
                "impact_ring",
            );
            expect(
                visuals.art_unit(UnitLook::Wolf),
                Vec2::new(62.0, 66.0),
                "wolf",
            );
            for id in app_visuals::ICON_TALENT_IDS {
                let icon = visuals.icon_for_talent(id).expect("图标槽位");
                assert!(
                    app_visuals::loaded_size(images, icon).is_some(),
                    "技能图标 {id} 应加载"
                );
            }
        }

        // ---- 待机动画 sheet + 图集布局（4 个单位） ----
        {
            let visuals = app.world().resource::<VisualAssets>();
            let images = app.world().resource::<Assets<Image>>();
            let layouts = app.world().resource::<Assets<TextureAtlasLayout>>();
            let expected = [
                (UnitLook::Player, (344, 132)),
                (UnitLook::Wolf, (528, 132)),
                (UnitLook::GoblinArcher, (448, 198)),
                (UnitLook::ShieldGuard, (472, 132)),
            ];
            for (look, (width, height)) in expected {
                let anim = look.idle_anim().expect("应有待机动画");
                assert_eq!(
                    app_visuals::loaded_size(images, visuals.idle_sheet(look)),
                    Some(Vec2::new(width as f32, height as f32)),
                    "{look:?} 动画 sheet 尺寸"
                );
                let layout = layouts
                    .get(visuals.idle_layout(look).id())
                    .expect("图集布局应已创建");
                assert_eq!(
                    layout.len(),
                    (anim.columns * anim.rows) as usize,
                    "{look:?} 图集格子数"
                );
                assert!(
                    layout.len() >= anim.frames as usize,
                    "{look:?} 图集格子应覆盖全部帧"
                );
                assert_eq!(layout.textures[0].size(), anim.cell);
            }
            // 木桩没有动画：sheet/布局都是默认句柄，不参与图集。
            assert!(UnitLook::TrainingDummy.idle_anim().is_none());
        }

        // 地形应使用 scrabling 等距图集（树暂时不渲染，等素材统一后再接）。
        let iso_handle = app.world().resource::<VisualAssets>().iso_sheet.clone();
        let iso_sprites = {
            let world = app.world_mut();
            let mut sprites = world.query::<&Sprite>();
            sprites
                .iter(world)
                .filter(|sprite| sprite.image == iso_handle)
                .count()
        };
        assert!(
            iso_sprites >= 384,
            "地形应使用等距图块（>=384），实际 {iso_sprites}"
        );

        // HUD 文本节点应已生成（HP/MP/技能栏/日志/提示）。
        {
            let world = app.world_mut();
            let mut texts = world.query::<&Text>();
            assert!(texts.iter(world).count() >= 15, "HUD 文本节点应已生成");
        }

        // ---- 单位表现：占位 token → 待机动画 → HD 8 方向角色（玩家） ----
        let player_sheet = app
            .world()
            .resource::<VisualAssets>()
            .hd_sheet(UnitLook::Player, HdAnimKind::Idle)
            .clone();
        app.update();
        let expected_feet = tile_to_world(TilePos::new(3, 12));
        {
            let world = app.world_mut();
            let mut visuals = world.query::<&UnitVisual>();
            assert_eq!(
                visuals.iter(world).count(),
                2,
                "单位应该生成身体 + 阴影两个表现实体"
            );
            let mut bodies = world.query::<(&UnitVisual, &Sprite)>();
            let (image, size, atlas, level) = bodies
                .iter(world)
                .find(|(visual, _)| visual.unit == unit && visual.kind == UnitVisualKind::Body)
                .map(|(visual, sprite)| {
                    (
                        sprite.image.clone(),
                        sprite.custom_size,
                        sprite.texture_atlas.clone(),
                        visual.level,
                    )
                })
                .expect("单位应有 body sprite");
            assert_eq!(image, player_sheet, "玩家 body 应升级为 HD 待机 sheet");
            assert_eq!(
                size,
                Some(Vec2::splat(HD_FRAME as f32 * HD_SCALE)),
                "HD 帧 128px × HD_SCALE"
            );
            let atlas = atlas.expect("HD body 应带 TextureAtlas");
            let expected_layout = world
                .resource::<VisualAssets>()
                .hd_layout(UnitLook::Player)
                .clone();
            assert_eq!(atlas.layout, expected_layout, "图集布局应是 HD 角色布局");
            assert_eq!(level, UnitArtLevel::Hd, "素材等级应升到 Hd");
            let mut transforms = world.query::<&Transform>();
            let near = transforms
                .iter(world)
                .filter(|transform| (transform.translation.x - expected_feet.x).abs() < 1.0)
                .count();
            assert!(near >= 2, "表现实体应落在单位格的世界坐标附近");
        }

        // ---- HD 动画推进：图集下标 = 方向行 × 15 + 动作列；施法中切 Cast sheet ----
        let body_entity = {
            let world = app.world_mut();
            let mut q = world.query::<(Entity, &UnitVisual)>();
            q.iter(world)
                .find(|(_, visual)| visual.unit == unit && visual.kind == UnitVisualKind::Body)
                .map(|(entity, _)| entity)
                .expect("应有 body 实体")
        };
        {
            let state = app
                .world()
                .get::<HdVisualState>(body_entity)
                .expect("HD body 应有 HdVisualState");
            assert_eq!(state.row, HD_DEFAULT_ROW, "默认朝南（第 2 行）");
            let sprite = app.world().get::<Sprite>(body_entity).expect("应带 Sprite");
            let index = sprite.texture_atlas.as_ref().map_or(0, |atlas| atlas.index);
            assert_eq!(index / 15, HD_DEFAULT_ROW, "图集下标行优先（15 列）");
        }
        // 有攻击/施法 action 时切到 Cast（这里只验证"列号落在 0..15 内"）。
        app.update();
        {
            let sprite = app.world().get::<Sprite>(body_entity).expect("应带 Sprite");
            let atlas = sprite.texture_atlas.as_ref().expect("HD body 应有图集");
            assert!(atlas.index < 15 * 8, "图集下标不能越出 15×8");
        }

        // ---- 飘字：DamageApplied → Text2d ----
        app.world_mut().write_message(DamageApplied {
            source: Some(unit),
            damage_type: None,
            target: unit,
            amount: value::Milli::from_int(7),
            hit: true,
            crit: false,
            direct: true,
        });
        app.update();
        {
            let world = app.world_mut();
            let mut floating = world.query::<&Text2d>();
            let labels: Vec<String> = floating.iter(world).map(|text| text.0.clone()).collect();
            assert!(
                labels.iter().any(|label| label == "-7"),
                "命中飘字应为 -7，实际 {labels:?}"
            );
        }

        // ---- 命中环：ProjectileImpact 消息 → 真素材扩散环 ----
        let ring_art = app
            .world()
            .resource::<VisualAssets>()
            .art_impact_ring
            .clone();
        app.world_mut().write_message(ProjectileImpact {
            source: unit,
            pos: TilePos::new(5, 5),
            radius: 1,
            damage_type: None,
        });
        app.update();
        {
            let world = app.world_mut();
            let mut rings = world.query::<(&ImpactRing, &Sprite)>();
            let ring = rings.iter(world).next().expect("应生成命中环");
            assert!(ring.0.external, "命中环应使用真素材");
            assert_eq!(ring.1.image, ring_art, "命中环应使用 fx/impact_ring.png");
        }

        // ---- 投射物：Added<Projectile> 挂火球 sprite，progress 插值 ----
        // 投射物表现只读运动数据；`talent` 是天赋实例实体，这里给一个最小占位。
        let talent = app.world_mut().spawn(TalentId("spark".to_string())).id();
        let projectile = app
            .world_mut()
            .spawn(Projectile {
                variant: None,
                source: unit,
                target: Some(unit),
                from: TilePos::new(1, 1),
                to: TilePos::new(5, 1),
                progress: 0.5,
                duration: 4.0,
                talent,
                caster_level: 1,
            })
            .id();
        app.update();
        {
            let world = app.world_mut();
            let fireball_art = world.resource::<VisualAssets>().art_fireball.clone();
            let sprite = world
                .get::<Sprite>(projectile)
                .expect("投射物实体应被挂上火球 sprite");
            assert_eq!(sprite.image, fireball_art, "火球应使用 fx/fireball.png");
            assert!(
                sprite.flip_x,
                "向右飞的火球应镜像（素材默认尾巴朝右 = 向左飞）"
            );
            let base = world
                .get::<ProjectileVisual>(projectile)
                .expect("应有火球表现组件")
                .base_size;
            assert!(
                (base.x - 29.9).abs() < 1.5 && (base.y - 21.0).abs() < 1.0,
                "真素材火球应等比缩到约 30×21，实际 {base:?}"
            );
            let from = tile_to_world(TilePos::new(1, 1));
            let to = tile_to_world(TilePos::new(5, 1));
            let mid = from.lerp(to, 0.5);
            let transform = world
                .get::<Transform>(projectile)
                .expect("投射物应有 Transform");
            // progress=0.5 → x 走到中点；y 叠加抛物线弧度（sin(pi/2)*10）。
            assert!(
                (transform.translation.x - mid.x).abs() < 1.0,
                "投射物 x 应插值到一半：{} vs {}",
                transform.translation.x,
                mid.x
            );
            assert!(
                transform.translation.y > mid.y + 5.0,
                "投射物应带抛物线弧度"
            );
        }

        // ---- 单位 despawn → 表现实体回收 ----
        app.world_mut().despawn(unit);
        for _ in 0..3 {
            app.update();
        }
        let world = app.world_mut();
        let mut orphans = world.query::<&UnitVisual>();
        assert_eq!(orphans.iter(world).count(), 0, "单位死亡后表现实体应被回收");

        // ---- 假玩家：HUD 的"有玩家"分支（HP/MP + 真技能图标）也应正常跑 ----
        let player = app
            .world_mut()
            .spawn((
                app_core::Player,
                combat_rules::vitals::pool_with(30, 60),
                combat_rules::vitals::fixed_mana(44),
            ))
            .id();
        // HUD 按 `TalentList` 取槽位，实例参数用同步组件直接给（不依赖资产加载）。
        spawn_talent_instance(
            app.world_mut(),
            player,
            "spark",
            (TalentName("spark".to_string()),),
        );
        app.update();
        {
            let world = app.world_mut();
            let mut texts = world.query::<&Text>();
            let all: Vec<String> = texts.iter(world).map(|text| text.0.clone()).collect();
            assert!(
                all.iter().any(|line| line.contains("HP 30/60")),
                "HP 文本应随玩家状态更新：{all:?}"
            );
            assert!(
                all.iter().any(|line| line == "spark"),
                "技能栏应把中文技能名回退成 ASCII id：{all:?}"
            );
            // 技能栏图标：第一个技能（spark）应使用 PixelForge 图标。
            let spark_icon = world
                .resource::<VisualAssets>()
                .icon_for_talent("spark")
                .expect("spark 图标槽位")
                .clone();
            let mut image_nodes = world.query::<&ImageNode>();
            assert!(
                image_nodes.iter(world).any(|node| node.image == spark_icon),
                "技能栏应显示 PixelForge 真图标"
            );
        }

        // ---- 回退阶梯：动画缺失 → 静态立绘；静态也缺失 → 程序化 token（不 panic） ----
        let wolf_anim_sheet = app
            .world()
            .resource::<VisualAssets>()
            .idle_sheet(UnitLook::Wolf)
            .clone();
        let wolf_art = app
            .world()
            .resource::<VisualAssets>()
            .art_unit(UnitLook::Wolf)
            .clone();
        let wolf_token = app
            .world()
            .resource::<VisualAssets>()
            .unit(UnitLook::Wolf)
            .clone();
        let body_of = |app: &mut App, unit: Entity| -> (Handle<Image>, Option<Vec2>, bool) {
            let world = app.world_mut();
            let mut bodies = world.query::<(&UnitVisual, &Sprite)>();
            bodies
                .iter(world)
                .find(|(visual, _)| visual.unit == unit && visual.kind == UnitVisualKind::Body)
                .map(|(_, sprite)| {
                    (
                        sprite.image.clone(),
                        sprite.custom_size,
                        sprite.texture_atlas.is_some(),
                    )
                })
                .expect("单位应有 body sprite")
        };

        // 1) 动画 sheet 缺失 → 回退静态立绘（`visuals/units/wolf.png`）。
        app.world_mut()
            .resource_mut::<Assets<Image>>()
            .remove(wolf_anim_sheet.id());
        let wolf_static = app
            .world_mut()
            .spawn((
                RenderUnit(UnitLook::Wolf),
                Footprint::single(TilePos::new(21, 8)),
            ))
            .id();
        for _ in 0..3 {
            app.update();
        }
        let (image, size, has_atlas) = body_of(&mut app, wolf_static);
        assert_eq!(image, wolf_art, "动画缺失时应回退静态立绘");
        assert_eq!(size, Some(Vec2::new(62.0, 66.0)));
        assert!(!has_atlas, "静态立绘不应带图集");

        // 2) 静态立绘也缺失 → 程序化 token（32×32）。
        app.world_mut()
            .resource_mut::<Assets<Image>>()
            .remove(wolf_art.id());
        let wolf_token_unit = app
            .world_mut()
            .spawn((
                RenderUnit(UnitLook::Wolf),
                Footprint::single(TilePos::new(20, 8)),
            ))
            .id();
        for _ in 0..3 {
            app.update();
        }
        let (image, size, has_atlas) = body_of(&mut app, wolf_token_unit);
        assert_eq!(image, wolf_token, "素材全缺时应回退程序化 token");
        assert_eq!(size, Some(Vec2::splat(TILE)), "回退 token 仍是 32×32");
        assert!(!has_atlas);

        // 3) 训练木桩没有待机动画：始终走静态立绘（不回退、不 panic）。
        let dummy = app
            .world_mut()
            .spawn((
                RenderUnit(UnitLook::TrainingDummy),
                Footprint::single(TilePos::new(12, 5)),
            ))
            .id();
        app.update();
        let dummy_art = app
            .world()
            .resource::<VisualAssets>()
            .art_unit(UnitLook::TrainingDummy)
            .clone();
        let (image, size, has_atlas) = body_of(&mut app, dummy);
        assert_eq!(image, dummy_art, "木桩应保持静态立绘");
        assert_eq!(size, Some(Vec2::new(46.0, 66.0)));
        assert!(!has_atlas, "木桩不应有动画图集");
    }
}
