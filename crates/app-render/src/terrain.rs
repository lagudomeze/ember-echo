//! 体素地图 → 等距图块的渲染。
//!
//! 负责什么：体素资产就绪后按 `iso_terrain` 的绘制计划生成地面/树/岩石 sprite，
//! 重算地图包围盒并取景，设置主题色罩与背景色。
//! 不负责什么：不写玩法状态；换幕/重开的触发由装配层放进 `VoxelSource`。

use std::collections::HashMap;

use bevy::prelude::*;

use content_asset::voxel_path;
use content_data::loaders::scenario_loader::{ScenarioAsset, scenario_path};
use spatial::TilePos;
use voxel::loader::VoxelAsset;
use voxel::systems::VoxelSource;

use app_core::tile_to_world;
use app_visuals::{self, FALLBACK_GRAY, VisualAssets};

use crate::camera::{CameraBase, GROUND_Z, UNDERLAY_Z, VIEWPORT_HEIGHT, VIEWPORT_WIDTH, layer_z};
use crate::iso_terrain::{self, IsoKind};
use crate::terrain_ortho;

/// 地形渲染状态：当前体素资产 + 是否需要重建。
#[derive(Resource, Default)]
pub(super) struct TerrainState {
    /// 场景配置句柄（没有装配层时的兜底加载）。
    scenario: Option<Handle<ScenarioAsset>>,
    /// 当前体素资产；换幕/重开时会换成新 handle。
    handle: Option<Handle<VoxelAsset>>,
    /// 已经渲染过至少一次。
    rendered: bool,
    /// handle 变了，需要清掉旧地形并重建。
    rebuild: bool,
}

/// 地形实体标记：换幕/重建时按标记整体清理。
#[derive(Component)]
pub(super) struct TerrainEntity;

/// 记录最近一次成功 install 的体素 handle（`VoxelSource::installed`）。
///
/// `VoxelSource.handles` 是 one-shot 队列，install 后会被清空；表现层改读
/// `installed`，避免依赖系统注册顺序。
pub(super) fn capture_terrain_handle(
    voxel_source: Option<Res<VoxelSource>>,
    mut state: ResMut<TerrainState>,
) {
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
pub(super) fn render_terrain(
    mut commands: Commands,
    asset_server: Res<AssetServer>,
    mut images: ResMut<Assets<Image>>,
    voxel_assets: Res<Assets<VoxelAsset>>,
    voxel_source: Option<Res<VoxelSource>>,
    mut visuals: ResMut<VisualAssets>,
    mut state: ResMut<TerrainState>,
    choice: Res<app_core::MapChoice>,
    scenarios: Res<Assets<ScenarioAsset>>,
    mut cameras: Query<(&mut Transform, &mut Projection, &Camera), With<Camera2d>>,
    mut camera_base: ResMut<CameraBase>,
    terrain_entities: Query<Entity, With<TerrainEntity>>,
    mut clear: ResMut<ClearColor>,
    projection: Res<app_core::Projection>,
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

    // 正交投影：交给方格计划（`terrain_ortho`）。等距分支以下代码保持原样。
    if *projection == app_core::Projection::Ortho {
        let (ground_tiles, decorations) = terrain_ortho::render_terrain_ortho(
            &mut commands,
            &mut images,
            asset,
            &mut visuals,
            &mut cameras,
            &mut camera_base,
            &mut clear,
        );
        state.rendered = true;
        state.rebuild = false;
        info!("render: 正交地形已渲染（{ground_tiles} 地面格 + {decorations} 装饰格，scale 1.00）");
        return;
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
    // 主题色罩 + 背景色（两套投影共用）：色罩在地面之上、岩石/单位之下，
    // 不遮挡玩法信息；背景取主材质提亮，等距图块的透明角露出时接缝不明显。
    clear.0 = apply_theme(&mut commands, asset, center, size);

    state.rendered = true;
    state.rebuild = false;
    info!(
        "render: 等距地形已渲染（{ground_tiles} 地面格 + {decorations} 装饰格，scale {scale:.2}）"
    );
}

/// 主题色罩 + 背景色（等距/正交共用）。
///
/// 色罩固定在地面之上、岩石/单位之下，不遮挡玩法信息；返回背景色供调用方
/// 写入 `ClearColor`。
pub(super) fn apply_theme(
    commands: &mut Commands,
    asset: &VoxelAsset,
    center: Vec2,
    size: Vec2,
) -> Color {
    let accent = dominant_material_color(asset).to_srgba();
    commands.spawn((
        Sprite::from_color(
            Color::srgba(accent.red, accent.green, accent.blue, 0.18),
            size,
        ),
        Transform::from_xyz(center.x, center.y, UNDERLAY_Z + 0.4),
        TerrainEntity,
        Name::new("terrain_theme_overlay"),
    ));
    lighten(dominant_material_color(asset), 0.45)
}

/// 出现次数最多的材质颜色（背景色用；没有材质时给灰）。
pub(super) fn dominant_material_color(asset: &VoxelAsset) -> Color {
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
pub(super) fn theme_tint(asset: &VoxelAsset, name: &str) -> Color {
    material_color(asset, name).mix(&Color::WHITE, 0.10)
}
/// 取材质的调色板颜色（未知材质给灰）。
pub(super) fn material_color(asset: &VoxelAsset, name: &str) -> Color {
    asset.materials.get(name).map_or(FALLBACK_GRAY, |material| {
        app_visuals::hex_color(&material.color)
    })
}

/// sRGB 明度缩放（背景色/通用提亮）。
pub(super) fn lighten(color: Color, factor: f32) -> Color {
    let srgb = color.to_srgba();
    Color::srgba(
        (srgb.red * factor).clamp(0.0, 1.0),
        (srgb.green * factor).clamp(0.0, 1.0),
        (srgb.blue * factor).clamp(0.0, 1.0),
        srgb.alpha,
    )
}
