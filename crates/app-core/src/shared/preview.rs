//! 点击移动的路径预览数据。

use bevy::prelude::*;
use spatial::TilePos;

/// 光标所在格的可走路径（白色点预览的数据源）。
///
/// **只读投影**：`app-sim` 的 `update_path_preview` 每帧写，`app-render` 只读画点；
/// 两边都不把它当玩法状态（真正移动仍是 `MoveRequest` / `PathFollow`）。
/// 空向量 = 不显示预览：瞄准、玩家缺失/死亡、无光标、面板激活、不可达都写空。
#[derive(Resource, Debug, Default, Clone)]
pub struct PathPreview {
    /// 玩家下一格到光标格的 4 邻路径（不含玩家当前格，末格是光标格）。
    pub tiles: Vec<TilePos>,
}
