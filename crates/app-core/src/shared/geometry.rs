//! 格坐标与投影（等距 / 正交双轨）。
//!
//! 负责：格 ↔ 世界坐标的换算规则，以及"用哪套投影"的开关资源。
//! 不负责：画面排序、相机取景、素材尺寸（见 `app-render`）。

use bevy::prelude::*;
use spatial::TilePos;

// ---------------------------------------------------------------------------
// 格坐标
// ---------------------------------------------------------------------------

/// 一格美术单元的尺寸（像素完美 1:1：1 world unit = 1 逻辑像素）。
///
/// 等距投影的世界菱形是 [`ISO_TILE_W`] × [`ISO_TILE_H`]；正交投影的世界格是
/// [`ORTHO_TILE`] × [`ORTHO_TILE`]。`TILE` 仍用于 sprite 尺寸、文字抬升等
/// "美术单元"偏移，不要把它当成任何一种格宽。
pub const TILE: f32 = 32.0;

/// 等距格子的世界宽度（2:1 菱形）。
pub const ISO_TILE_W: f32 = 64.0;
/// 等距格子的世界高度（2:1 菱形）。
pub const ISO_TILE_H: f32 = 32.0;

/// 正交格子的世界边长（正方形，1 格 = 64 世界像素）。
pub const ORTHO_TILE: f32 = 64.0;

// ---------------------------------------------------------------------------
// 投影开关
// ---------------------------------------------------------------------------

/// 格 → 世界坐标使用的投影。
///
/// 双轨开关（P1）：默认仍是等距，主分支画面零变化；正交迁移完成后由 P6 翻转默认值。
/// 渲染/拾取系统读同一个资源，各自按 [`Projection`] 分支，不允许判断命令行字符串。
#[derive(Resource, Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Projection {
    /// 等距 2:1 菱形（当前主分支画面）。
    #[default]
    Iso,
    /// 正交正方形网格（迁移目标）。
    Ortho,
}

impl Projection {
    /// 从命令行解析（`--projection iso|ortho`）。
    ///
    /// 大小写不敏感，接受常见别名；未知值返回 `None`，由调用方回落到默认。
    pub fn parse(raw: &str) -> Option<Projection> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "iso" | "isometric" | "diamond" => Some(Projection::Iso),
            "ortho" | "orthogonal" | "orthographic" | "square" => Some(Projection::Ortho),
            _ => None,
        }
    }
}

// ---------------------------------------------------------------------------
// 投影公式
// ---------------------------------------------------------------------------

/// 格坐标 → 世界坐标（`y` 轴向上为正），按 [`Projection`] 选择公式。
///
/// - `Iso`：2:1 菱形 `world = ((x-y)*32, -(x+y)*16)`；
/// - `Ortho`：正方形网格 `world = (x*64, -y*64)`。
///
/// 地图、单位、特效、HUD 世界文字都必须走这里，避免两套坐标系漂移。
pub fn tile_to_world_in(tile: TilePos, projection: Projection) -> Vec2 {
    let x = tile.x as f32;
    let y = tile.y as f32;
    match projection {
        Projection::Iso => Vec2::new((x - y) * ISO_TILE_W * 0.5, -(x + y) * ISO_TILE_H * 0.5),
        Projection::Ortho => Vec2::new(x * ORTHO_TILE, -y * ORTHO_TILE),
    }
}

/// 世界坐标 → 最近的格坐标（[`tile_to_world_in`] 的逆投影）。
///
/// 用于鼠标/指针拾取。边界处按最近的格中心取整；调用方仍需用
/// `ArenaBounds` / `VoxelWorld` 校验结果是否合法。
pub fn world_to_tile_in(world: Vec2, projection: Projection) -> TilePos {
    match projection {
        Projection::Iso => {
            let half_w = ISO_TILE_W * 0.5;
            let half_h = ISO_TILE_H * 0.5;
            let u = world.x / half_w; // x - y
            let v = -world.y / half_h; // x + y
            TilePos::new(
                ((u + v) * 0.5).round() as i32,
                ((v - u) * 0.5).round() as i32,
            )
        }
        Projection::Ortho => TilePos::new(
            (world.x / ORTHO_TILE).round() as i32,
            (-world.y / ORTHO_TILE).round() as i32,
        ),
    }
}

