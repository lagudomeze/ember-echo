//! 体素运行时系统：把已加载的 `Assets<VoxelAsset>` 一次性装进 [`VoxelWorld`]。
//!
//! ## 用法（Lead 在 `plugin.rs` 统一接线，或测试里直接调 [`register_voxel_systems`]）
//!
//! 1. `app.init_asset::<VoxelAsset>()` + `register_asset_loader(VoxelLoader)`（资产侧）；
//! 2. 调 [`register_voxel_systems`]：插入 `VoxelWorld` / `VoxelSource` 资源、注册观测消息、
//!    挂 [`install_loaded_voxels`] + [`apply_voxel_damage`]；
//! 3. 加载完成后把 handle 塞进 `VoxelSource { handles }`：
//!    ```ignore
//!    let handle: Handle<VoxelAsset> = asset_server.load("voxel/forest_floor.voxel.scn.json");
//!    app.world_mut().resource_mut::<VoxelSource>().handles.push(handle);
//!    ```
//! 4. [`install_loaded_voxels`] 等**所有** handle 都 `is_loaded_with_dependencies` 后一次性
//!    `install`，并清空 `VoxelSource.handles`（one-shot：同一批不会重复装）。之后再加载新资产
//!    就往 `handles` 里重新 push。
//!
//! 体素受击走消息：[`VoxelDamageRequest`] → [`VoxelWorld::damage_voxel`] →
//! [`VoxelDamaged`] / [`VoxelDestroyed`]（观测用，不承载因果）。
//! **本文件不引用 combat / crafting 的任何类型。**

use bevy::prelude::*;
use spatial::TilePos;

use crate::loader::VoxelAsset;
use crate::query::VoxelWorld;

/// 待安装的体素资产句柄。持有强 handle，同时防止资产加载完被回收。
#[derive(Resource, Debug, Clone, Default)]
pub struct VoxelSource {
    /// 要装进 [`VoxelWorld`] 的资产；装载成功后被系统清空。
    pub handles: Vec<Handle<VoxelAsset>>,
    /// 已装过的资产句柄（按加载顺序保留；渲染层取"当前地图"用，不参与装载）。
    pub installed: Vec<Handle<VoxelAsset>>,
}

/// 请求对某格体素造成结构伤害（战斗/环境系统写）。
#[derive(Message, Debug, Clone, Copy, PartialEq, Eq)]
pub struct VoxelDamageRequest {
    /// 世界格坐标。
    pub pos: TilePos,
    /// 结构伤害量（>=0）。
    pub amount: i32,
}

/// 观测消息：某格被扣了结构值（无论是否因此破坏）。
#[derive(Message, Debug, Clone, Copy, PartialEq, Eq)]
pub struct VoxelDamaged {
    /// 世界格坐标。
    pub pos: TilePos,
    /// 本次结构伤害量。
    pub amount: i32,
    /// 本次伤害之后剩余的结构值（破坏时为 0）。
    pub remaining_hp: i32,
}

/// 观测消息：某格被破坏（结构值归零）。
#[derive(Message, Debug, Clone, Copy, PartialEq, Eq)]
pub struct VoxelDestroyed {
    /// 世界格坐标。
    pub pos: TilePos,
}

/// 体素运行时接线：资源 + 消息 + 系统。
///
/// - 资源：[`VoxelWorld`]、[`VoxelSource`]
/// - 消息：[`VoxelDamageRequest`]、[`VoxelDamaged`]、[`VoxelDestroyed`]
/// - 系统：[`install_loaded_voxels`] → [`apply_voxel_damage`]（`Update`，链式保证同帧先装后打）
pub fn register_voxel_systems(app: &mut App) -> &mut App {
    app.init_resource::<VoxelWorld>()
        .init_resource::<VoxelSource>()
        .add_message::<VoxelDamageRequest>()
        .add_message::<VoxelDamaged>()
        .add_message::<VoxelDestroyed>()
        .add_systems(Update, (install_loaded_voxels, apply_voxel_damage).chain())
}

