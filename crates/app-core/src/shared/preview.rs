//! 点击移动的路径预览数据。

use bevy::prelude::*;
use spatial::TilePos;

/// 光标所在格的可走路径（白色点预览的数据源）。
///
/// **只读投影**：`app-sim` 的 `update_path_preview` 每帧写，`app-render` 只读画点；
/// 两边都不把它当玩法状态（真正移动仍是 `MoveRequest` / `PathFollow`）。
///
/// 三种状态，渲染层据此决定画什么：
/// - 空预览：瞄准、玩家缺失/死亡、无光标、面板激活 → `target = None`、`reachable = false`；
/// - 可达：`tiles` 非空、`target = Some(光标格)`、`reachable = true` → 画白色点；
/// - 不可达：`tiles` 空、`target = Some(光标格)`、`reachable = false` → 光标格画红叉。
#[derive(Resource, Debug, Default, Clone)]
pub struct PathPreview {
    /// 玩家下一格到光标格的 4 邻路径（不含玩家当前格，末格是光标格）。
    pub tiles: Vec<TilePos>,
    /// 当前光标格；不可达时仍保留，供渲染层在目标格画红叉；清空时为 `None`。
    pub target: Option<TilePos>,
    /// 有可走路径为 `true`（即 `tiles` 非空）；有光标但无路为 `false`。
    pub reachable: bool,
}
