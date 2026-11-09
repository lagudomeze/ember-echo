//! 制造运行时组件：`Inventory` / `KnownRecipes` / `Workbench` / `CraftingJob`。
//!
//! 契约 §3 的组件名与字段名固定，制造系统与其它领域只通过这些组件 + `Handle<ObjectAsset>`
//! 交界（不引用 combat / cast / 其它领域的 enum）。

use bevy::prelude::*;

use crate::crafting::loader::{RecipeAsset, WorkbenchAsset, WorkbenchKind};
use crate::loaders::object_loader::ObjectAsset;

// ---------------------------------------------------------------------------
// 背包
// ---------------------------------------------------------------------------

/// 一种物品在背包里的堆叠。比较 / 合并按 `Handle` 的 `AssetId` 走（`Handle: Eq + Hash`）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ItemStack {
    /// 物品对象句柄（材料、装备、消耗品都是 `ObjectAsset`）。
    pub object: Handle<ObjectAsset>,
    /// 数量（>= 1；0 的条目不应存在于背包里）。
    pub count: u32,
}

impl ItemStack {
    /// 新建一个堆叠；`count == 0` 会被夹到 1（背包里不存在空堆叠）。
    pub fn new(object: Handle<ObjectAsset>, count: u32) -> Self {
        Self {
            object,
            count: count.max(1),
        }
    }
}

/// 背包。材料数量一律整数（内容清单 §8.1），不用 `Value`。
#[derive(Component, Debug, Clone, Default)]
pub struct Inventory {
    pub items: Vec<ItemStack>,
}

impl Inventory {
    /// 空背包。
    pub fn new() -> Self {
        Self::default()
    }

    /// 直接按 `(handle, count)` 列表构造（测试 / 存档恢复用）。
    pub fn from_stacks(stacks: impl IntoIterator<Item = (Handle<ObjectAsset>, u32)>) -> Self {
        let mut inventory = Self::default();
        for (object, count) in stacks {
            inventory.add(object, count);
        }
        inventory
    }

    /// 某种物品的总数量。
    pub fn count_of(&self, object: &Handle<ObjectAsset>) -> u32 {
        self.items
            .iter()
            .filter(|stack| stack.object == *object)
            .map(|stack| stack.count)
            .sum()
    }

    /// 是否够 `count` 个。
    pub fn has(&self, object: &Handle<ObjectAsset>, count: u32) -> bool {
        self.count_of(object) >= count
    }

    /// 加物品（同句柄自动合并）；`count == 0` 是 no-op。
    pub fn add(&mut self, object: Handle<ObjectAsset>, count: u32) {
        if count == 0 {
            return;
        }
        if let Some(stack) = self.items.iter_mut().find(|stack| stack.object == object) {
            stack.count = stack.count.saturating_add(count);
            return;
        }
        self.items.push(ItemStack { object, count });
    }

    /// 扣物品：数量不够时**不改变背包**并返回 `false`；够则扣掉并清掉归零的堆叠。
    pub fn remove(&mut self, object: &Handle<ObjectAsset>, count: u32) -> bool {
        if count == 0 {
            return true;
        }
        if !self.has(object, count) {
            return false;
        }
        let mut remaining = count;
        self.items.retain_mut(|stack| {
            if remaining == 0 || stack.object != *object {
                return true;
            }
            let taken = stack.count.min(remaining);
            stack.count -= taken;
            remaining -= taken;
            stack.count > 0
        });
        true
    }

    /// 物品堆叠数（种类数）。
    pub fn len(&self) -> usize {
        self.items.len()
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }
}

// ---------------------------------------------------------------------------
// 已知配方
// ---------------------------------------------------------------------------

/// 已解锁配方。解锁是运行时/存档状态，**不写回** `.scn` 资产（契约 §5.1 反模式 2）。
#[derive(Component, Debug, Clone, Default)]
pub struct KnownRecipes {
    pub unlocked: Vec<Handle<RecipeAsset>>,
}

impl KnownRecipes {
    /// 是否已掌握该配方。
    pub fn knows(&self, recipe: &Handle<RecipeAsset>) -> bool {
        self.unlocked.iter().any(|known| known == recipe)
    }

    /// 解锁；返回 `true` = 本次新加入（重复解锁返回 `false`，天然去重）。
    pub fn unlock(&mut self, recipe: Handle<RecipeAsset>) -> bool {
        if self.knows(&recipe) {
            return false;
        }
        self.unlocked.push(recipe);
        true
    }

    pub fn len(&self) -> usize {
        self.unlocked.len()
    }

    pub fn is_empty(&self) -> bool {
        self.unlocked.is_empty()
    }
}

// ---------------------------------------------------------------------------
// 工作台
// ---------------------------------------------------------------------------

/// 工作台实体上的组件。`WorkbenchAsset` 的 `kind/tier` 在这里复制一份，
/// 制造系统不必读 `Assets`（仍只认句柄/组件）。
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub struct Workbench {
    pub kind: WorkbenchKind,
    pub tier: u8,
}

impl Workbench {
    pub const fn new(kind: WorkbenchKind, tier: u8) -> Self {
        Self { kind, tier }
    }

    /// 从工作台资产生成运行时组件（关卡/插件 spawn 工作台实体时用）。
    ///
    /// 系统链只读组件、不读 `Assets<WorkbenchAsset>`，所以这一步由上层接线做即可。
    pub fn from_asset(asset: &WorkbenchAsset) -> Self {
        Self {
            kind: asset.kind,
            tier: asset.tier,
        }
    }
}

// ---------------------------------------------------------------------------
// 制造任务
// ---------------------------------------------------------------------------

/// 进行中的制造任务（一个实体同时只能有一个）。
#[derive(Component, Debug, Clone)]
pub struct CraftingJob {
    /// 正在执行的配方句柄。
    pub recipe: Handle<RecipeAsset>,
    /// 已累计的制造时间（秒）。
    pub progress: f32,
    /// 完成所需的总时间（秒）= 配方 `time`）。
    pub time: f32,
}

impl CraftingJob {
    /// 按配方开始一个任务。
    pub fn new(recipe: Handle<RecipeAsset>, time: f32) -> Self {
        Self {
            recipe,
            progress: 0.0,
            time: time.max(0.0),
        }
    }

    /// 进度比例（0.0-1.0），UI 进度条用。
    pub fn fraction(&self) -> f32 {
        if self.time <= 0.0 {
            1.0
        } else {
            (self.progress / self.time).clamp(0.0, 1.0)
        }
    }

    /// 是否已完成（`time == 0` 视为立即完成）。
    pub fn is_done(&self) -> bool {
        self.progress >= self.time
    }
}
