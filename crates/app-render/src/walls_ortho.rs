//! 正交立面墙与遮挡（P3）。
//!
//! 数据侧只多一个可选字段 [`voxel::loader::VoxelMaterial::height`]（单位：格）；
//! 本模块只读它，规则层（`voxel::VoxelWorld`）完全不知道墙的存在。
//!
//! ## 画法（方案文档 `docs/design/正交俯视迁移实施方案-v1.md` §三.3 规则 2）
//!
//! `solid 且 height > 0` 的格子画墙 = **顶面 + 仅当南邻格可通行时画朝南立面**。
//! 正交 3/4 看不到东/西侧面，所以没有"侧墙墙身"这一档：
//!
//! - **南缘格**（南邻可通行/越界，`facade == true`）→ 朝南立面 sprite：宽 64 世界像素、
//!   高 `墙高 × 64`，**底边中点在格南边**（2 格墙 = 128 世界像素，正好盖住本格 +
//!   北邻格，也盖住北邻格的单位脚部），砖缝 + 接地阴影，顶部 8 美术像素是提亮的 cap；
//! - **实心内部格**（南邻仍是墙）→ 1 格 64×64 **顶面平铺块**，居中贴满本格 footprint；
//!   与立面 cap 同一提亮基调，南北向叠起来是连续台地，不再是一格格墙身拼成的灰帘；
//! - **被南邻立面整格盖住的格**（南邻是南缘格且墙高 ≥ 2 格）→ 显式不画，省一次 draw：
//!   那 128 高的立面已经把它遮严了，再画顶面既看不见又可能与立面抢 z；
//! - **北缘**（内部格北邻可通行）是台地外沿，顶面块压暗北侧 16 世界像素，别让顶面
//!   直接怼到地板；
//! - z = `layer_z(格) + [`WALL_Z_OFFSET`]`：同格墙压住北侧单位，南侧单位压住墙。
//!   顶面块也走墙层，但它铺在台地高度、不挡单位，所以不进遮挡淡出（见 [`OrthoWallTop`]）。
//!
//! ## 遮挡（方案 A：整墙淡出）
//!
//! 每帧把墙的屏幕矩形与单位 body 的屏幕矩形求交：重叠且墙在单位前面时，
//! 整张墙淡到 [`OCCLUDED_WALL_ALPHA`]（样张验证 0.66 时角色轮廓仍可读）。
//! 阈值/透明度常量只在本文件出现，方便整体回调。
//!
//! 不负责什么：不写玩法状态；树的 prop 美术仍由 `terrain_ortho` 负责
//! （数据里 `tree` 的 `height` 是 0，不会进墙计划）。

use std::collections::{BTreeMap, HashMap};

use bevy::prelude::*;
use bevy::sprite::Anchor;

use spatial::TilePos;
use voxel::loader::VoxelAsset;

use app_core::{ORTHO_TILE, Projection as ProjectionMode, tile_to_world_in};
use app_visuals::{PIXELS_PER_ART, VisualAssets, WallFace, WallRim, hash2, wall_art_height};

use crate::camera::{UNDERLAY_Z, layer_z};
use crate::terrain::{TerrainEntity, theme_tint};
use crate::terrain_kind::{collect_materials, expand};
use crate::terrain_ortho::{ground_tile_id, spawn_ortho_tile};
use crate::units::{UnitVisual, UnitVisualKind};

/// 被墙挡住脚部的单位：整墙淡出到该透明度（方案 A；样张验证 0.66 仍能读出轮廓）。
pub(crate) const OCCLUDED_WALL_ALPHA: f32 = 0.66;
/// 墙相对 `layer_z(格)` 的 z 抬升。
///
/// 必须**大于 0 且小于一格的正交 z 步长**（`64 世界像素 × 0.001 = 0.064`）：
/// - `> 0`：压住北邻一格的单位（北邻 z 比本格小 0.064），墙才盖得住它的脚；
/// - `< 0.064`：不越过南邻一格（南邻单位 z 比本格大 0.064），否则站在墙南边的
///   角色会被墙盖住。
///
/// 方案文档写的是 `+0.1`，但那是按等距的 0.016/格 估的；正交一格是 0.064，
/// `+0.1` 会跨过 1.5 格，直接把南侧角色压到墙后（实测已复现），故改用 0.02。
pub(crate) const WALL_Z_OFFSET: f32 = 0.02;

