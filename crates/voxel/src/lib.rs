//! 体素领地：独立 loader + 独立查询，战斗层只消费查询结果。
//!
//! 分工：
//! - [`loader`]：`VoxelAsset` + `VoxelLoader`（`data/voxel/{id}.voxel.scn.json`，复合扩展名
//!   `voxel.scn.json`），材质/形状是**领域私有 enum**；
//! - [`query`]：[`VoxelWorld`]（[`Resource`]）与 [`VoxelCollider`]，对外只有
//!   `line_of_sight` / `cover_at` / `voxel_at` 三个查询；
//! - [`systems`]：[`VoxelSource`] → `VoxelWorld` 的一次性装载，以及体素受击/破坏观测消息。
//!
//! ## 硬边界
//!
//! 战斗/制造层**只允许**调用 `VoxelWorld::line_of_sight` / `cover_at` / `voxel_at`
//! （破坏走 `damage_voxel` 或 `VoxelDamageRequest`），不认识 [`loader::VoxelShape`] /
//! [`loader::VoxelMaterialClass`] 任何变体；本模块的任何文件也不引用
//! `DamageTypeAsset` / combat / crafting 类型。
//!
//! ## 装配顺序
//!
//! 组合根 `add_plugins(VoxelPlugin)` 即可：
//! 1. `init_asset::<VoxelAsset>()` + `register_asset_loader(VoxelLoader)`；
//! 2. `register_voxel_systems(app)`；
//! 3. 资产加载后把 handle 放进 `VoxelSource.handles` → 系统自动装入 `VoxelWorld`。

pub mod generator;
pub mod loader;
pub mod query;
pub mod systems;

pub use generator::{GeneratedArena, generate_arena};
pub use loader::{VoxelAsset, VoxelLoader};
pub use query::{VoxelCollider, VoxelWorld};
pub use systems::{
    VoxelDamageRequest, VoxelDamaged, VoxelDestroyed, VoxelSource, apply_voxel_damage,
    install_loaded_voxels, register_voxel_systems,
};

use bevy::asset::AssetApp;
use bevy::prelude::*;

/// 体素领域的组合入口：资产类型 + loader + 系统。
#[derive(Default)]
pub struct VoxelPlugin;

impl Plugin for VoxelPlugin {
    fn build(&self, app: &mut App) {
        app.init_asset::<VoxelAsset>()
            .register_asset_loader(VoxelLoader);
        register_voxel_systems(app);
    }
}
