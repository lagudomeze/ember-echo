//! 体素地图 → 正交方格图块的纯规划 + 渲染（P6 起为唯一渲染路径）。
//!
//! 规划层 `plan_terrain` 只做"材质名 → 正交图块 id"，材质分类与 4 邻域岸线
//! 来自共享的 `terrain_kind`；
//! - 世界坐标用 `app_core::tile_to_world_in(_, Projection::Ortho)` = `(x*64, -y*64)`，
//!   32×32 美术单元整数 2× = 64×64 世界像素，方格之间没有菱形接缝；
//! - 地面 z **按 `y`** 递增（`GROUND_Z + y*0.0005`），不再用等距的 `(x+y)`；
//! - 相机按**轴对齐包围盒**取景、`scale` 固定 1.0（D34 禁止非整数缩放）。
//!
//! 不负责什么：不写玩法状态；换幕/重建由 `terrain::render_terrain` 统一触发。

use std::collections::HashMap;

use bevy::prelude::*;
use bevy::sprite::Anchor;

use spatial::TilePos;
use voxel::loader::VoxelAsset;

use app_core::{ORTHO_TILE, Projection as ProjectionMode, tile_to_world_in};
use app_visuals::{VisualAssets, ortho_tiles};

use crate::camera::{
    CameraBase, GROUND_Z, MapFraming, UNDERLAY_Z, VIEWPORT_HEIGHT, VIEWPORT_WIDTH, layer_z,
};
use crate::terrain::{TerrainEntity, apply_theme, material_color, theme_tint};
use crate::terrain_kind::{
    Shore, TerrainKind, collect_materials, expand, ground_material, material_kind, shore_kind,
};
use crate::walls_ortho::{north_overhang, plan_walls, spawn_wall};

/// 一个待绘制的正交地形元素。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct OrthoPiece {
    /// 世界格。
    pub tile: TilePos,
    /// 材质名（spawn 时查颜色/tint）。
    pub material: String,
    /// 表现分类。
    pub kind: TerrainKind,
    /// 正交图块 id；`Tree`/`Rock` 的贴图另走 prop 素材。
    pub tile_id: u32,
}

/// 把 `VoxelAsset` 展开成正交绘制计划（纯函数，可无窗口单测）。
///
/// `cells[]` 逐格；`volumes[]` 按矩形展开。水格按 4 邻域选定向岸线图块。
pub(crate) fn plan_terrain(asset: &VoxelAsset) -> Vec<OrthoPiece> {
    let materials = collect_materials(asset);
    expand(asset)
        .into_iter()
        .map(|(tile, material)| piece_for(tile, material, &materials))
        .collect()
}

/// 单格 → 绘制元素。
fn piece_for(tile: TilePos, material: &str, materials: &HashMap<(i32, i32), &str>) -> OrthoPiece {
    let kind = material_kind(material);
    let tile_id = match kind {
        TerrainKind::Dirt | TerrainKind::Block => variant_coarse(&ortho_tiles::DIRT, tile, 2),
        TerrainKind::Grass => variant_coarse(&ortho_tiles::GRASS, tile, 2),
        TerrainKind::DryGrass => variant_coarse(&ortho_tiles::DRY_GRASS, tile, 2),
        TerrainKind::DeepWater => variant(&ortho_tiles::WATER_DEEP, tile),
        TerrainKind::Water => water_tile(tile, materials),
        TerrainKind::Rock => ortho_tiles::ROCK,
        // 树用 prop 素材；图块 id 不用。
        TerrainKind::Tree => 0,
    };
    OrthoPiece {
        tile,
        material: material.to_string(),
        kind,
        tile_id,
    }
}

/// 水格图块：开阔水用深水，近岸按 4 邻域方向选岸线。
fn water_tile(tile: TilePos, materials: &HashMap<(i32, i32), &str>) -> u32 {
    match shore_kind(tile, materials) {
        Shore::None => variant(&ortho_tiles::WATER_DEEP, tile),
        Shore::N => ortho_tiles::SHORE_N,
        Shore::E => ortho_tiles::SHORE_E,
        Shore::S => ortho_tiles::SHORE_S,
        Shore::W => ortho_tiles::SHORE_W,
        Shore::NW => ortho_tiles::SHORE_NW,
        Shore::ES => ortho_tiles::SHORE_ES,
        Shore::SW => ortho_tiles::SHORE_SW,
        Shore::EN => ortho_tiles::SHORE_EN,
        Shore::Ring => ortho_tiles::SHORE_RING,
        // 对边/三边等无专用图块的组合：平面浅水（观感可接受，不 panic）。
        Shore::Mixed => variant(&ortho_tiles::WATER_SHALLOW, tile),
    }
}

