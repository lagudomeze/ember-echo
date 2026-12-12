//! 格子空间机制（机制层 crate，无游戏内容）。
//!
//! 空间的唯一职责是**回答查询**，不是物理碰撞：
//!
//! | 问题 | 函数 |
//! |---|---|
//! | 谁在里面 | [`Shape::contains`] + 遍历单位 |
//! | 看得见吗 | [`line_of_sight`] |
//! | 多远 | [`manhattan`] / [`chebyshev`] |
//! | 怎么走 | [`path::find_path_4`] |
//! | 占了吗 | 由游戏层规则决定（一格一单位） |
//!
//! 没有连续碰撞检测，没有 z 轴。高差是格的属性，不是空间维度。
//!
//! 只依赖 `bevy_ecs`（[`Footprint`] 是组件）；不 import 任何领域 crate。

pub mod path;

use bevy_ecs::component::Component;

/// 格子坐标（整数）。8 方向移动。
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct TilePos {
    pub x: i32,
    pub y: i32,
}

impl TilePos {
    pub const fn new(x: i32, y: i32) -> Self {
        Self { x, y }
    }

    pub fn offset(self, dx: i32, dy: i32) -> Self {
        Self::new(self.x + dx, self.y + dy)
    }

    /// 8 邻格（顺序固定：从正上方开始顺时针）。
    pub fn neighbors8(self) -> [TilePos; 8] {
        const DIRS: [(i32, i32); 8] = [
            (0, -1),
            (1, -1),
            (1, 0),
            (1, 1),
            (0, 1),
            (-1, 1),
            (-1, 0),
            (-1, -1),
        ];
        DIRS.map(|(dx, dy)| self.offset(dx, dy))
    }
}

/// 曼哈顿距离（4 方向移动用）。
pub fn manhattan(a: TilePos, b: TilePos) -> u32 {
    a.x.abs_diff(b.x) + a.y.abs_diff(b.y)
}

/// 切比雪夫距离（8 方向移动用；也用于"圆形"的近似）。
pub fn chebyshev(a: TilePos, b: TilePos) -> u32 {
    a.x.abs_diff(b.x).max(a.y.abs_diff(b.y))
}

/// 形状：以某个原点展开的一块区域。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shape {
    /// 单格。
    Point,
    /// 圆形（用平方距离判定，半径为格数）。
    Circle(u32),
    /// 线形：从原点向 +x 方向延伸 `len` 格，宽度 `width`（±width 行）。
    Line { len: u32, width: u32 },
    /// 矩形：从原点向 +x / +y 展开。
    Rect { w: u32, h: u32 },
}

impl Shape {
    /// 判断某格是否落在形状内。
    pub fn contains(self, origin: TilePos, target: TilePos) -> bool {
        let dx = target.x - origin.x;
        let dy = target.y - origin.y;
        match self {
            Shape::Point => dx == 0 && dy == 0,
            Shape::Circle(radius) => {
                let r = radius as i64;
                let (dx, dy) = (dx as i64, dy as i64);
                dx * dx + dy * dy <= r * r
            }
            Shape::Line { len, width } => {
                dx >= 0 && (dx as u32) < len && dy.unsigned_abs() <= width
            }
            Shape::Rect { w, h } => dx >= 0 && dy >= 0 && (dx as u32) < w && (dy as u32) < h,
        }
    }

    /// 展开成格列表（顺序固定：按 y 再按 x）。
    pub fn cells(self, origin: TilePos) -> Vec<TilePos> {
        let radius = match self {
            Shape::Point => 0,
            Shape::Circle(r) => r,
            Shape::Line { len, width } => len.max(width),
            Shape::Rect { w, h } => w.max(h),
        } as i32;

        let mut out = Vec::new();
        for dy in -radius..=radius {
            for dx in -radius..=radius {
                let p = origin.offset(dx, dy);
                if self.contains(origin, p) {
                    out.push(p);
                }
            }
        }
        out
    }
}