/// 资产 → 世界：所有待安装 handle 在 `Assets` 里就绪后一次性 `install` 并清空 `VoxelSource`。
///
/// 一次性语义：先 `mem::take` 再 install，所以同一批 handle 不会被装第二遍；
/// 资产加载失败（永远不 ready）时系统只是每帧空转检查，不 panic、不重复装。
pub fn install_loaded_voxels(
    mut source: ResMut<VoxelSource>,
    assets: Res<Assets<VoxelAsset>>,
    mut world: ResMut<VoxelWorld>,
) {
    if source.handles.is_empty() {
        return;
    }
    // 只看 `Assets` 里有没有：数据加载的资产加载完成才出现；程序化地图直接 `add` 进
    // `Assets`，不经过 `AssetServer`（也不能要求它"已加载"）。
    if !source
        .handles
        .iter()
        .all(|handle| assets.get(handle).is_some())
    {
        return;
    }

    let handles = std::mem::take(&mut source.handles);
    source.installed = handles.clone();
    for handle in handles {
        if let Some(asset) = assets.get(&handle) {
            world.install(asset);
            // 保留历史供渲染层取当前地图（`handles` 会被清空，不能只靠它）。
            source.installed.push(handle.clone());
        }
    }
}

/// 体素受击：`VoxelDamageRequest` → [`VoxelWorld::damage_voxel`] + 观测消息。
pub fn apply_voxel_damage(
    mut requests: MessageReader<VoxelDamageRequest>,
    mut damaged: MessageWriter<VoxelDamaged>,
    mut destroyed: MessageWriter<VoxelDestroyed>,
    mut world: ResMut<VoxelWorld>,
) {
    for request in requests.read().copied() {
        // 只对"存在、未破坏、可破坏"的格子回应；空格/水等不可破坏材质直接忽略。
        let alive = world
            .cell(request.pos)
            .is_some_and(|cell| cell.is_alive() && cell.structure_hp > 0);
        if !alive {
            continue;
        }

        let broke = world.damage_voxel(request.pos, request.amount);
        let remaining_hp = world.cell(request.pos).map_or(0, |cell| cell.structure_hp);
        damaged.write(VoxelDamaged {
            pos: request.pos,
            amount: request.amount,
            remaining_hp,
        });
        if broke {
            destroyed.write(VoxelDestroyed { pos: request.pos });
        }
    }
}

#[cfg(test)]
mod tests {
    use bevy::prelude::{App, Assets, MinimalPlugins};

    use super::*;
    use crate::loader::{VoxelAsset, VoxelCellSpec, VoxelShape};

    fn tiny_asset() -> VoxelAsset {
        VoxelAsset {
            id: "tiny".to_string(),
            shape: VoxelShape::Chunk,
            origin: [0, 0],
            size: [2, 2],
            materials: Default::default(),
            cells: vec![VoxelCellSpec {
                pos: [0, 0],
                material: "grass".to_string(),
            }],
            volumes: Vec::new(),
        }
    }

    #[test]
    fn installed_handles_survive_drain_for_renderer() {
        let mut app = App::new();
        app.add_plugins(MinimalPlugins)
            .init_resource::<VoxelWorld>()
            .init_resource::<VoxelSource>();
        let mut assets = Assets::<VoxelAsset>::default();
        let handle = assets.add(tiny_asset());
        app.insert_resource(assets);
        app.world_mut()
            .resource_mut::<VoxelSource>()
            .handles
            .push(handle.clone());

        app.add_systems(Update, install_loaded_voxels);
        app.update();

        let source = app.world().resource::<VoxelSource>();
        assert!(source.handles.is_empty(), "待装队列应清空");
        assert_eq!(
            source.installed.last(),
            Some(&handle),
            "已装句柄要留给渲染层取当前地图"
        );
    }
}
