//! `CraftingPlugin`：制造领域的 App 装配点。
//!
//! 规则与校验仍在 [`crate::systems`]；这里只把消息注册与 `FixedUpdate` 系统链收进一个入口，
//! 让组合根不必知道制造内部的系统名。

use bevy::asset::Assets;
use bevy::prelude::*;

use crate::loader::RecipeAsset;
use crate::systems::{add_crafting_messages, add_crafting_systems_to_fixed_update};

/// 制造领域插件。
///
/// 前置：资产 loader 由内容层注册；本插件只初始化系统直接读取的 `Assets<RecipeAsset>` 存储。
#[derive(Default)]
pub struct CraftingPlugin;

impl Plugin for CraftingPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Assets<RecipeAsset>>();
        add_crafting_messages(app);
        add_crafting_systems_to_fixed_update(app);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 插件 smoke test：空世界连跑两帧不 panic（缺资源/查询冲突只在首帧暴露）。
    #[test]
    fn plugin_runs_two_updates() {
        let mut app = App::new();
        app.add_plugins(MinimalPlugins);
        app.add_plugins(CraftingPlugin);
        app.update();
        app.update();
    }
}
