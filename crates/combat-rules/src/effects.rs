//! 状态效果：**每个效果是一个实体**。
//!
//! ```text
//! 效果实体：EffectInstance{effect, stacks} + EffectOf(目标) + ExpiresAt + Deadline(可选)
//! 目标实体：Effects(效果实体列表)   ← 关系目标，空集合自动补回
//! ```
//!
//! 时间全部用 `timeline` 的绝对时刻表达，不再自己数秒：
//!
//! - **到期**用 [`combat::time::ExpiresAt`]：绝对时刻，`expire_deadlines` 打 `Expired`，
//!   再由清理系统 despawn；
//! - **周期 tick** 用 [`combat::time::Deadline`]：绝对时刻，`collect_due` 统一排队。
//!
//! 这样可以有多个效果各自独立地到期与 tick，又不共享一个倒计时字段。
//! 旧实现把效果存在目标实体的 `Vec<StatusEntry>` 里，用 `remaining -= dt` 与
//! `tick_accum += dt` 推进——漏一步就漂，也没法复用到期机制。

use adjust::restore_empty;
use bevy::asset::Handle;
use bevy::prelude::*;
use combat::ModifierOf;
use content_data::loaders::effect_loader::{EffectAsset, ModifierOp};

use crate::stat_modifiers::{StatOp, insert_stat_modifier, remove_stat_modifiers};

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

// ---------------------------------------------------------------------------
// 属性修正：效果实体 → 关系目标 `Modifiers` 上的 `Adjust<T>`
// ---------------------------------------------------------------------------

/// 把效果资产里的 `modifiers` 同步成角色身上的属性修正。
///
/// 效果实体同时挂 [`ModifierOf`]（目标 = 宿主），因此它的 `Adjust<T>` 会通过宿主
/// 的 `Modifiers` 关系目标进入属性重算链（与装备同一条链）。
///
/// 触发：`EffectInstance` 变化（新增/叠层变化）；层数变化时先清旧修正再按新层数重建。
/// v1 叠层口径：所有运算都按层数线性放大（`Add` 每层加一次；`Mul/More` 按层数重复叠加）。
pub fn sync_effect_modifiers(
    mut commands: Commands,
    effects: Res<Assets<EffectAsset>>,
    changed: Query<(Entity, &EffectInstance, &EffectOf), Changed<EffectInstance>>,
) {
    for (entity, instance, host) in &changed {
        let mut entity = commands.entity(entity);
        // 叠层变化：旧修正先全部清掉，再按新层数重建（避免层数下降后残留）。
        remove_stat_modifiers(&mut entity);
        let Some(asset) = effects.get(&instance.effect) else {
            continue;
        };
        // `modifiers[]`（持续修正列表）与 `tick.kind = stat_modifier`（单一修正）等价：
        // 两者都在效果存续期内提供 `Adjust<T>`。
        let tick_modifier = crate::combat::effect_runtime::tick_stat_modifier(&asset.tick);
        if asset.modifiers.is_empty() && tick_modifier.is_none() {
            continue;
        }
        entity.insert(ModifierOf(host.0));
        let stacks = instance.stacks.max(1);
        for modifier in &asset.modifiers {
            insert_stat_modifier(
                &mut entity,
                &modifier.stat,
                stat_op(modifier.op),
                effective_value(modifier.op, modifier.value, stacks),
            );
        }
        if let Some((stat, op, value)) = tick_modifier {
            insert_stat_modifier(
                &mut entity,
                stat,
                stat_op(op),
                effective_value(op, value, stacks),
            );
        }
    }
}

/// 效果域运算 → 属性链运算。
fn stat_op(op: ModifierOp) -> StatOp {
    match op {
        ModifierOp::Set => StatOp::Set,
        ModifierOp::Add => StatOp::Add,
        ModifierOp::Mul => StatOp::Mul,
        ModifierOp::More => StatOp::More,
    }
}

/// 按层数换算修正值。
///
/// - `set/add` 线性叠加（每层加一次）；
/// - `mul/more` 按层复合（两层 ×0.75 = ×0.5625）——线性放大会把减益变成增益。
fn effective_value(op: ModifierOp, value: f32, stacks: u8) -> f32 {
    let layers = i32::from(stacks.max(1));
    match op {
        ModifierOp::Set | ModifierOp::Add => value * f32::from(stacks.max(1)),
        ModifierOp::Mul | ModifierOp::More => value.powi(layers),
    }
}

// ---------------------------------------------------------------------------
// 控制类效果：Control tick → 宿主标记
// ---------------------------------------------------------------------------

/// 被控制（冻结）：不能开始新的 action、不累积行动槽。
///
/// v1 只解释 `tick.control = "frozen"`；`stun` 等其它控制标签先 warn 不生效
/// （数据可以写，运行时口径等战斗重写 D 系列拍板）。
#[derive(Component, Debug, Clone, Copy)]
pub struct Frozen;

/// 每步按活动效果重算宿主控制标记。
///
/// 单位数量少（≤ 一屏），每步全量重建比维护增量集合更不容易错；
/// `Commands` 在同步点统一应用，同帧"先清后插"顺序稳定。
pub fn sync_control_effects(
    mut commands: Commands,
    effects: Res<Assets<EffectAsset>>,
    instances: Query<(&EffectInstance, &EffectOf)>,
    hosts: Query<Entity, With<Effects>>,
) {
    for entity in &hosts {
        commands.entity(entity).remove::<Frozen>();
    }
    for (instance, host) in &instances {
        let Some(asset) = effects.get(&instance.effect) else {
            continue;
        };
        let Some(control) = crate::combat::effect_runtime::tick_control_label(&asset.tick) else {
            continue;
        };
        if control == "frozen" {
            commands.entity(host.0).insert(Frozen);
        } else {
            warn!("未知控制标签 `{control}`（已忽略）");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::StackRule;

    #[test]
    fn stack_merge_rules() {
        assert_eq!(StackRule::Refresh.merge(1, 2, 3), 2);
        assert_eq!(StackRule::Stack.merge(2, 2, 3), 3, "封顶 max_stacks");
        assert_eq!(StackRule::Replace.merge(3, 1, 3), 1);
        assert_eq!(StackRule::Stack.merge(1, 1, 0), 1, "max=0 时按 1 处理");
    }
}