/// 一个实体占的空间：位置 + 形状。
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub struct Footprint {
    pub origin: TilePos,
    pub shape: Shape,
}

impl Footprint {
    pub const fn single(origin: TilePos) -> Self {
        Self {
            origin,
            shape: Shape::Point,
        }
    }

    pub const fn new(origin: TilePos, shape: Shape) -> Self {
        Self { origin, shape }
    }

    pub fn contains(&self, target: TilePos) -> bool {
        self.shape.contains(self.origin, target)
    }
}

/// 视线判定（Bresenham）。
///
/// `blocked` 判断某格是否阻挡；起点与终点不参与判定
/// （终点被墙占据时仍然"看得见那面墙"）。
pub fn line_of_sight(from: TilePos, to: TilePos, blocked: impl Fn(TilePos) -> bool) -> bool {
    let (mut x, mut y) = (from.x, from.y);
    let (x1, y1) = (to.x, to.y);

    let dx = (x1 - x).abs();
    let dy = -(y1 - y).abs();
    let sx = if x < x1 { 1 } else { -1 };
    let sy = if y < y1 { 1 } else { -1 };
    let mut err = dx + dy;

    loop {
        if x == x1 && y == y1 {
            return true;
        }
        if !(x == from.x && y == from.y) && blocked(TilePos::new(x, y)) {
            return false;
        }
        let e2 = 2 * err;
        if e2 >= dy {
            err += dy;
            x += sx;
        }
        if e2 <= dx {
            err += dx;
            y += sy;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn point_contains_only_origin() {
        let o = TilePos::new(3, 3);
        assert!(Shape::Point.contains(o, o));
        assert!(!Shape::Point.contains(o, TilePos::new(4, 3)));
    }

    #[test]
    fn circle_is_euclidean_squared() {
        let o = TilePos::new(0, 0);
        let c = Shape::Circle(2);
        assert!(c.contains(o, TilePos::new(2, 0)));
        assert!(c.contains(o, TilePos::new(1, 1)));
        assert!(!c.contains(o, TilePos::new(2, 2)), "2,2 距离平方为 8 > 4");
    }

    #[test]
    fn line_extends_along_positive_x() {
        let o = TilePos::new(0, 0);
        let shape = Shape::Line { len: 3, width: 0 };
        assert!(shape.contains(o, TilePos::new(0, 0)));
        assert!(shape.contains(o, TilePos::new(2, 0)));
        assert!(!shape.contains(o, TilePos::new(3, 0)));
        assert!(!shape.contains(o, TilePos::new(-1, 0)));
        assert!(!shape.contains(o, TilePos::new(0, 1)));
    }

    #[test]
    fn cells_are_deterministic_order() {
        let o = TilePos::new(0, 0);
        let cells = Shape::Rect { w: 2, h: 2 }.cells(o);
        assert_eq!(
            cells,
            vec![
                TilePos::new(0, 0),
                TilePos::new(1, 0),
                TilePos::new(0, 1),
                TilePos::new(1, 1),
            ]
        );
    }

    #[test]
    fn los_blocked_by_wall() {
        let from = TilePos::new(0, 0);
        let to = TilePos::new(4, 0);
        // 没有阻挡
        assert!(line_of_sight(from, to, |_| false));
        // 中间有墙
        assert!(!line_of_sight(from, to, |p| p == TilePos::new(2, 0)));
        // 终点是墙，仍然看得见
        assert!(line_of_sight(from, to, |p| p == to));
        // 起点自身不被判定
        assert!(line_of_sight(from, to, |p| p == from));
    }

    #[test]
    fn neighbors_are_eight_and_ordered() {
        let n = TilePos::new(0, 0).neighbors8();
        assert_eq!(n[0], TilePos::new(0, -1));
        assert_eq!(n[2], TilePos::new(1, 0));
        assert_eq!(n[4], TilePos::new(0, 1));
        assert_eq!(n[6], TilePos::new(-1, 0));
    }
}
