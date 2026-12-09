//! `ContentPlugin`：内容组合根——只负责资产注册与领域插件装配。
//!
//! 做三件事：
//! 1. 校验宿主前置（`AssetPlugin`；NPC 场景需要 `ScenePlugin`）；
//! 2. 注册全部领域的资产类型 + loader（复合扩展名一一对应）；
//! 3. 装配领域插件：`VoxelPlugin`、[`combat_rules::CombatRulesPlugin`]、
//!    [`crafting::CraftingPlugin`]。
//!
//! 战斗规则的资源、消息与系统顺序由 `combat-rules` 自己的插件维护，本文件不再重复。
//!
//! 前置：宿主 App 需先加 `AssetPlugin`（`DefaultPlugins` 自带）。若要生成 NPC 场景实体，
//! 还需要 `ScenePlugin`——本插件会在检测到 `AssetPlugin` 且未加 `ScenePlugin` 时自动补上。
//!
//! 数据根目录约定为仓库根 `data/`；测试里用
//! `AssetPlugin { file_path: <仓库根>/data 绝对路径, ..default() }`。

use bevy::asset::AssetPlugin;
use bevy::prelude::*;
use bevy::scene::ScenePlugin;

use crate::loaders::npc_loader::NpcSceneLoader;
use combat_rules::CombatRulesPlugin;
use content_data::loaders::ai_loader::{AiLoader, AiProfileAsset};
use content_data::loaders::challenge_loader::{ChallengeAsset, ChallengeLoader};
use content_data::loaders::damage_loader::{DamageLoader, DamageTypeAsset};
use content_data::loaders::effect_loader::{EffectAsset, EffectLoader};
use content_data::loaders::event_loader::{EventAsset, EventLoader};
use content_data::loaders::object_loader::{ObjectAsset, ObjectLoader};
use content_data::loaders::scenario_loader::{ScenarioAsset, ScenarioLoader};
use content_data::loaders::surface_loader::{SurfaceAsset, SurfaceLoader};
use content_data::loaders::variant_loader::{VariantAsset, VariantLoader};
use crafting::CraftingPlugin;
use crafting::loader::{RecipeAsset, RecipeLoader, WorkbenchAsset, WorkbenchLoader};
use talent::TalentLoader;
use voxel::VoxelPlugin;

/// 配置化内容层插件。
#[derive(Default)]
pub struct ContentPlugin;

impl Plugin for ContentPlugin {
    fn build(&self, app: &mut App) {
        if !app.is_plugin_added::<AssetPlugin>() {
            warn!(
                "ContentPlugin 需要 AssetPlugin（通常在 DefaultPlugins 里）；\
                 资产 loader 注册可能失败。"
            );
            return;
        }

        // NPC 场景实体需要 ScenePlugin（ScenePatch / ScenePatchInstance / resolve 系统）。
        if !app.is_plugin_added::<ScenePlugin>() {
            warn!(
                "ContentPlugin 已注册 NPC 场景 loader，但宿主未加 ScenePlugin；\
                 需要生成 NPC 实体时请把 ScenePlugin 加在 ContentPlugin 之前。"
            );
        }

        // 体素是独立领域 crate：资产类型 + loader + 系统都由它自己的 Plugin 装配。
        app.add_plugins(VoxelPlugin);

        // 1. 资产类型 + loader（一个领域一个 loader，互不抢扩展名）。
        // 天赋 loader 产出 `ScenePatch`（类型由 ScenePlugin 初始化），定义实体在加载后生成。
        app.register_asset_loader(TalentLoader)
            .init_asset::<VariantAsset>()
            .register_asset_loader(VariantLoader)
            .init_asset::<EffectAsset>()
            .register_asset_loader(EffectLoader)
            .init_asset::<DamageTypeAsset>()
            .register_asset_loader(DamageLoader)
            .init_asset::<ObjectAsset>()
            .register_asset_loader(ObjectLoader)
            .init_asset::<AiProfileAsset>()
            .register_asset_loader(AiLoader)
            // 场景配置（地图 + 出生点 + 波次）：纯数据，由 app-sim 的 ArenaPlugin 消费。
            .init_asset::<ChallengeAsset>()
            .register_asset_loader(ChallengeLoader)
            .init_asset::<EventAsset>()
            .register_asset_loader(EventLoader)
            .init_asset::<ScenarioAsset>()
            .register_asset_loader(ScenarioLoader)
            .init_asset::<SurfaceAsset>()
            .register_asset_loader(SurfaceLoader)
            .init_asset::<RecipeAsset>()
            .register_asset_loader(RecipeLoader)
            .init_asset::<WorkbenchAsset>()
            .register_asset_loader(WorkbenchLoader)
            .register_asset_loader(NpcSceneLoader);

        // 战斗规则运行时（资源/消息/FixedUpdate 系统链）由领域 crate 自己的插件装配。
        app.add_plugins(CombatRulesPlugin);
        // 制造（消息 + 系统链）同样由领域插件装配。
        app.add_plugins(CraftingPlugin);
    }
}
