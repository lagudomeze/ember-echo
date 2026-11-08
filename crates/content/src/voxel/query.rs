//! 体素只读查询：`line_of_sight` / `cover_at` / `voxel_at`。
//!
//! 战斗层只调这三个查询（外加 [`VoxelWorld::damage_voxel`] 由破坏系统调用），
//! 不认识任何体素 enum：`VoxelMaterialClass` 只作为格子数据被保存/搬运，从不在这里 `match`。
//!
//! [`VoxelWorld`] 是一个 [`Resource`]：`voxel/systems.rs` 在资产加载完成后把
//! `Assets<VoxelAsset>` 里的格子一次性 `install` 进来；无头测试也可以直接构造并 `install`。

use std::collections::BTreeMap;

use bevy::prelude::*;
use prototype::spatial::{TilePos, line_of_sight};

use crate::voxel::loader::{VoxelAsset, VoxelMaterial, VoxelMaterialClass};

/// 体素格的碰撞 / 遮挡查询结果（普通数据 struct，**不是组件**）。
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct VoxelCollider {
    /// 是否占据整格体积（阻挡移动）。
    pub solid: bool,
    /// 是否遮挡视线 / 投射物。
    pub occluder: bool,
    /// 掩体值 `0.0..=1.0`（伤害结算用）。
    pub cover: f32,
}

/// 运行时格子状态（`VoxelWorld` 内部单元；普通数据 struct，**不是组件**）。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct VoxelCell {
    /// 材质分类（领域私有 enum，只存不 match）。
    pub material_class: VoxelMaterialClass,
    /// 是否遮挡视线 / 投射物。
    pub occluder: bool,
    /// 掩体值 `0.0..=1.0`。
    pub cover: f32,
    /// 是否实体整格。
    pub solid: bool,
    /// 结构值；`<= 0` 表示不可破坏。
    pub structure_hp: i32,
    /// 是否已被破坏（破坏后保留在表里，查询视为空气）。
    pub destroyed: bool,
}

impl VoxelCell {
    /// 由材质定义构造运行时格子；`hp_override` 来自 volume 的 `destructible.hp`。
    pub(crate) fn from_material(material: &VoxelMaterial, hp_override: Option<i32>) -> Self {
        Self {
            material_class: material.class,
            occluder: material.occluder,
            cover: material.cover,
            solid: material.class.is_solid(),
            structure_hp: hp_override.unwrap_or(material.structure_hp),
            destroyed: false,
        }
    }

    /// 这个格子现在还算数吗（存在且未破坏）。
    pub const fn is_alive(&self) -> bool {
        !self.destroyed
    }
}

/// 运行时体素世界（[`Resource`]）：保存所有已装载 chunk / volume 的格子。
#[derive(Resource, Debug, Clone, Default)]
pub struct VoxelWorld {
    /// 世界坐标 → 格子。`BTreeMap` 保证遍历顺序确定（测试/回放友好）。
    cells: BTreeMap<TilePos, VoxelCell>,
}

impl VoxelWorld {
    /// 空格子世界。
    pub fn new() -> Self {
        Self::default()
    }

    /// 已装载的格子数（含已破坏、尚未从表里移除的格子）。
    pub fn len(&self) -> usize {
        self.cells.len()
    }

    /// 是否没有任何格子。
    pub fn is_empty(&self) -> bool {
        self.cells.is_empty()
    }

    /// 取某个格子的原始状态（含已破坏的格子）。
    pub fn cell(&self, pos: TilePos) -> Option<&VoxelCell> {
        self.cells.get(&pos)
    }

    /// 遍历所有格子（顺序按 `TilePos` 排序，确定）。
    pub fn cells(&self) -> impl Iterator<Item = (&TilePos, &VoxelCell)> {
        self.cells.iter()
    }

