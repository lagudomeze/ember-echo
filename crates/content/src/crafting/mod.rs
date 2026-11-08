//! 制造领域：独立 loader + 独立系统，战斗零感知。
//!
//! - 资产：`data/crafting/recipes/{id}.recipe.scn.json`、
//!   `data/crafting/workbenches/{id}.workbench.scn.json`（契约 §2.8）
//! - 组件：[`Inventory`] / [`KnownRecipes`] / [`Workbench`] / [`CraftingJob`]（契约 §3）
//! - 系统链：[`craft_start_system`] → [`craft_progress_system`] → [`recipe_unlock_system`]
//! - 消息：`CraftRequest` / `CraftCompleted` / `CraftFailed` / `RecipeUnlock`（只观测）
//!
//! 接线（`plugin.rs`，由 Lead 统一做）：
//! ```ignore
//! app.init_asset::<RecipeAsset>().register_asset_loader(RecipeLoader)
//!    .init_asset::<WorkbenchAsset>().register_asset_loader(WorkbenchLoader);
//! crafting::add_crafting_messages(app);
//! crafting::add_crafting_systems_to_fixed_update(app);
//! ```

pub mod components;
pub mod loader;
pub mod systems;

pub use components::{CraftingJob, Inventory, ItemStack, KnownRecipes, Workbench};
pub use loader::{
    IngredientSlot, RecipeAsset, RecipeByproduct, RecipeInput, RecipeKind, RecipeLoader,
    RecipeOutput, RecipeSkill, WorkbenchAsset, WorkbenchKind, WorkbenchLoader, object_path,
};
pub use systems::{
    CraftCompleted, CraftFailReason, CraftFailed, CraftRequest, CraftingSet, RecipeUnlock,
    add_crafting_messages, add_crafting_systems, add_crafting_systems_to_fixed_update,
    craft_progress_system, craft_start_system, init_crafting_messages, recipe_unlock_system,
};
