//! 格子寻路：4 邻 BFS 最短路径。
//!
//! 只回答"从 A 到 B 怎么走最短"，不移动、不结算、不查世界：
//! 边界、体素、单位占用全部由调用方的 `walkable` 闭包决定。
//! 用 4 邻而非 8 邻，对齐"一步走一格、对角线收敛到主轴"的移动语义。

use std::collections::{HashMap, HashSet, VecDeque};

use crate::TilePos;

/// 4 邻偏移，顺序固定：北、东、南、西。
///
/// 顺序参与 BFS 出队顺序，是"同输入同路径"的一部分，不要随意重排。
const NEIGHBORS4: [(i32, i32); 4] = [(0, -1), (1, 0), (0, 1), (-1, 0)];

/// 4 邻 BFS 最短路径（只计算，不执行移动）。
///
/// 是否可走由 `walkable` 回答；本函数不查边界、体素或单位占用，
/// 因此可以用于任何地图（含负坐标）。
///
/// # 返回
///
/// - 不含 `start`、含 `goal` 的格子序列；`start == goal` 返回 `Some(vec![])`。
/// - 起点或终点不可走、无可达路径、或最短路径超过 `max_steps` 步时返回 `None`。
///
/// 路径上每一格（含 `goal`）都满足 `walkable`；邻居按 北/东/南/西 顺序展开，
/// 相同输入总是得到相同路径。
///
/// 复杂度：时间与内存都是 O(可达格数)，最坏为 `max_steps` 步内的全部格子
/// （约 `(2 * max_steps + 1)^2`），不会遍历整张地图。
pub fn find_path_4(
    start: TilePos,
    goal: TilePos,
    max_steps: u32,
    walkable: impl Fn(TilePos) -> bool,
) -> Option<Vec<TilePos>> {
    if !walkable(start) || !walkable(goal) {
        return None;
    }
    if start == goal {
        return Some(Vec::new());
    }

    // 4 邻每走一步最多让曼哈顿距离减 1；下界都超了就不必搜。
    // 用 u64 相加，避免极端坐标下 u32 溢出。
    let lower_bound = u64::from(start.x.abs_diff(goal.x)) + u64::from(start.y.abs_diff(goal.y));
    if lower_bound > u64::from(max_steps) {
        return None;
    }

    let mut visited: HashSet<TilePos> = HashSet::new();
    visited.insert(start);
    let mut parents: HashMap<TilePos, TilePos> = HashMap::new();
    let mut queue: VecDeque<(TilePos, u32)> = VecDeque::new();
    queue.push_back((start, 0));

    while let Some((current, depth)) = queue.pop_front() {
        // 已到步数上限的格子只可能被当作终点，不该继续展开。
        if depth >= max_steps {
            continue;
        }
        for (dx, dy) in NEIGHBORS4 {
            let next = current.offset(dx, dy);
            // 先标记已访问再判可走：每个格子最多调用一次 walkable。
            if !visited.insert(next) || !walkable(next) {
                continue;
            }
            parents.insert(next, current);
            if next == goal {
                return reconstruct(&parents, start, goal);
            }
            queue.push_back((next, depth + 1));
        }
    }
    None
}

/// 从父指针回溯 `start -> goal`，结果不含 `start`。
///
/// 不变量：`goal` 入队前必已写入 `parents`，回溯一定会停在 `start`；
/// 这里用 `?` 兜底而不是 unwrap，真被破坏时返回 `None` 而不是 panic。
fn reconstruct(
    parents: &HashMap<TilePos, TilePos>,
    start: TilePos,
    goal: TilePos,
) -> Option<Vec<TilePos>> {
    let mut path = vec![goal];
    let mut current = goal;
    while current != start {
        let parent = *parents.get(&current)?;
        current = parent;
        if current != start {
            path.push(current);
        }
    }
    path.reverse();
    Some(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(x: i32, y: i32) -> TilePos {
        TilePos::new(x, y)
    }

    /// 用"阻挡格集合"包装 `walkable`，其余格子都可走。
    fn find(
        start: TilePos,
        goal: TilePos,
        max_steps: u32,
        blocked: &[TilePos],
    ) -> Option<Vec<TilePos>> {
        find_path_4(start, goal, max_steps, |tile| !blocked.contains(&tile))
    }

    #[test]
    fn straight_line_excludes_start_and_includes_goal() {
        let (start, goal) = (p(0, 0), p(3, 0));
        assert_eq!(
            find(start, goal, 8, &[]),
            Some(vec![p(1, 0), p(2, 0), p(3, 0)]),
            "直线 {start:?} -> {goal:?}"
        );
    }

    #[test]
    fn supports_negative_coordinates() {
        let (start, goal) = (p(-2, -1), p(-2, 1));
        assert_eq!(
            find(start, goal, 2, &[]),
            Some(vec![p(-2, 0), p(-2, 1)]),
            "负坐标 {start:?} -> {goal:?}"
        );
    }

    #[test]
    fn detours_around_blocked_tile() {
        let (start, goal, blocked) = (p(0, 0), p(2, 0), [p(1, 0)]);
        assert_eq!(
            find(start, goal, 8, &blocked),
            // 北侧邻居先于南侧展开，两条等长绕行里选北侧。
            Some(vec![p(0, -1), p(1, -1), p(2, -1), p(2, 0)]),
            "绕开 {blocked:?} 从 {start:?} 到 {goal:?}"
        );
    }

    #[test]
    fn enclosed_start_has_no_path() {
        let (start, goal) = (p(0, 0), p(3, 0));
        let blocked = [p(0, -1), p(1, 0), p(0, 1), p(-1, 0)];
        assert_eq!(
            find(start, goal, 16, &blocked),
            None,
            "起点 {start:?} 被 {blocked:?} 围死"
        );
    }

    #[test]
    fn blocked_goal_returns_none() {
        let (start, goal) = (p(0, 0), p(2, 0));
        assert_eq!(
            find(start, goal, 8, &[goal]),
            None,
            "终点 {goal:?} 被阻挡时不应返回路径"
        );
    }

    #[test]
    fn blocked_start_returns_none() {
        let start = p(0, 0);
        assert_eq!(
            find(start, p(2, 0), 8, &[start]),
            None,
            "起点 {start:?} 不可走时不应返回路径"
        );
    }

    #[test]
    fn start_equals_goal_returns_empty_path() {
        let start = p(4, -3);
        assert_eq!(
            find(start, start, 0, &[]),
            Some(vec![]),
            "起点=终点 {start:?} 应返回空路径"
        );
        assert_eq!(
            find(start, start, 8, &[start]),
            None,
            "起点=终点但不可走时按不可走处理"
        );
    }

    #[test]
    fn max_steps_truncates_long_paths() {
        let (start, goal) = (p(0, 0), p(5, 0));
        assert_eq!(
            find(start, goal, 4, &[]),
            None,
            "最短 5 步，超过 max_steps=4"
        );
        assert_eq!(
            find(start, goal, 5, &[]),
            Some(vec![p(1, 0), p(2, 0), p(3, 0), p(4, 0), p(5, 0)]),
            "max_steps=5 恰好够用"
        );
    }

    #[test]
    fn neighbor_order_is_north_east_south_west_and_repeatable() {
        let (start, goal) = (p(0, 0), p(1, 1));
        let first = find(start, goal, 8, &[]);
        let second = find(start, goal, 8, &[]);
        assert_eq!(
            first,
            Some(vec![p(1, 0), p(1, 1)]),
            "北/东/南/西顺序下应先向东再向南，实际 {first:?}"
        );
        assert_eq!(first, second, "同输入两次调用路径必须一致");
    }
}
