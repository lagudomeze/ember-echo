//! 渲染：相机、体素地面、树/水、单位 sprite、阴影、y-sort、telegraph、投射物、命中环。
//!
//! ## 分工（`docs/design/M1-可玩切片-v1.md` §2/§6）
//!
//! - **本文件只做表现**：不写 `Health`/`Footprint`/`CastState` 等玩法状态，
//!   只读取它们并把结果画成 sprite/gizmo；本地组件（`UnitVisual`/`SmoothPos`/
//!   `ImpactRing`）**只影响显示**。
//! - 层排序（2.5D）：
//!   `z = -world_y * 0.001`（world_y 向上为正），即"越靠下（y 越大）越靠前"；
//!   地面固定 `GROUND_Z`；树冠在树干基础上 +0.02（仍低于下一排单位，避免整片树冠盖住
//!   前排单位）；投射物/命中环/飘字用高 z。
//! - 坐标：`world = (tile.x * TILE, -tile.y * TILE)`，`TILE = 32`（像素完美 1:1）。
//! - 相机：`Camera2d` + `OrthographicProjection::FixedVertical { 720 }` + `Msaa::Off`，
//!   静态俯视整块 24×16 空地（不跟随玩家）。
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

use bevy::camera::ScalingMode;
use bevy::prelude::*;
use bevy::sprite::Anchor;
use bevy::time::Fixed;

use combat_rules::action::ActionOf;
use combat_rules::combat::cast::{CastPhase, CastState};
use combat_rules::combat::projectile::{Projectile, ProjectileImpact};
use combat_rules::components::{Facing, Faction};
use content_asset::voxel_path;
use content_data::loaders::scenario_loader::{ScenarioAsset, scenario_path};
use spatial::{Footprint, TilePos};
use voxel::loader::VoxelAsset;
use voxel::systems::VoxelSource;

use app_visuals::{
    self, FALLBACK_GRAY, HD_FRAME, HD_SCALE, HdAnimKind, IdleAnim, MaterialLook, RenderUnit,
    UnitLook, VisualAssets, direction_row, hash2, hd_frame_index, hd_loop_column, hd_once_column,
};

pub use app_core::{TILE, tile_to_world};

/// 相机固定垂直世界高度：窗口 720 逻辑像素 → 1 world unit = 1 px。
const VIEWPORT_HEIGHT: f32 = 720.0;

/// 地面地面层的固定 z（地面格之间互不重叠，不需要 y-sort）。
const GROUND_Z: f32 = -10.0;
/// 地面垫层（树/岩石脚下）比地面略高，避免与地面 z-fighting。
const UNDERLAY_Z: f32 = -9.9;
/// 命中环 z（盖在单位上）。
const IMPACT_Z: f32 = 4.0;
/// 火球 z（最高的一层）。
const PROJECTILE_Z: f32 = 5.0;

/// 等外部树/岩素材的最长秒数；超时回退程序化装饰（素材缺失也能跑）。
const PROP_ART_WAIT_SECS: f32 = 2.0;

/// 首帧相机取景用的占位场景尺寸（真实尺寸在体素资产加载后由 `render_terrain` 重算）。
const DEFAULT_ARENA_TILES: (u32, u32) = (24, 16);

