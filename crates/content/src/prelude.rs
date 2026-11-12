//! 常用导出：内容层资产、运行时组件、系统脚手架。
//!
//! 领域内部的私有 enum 不在这里导出——引用方只该看到 `Handle<T>` 和组件。

pub use crate::asset::{
    MergeIntoEntity, ai_path, component_scene, damage_path, effect_path, insert_component,
    npc_path, object_path, recipe_path, talent_path, voxel_path, workbench_path,
};
pub use crate::combat::cast::{CastPhase, CastRequest, CastStarted, CastState};
pub use crate::combat::interrupt::{InterruptClass, InterruptEvent};
pub use crate::combat::react::{CounterEvent, ReactChoice, ReactKind, ReactWindow};
pub use crate::combat::systems::{
    ApplyEffect, ContentSet, DamageApplied, DamageEvent, build_schedule, build_world, step, step_n,
};
pub use crate::combat::talent_instance::{
    CooldownRemaining, ReactReady, TalentLevel, TalentLevelUp, TalentList, TalentLoadout, TalentOf,
    TalentSource, spawn_talent_instance,
};
pub use crate::components::*;
pub use crate::crafting::components::{CraftingJob, Inventory, ItemStack, KnownRecipes, Workbench};
pub use crate::crafting::loader::{RecipeAsset, RecipeKind, WorkbenchAsset, WorkbenchKind};
pub use crate::loaders::ai_loader::AiProfileAsset;
pub use crate::loaders::damage_loader::DamageTypeAsset;
pub use crate::loaders::effect_loader::EffectAsset;
pub use crate::loaders::object_loader::ObjectAsset;
pub use crate::loaders::talent_loader::{
    RequiresChain, TalentApplies, TalentCooldown, TalentCost, TalentDamage, TalentId,
    TalentKindComp, TalentLevelsComp, TalentName, TalentProjectile, TalentReact, TalentTargeting,
    TalentTiming, TalentVariants,
};
pub use crate::plugin::ContentPlugin;
pub use crate::voxel::loader::VoxelAsset;
pub use crate::voxel::query::{VoxelCollider, VoxelWorld};
pub use crate::voxel::systems::VoxelSource;