    /// 装载一个体素资产，返回写入的格子数。
    ///
    /// - `cells[].pos` / `volumes[].origin` 都是相对 `asset.origin` 的局部坐标；
    /// - volume 的 `destructible.hp` 覆盖材质结构值；
    /// - **幂等**：同一资产重复 install 是"同样的坐标写同样的值"，`len()` 不变
    ///   （但会重置 `destroyed`——运行时破坏状态不要依赖重复 install 保留）。
    pub fn install(&mut self, asset: &VoxelAsset) -> usize {
        let mut written = 0;

        for cell in &asset.cells {
            let Some(material) = asset.material(&cell.material) else {
                continue;
            };
            let pos = TilePos::new(asset.origin[0] + cell.pos[0], asset.origin[1] + cell.pos[1]);
            self.cells
                .insert(pos, VoxelCell::from_material(material, None));
            written += 1;
        }

        for volume in &asset.volumes {
            let Some(material) = asset.material(&volume.material) else {
                continue;
            };
            let hp_override = volume.destructible.map(|destructible| destructible.hp);
            for dy in 0..volume.size[1] as i32 {
                for dx in 0..volume.size[0] as i32 {
                    let pos = TilePos::new(
                        asset.origin[0] + volume.origin[0] + dx,
                        asset.origin[1] + volume.origin[1] + dy,
                    );
                    self.cells
                        .insert(pos, VoxelCell::from_material(material, hp_override));
                    written += 1;
                }
            }
        }

        written
    }

    /// 清空整个体素世界（换场景用）。
    pub fn clear(&mut self) {
        self.cells.clear();
    }

    /// 视线判定（复用 `prototype::spatial::line_of_sight`：Bresenham，起点终点不参与遮挡）。
    ///
    /// 只有"存在且未破坏且材质 `occluder`"的格子才挡视线。
    pub fn line_of_sight(&self, from: TilePos, to: TilePos) -> bool {
        line_of_sight(from, to, |pos| self.occludes(pos))
    }

    /// 是否可走：空格/已破坏可走；`solid` 或液体都挡移动（水在 M1 不可站立）。
    ///
    /// 材质分类的解释留在体素领域内；战斗/移动层只调这个方法。
    pub fn is_walkable(&self, pos: TilePos) -> bool {
        self.alive(pos)
            .is_none_or(|cell| !cell.solid && cell.material_class != VoxelMaterialClass::Liquid)
    }

    /// 某格提供的掩体值；空格/已破坏 = `0.0`。
    pub fn cover_at(&self, pos: TilePos) -> f32 {
        self.alive(pos).map_or(0.0, |cell| cell.cover)
    }

    /// 某格的碰撞/遮挡查询结果；空格/已破坏 = `None`。
    pub fn voxel_at(&self, pos: TilePos) -> Option<VoxelCollider> {
        self.alive(pos).map(|cell| VoxelCollider {
            solid: cell.solid,
            occluder: cell.occluder,
            cover: cell.cover,
        })
    }

    /// 对某格造成结构伤害：扣 `structure_hp`，归零则 `destroyed = true`。
    ///
    /// 返回值 = **本次是否把它打碎**（未命中/不可破坏/仍存活都返回 false）。
    /// `structure_hp <= 0` 的材质（水/空气）不可破坏；负数 `amount` 按 0 处理。
    pub fn damage_voxel(&mut self, pos: TilePos, amount: i32) -> bool {
        let Some(cell) = self.cells.get_mut(&pos) else {
            return false;
        };
        if cell.destroyed || cell.structure_hp <= 0 {
            return false;
        }
        cell.structure_hp -= amount.max(0);
        if cell.structure_hp <= 0 {
            cell.structure_hp = 0;
            cell.destroyed = true;
            true
        } else {
            false
        }
    }

    /// 存在且未破坏的格子。
    fn alive(&self, pos: TilePos) -> Option<&VoxelCell> {
        self.cells.get(&pos).filter(|cell| cell.is_alive())
    }

    /// 该格是否挡视线。
    fn occludes(&self, pos: TilePos) -> bool {
        self.alive(pos).is_some_and(|cell| cell.occluder)
    }
}
