//! Action 实体化：一次执行 = 一个实体（M2 S1）。
//!
//! 设计见 `docs/design/M2-action实体化-v1.md`。S1 只把"执行"从施法者身上搬到
//! action 实体：
//!
//! ```text
//! 行动者
//! └─ combat::Action { ready_at, payload, targeting }  ← 调度（唯一的动作槽）
//!
//! Action 实体
//! ├─ ActionOf(owner)      ← 属于哪个角色
//! └─ CastState            ← 相位 / 目标 / 天赋实例 / 绝对时刻（hit_at / ends_at）
//! ```
//!
//! 施法者身上不再挂 `CastState`：需要"某角色当前在做什么"的地方统一查
//! [`ActionOf`]（例如 `interrupt_system`、HUD 前摇条、渲染 telegraph）。
//! 结束/打断即 despawn action，因此"角色身上查不到 action" == 空闲。
//! `combat::Action` 只负责"到点"，相位推进由 `cast_tick_system` 重挂下一个
//! `ready_at`；两边不再各存一份 `Deadline`。

use bevy::prelude::*;

/// 关系：action 实体属于哪个角色（执行者）。
///
/// 一个角色同一时刻最多一个 action；`cast_start_system` 用它的存在性做
/// "正在执行中，拒绝新请求"的守卫。
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub struct ActionOf(pub Entity);
