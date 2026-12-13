//! 点击移动的路径预览数据。

use bevy::prelude::*;
use spatial::TilePos;

/// 路径预览（白色点 / 红叉的数据源）：光标预览或执行中剩余路径。
///
/// **只读投影**：`app-sim` 的 `update_path_preview` 每帧写，`app-render` 只读画点；
/// 两边都不把它当玩法状态（真正移动仍是 `MoveRequest` / `PathFollow`）。
///
/// 四种状态，渲染层据此决定画什么：
/// - 空预览：瞄准、玩家缺失/死亡、无光标、面板激活、指针在 HUD 上 →
///   `target = None`、`reachable = false`；
/// - 可达（光标）：`tiles` 非空、`target = Some(光标格)`、`reachable = true` → 画白色点；
/// - 不可达（光标）：`tiles` 空、`target = Some(光标格)`、`reachable = false` → 光标格画红叉；
/// - 执行中：`tiles` = `PathFollow` 的剩余格（每走一格少一个）、`target = None`、
///   `reachable = false` → 只画白色点，不叠红叉。
#[derive(Resource, Debug, Default, Clone)]
pub struct PathPreview {
    /// 光标预览是"下一格到光标格"的 4 邻路径（不含玩家当前格，末格是光标格）；
    /// 执行中是 `PathFollow` 还没走到的剩余格。
    pub tiles: Vec<TilePos>,
    /// 当前光标格；不可达时仍保留，供渲染层在目标格画红叉；清空时为 `None`。
    pub target: Option<TilePos>,
    /// 有可走路径为 `true`（即 `tiles` 非空）；有光标但无路为 `false`。
    pub reachable: bool,
}