fn variant(ids: &[u32], tile: TilePos) -> u32 {
    let index = (app_visuals::hash2(tile.x, tile.y) as usize) % ids.len();
    ids[index]
}

/// 粗粒度变体：2×2 块共享同一图块，压掉逐格噪点。
fn variant_coarse(ids: &[u32], tile: TilePos, block: i32) -> u32 {
    let block = block.max(1);
    let index = (app_visuals::hash2(tile.x.div_euclid(block), tile.y.div_euclid(block)) as usize)
        % ids.len();
    ids[index]
}

/// 树/岩石脚下垫层图块（草地优先，其次泥土）。
pub(super) fn ground_tile_id(name: &str, tile: TilePos) -> u32 {
    match material_kind(name) {
        TerrainKind::Dirt | TerrainKind::Block => variant(&ortho_tiles::DIRT, tile),
        _ => variant_coarse(&ortho_tiles::GRASS, tile, 2),
    }
}

/// 单格地面 z：**只由 `y` 决定**（`x` 不参与；等距的 `(x+y)` 已废弃）。
pub(crate) fn tile_ground_z(base_z: f32, tile: TilePos) -> f32 {
    base_z + tile.y as f32 * 0.0005
}

/// 正交地图的轴对齐世界包围盒（含半格，正好等于 `尺寸 × 64`）。
pub(crate) fn map_bounds(asset: &VoxelAsset) -> (Vec2, Vec2) {
    let min_tile = TilePos::new(asset.origin[0], asset.origin[1] + asset.size[1] as i32 - 1);
    let max_tile = TilePos::new(asset.origin[0] + asset.size[0] as i32 - 1, asset.origin[1]);
    let half = ORTHO_TILE * 0.5;
    (
        tile_to_world_in(min_tile, ProjectionMode::Ortho) - Vec2::splat(half),
        tile_to_world_in(max_tile, ProjectionMode::Ortho) + Vec2::splat(half),
    )
}

/// 正交地图的世界尺寸（像素）：`宽 × 64`、`高 × 64`。
pub(crate) fn map_world_size(asset: &VoxelAsset) -> Vec2 {
    let (min, max) = map_bounds(asset);
    max - min
}

