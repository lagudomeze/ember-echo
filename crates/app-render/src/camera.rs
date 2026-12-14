//! 相机取景、跟随、层 z 排序与地面 helper。
//!
//! 负责什么：启动时建相机、按地图包围盒取景、每帧跟随玩家并夹进地图边界，
//! 提供画家排序用的 `layer_z` 和地面圆画法。
//! 不负责什么：不读玩法规则，不生成地形/单位实体；玩家位置只读表现层已有的
//! 插值位置（`SmoothPos`）。

use bevy::prelude::*;

use spatial::TilePos;

use app_core::{Player, tile_to_world_in};

use crate::units::{SmoothPos, UnitVisual, UnitVisualKind};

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

/// 地面上的圆（正圆；P6 起等距压扁逻辑已删除）。
///
/// 只影响画法；AoE/射程/锁定环的**规则半径**与投影无关。
pub(crate) fn ellipse_2d(gizmos: &mut Gizmos, center: Vec2, radius: f32, color: Color) {
    const SEGMENTS: usize = 48;
    let points = (0..=SEGMENTS).map(|index| {
        let angle = std::f32::consts::TAU * index as f32 / SEGMENTS as f32;
        center + Vec2::new(angle.cos() * radius, angle.sin() * radius)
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

/// 相机取景系统集：`Follow` 先写基准中心，`Apply` 再叠加震动落到 Transform。
///
/// 显式排序保证先跟随、后震动，两者不会互相覆盖。
#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum CameraSet {
    Follow,
    Apply,
}

/// 当前地图的取景边界（世界像素，含北侧墙顶外扩）。
///
/// 由 `terrain_ortho::render_terrain_ortho` 在地图装配时写入；默认值的
/// `min == max` 表示还没有地图，跟随系统不动作。
#[derive(Resource, Debug, Clone, Copy, Default)]
pub(crate) struct MapFraming {
    pub(crate) min: Vec2,
    pub(crate) max: Vec2,
}

impl MapFraming {
    /// 是否已装好地图（两轴都有正尺寸）。
    pub(crate) fn is_ready(self) -> bool {
        self.max.x > self.min.x && self.max.y > self.min.y
    }
}

/// 把相机中心夹进地图取景矩形：视口矩形不得越出 `[min, max]`。
///
/// 某轴地图小于视口时该轴居中（与"整图居中"的旧行为一致）；否则把中心夹在
/// `min + half` 与 `max - half` 之间。`scale` 只影响视口换算成的世界尺寸。
pub(crate) fn clamp_camera_center(
    focus: Vec2,
    min: Vec2,
    max: Vec2,
    viewport: Vec2,
    scale: f32,
) -> Vec2 {
    let half = viewport * 0.5 * scale.max(f32::EPSILON);
    let axis = |value: f32, lo: f32, hi: f32, half: f32| {
        if hi - lo <= half * 2.0 {
            (lo + hi) * 0.5
        } else {
            value.clamp(lo + half, hi - half)
        }
    };
    Vec2::new(
        axis(focus.x, min.x, max.x, half.x),
        axis(focus.y, min.y, max.y, half.y),
    )
}

/// 相机跟随玩家（每帧）：把取景中心放到玩家**插值后**的世界位置，再夹进地图
/// 边界写回 `CameraBase`；screen shake 随后在它之上加偏移。
///
/// 玩家表现实体还没生成时保留整图取景中心，避免首帧跳到原点。
pub(crate) fn follow_player_camera(
    framing: Res<MapFraming>,
    players: Query<Entity, With<Player>>,
    visuals: Query<(&UnitVisual, &SmoothPos)>,
    cameras: Query<(&Camera, &Projection), With<Camera2d>>,
    mut base: ResMut<CameraBase>,
) {
    if !framing.is_ready() {
        return;
    }
    let Some(player) = players.iter().next() else {
        return;
    };
    // 身体表现实体每帧在 `update_unit_visuals` 里被插值到玩法格附近；
    // 阴影与身体同一位置，取身体即可。
    let Some(focus) = visuals
        .iter()
        .find(|(visual, _)| visual.unit == player && visual.kind == UnitVisualKind::Body)
        .map(|(_, smooth)| smooth.current)
    else {
        return;
    };
    let (viewport, scale) = cameras.iter().next().map_or(
        (Vec2::new(VIEWPORT_WIDTH, VIEWPORT_HEIGHT), 1.0),
        |(camera, projection)| {
            let viewport = camera
                .logical_viewport_size()
                .unwrap_or(Vec2::new(VIEWPORT_WIDTH, VIEWPORT_HEIGHT));
            let scale = match projection {
                Projection::Orthographic(ortho) => ortho.scale,
                _ => 1.0,
            };
            (viewport, scale)
        },
    );
    base.0 = clamp_camera_center(focus, framing.min, framing.max, viewport, scale);
}