/// 格坐标 → 等距世界坐标（[`tile_to_world_in`] 的 Iso 薄封装）。
///
/// 现有调用点保持不变；切换到正交后由各子系统改走 `tile_to_world_in(_, projection)`。
pub fn tile_to_world(tile: TilePos) -> Vec2 {
    tile_to_world_in(tile, Projection::Iso)
}

/// 等距世界坐标 → 最近的格坐标（[`world_to_tile_in`] 的 Iso 薄封装）。
pub fn world_to_tile(world: Vec2) -> TilePos {
    world_to_tile_in(world, Projection::Iso)
}

#[cfg(test)]
mod tests {
    use bevy::prelude::Vec2;
    use spatial::TilePos;

    /// 往返测试的探针格：覆盖原点、四象限与偏移量。
    const PROBE_TILES: [TilePos; 8] = [
        TilePos::new(0, 0),
        TilePos::new(1, 0),
        TilePos::new(0, 1),
        TilePos::new(5, 3),
        TilePos::new(-2, 4),
        TilePos::new(7, 9),
        TilePos::new(-3, -5),
        TilePos::new(11, 2),
    ];

    #[test]
    fn iso_projection_round_trips_and_orders_depth() {
        use crate::{ISO_TILE_H, ISO_TILE_W, tile_to_world, world_to_tile};

        for tile in PROBE_TILES {
            let world = tile_to_world(tile);
            assert_eq!(world_to_tile(world), tile, "tile {tile:?} world {world:?}");
        }

        assert_eq!(tile_to_world(TilePos::new(0, 0)), Vec2::ZERO);
        assert_eq!(
            tile_to_world(TilePos::new(1, 0)),
            Vec2::new(ISO_TILE_W * 0.5, -ISO_TILE_H * 0.5)
        );
        assert_eq!(
            tile_to_world(TilePos::new(0, 1)),
            Vec2::new(-ISO_TILE_W * 0.5, -ISO_TILE_H * 0.5)
        );
        // x+y 越大越靠前（世界 y 越小）。
        assert!(
            tile_to_world(TilePos::new(2, 2)).y < tile_to_world(TilePos::new(1, 1)).y,
            "等距深度应随 x+y 增加"
        );
    }

    #[test]
    fn ortho_projection_round_trips_and_orders_depth() {
        use crate::{ORTHO_TILE, Projection, tile_to_world_in, world_to_tile_in};

        for tile in PROBE_TILES {
            let world = tile_to_world_in(tile, Projection::Ortho);
            assert_eq!(
                world_to_tile_in(world, Projection::Ortho),
                tile,
                "tile {tile:?} world {world:?}"
            );
        }

        assert_eq!(
            tile_to_world_in(TilePos::new(0, 0), Projection::Ortho),
            Vec2::ZERO
        );
        assert_eq!(
            tile_to_world_in(TilePos::new(1, 0), Projection::Ortho),
            Vec2::new(ORTHO_TILE, 0.0)
        );
        assert_eq!(
            tile_to_world_in(TilePos::new(0, 1), Projection::Ortho),
            Vec2::new(0.0, -ORTHO_TILE)
        );
        // 正交下屏幕 y 只由格 y 决定：格 x 变化不改深度，格 y 增大屏幕 y 减小。
        assert_eq!(
            tile_to_world_in(TilePos::new(3, 2), Projection::Ortho).y,
            tile_to_world_in(TilePos::new(9, 2), Projection::Ortho).y
        );
        assert!(
            tile_to_world_in(TilePos::new(1, 2), Projection::Ortho).y
                < tile_to_world_in(TilePos::new(1, 1), Projection::Ortho).y,
            "正交深度应随格 y 增加"
        );
    }

