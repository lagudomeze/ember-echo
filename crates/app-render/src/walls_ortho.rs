//! 正交立面墙与遮挡（P3）。
//!
//! 数据侧只多一个可选字段 [`voxel::loader::VoxelMaterial::height`]（单位：格）；
//! 本模块只读它，规则层（`voxel::VoxelWorld`）完全不知道墙的存在。
//!
//! ## 画法
//!
//! - 每格先画地面垫层（与 P2 的树/岩石一致），墙 sprite 再盖上去；
//! - 墙 sprite 宽 64 世界像素，高 = `墙高 × 64`，**底边中点在格南边**：
//!   2 格墙从格南边向上 128 世界像素，正好盖住北侧一格的单位脚部；
//! - 南邻可通行（或没有南邻）→ 画朝南立面（砖缝 + 接地阴影）；
//!   南邻仍是墙 → 画侧墙墙身（平面 + 内侧 16px 边条），避免南北向墙出现
//!   "一格一台阶"的接缝（正交 3/4 看不到东/西侧面立面）；
//! - 顶面只画在南北向连续墙的**最北一格**（北邻不是墙）：否则每格一条亮顶面，
//!   南北向长墙会出现"一格一横杠"的亮带；
//! - z = `layer_z(格) + [`WALL_Z_OFFSET`]`：同格墙压住北侧单位，南侧单位压住墙。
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
use app_visuals::{PIXELS_PER_ART, VisualAssets, WallFace, wall_art_height};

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
    /// 南邻可通行/缺失 → 朝南立面可见；否则是侧墙/内墙。
    pub(crate) facade: bool,
    /// 北邻不是墙（南北向连续墙的最北一格）→ 只有它画顶面。
    pub(crate) capped: bool,
}

impl WallPiece {
    /// 贴图美术高度（1 格 = 32 美术像素）。
    pub(crate) fn art_height(&self) -> u32 {
        wall_art_height(self.height)
    }

    /// 世界尺寸：宽 1 格、高 `美术高度 × 2`（与贴图同密度）。
    pub(crate) fn world_size(&self) -> Vec2 {
        Vec2::new(ORTHO_TILE, self.art_height() as f32 * PIXELS_PER_ART)
    }

    /// 立面种类（决定用哪张贴图）。
    pub(crate) fn face(&self) -> WallFace {
        if self.facade {
            WallFace::Facade
        } else {
            WallFace::Body
        }
    }
}

/// 墙格标记（遮挡淡出系统只动这些 sprite）。
#[derive(Component)]
pub(crate) struct OrthoWall;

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
        let facade = !is_wall(&materials, asset, tile.x, tile.y + 1);
        let capped = !is_wall(&materials, asset, tile.x, tile.y - 1);
        walls.insert(
            (tile.x, tile.y),
            WallPiece {
                tile,
                material: name.to_string(),
                height,
                facade,
                capped,
            },
        );
    }
    walls
}

/// 邻格是否也是墙（与 [`plan_walls`] 同一条判定）。
fn is_wall(materials: &HashMap<(i32, i32), &str>, asset: &VoxelAsset, x: i32, y: i32) -> bool {
    materials
        .get(&(x, y))
        .and_then(|name| asset.material(name))
        .is_some_and(|material| material.class.is_solid() && material.wall_height() > 0.0)
}

/// 墙 sprite 的 z：按格 y 做画家排序，再抬高 [`WALL_Z_OFFSET`]。
pub(crate) fn wall_sprite_z(tile: TilePos) -> f32 {
    layer_z(tile_to_world_in(tile, ProjectionMode::Ortho).y) + WALL_Z_OFFSET
}

/// 北侧墙顶超出地面包围盒的高度（取景要往上让出这么多，否则北墙顶被裁掉）。
pub(crate) fn north_overhang(walls: &BTreeMap<(i32, i32), WallPiece>) -> f32 {
    walls
        .values()
        .map(|wall| (wall.world_size().y - ORTHO_TILE).max(0.0))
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

/// 画一格墙：地面垫层 + 墙 sprite（贴图由 `VisualAssets` 按材质色/高度缓存）。
pub(crate) fn spawn_wall(
    commands: &mut Commands,
    images: &mut Assets<Image>,
    visuals: &mut VisualAssets,
    asset: &VoxelAsset,
    wall: &WallPiece,
    ground_name: Option<&str>,
) {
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
    let color_hex = asset
        .material(&wall.material)
        .map_or_else(|| "#808080".to_string(), |material| material.color.clone());
    let image = visuals.wall_texture(images, &color_hex, wall.height, wall.face(), wall.capped);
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