/// 一个待绘制的墙格（纯数据，可无窗口单测）。
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct WallPiece {
    /// 世界格（已加 `asset.origin`）。
    pub(crate) tile: TilePos,
    /// 材质名（查颜色/主题 tint 用）。
    pub(crate) material: String,
    /// 墙高（格）：材质显式 `height`，缺省按 class 推导。
    pub(crate) height: f32,
    /// 南邻可通行/缺失 → 这格是南缘，画朝南立面。
    pub(crate) facade: bool,
    /// 北邻不是墙 → 顶面块的北缘是台地外沿（压暗一圈）。
    pub(crate) capped: bool,
    /// 被南邻的立面 sprite（墙高 ≥ 2 格时正好 2 格高）整格盖住 → 不画。
    pub(crate) covered: bool,
}

impl WallPiece {
    /// 贴图美术高度（1 格 = 32 美术像素）。
    pub(crate) fn art_height(&self) -> u32 {
        wall_art_height(self.height)
    }

    /// 世界尺寸：立面 = 1 格宽 × `美术高度 × 2`；顶面块 = 1 格见方（64×64）。
    pub(crate) fn world_size(&self) -> Vec2 {
        match self.face() {
            WallFace::Facade => Vec2::new(ORTHO_TILE, self.art_height() as f32 * PIXELS_PER_ART),
            WallFace::Top => Vec2::splat(ORTHO_TILE),
        }
    }

    /// 画法（决定用哪张贴图、哪个尺寸）。
    pub(crate) fn face(&self) -> WallFace {
        if self.facade {
            WallFace::Facade
        } else {
            WallFace::Top
        }
    }
}

/// 墙格标记（遮挡淡出系统只动这些 sprite）。
#[derive(Component)]
pub(crate) struct OrthoWall;

/// 顶面块标记：不参与遮挡淡出。
///
/// 顶面块铺在台地高度上，不会挡单位（单位 body 最多盖到北邻格，而顶面块至少在南缘
/// 立面以北一格），淡出它只会让地面透出来。
#[derive(Component)]
pub(crate) struct OrthoWallTop;

/// 把体素资产展开成墙计划（纯函数）。
///
/// 规则只有一条：`class.is_solid() && wall_height() > 0` 的格子是墙。
/// 树等想要保留 prop 美术的材质，在数据里写 `"height": 0.0`。
pub(crate) fn plan_walls(asset: &VoxelAsset) -> BTreeMap<(i32, i32), WallPiece> {
    let materials = collect_materials(asset);
    let mut walls = BTreeMap::new();
    for (tile, name) in expand(asset) {
        let Some(material) = asset.material(name) else {
            continue;
        };
        if !material.class.is_solid() {
            continue;
        }
        let height = material.wall_height();
        if !height.is_finite() || height <= 0.0 {
            // 0 或非法值：不画墙（树的 prop 美术继续走 `terrain_ortho`）。
            continue;
        }
        // 南邻：不是墙 → 本格是南缘，画朝南立面。
        let south = wall_height_at(&materials, asset, tile.x, tile.y + 1);
        let facade = south.is_none();
        // 北邻不是墙 → 顶面块的北缘是台地外沿。
        let capped = wall_height_at(&materials, asset, tile.x, tile.y - 1).is_none();
        // 南邻自己是南缘格（它的南邻也不是墙）且墙高够 2 格 → 它的立面正好盖住本格。
        let covered = south.is_some_and(|south_height| {
            wall_height_at(&materials, asset, tile.x, tile.y + 2).is_none()
                && facade_covers_north(south_height)
        });
        walls.insert(
            (tile.x, tile.y),
            WallPiece {
                tile,
                material: name.to_string(),
                height,
                facade,
                capped,
                covered,
            },
        );
    }
    walls
}

