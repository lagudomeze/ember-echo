//! 相机取景、层 z 排序与地面 helper。
//!
//! 负责什么：启动时建相机、按地图包围盒取景（等距菱形 / 正交方格两种），提供画家
//! 排序用的 `layer_z` 和按投影画法的地面圆（等距压成 2:1，正交是正圆）。
//! 不负责什么：不读玩法状态，不生成地形/单位实体。

use bevy::prelude::*;

use spatial::TilePos;

use app_core::{Projection as ProjectionMode, ground_circle_y_scale, tile_to_world_in};

/// 窗口逻辑尺寸：iso 取景用 `viewport * scale` 覆盖地图包围盒。
pub(crate) const VIEWPORT_WIDTH: f32 = 1280.0;
pub(crate) const VIEWPORT_HEIGHT: f32 = 720.0;

/// 地面地面层的固定 z（地面格之间互不重叠，不需要 y-sort）。
pub(crate) const GROUND_Z: f32 = -10.0;
/// 地面垫层（树/岩石脚下）比地面略高，避免与地面 z-fighting。
pub(crate) const UNDERLAY_Z: f32 = -9.9;
/// 命中环 z（盖在单位上）。
pub(crate) const IMPACT_Z: f32 = 4.0;
/// 火球 z（最高的一层）。
pub(crate) const PROJECTILE_Z: f32 = 5.0;

/// 首帧相机取景用的占位场景尺寸（真实尺寸在体素资产加载后由 `render_terrain` 重算）。
const DEFAULT_ARENA_TILES: (u32, u32) = (24, 16);

/// 2.5D 画家排序：越靠下（世界 y 越小）z 越大，盖住后面的单位/树。
pub fn layer_z(world_y: f32) -> f32 {
    -world_y * 0.001
}

/// 地面上的圆：按投影决定 y 半径系数。
///
/// - 等距：压扁成 2:1 椭圆（`Gizmos::circle_2d` 是世界正圆，贴不住菱形地面）；
/// - 正交：保持正圆（[`ground_circle_y_scale`] = 1.0）。
///
/// 只影响画法；AoE/射程/锁定环的**规则半径**与投影无关。
pub(crate) fn ellipse_2d(
    gizmos: &mut Gizmos,
    projection: ProjectionMode,
    center: Vec2,
    radius: f32,
    color: Color,
) {
    const SEGMENTS: usize = 48;
    let y_scale = ground_circle_y_scale(projection);
    let points = (0..=SEGMENTS).map(|index| {
        let angle = std::f32::consts::TAU * index as f32 / SEGMENTS as f32;
        center + Vec2::new(angle.cos() * radius, angle.sin() * radius * y_scale)
    });
    gizmos.linestrip_2d(points, color);
}

/// 初始相机中心（场景加载前；之后由 `render_terrain` 按体素尺寸重新取景）。
///
/// 取默认占位场景的包围盒中心：等距是四角菱形包围盒，正交是轴对齐方格包围盒
/// （`tile_to_world_in` 已按投影给出角点，两种投影共用同一段取中心逻辑）。
pub(crate) fn camera_center(projection: app_core::Projection) -> Vec2 {
    let max = TilePos::new(
        DEFAULT_ARENA_TILES.0 as i32 - 1,
        DEFAULT_ARENA_TILES.1 as i32 - 1,
    );
    let min_world = tile_to_world_in(TilePos::new(0, max.y), projection);
    let max_world = tile_to_world_in(TilePos::new(max.x, 0), projection);
    (min_world + max_world) * 0.5
}

pub(super) fn setup_camera(mut commands: Commands, projection: Res<app_core::Projection>) {
    let center = camera_center(*projection);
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

/// 相机基准中心：screen shake 在它上面加偏移，而不是每帧写死旧地图中心。
#[derive(Resource, Default)]
pub(crate) struct CameraBase(pub Vec2);