    #[test]
    fn legacy_helpers_are_iso_aliases() {
        use crate::{Projection, tile_to_world, tile_to_world_in, world_to_tile, world_to_tile_in};

        assert_eq!(
            Projection::default(),
            Projection::Iso,
            "P1 阶段默认必须是等距，主分支画面零变化"
        );
        for tile in PROBE_TILES {
            assert_eq!(
                tile_to_world(tile),
                tile_to_world_in(tile, Projection::Iso),
                "tile {tile:?}"
            );
            assert_eq!(
                world_to_tile(tile_to_world(tile)),
                world_to_tile_in(tile_to_world_in(tile, Projection::Iso), Projection::Iso),
                "tile {tile:?}"
            );
        }
    }

    #[test]
    fn projection_parse_accepts_cli_aliases() {
        use crate::Projection;

        assert_eq!(Projection::parse("iso"), Some(Projection::Iso));
        assert_eq!(Projection::parse(" ISO "), Some(Projection::Iso));
        assert_eq!(Projection::parse("isometric"), Some(Projection::Iso));
        assert_eq!(Projection::parse("ortho"), Some(Projection::Ortho));
        assert_eq!(Projection::parse("Orthographic"), Some(Projection::Ortho));
        assert_eq!(Projection::parse("square"), Some(Projection::Ortho));
        assert_eq!(Projection::parse("perspective"), None);
        assert_eq!(Projection::parse(""), None);
    }

    /// 四角落包围盒：两套投影都要让 `(0,0)..(w-1,h-1)` 的所有格落在
    /// 由四角定义的轴对齐包围盒内，且包围盒贴边不浪费空间。
    #[test]
    fn projection_corners_define_tight_axis_aligned_bounds() {
        use crate::{ISO_TILE_H, ISO_TILE_W, ORTHO_TILE, Projection, tile_to_world_in};

        const W: i32 = 20;
        const H: i32 = 12;

        let bounds = |projection: Projection| {
            let corners = [
                tile_to_world_in(TilePos::new(0, 0), projection),
                tile_to_world_in(TilePos::new(W - 1, 0), projection),
                tile_to_world_in(TilePos::new(0, H - 1), projection),
                tile_to_world_in(TilePos::new(W - 1, H - 1), projection),
            ];
            let min = corners
                .iter()
                .fold(Vec2::splat(f32::INFINITY), |a, b| a.min(*b));
            let max = corners
                .iter()
                .fold(Vec2::splat(f32::NEG_INFINITY), |a, b| a.max(*b));
            (min, max)
        };

        let half_w = ISO_TILE_W * 0.5;
        let half_h = ISO_TILE_H * 0.5;
        let (iso_min, iso_max) = bounds(Projection::Iso);
        assert_eq!(
            iso_min,
            Vec2::new(-((H - 1) as f32) * half_w, -((W + H - 2) as f32) * half_h)
        );
        assert_eq!(iso_max, Vec2::new(((W - 1) as f32) * half_w, 0.0));

        let (ortho_min, ortho_max) = bounds(Projection::Ortho);
        assert_eq!(
            ortho_min,
            Vec2::new(0.0, -((H - 1) as f32) * ORTHO_TILE),
            "正交包围盒左上角 = 北边第一格"
        );
        assert_eq!(
            ortho_max,
            Vec2::new(((W - 1) as f32) * ORTHO_TILE, 0.0),
            "正交包围盒右下角 = 东边第一格"
        );

        // 两套投影：任意格都在包围盒内。
        for projection in [Projection::Iso, Projection::Ortho] {
            let (min, max) = bounds(projection);
            for x in 0..W {
                for y in 0..H {
                    let world = tile_to_world_in(TilePos::new(x, y), projection);
                    assert!(
                        world.x >= min.x
                            && world.x <= max.x
                            && world.y >= min.y
                            && world.y <= max.y,
                        "{projection:?} tile ({x},{y}) world {world:?} 超出包围盒 {min:?}..{max:?}"
                    );
                }
            }
        }
    }
}
