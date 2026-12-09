//! 制造领域：配方 / 工作台资产、背包与制造系统。
//!
//! - [`loader`]：`data/recipes/{id}.recipe.scn.json`、`data/workbenches/{id}.workbench.scn.json`
//!   的资产类型与 loader（配方/工作台是领域私有 enum，只在本 crate 被 `match`）；
//! - [`components`]：运行时组件（`Inventory` / `CraftingJob` / `Workbench` / `KnownRecipes`）；
//! - [`systems`]：制造请求 → 校验（等级/材料/工位）→ 扣料 → 产出，独立 `CraftingSet`。
//!
//! 装配入口是 [`CraftingPlugin`]；裸 `World + Schedule` 测试仍可直接用 [`systems`] 的辅助函数。
//!
//! 依赖方向：`combat`（等级标量）+ `content-data`（物品/对象资产）+ `content-asset`（JSON 工具）。
//! 不依赖 `content` 组合根。

pub mod components;
pub mod loader;
mod plugin;
pub mod systems;

pub use components::{CraftingJob, Inventory, ItemStack, KnownRecipes, Workbench};
pub use loader::{
    IngredientSlot, RecipeAsset, RecipeByproduct, RecipeInput, RecipeKind, RecipeLoader,
    RecipeOutput, RecipeSkill, WorkbenchAsset, WorkbenchKind, WorkbenchLoader, object_path,
};
pub use plugin::CraftingPlugin;
pub use systems::{
    CraftCompleted, CraftFailReason, CraftFailed, CraftRequest, CraftingSet, RecipeUnlock,
    add_crafting_messages, add_crafting_systems, add_crafting_systems_to_fixed_update,
    craft_progress_system, craft_start_system, init_crafting_messages, recipe_unlock_system,
};