/// 邻格的墙高（不是墙 → `None`；与 [`plan_walls`] 同一条判定）。
fn wall_height_at(
    materials: &HashMap<(i32, i32), &str>,
    asset: &VoxelAsset,
    x: i32,
    y: i32,
) -> Option<f32> {
    let material = materials
        .get(&(x, y))
        .and_then(|name| asset.material(name))?;
    if !material.class.is_solid() {
        return None;
    }
    let height = material.wall_height();
    (height.is_finite() && height > 0.0).then_some(height)
}

/// 立面 sprite 是否整格盖住北邻格：sprite 高 = `美术高度 × 2`，需要够 2 格（128）。
fn facade_covers_north(height_cells: f32) -> bool {
    wall_art_height(height_cells) as f32 * PIXELS_PER_ART >= ORTHO_TILE * 2.0
}

/// 墙 sprite 的 z：按格 y 做画家排序，再抬高 [`WALL_Z_OFFSET`]。
pub(crate) fn wall_sprite_z(tile: TilePos) -> f32 {
    layer_z(tile_to_world_in(tile, ProjectionMode::Ortho).y) + WALL_Z_OFFSET
}

/// 墙 sprite 的顶边世界 y：立面取 `BOTTOM_CENTER` 矩形的上边，顶面块取格子北边。
pub(crate) fn wall_top_y(wall: &WallPiece) -> f32 {
    match wall.face() {
        WallFace::Facade => wall_sprite_rect(wall.tile, wall.height).max.y,
        WallFace::Top => tile_to_world_in(wall.tile, ProjectionMode::Ortho).y + ORTHO_TILE * 0.5,
    }
}

/// 北侧墙顶超出地图北边界（`map_max_y`）的高度：取景要往上让出这么多，否则北墙顶被裁掉。
///
/// 按**每张 sprite 的实际顶边**与地图北边界比较，而不是「全图最高墙 − 1 格」：
/// 地图中部的高墙不会把取景上界推出地图。只统计真正会画的墙——`covered` 的格被南邻
/// 2 格高立面整格盖住、不生成 sprite，不能拿它的高度外扩。
///
/// 返回值恒 ≥ 0：没有墙、或所有墙顶都在地图内时不让位。
pub(crate) fn north_overhang(walls: &BTreeMap<(i32, i32), WallPiece>, map_max_y: f32) -> f32 {
    walls
        .values()
        .filter(|wall| !wall.covered)
        .map(|wall| wall_top_y(wall) - map_max_y)
        .fold(0.0, f32::max)
}

/// 墙格的屏幕矩形（`Anchor::BOTTOM_CENTER`，底边在格南边）。
pub(crate) fn wall_sprite_rect(tile: TilePos, height: f32) -> Rect {
    let world = tile_to_world_in(tile, ProjectionMode::Ortho);
    let size = Vec2::new(ORTHO_TILE, wall_art_height(height) as f32 * PIXELS_PER_ART);
    sprite_rect(
        Vec2::new(world.x, world.y - ORTHO_TILE * 0.5),
        size,
        Anchor::BOTTOM_CENTER,
    )
}

/// 任意锚点 sprite 的屏幕矩形。
///
/// 与 Bevy 的 `sprite_center = -anchor * size` 一致：`Anchor::BOTTOM_CENTER = (0, -0.5)`，
/// 所以底边中点锚点时 translation 就是底边中点。
pub(crate) fn sprite_rect(translation: Vec2, size: Vec2, anchor: Anchor) -> Rect {
    let center = translation - anchor.0 * size;
    Rect::from_center_size(center, size)
}

/// 两个屏幕矩形是否相交（边缘相接不算，避免贴边误淡出）。
pub(crate) fn rects_overlap(a: Rect, b: Rect) -> bool {
    a.min.x < b.max.x && b.min.x < a.max.x && a.min.y < b.max.y && b.min.y < a.max.y
}

/// 遮挡时的墙透明度：被挡 = 半透明，其余 = 完全不透明。
pub(crate) fn occluded_alpha(occluded: bool) -> f32 {
    if occluded { OCCLUDED_WALL_ALPHA } else { 1.0 }
}

