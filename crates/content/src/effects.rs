//! 状态效果：**每个效果是一个实体**。
//!
//! ```text
//! 效果实体：EffectInstance{effect, stacks} + EffectOf(目标) + ExpiresAt + Deadline(可选)
//! 目标实体：Effects(效果实体列表)   ← 关系目标，空集合自动补回
//! ```
//!
//! 时间全部由 `prototype` 的机制表达，不再自己数秒：
//!
//! - **到期**用 [`prototype::time::ExpiresAt`]：绝对时刻，`expire_deadlines` 打 `Expired`，
//!   再由清理系统 despawn；
//! - **周期 tick** 用 [`prototype::action::Deadline`]：绝对时刻，`collect_due` 统一排队。
//!
//! 这样可以有多个效果各自独立地到期与 tick，又不共享一个倒计时字段。
//! 旧实现把效果存在目标实体的 `Vec<StatusEntry>` 里，用 `remaining -= dt` 与
//! `tick_accum += dt` 推进——漏一步就漂，也没法复用到期机制。

use bevy::asset::Handle;
use bevy::prelude::*;
use prototype::relationship::restore_empty;

use crate::loaders::effect_loader::EffectAsset;

/// 一条挂在目标身上的状态实例。
#[derive(Component, Debug, Clone)]
pub struct EffectInstance {
    pub effect: Handle<EffectAsset>,
    pub stacks: u8,
}

/// 效果实体指向其宿主。
#[derive(Component, Debug, Clone, Copy)]
#[relationship(relationship_target = Effects)]
pub struct EffectOf(pub Entity);

/// 宿主身上的效果列表（关系目标）。
#[derive(Component, Default, Debug, Clone)]
#[relationship_target(relationship = EffectOf)]
#[component(on_remove = restore_empty::<Effects>)]
pub struct Effects(Vec<Entity>);

impl Effects {
    pub fn collection(&self) -> &[Entity] {
        &self.0
    }
}

// ---------------------------------------------------------------------------
// 叠层规则
// ---------------------------------------------------------------------------

/// 运行时叠层规则（效果域 `Stacking` 的翻译结果，避免跨领域 match）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StackRule {
    /// 刷新时长，层数取较大值。
    Refresh,
    /// 累加层数，封顶 `max_stacks`。
    Stack,
    /// 用本次层数替换。
    Replace,
}

impl StackRule {
    /// 合并后的层数。
    pub fn merge(self, current: u8, incoming: u8, max_stacks: u8) -> u8 {
        match self {
            StackRule::Refresh => incoming.max(current),
            StackRule::Stack => current.saturating_add(incoming).min(max_stacks.max(1)),
            StackRule::Replace => incoming.min(max_stacks.max(1)),
        }
    }
}