/// 正交地形渲染入口：清场后由 `terrain::render_terrain` 调用。
///
/// 返回 `(地面格数, 装饰格数, 立面墙数, 顶面块数)` 供日志：立面与顶面块是两类
/// 实体、尺寸也不同，性能核对与验收都要分开计。
pub(super) fn render_terrain_ortho(
    commands: &mut Commands,
    images: &mut Assets<Image>,
    asset: &VoxelAsset,
    visuals: &mut VisualAssets,
    cameras: &mut Query<(&mut Transform, &mut Projection, &Camera), With<Camera2d>>,
    camera_base: &mut CameraBase,
    framing: &mut MapFraming,
    clear: &mut ClearColor,
) -> (usize, usize, usize, usize) {
    let ground_name = ground_material(asset).map(str::to_string);
    let mut ground_tiles = 0usize;
    let mut decorations = 0usize;

    // 墙格（P3）：地面垫层 + 墙 sprite 由 `walls_ortho` 负责，这里跳过 P2 的平面绘制。
    let walls = plan_walls(asset);

    for piece in plan_terrain(asset) {
        if walls.contains_key(&(piece.tile.x, piece.tile.y)) {
            continue;
        }
        let world = tile_to_world_in(piece.tile, ProjectionMode::Ortho);
        match piece.kind {
            TerrainKind::Tree => {
                // 树：沿用现有 prop 素材与"高度 ≤ 2 格"的尺寸规则。
                if let Some(size) = app_visuals::loaded_size(images, &visuals.art_tree) {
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
                    spawn_ortho_tile(
                        commands,
                        visuals,
                        piece.tile,
                        ground_tile_id(name, piece.tile),
                        theme_tint(asset, &piece.material),
                        UNDERLAY_Z,
                        "terrain_tree_ground",
                    );
                }
                ground_tiles += 1;
            }
            TerrainKind::Rock => {
                if let Some(name) = ground_name.as_deref() {
                    spawn_ortho_tile(
                        commands,
                        visuals,
                        piece.tile,
                        ground_tile_id(name, piece.tile),
                        theme_tint(asset, &piece.material),
                        UNDERLAY_Z,
                        "terrain_underlay",
                    );
                }
                // 岩石沿用现有 prop 素材：底边中点锚在格子底边（native 1:1）。
                if let Some(size) = app_visuals::loaded_size(images, &visuals.art_rock) {
                    let mut sprite = Sprite::from_image(visuals.art_rock.clone());
                    sprite.custom_size = Some(size);
                    commands.spawn((
                        sprite,
                        Anchor::BOTTOM_CENTER,
                        Transform::from_xyz(
                            world.x,
                            world.y - ORTHO_TILE * 0.5,
                            layer_z(world.y) + 0.004,
                        ),
                        TerrainEntity,
                        Name::new("terrain_rock"),
                    ));
                } else {
                    // 素材未就绪：退回正交岩石图块。
                    spawn_ortho_tile(
                        commands,
                        visuals,
                        piece.tile,
                        ortho_tiles::ROCK,
                        theme_tint(asset, &piece.material),
                        GROUND_Z,
                        "terrain_rock",
                    );
                }
                decorations += 1;
            }
            TerrainKind::Block => {
                spawn_ortho_tile(
                    commands,
                    visuals,
                    piece.tile,
                    piece.tile_id,
                    material_color(asset, &piece.material),
                    GROUND_Z,
                    "terrain_block",
                );
                ground_tiles += 1;
            }
            _ => {
                spawn_ortho_tile(
                    commands,
                    visuals,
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

    // 墙在平面地形之后生成：同格墙靠 z（`layer_z + 0.02`）压住地面，不依赖 spawn 顺序。
    // 立面与顶面块分开计数，日志才与验收口径一致（旧日志把顶面混进"墙面"）。
    let mut facades = 0usize;
    let mut tops = 0usize;
    for wall in walls.values() {
        if wall.covered {
            // 被南邻 2 格高立面整格盖住：不画，省一次 draw。
            continue;
        }
        spawn_wall(
            commands,
            images,
            visuals,
            asset,
            wall,
            ground_name.as_deref(),
        );
        if wall.facade {
            facades += 1;
            // 只有立面铺地面垫层（遮挡淡出时要透出地面）。
            ground_tiles += 1;
        } else {
            tops += 1;
        }
    }

    // 相机：轴对齐包围盒中心 + 固定 scale 1.0（D34 禁止非整数缩放）。
    // 北侧墙顶会伸出包围盒 `north_overhang`，取景往上让出半格高，避免北墙被裁。
    let (min, max) = map_bounds(asset);
    let center = (min + max) * 0.5;
    let size = map_world_size(asset);
    let overhang = north_overhang(&walls);
    // 跟随系统的夹取矩形：地图包围盒 + 北侧墙顶外扩。之后每帧只在这里面移动。
    framing.min = Vec2::new(min.x, min.y);
    framing.max = Vec2::new(max.x, max.y + overhang);
    let framed_center = (framing.min + framing.max) * 0.5;
    let framed_size = framing.max - framing.min;
    for (mut transform, mut projection, camera) in cameras.iter_mut() {
        let viewport = camera
            .logical_viewport_size()
            .unwrap_or(Vec2::new(VIEWPORT_WIDTH, VIEWPORT_HEIGHT));
        if framed_size.x > viewport.x || framed_size.y > viewport.y {
            // 地图大于视口时只记录，不缩放：P2 约束是"64px 格宽、取景按格数"。
            debug!(
                "render: 正交地图 {:.0}×{:.0}（含墙顶 {:.0}）大于视口 {:.0}×{:.0}，按 scale 1.0 居中",
                size.x, size.y, overhang, viewport.x, viewport.y
            );
        }
        transform.translation.x = framed_center.x;
        transform.translation.y = framed_center.y;
        if let Projection::Orthographic(ortho) = &mut *projection {
            ortho.scale = 1.0;
        }
    }
    camera_base.0 = framed_center;

    // 主题色罩 + 背景色：与等距路径共用同一套颜色规则，只是矩形换成轴对齐。
    clear.0 = apply_theme(commands, asset, center, size);

    (ground_tiles, decorations, facades, tops)
}

/// 单个正交图块：32×32 美术单元，整数 2× → 64×64 世界像素。
pub(super) fn spawn_ortho_tile(
    commands: &mut Commands,
    visuals: &VisualAssets,
    tile: TilePos,
    tile_id: u32,
    color: Color,
    base_z: f32,
    name: &'static str,
) {
    debug_assert!(
        (tile_id as usize) < app_visuals::ORTHO_TILE_COUNT as usize,
        "正交图块 id {tile_id} 越界"
    );
    let world = tile_to_world_in(tile, ProjectionMode::Ortho);
    commands.spawn((
        Sprite {
            image: visuals.ortho_sheet.clone(),
            texture_atlas: Some(TextureAtlas {
                layout: visuals.ortho_layout.clone(),
                index: tile_id as usize,
            }),
            color,
            ..default()
        },
        Transform::from_xyz(world.x, world.y, tile_ground_z(base_z, tile))
            .with_scale(Vec3::splat(2.0)),
        TerrainEntity,
        Name::new(name),
    ));
}