pub mod ambient_fx;
pub mod cast_fx;
pub mod danger;
pub mod feedback;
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
            .init_resource::<VisualAssets>()
            .init_resource::<app_core::Selection>()
            .init_resource::<TerrainState>()
            .init_resource::<app_core::MapChoice>()
            .add_systems(Startup, (setup_camera, app_visuals::setup_visuals).chain())
            .add_systems(
                Update,
                (
                    render_terrain,
                    (
                        spawn_unit_visuals,
                        upgrade_unit_art,
                        update_unit_visuals,
                        animate_idle_units,
                        animate_hd_units,
                        cleanup_orphan_unit_visuals,
                    )
                        .chain(),
                    (attach_projectile_visuals, update_projectiles).chain(),
                    spawn_impact_rings,
                    update_impact_rings,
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

/// 初始相机中心（场景加载前；之后由 [`render_terrain`] 按体素尺寸重新取景）。
pub(crate) fn camera_center() -> Vec2 {
    Vec2::new(
        DEFAULT_ARENA_TILES.0 as f32 * TILE * 0.5,
        -(DEFAULT_ARENA_TILES.1 as f32) * TILE * 0.5,
    )
}

// ---------------------------------------------------------------------------
// 相机
// ---------------------------------------------------------------------------

fn setup_camera(mut commands: Commands) {
    let center = camera_center();
    commands.spawn((
        Camera2d,
        Projection::Orthographic(OrthographicProjection {
            scaling_mode: ScalingMode::FixedVertical {
                viewport_height: VIEWPORT_HEIGHT,
            },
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

/// 地形渲染的一次性状态（资产句柄 + 是否已渲染 + 外部树/岩素材等待）。
#[derive(Resource, Default)]
struct TerrainState {
    /// 场景配置句柄（场景里有体素 id）。
    scenario: Option<Handle<ScenarioAsset>>,
    handle: Option<Handle<VoxelAsset>>,
    rendered: bool,
    /// 已等待外部树/岩素材的秒数（超时后回退程序化装饰）。
    art_wait: f32,
    /// 外部树/岩素材等待超时，已回退程序化装饰。
    art_fallback: bool,
}

/// 资产加载完成后把森林空地画成地面 + 装饰 sprite（只做一次）。
///
/// 地面/水始终程序化；树/岩石优先用 `data/visuals/props/*.png` 真素材，
/// 最多等 [`PROP_ART_WAIT_SECS`] 秒，超时回退程序化装饰（素材缺失也能跑，不 panic）。
#[expect(
    clippy::too_many_arguments,
    reason = "地形渲染一次性要读资产/图像/时间/相机，参数显式展开便于核对初始化顺序"
)]
fn render_terrain(
    mut commands: Commands,
    asset_server: Res<AssetServer>,
    voxel_assets: Res<Assets<VoxelAsset>>,
    mut images: ResMut<Assets<Image>>,
    mut visuals: ResMut<VisualAssets>,
    mut state: ResMut<TerrainState>,
    time: Res<Time>,
    choice: Res<app_core::MapChoice>,
    scenarios: Res<Assets<ScenarioAsset>>,
    voxel_source: Option<Res<VoxelSource>>,
    mut cameras: Query<&mut Transform, With<Camera2d>>,
) {
    if state.rendered {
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
    if state.handle.is_none() && !choice.id().starts_with("gen:") {
        let scenario_handle = match &state.scenario {
            Some(handle) => handle.clone(),
            None => {
                let handle: Handle<ScenarioAsset> = asset_server.load(scenario_path(choice.id()));
                state.scenario = Some(handle.clone());
                handle
            }
        };
        let Some(scenario) = scenarios.get(&scenario_handle) else {
            // 场景配置还没加载完：下一帧再试，不 panic。
            return;
        };
        let handle = asset_server.load::<VoxelAsset>(voxel_path(&scenario.voxel));
        state.handle = Some(handle);
    }
    let Some(handle) = state.handle.clone() else {
        return;
    };
    let Some(asset) = voxel_assets.get(&handle) else {
        // 资产还没加载完 / 加载失败：下一帧再试，不 panic。
        return;
    };

    // 等真素材：树/岩石都在同一批 Async IO 里，通常和体素资产同帧到达。
    let props_ready = app_visuals::loaded_size(&images, &visuals.art_tree).is_some()
        && app_visuals::loaded_size(&images, &visuals.art_rock).is_some();
    if !props_ready && !state.art_fallback {
        state.art_wait += time.delta_secs();
        if state.art_wait < PROP_ART_WAIT_SECS {
            return;
        }
        state.art_fallback = true;
        warn!("render: 外部树/岩素材 {PROP_ART_WAIT_SECS}s 内未加载，回退程序化装饰");
    }
    state.rendered = true;

    // 依据资产实际尺寸给相机重新取景（数据改尺寸不用改代码；仍保持垂直像素 1:1）。
    let center = Vec2::new(
        (asset.origin[0] as f32 + asset.size[0] as f32 * 0.5) * TILE,
        -((asset.origin[1] as f32 + asset.size[1] as f32 * 0.5) * TILE),
    );
    for mut transform in &mut cameras {
        transform.translation.x = center.x;
        transform.translation.y = center.y;
    }

    // 地面垫层材质：优先名字带 grass 的材质（树/岩石脚下用），否则第一个非装饰材质。
    let ground_name = asset
        .materials
        .keys()
        .find(|name| name.to_ascii_lowercase().contains("grass"))
        .cloned()
        .or_else(|| {
            asset
                .materials
                .keys()
                .find(|name| app_visuals::material_look(name) == MaterialLook::Ground)
                .cloned()
        });
    let ground_color = ground_name
        .as_deref()
        .map_or(FALLBACK_GRAY, |name| material_color(asset, name));

    let mut ground_tiles = 0usize;
    let mut decorations = 0usize;
    for piece in plan_terrain(asset) {
        match piece {
            TerrainPiece::Ground { tile, material } => {
                let world = tile_to_world(tile);
                let color = material_color(asset, &material);
                let look = app_visuals::material_look(&material);
                let variant = (hash2(tile.x, tile.y) % 4) as usize;
                let texture =
                    visuals.material_texture(&mut images, &material, color, look, variant);
                spawn_ground_at(&mut commands, texture, world, GROUND_Z);
                ground_tiles += 1;
            }
            TerrainPiece::Water { tile, material } => {
                let color = material_color(asset, &material);
                let variant = (hash2(tile.x, tile.y) % 4) as usize;
                let texture = visuals.material_texture(
                    &mut images,
                    &material,
                    color,
                    MaterialLook::Water,
                    variant,
                );
                spawn_ground(&mut commands, texture, tile);
                ground_tiles += 1;
            }
            TerrainPiece::Tree { tile, material }
            | TerrainPiece::Rock { tile, material }
            | TerrainPiece::Block { tile, material } => {
                let world = tile_to_world(tile);
                let base_z = layer_z(world.y);
                // 脚下垫一层草地，避免树/岩石下面是空背景。
                if let Some(name) = ground_name.as_deref() {
                    let variant = (hash2(tile.x, tile.y) % 4) as usize;
                    let texture = visuals.material_texture(
                        &mut images,
                        name,
                        ground_color,
                        MaterialLook::Ground,
                        variant,
                    );
                    spawn_ground_at(&mut commands, texture, world, UNDERLAY_Z);
                }
                let color = material_color(asset, &material);
                let jitter = hash2(tile.x, tile.y);
                match app_visuals::material_look(&material) {
                    MaterialLook::Tree => spawn_prop(
                        &mut commands,
                        &visuals,
                        &images,
                        world,
                        base_z,
                        jitter,
                        PropKind::Tree,
                        color,
                    ),
                    MaterialLook::Rock => spawn_prop(
                        &mut commands,
                        &visuals,
                        &images,
                        world,
                        base_z,
                        jitter,
                        PropKind::Rock,
                        color,
                    ),
                    // 未知 solid 材质：画成普通色块（不 panic、不消失）。
                    MaterialLook::Ground | MaterialLook::Water => {
                        commands.spawn((
                            Sprite {
                                image: visuals.white.clone(),
                                color,
                                custom_size: Some(Vec2::splat(TILE)),
                                ..default()
                            },
                            Transform::from_xyz(world.x, world.y, base_z + 0.005),
                            Name::new("terrain_block"),
                        ));
                    }
                }
                decorations += 1;
            }
        }
    }

    info!("render: 地形已渲染（{ground_tiles} 地面格 + {decorations} 装饰格）");
}

/// 取材质的调色板颜色（未知材质给灰）。
fn material_color(asset: &VoxelAsset, name: &str) -> Color {
    asset.materials.get(name).map_or(FALLBACK_GRAY, |material| {
        app_visuals::hex_color(&material.color)
    })
}

// ---------------------------------------------------------------------------
// 地形规划（纯函数，便于无窗口验证）
// ---------------------------------------------------------------------------

/// 资产 → 待绘制的地形元素（不 spawn、不碰 ECS，方便测试）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TerrainPiece {
    /// 显式格子：普通地面（草地/泥路/干草）。
    Ground { tile: TilePos, material: String },
    /// 显式格子或体积里的液体：水面。
    Water { tile: TilePos, material: String },
    /// 体积里的树：地面垫层 + 树干 + 树冠。
    Tree { tile: TilePos, material: String },
    /// 体积里的岩石：地面垫层 + 岩石。
    Rock { tile: TilePos, material: String },
    /// 其它 solid 材质：色块（兜底，不 panic）。
    Block { tile: TilePos, material: String },
}

impl TerrainPiece {
    /// 这个元素占的格。
    pub fn tile(&self) -> TilePos {
        match self {
            TerrainPiece::Ground { tile, .. }
            | TerrainPiece::Water { tile, .. }
            | TerrainPiece::Tree { tile, .. }
            | TerrainPiece::Rock { tile, .. }
            | TerrainPiece::Block { tile, .. } => *tile,
        }
    }

    /// 这个元素用的材质名。
    pub fn material(&self) -> &str {
        match self {
            TerrainPiece::Ground { material, .. }
            | TerrainPiece::Water { material, .. }
            | TerrainPiece::Tree { material, .. }
            | TerrainPiece::Rock { material, .. }
            | TerrainPiece::Block { material, .. } => material,
        }
    }

    /// 是否需要脚下地面垫层（体积元素需要）。
    pub fn needs_underlay(&self) -> bool {
        matches!(
            self,
            TerrainPiece::Tree { .. } | TerrainPiece::Rock { .. } | TerrainPiece::Block { .. }
        )
    }
}

/// 把体素资产展开成绘制计划：
/// `cells[]` 逐格 → 地面/水；`volumes[]` 按矩形展开 → 树/岩石/色块。
///
/// 坐标是**世界格**（`asset.origin + 局部坐标`）；材质名原样带给渲染层查调色板。
pub fn plan_terrain(asset: &VoxelAsset) -> Vec<TerrainPiece> {
    let mut pieces = Vec::new();
    for cell in &asset.cells {
        let tile = TilePos::new(asset.origin[0] + cell.pos[0], asset.origin[1] + cell.pos[1]);
        let piece = match app_visuals::material_look(&cell.material) {
            MaterialLook::Water => TerrainPiece::Water {
                tile,
                material: cell.material.clone(),
            },
            _ => TerrainPiece::Ground {
                tile,
                material: cell.material.clone(),
            },
        };
        pieces.push(piece);
    }
    for volume in &asset.volumes {
        let look = app_visuals::material_look(&volume.material);
        for dy in 0..volume.size[1] as i32 {
            for dx in 0..volume.size[0] as i32 {
                let tile = TilePos::new(
                    asset.origin[0] + volume.origin[0] + dx,
                    asset.origin[1] + volume.origin[1] + dy,
                );
                let material = volume.material.clone();
                pieces.push(match look {
                    MaterialLook::Tree => TerrainPiece::Tree { tile, material },
                    MaterialLook::Rock => TerrainPiece::Rock { tile, material },
                    MaterialLook::Water => TerrainPiece::Water { tile, material },
                    MaterialLook::Ground => TerrainPiece::Block { tile, material },
                });
            }
        }
    }
    pieces
}

fn spawn_ground(commands: &mut Commands, texture: Handle<Image>, tile: TilePos) {
    let world = tile_to_world(tile);
    spawn_ground_at(commands, texture, world, GROUND_Z);
}

fn spawn_ground_at(commands: &mut Commands, texture: Handle<Image>, world: Vec2, z: f32) {
    commands.spawn((
        Sprite {
            image: texture,
            custom_size: Some(Vec2::splat(TILE)),
            ..default()
        },
        Transform::from_xyz(world.x, world.y, z),
        Name::new("terrain_ground"),
    ));
}

/// 树：**优先 PixelForge 真素材**（`visuals/props/tree.png`，底边中点锚在格中心），
/// 真素材未就绪时回退程序化「树干 + 两层树冠」。
#[expect(
    clippy::too_many_arguments,
    reason = "单个装饰 sprite 的绘制参数（位置/层级/抖动/种类/颜色），拆结构体只在两个调用点间传递"
)]
fn spawn_prop(
    commands: &mut Commands,
    visuals: &VisualAssets,
    images: &Assets<Image>,
    world: Vec2,
    base_z: f32,
    jitter: u32,
    kind: PropKind,
    color: Color,
) {
    let art = match kind {
        PropKind::Tree => &visuals.art_tree,
        PropKind::Rock => &visuals.art_rock,
    };
    // 真素材：native 像素 1:1（不缩放），bottom-center 锚在格中心 = 脚底。
    if let Some(size) = app_visuals::loaded_size(images, art) {
        let shadow_size = Vec2::new(
            (size.x * 0.62).clamp(24.0, 64.0),
            (size.y * 0.13).clamp(10.0, 16.0),
        );
        commands.spawn((
            Sprite {
                image: visuals.shadow.clone(),
                custom_size: Some(shadow_size),
                ..default()
            },
            Transform::from_xyz(world.x, world.y - shadow_size.y * 0.30, base_z - 0.002),
            Name::new(match kind {
                PropKind::Tree => "tree_shadow",
                PropKind::Rock => "rock_shadow",
            }),
        ));
        commands.spawn((
            Sprite {
                image: art.clone(),
                custom_size: Some(size),
                ..default()
            },
            Anchor::BOTTOM_CENTER,
            Transform::from_xyz(world.x, world.y, base_z + 0.004),
            Name::new(match kind {
                PropKind::Tree => "tree_art",
                PropKind::Rock => "rock_art",
            }),
        ));
        return;
    }
    // 程序化兜底（素材缺失/未加载）。jitter 只用于轻微左右偏移。
    match kind {
        PropKind::Tree => spawn_tree_fallback(commands, visuals, world, base_z, color, jitter),
        PropKind::Rock => spawn_rock_fallback(commands, visuals, world, base_z, color, jitter),
    }
}

/// 装饰物种类（树/岩石）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PropKind {
    Tree,
    Rock,
}

/// 程序化树兜底：阴影 + 树干 + 两层树冠（树冠色 = 材质色，纹理是灰阶圆）。
fn spawn_tree_fallback(
    commands: &mut Commands,
    visuals: &VisualAssets,
    world: Vec2,
    base_z: f32,
    canopy_color: Color,
    jitter: u32,
) {
    let feet = world + Vec2::new(0.0, -TILE * 0.5 + 6.0);
    // 阴影
    commands.spawn((
        Sprite {
            image: visuals.shadow.clone(),
            custom_size: Some(Vec2::new(36.0, 15.0)),
            ..default()
        },
        Transform::from_xyz(feet.x, feet.y - 1.0, base_z - 0.002),
        Name::new("tree_shadow"),
    ));
    // 树干（深棕）
    commands.spawn((
        Sprite {
            image: visuals.white.clone(),
            color: Color::srgb(0.34, 0.23, 0.12),
            custom_size: Some(Vec2::new(8.0, 22.0)),
            ..default()
        },
        Anchor::BOTTOM_CENTER,
        Transform::from_xyz(world.x, feet.y + 2.0, base_z),
        Name::new("tree_trunk"),
    ));
    // 树冠（下大上小两层；轻微左右偏移让每棵树不完全一样）
    let lean = ((jitter % 7) as f32 - 3.0) * 0.8;
    commands.spawn((
        Sprite {
            image: visuals.canopy.clone(),
            color: canopy_color,
            custom_size: Some(Vec2::new(48.0, 44.0)),
            ..default()
        },
        Anchor::BOTTOM_CENTER,
        Transform::from_xyz(world.x + lean, world.y + 4.0, base_z + 0.02),
        Name::new("tree_canopy_lower"),
    ));
    commands.spawn((
        Sprite {
            image: visuals.canopy.clone(),
            color: lighten(canopy_color, 1.35),
            custom_size: Some(Vec2::new(32.0, 30.0)),
            ..default()
        },
        Anchor::BOTTOM_CENTER,
        Transform::from_xyz(world.x - lean, world.y + 20.0, base_z + 0.021),
        Name::new("tree_canopy_upper"),
    ));
}

/// 程序化岩石兜底：阴影 + 灰岩（灰阶纹理 tint 材质色）。
fn spawn_rock_fallback(
    commands: &mut Commands,
    visuals: &VisualAssets,
    world: Vec2,
    base_z: f32,
    color: Color,
    jitter: u32,
) {
    let feet = world + Vec2::new(0.0, -TILE * 0.5 + 6.0);
    let lean = ((jitter % 5) as f32 - 2.0) * 1.2;
    commands.spawn((
        Sprite {
            image: visuals.shadow.clone(),
            custom_size: Some(Vec2::new(32.0, 13.0)),
            ..default()
        },
        Transform::from_xyz(feet.x, feet.y - 1.0, base_z - 0.002),
        Name::new("rock_shadow"),
    ));
    commands.spawn((
        Sprite {
            image: visuals.rock.clone(),
            color,
            custom_size: Some(Vec2::new(38.0, 30.0)),
            ..default()
        },
        Anchor::BOTTOM_CENTER,
        Transform::from_xyz(world.x + lean, feet.y + 4.0, base_z + 0.005),
        Name::new("rock"),
    ));
}

/// sRGB 明度缩放（给树冠加一层更亮的高光冠）。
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
        let feet = world + Vec2::new(0.0, -TILE * 0.5 + 6.0);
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
        let target = tile_to_world(footprint.origin) + Vec2::new(0.0, -TILE * 0.5 + 6.0);
        let moving = smooth.is_some_and(|smooth| smooth.current.distance_squared(target) > 4.0);
        if let Some(facing) = facing {
            state.row = direction_row(facing.dx, facing.dy);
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
        let target = tile_to_world(footprint.origin) + Vec2::new(0.0, -TILE * 0.5 + 6.0);
        smooth.current = smooth.current.lerp(target, factor.clamp(0.0, 1.0));
        let z = layer_z(smooth.current.y);
        match visual.kind {
            UnitVisualKind::Body => {
                transform.translation = Vec3::new(smooth.current.x, smooth.current.y, z);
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
        let feet = tile_to_world(footprint.origin) + Vec2::new(0.0, -TILE * 0.5 + 6.0);

        if matches!(*faction, Faction::Hostile) {
            // 外层圆环：黄 → 红
            let color = Color::srgba(1.0, 1.0 - progress, 0.08, 0.9);
            let radius = TILE * (0.30 + 0.20 * progress);
            gizmos
                .circle_2d(Isometry2d::from_translation(feet), radius, color)
                .resolution(28);
            // 内层收缩圈：提示"还有多久出招"
            let inner = TILE * (0.28 * (1.0 - progress)).max(0.06);
            gizmos
                .circle_2d(
                    Isometry2d::from_translation(feet),
                    inner,
                    Color::srgba(1.0, 0.55, 0.15, 0.55),
                )
                .resolution(20);
        } else if matches!(*faction, Faction::Player)
            && let Some(target_pos) = cast.target_pos
        {
            // 玩家地面技能的目标格准星（前摇期间显示）。
            let target = tile_to_world(target_pos);
            gizmos
                .circle_2d(
                    Isometry2d::from_translation(target),
                    TILE * 0.42,
                    Color::srgba(1.0, 0.62, 0.20, 0.85),
                )
                .resolution(24);
            gizmos
                .circle_2d(
                    Isometry2d::from_translation(target),
                    TILE * (0.20 + 0.22 * progress),
                    Color::srgba(1.0, 0.85, 0.35, 0.5),
                )
                .resolution(20);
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
    fn tile_to_world_is_y_up_and_tile_sized() {
        assert_eq!(tile_to_world(TilePos::new(0, 0)), Vec2::new(0.0, 0.0));
        assert_eq!(tile_to_world(TilePos::new(1, 0)), Vec2::new(TILE, 0.0));
        assert_eq!(tile_to_world(TilePos::new(0, 1)), Vec2::new(0.0, -TILE));
        assert_eq!(
            tile_to_world(TilePos::new(3, 4)),
            Vec2::new(3.0 * TILE, -4.0 * TILE)
        );
    }

    #[test]
    fn painter_order_sorts_lower_rows_on_top() {
        // 越靠下（y 越大）→ 世界 y 越小 → z 越大 → 后画。
        let upper = layer_z(tile_to_world(TilePos::new(0, 1)).y);
        let lower = layer_z(tile_to_world(TilePos::new(0, 2)).y);
        assert!(lower > upper, "下一排必须画在上一排之上");
        // 树冠层高于同排单位（+0.02），但仍低于下一排单位（+0.032）。
        assert!(lower + 0.02 > lower);
        assert!(lower + 0.02 < lower + 0.032);
        // 地面层远低于所有单位/装饰。
        assert!(GROUND_Z < upper && GROUND_Z < lower);
    }

    #[test]
    fn plan_terrain_expands_cells_and_volumes_to_world_tiles() {
        let asset = probe_asset();
        let plan = plan_terrain(&asset);

        // 3 显式格 + 2 树 + 1 岩石 + 1 色块 = 7
        assert_eq!(plan.len(), 7);
        let count = |f: fn(&TerrainPiece) -> bool| plan.iter().filter(|piece| f(piece)).count();
        assert_eq!(
            count(|piece| matches!(piece, TerrainPiece::Ground { .. })),
            2
        );
        assert_eq!(
            count(|piece| matches!(piece, TerrainPiece::Water { .. })),
            1
        );
        assert_eq!(count(|piece| matches!(piece, TerrainPiece::Tree { .. })), 2);
        assert_eq!(count(|piece| matches!(piece, TerrainPiece::Rock { .. })), 1);
        assert_eq!(
            count(|piece| matches!(piece, TerrainPiece::Block { .. })),
            1,
            "不认识的 solid 材质要退化成色块而不是消失"
        );
    }

    #[test]
    fn plan_terrain_applies_asset_origin() {
        let asset = probe_asset();
        let plan = plan_terrain(&asset);
        // 显式格 (0,0) → 世界 (1,2)
        assert!(plan.iter().any(|piece| {
            matches!(piece, TerrainPiece::Ground { tile, .. } if *tile == TilePos::new(1, 2))
        }));
        // 水格 (1,0) → 世界 (2,2)
        assert!(plan.iter().any(|piece| {
            matches!(piece, TerrainPiece::Water { tile, .. } if *tile == TilePos::new(2, 2))
        }));
        // 树体积 origin (0,1) size 2×1 → 世界 (1,3) 与 (2,3)
        assert!(plan.iter().any(|piece| {
            matches!(piece, TerrainPiece::Tree { tile, .. } if *tile == TilePos::new(1, 3))
        }));
        assert!(plan.iter().any(|piece| {
            matches!(piece, TerrainPiece::Tree { tile, .. } if *tile == TilePos::new(2, 3))
        }));
        // 岩石体积 origin (3,2) → 世界 (4,4)
        assert!(plan.iter().any(|piece| {
            matches!(piece, TerrainPiece::Rock { tile, .. } if *tile == TilePos::new(4, 4))
        }));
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
    fn only_volume_pieces_need_underlay() {
        let plan = plan_terrain(&probe_asset());
        for piece in &plan {
            let volume_piece = matches!(
                piece,
                TerrainPiece::Tree { .. } | TerrainPiece::Rock { .. } | TerrainPiece::Block { .. }
            );
            assert_eq!(piece.needs_underlay(), volume_piece);
        }
    }

    #[test]
    fn plan_terrain_keeps_material_names() {
        let plan = plan_terrain(&probe_asset());
        assert!(plan.iter().any(|piece| piece.material() == "water"));
        assert!(plan.iter().any(|piece| piece.material() == "tree"));
        assert!(plan.iter().any(|piece| piece.material() == "rock"));
        assert!(plan.iter().any(|piece| piece.material() == "mystery"));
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
            content::ContentPlugin,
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

        // 树/岩石真的用真素材画进场景（外圈 + 内部树 79 棵、岩石 3 块）。
        let tree_handle = app.world().resource::<VisualAssets>().art_tree.clone();
        let rock_handle = app.world().resource::<VisualAssets>().art_rock.clone();
        let (tree_sprites, rock_sprites) = {
            let world = app.world_mut();
            let mut sprites = world.query::<&Sprite>();
            let mut trees = 0;
            let mut rocks = 0;
            for sprite in sprites.iter(world) {
                if sprite.image == tree_handle {
                    trees += 1;
                }
                if sprite.image == rock_handle {
                    rocks += 1;
                }
            }
            (trees, rocks)
        };
        assert!(
            tree_sprites >= 70,
            "树应使用 PixelForge 真素材（>=70），实际 {tree_sprites}"
        );
        assert!(
            rock_sprites >= 3,
            "岩石应使用 PixelForge 真素材，实际 {rock_sprites}"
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
        let expected_feet = tile_to_world(TilePos::new(3, 12)) + Vec2::new(0.0, -TILE * 0.5 + 6.0);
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
                "HD 帧 128px × 0.5 = 64px"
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
