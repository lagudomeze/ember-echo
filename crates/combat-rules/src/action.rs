//! Action 实体化：一次执行 = 一个实体（M2 S1）。
//!
//! 设计见 `docs/design/M2-action实体化-v1.md`。S1 只把"执行"从施法者身上搬到
//! action 实体：
//!
//! ```text
//! Action 实体
//! ├─ ActionOf(owner)      ← 属于哪个角色
//! ├─ CastState            ← 相位 / 目标 / 天赋实例 / 绝对时刻（hit_at / ends_at）
//! └─ Deadline             ← 下一个到点事件（由 collect_due / cast_tick_system 消费）
//! ```
//!
//! 施法者身上不再挂 `CastState`：需要"某角色当前在做什么"的地方统一查
//! [`ActionOf`]（例如 `interrupt_system`、HUD 前摇条、渲染 telegraph）。
//! 结束/打断即 despawn action，因此"角色身上查不到 action" == 空闲。

use bevy::prelude::*;

/// 关系：action 实体属于哪个角色（执行者）。
///
/// 一个角色同一时刻最多一个 action；`cast_start_system` 用它的存在性做
/// "正在执行中，拒绝新请求"的守卫。
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub struct ActionOf(pub Entity);

/// 在一个 action 查询结果里找某个执行者当前的 action 实体。
///
/// action 数量很少（每个行动单位最多一个），线性查找足够；等 action 数量上来
/// 再换成反向索引（例如角色身上的 `CurrentAction(Entity)`）。
pub fn action_of_owner<'a>(
    mut actions: impl Iterator<Item = (Entity, &'a ActionOf)>,
    owner: Entity,
) -> Option<Entity> {
    actions
        .find(|(_, action_of)| action_of.0 == owner)
        .map(|(entity, _)| entity)
}
