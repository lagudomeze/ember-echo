//! 相机取景、层 z 排序与等距地面 helper。
//!
//! 负责什么：启动时建相机、按地图等距包围盒取景，提供画家排序用的 `layer_z`
//! 和压扁成 2:1 的椭圆绘制。
//! 不负责什么：不读玩法状态，不生成地形/单位实体。

use bevy::prelude::*;

use spatial::TilePos;

use app_core::tile_to_world;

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

/// 等距地面上的圆：压扁成 2:1 椭圆（`Gizmos::circle_2d` 是世界圆，不适合等距地面）。
pub(crate) fn ellipse_2d(gizmos: &mut Gizmos, center: Vec2, radius: f32, color: Color) {
    const SEGMENTS: usize = 48;
    let points = (0..=SEGMENTS).map(|index| {
        let angle = std::f32::consts::TAU * index as f32 / SEGMENTS as f32;
        center + Vec2::new(angle.cos() * radius, angle.sin() * radius * 0.5)
    });
    gizmos.linestrip_2d(points, color);
}

/// 初始相机中心（场景加载前；之后由 `render_terrain` 按体素尺寸重新取景）。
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

pub(super) fn setup_camera(mut commands: Commands) {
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

/// 相机基准中心：screen shake 在它上面加偏移，而不是每帧写死旧地图中心。
#[derive(Resource, Default)]
pub(crate) struct CameraBase(pub Vec2);
