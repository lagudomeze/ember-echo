//! 格坐标与等距投影。

use bevy::prelude::*;
use spatial::TilePos;

// ---------------------------------------------------------------------------
// 格坐标
// ---------------------------------------------------------------------------

/// 一格美术单元的尺寸（像素完美 1:1：1 world unit = 1 逻辑像素）。
///
/// 等距投影的世界菱形是 [`ISO_TILE_W`] × [`ISO_TILE_H`]；`TILE` 仍用于
/// sprite 尺寸、文字抬升等"美术单元"偏移，不要把它当成等距格宽。
pub const TILE: f32 = 32.0;

/// 等距格子的世界宽度（2:1 菱形）。
pub const ISO_TILE_W: f32 = 64.0;
/// 等距格子的世界高度（2:1 菱形）。
pub const ISO_TILE_H: f32 = 32.0;

/// 格坐标 → 等距世界坐标（`y` 轴向上为正）。
///
/// 2:1 菱形：`world = ((x-y)*32, -(x+y)*16)`。这是主游戏唯一的格→世界投影；
/// 地图、单位、特效、HUD 世界文字都必须走这里，避免两套坐标系漂移。
pub fn tile_to_world(tile: TilePos) -> Vec2 {
    let x = tile.x as f32;
    let y = tile.y as f32;
    Vec2::new((x - y) * ISO_TILE_W * 0.5, -(x + y) * ISO_TILE_H * 0.5)
}

/// 等距世界坐标 → 最近的格坐标（[`tile_to_world`] 的逆投影）。
///
/// 用于鼠标/指针拾取。边界处按最近的菱形中心取整；调用方仍需用
/// `ArenaBounds` / `VoxelWorld` 校验结果是否合法。
pub fn world_to_tile(world: Vec2) -> TilePos {
    let half_w = ISO_TILE_W * 0.5;
    let half_h = ISO_TILE_H * 0.5;
    let u = world.x / half_w; // x - y
    let v = -world.y / half_h; // x + y
    TilePos::new(
        ((u + v) * 0.5).round() as i32,
        ((v - u) * 0.5).round() as i32,
    )
}

#[cfg(test)]
mod tests {
    #[test]
    fn iso_projection_round_trips_and_orders_depth() {
        use crate::{ISO_TILE_H, ISO_TILE_W, tile_to_world, world_to_tile};
        use bevy::prelude::Vec2;
        use spatial::TilePos;

        for tile in [
            TilePos::new(0, 0),
            TilePos::new(1, 0),
            TilePos::new(0, 1),
            TilePos::new(5, 3),
            TilePos::new(-2, 4),
        ] {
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
}