/// 画一格墙：南缘立面 sprite 或实心内部顶面块（贴图由 `VisualAssets` 按材质色缓存）。
///
/// 调用方负责跳过 [`WallPiece::covered`] 的格：那是被南邻立面整格盖住、不画的格。
pub(crate) fn spawn_wall(
    commands: &mut Commands,
    images: &mut Assets<Image>,
    visuals: &mut VisualAssets,
    asset: &VoxelAsset,
    wall: &WallPiece,
    ground_name: Option<&str>,
) {
    let face = wall.face();
    let color_hex = asset
        .material(&wall.material)
        .map_or_else(|| "#808080".to_string(), |material| material.color.clone());
    // 顶面块按格位取变体（相邻格花纹不同）；立面按材质色/高度共享同一张。
    let variant = hash2(wall.tile.x, wall.tile.y) as usize;
    let rim = if wall.capped {
        WallRim::NorthEdge
    } else {
        WallRim::Interior
    };
    let image = visuals.wall_texture(images, &color_hex, wall.height, face, rim, variant);

    match face {
        WallFace::Facade => {
            // 地面垫层：立面被遮挡淡出到半透明时能透出地面（顶面块不淡出，故不铺）。
            if let Some(name) = ground_name {
                spawn_ortho_tile(
                    commands,
                    visuals,
                    wall.tile,
                    ground_tile_id(name, wall.tile),
                    theme_tint(asset, &wall.material),
                    UNDERLAY_Z,
                    "terrain_wall_ground",
                );
            }
            // 位置与测试共用同一份矩形数学：`BOTTOM_CENTER` 的 translation = 底边中点。
            let rect = wall_sprite_rect(wall.tile, wall.height);
            commands.spawn((
                Sprite {
                    image,
                    custom_size: Some(wall.world_size()),
                    ..default()
                },
                Anchor::BOTTOM_CENTER,
                Transform::from_xyz(rect.center().x, rect.min.y, wall_sprite_z(wall.tile)),
                TerrainEntity,
                OrthoWall,
                Name::new("ortho_wall"),
            ));
        }
        WallFace::Top => {
            let world = tile_to_world_in(wall.tile, ProjectionMode::Ortho);
            commands.spawn((
                Sprite {
                    image,
                    custom_size: Some(wall.world_size()),
                    ..default()
                },
                Transform::from_xyz(world.x, world.y, wall_sprite_z(wall.tile)),
                TerrainEntity,
                OrthoWallTop,
                Name::new("ortho_wall_top"),
            ));
        }
    }
}

/// 遮挡淡出（方案 A）：墙的屏幕矩形压住某个单位 body、且 z 在单位前面时，整墙淡出。
///
/// 单位在 ortho 下的坐标适配归 P4；本系统只比较**屏幕矩形与 z**，
/// 不依赖单位当前用哪套投影摆位。
pub(super) fn fade_occluding_walls(
    units: Query<(&Transform, &Sprite, Option<&Anchor>, &UnitVisual), Without<OrthoWall>>,
    mut walls: Query<(&Transform, &mut Sprite, Option<&Anchor>), With<OrthoWall>>,
) {
    let bodies = units
        .iter()
        .filter(|(_, _, _, visual)| visual.kind == UnitVisualKind::Body)
        .map(|(transform, sprite, anchor, _)| {
            let size = sprite.custom_size.unwrap_or(Vec2::splat(ORTHO_TILE));
            let anchor = anchor.copied().unwrap_or(Anchor::CENTER);
            (
                sprite_rect(transform.translation.truncate(), size, anchor),
                transform.translation.z,
            )
        })
        .collect::<Vec<_>>();

    for (transform, mut sprite, anchor) in &mut walls {
        let size = sprite.custom_size.unwrap_or(Vec2::splat(ORTHO_TILE));
        let anchor = anchor.copied().unwrap_or(Anchor::CENTER);
        let rect = sprite_rect(transform.translation.truncate(), size, anchor);
        let wall_z = transform.translation.z;
        let occluded = bodies
            .iter()
            .any(|(body_rect, body_z)| *body_z < wall_z && rects_overlap(rect, *body_rect));
        sprite.color = sprite.color.with_alpha(occluded_alpha(occluded));
    }
}
