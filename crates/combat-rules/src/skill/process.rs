//! 执行层 Process：跨帧单元的统一生命周期（S2）。
//!
//! Process = 跨帧执行单元。当前有三种：
//!
//! | Process | 承载实体 | 时间驱动 | 开始 | 结束 |
//! |---|---|---|---|---|
//! | [`ProcessKind::Cast`] | 施法 action 实体（`ActionOf + CastState + Deadline`） | `Deadline` | `cast_start_system` | `cast_tick_system`（自然） / `interrupt_system`（打断） |
//! | [`ProcessKind::Move`] | 移动 action 实体（`ActionOf + MoveStep + Deadline`） | `Deadline` | `spawn_move_actions` | `expire_move_actions` |
//! | [`ProcessKind::Projectile`] | 投射物实体（`Projectile`） | 每帧进度 | `spawn_projectile` | `projectile_system` 命中 |
//!
//! 三种 Process 的实现各自独立（不认识彼此），但对 Trigger 层（S3）暴露**同一套事件**：
//! 只发 [`ProcessStarted`] / [`ProcessFinished`]，Trigger 只按 `kind` 过滤。
//!
//! **刻意不做**：不引入 `Process` trait —— Bevy 里跨帧单元是实体 + 组件，
//! 强行 trait 化会把调度塞进 trait 对象，反而丢掉 ECS 的并行与查询能力。
//! 统一的是**生命周期事件协议**，不是实现。

use bevy::prelude::*;

/// 跨帧执行单元的种类。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ProcessKind {
    /// 施法（前摇/生效/后摇）。
    Cast,
    /// 移动（占用一个 action，位移在开始时结算）。
    Move,
    /// 投射物飞行。
    Projectile,
}

/// 一个 Process 开始执行。
///
/// - `actor`：归属单位（被打断/完成时仍能定位施法者）；
/// - `process`：承载实体（action / projectile），可用于调试或强制中止。
#[derive(Message, Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProcessStarted {
    pub actor: Entity,
    pub process: Entity,
    pub kind: ProcessKind,
}

/// 一个 Process 结束。
///
/// `interrupted` = `true` 表示被打断/中止（打断、目标消失、强制清理），
/// `false` 表示自然完成。Trigger 层用这个区分 `OnProcessEnd` 与 `OnInterrupt`。
#[derive(Message, Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProcessFinished {
    pub actor: Entity,
    pub process: Entity,
    pub kind: ProcessKind,
    pub interrupted: bool,
}

impl ProcessStarted {
    /// 施法开始。
    pub fn cast(actor: Entity, process: Entity) -> Self {
        Self {
            actor,
            process,
            kind: ProcessKind::Cast,
        }
    }

    /// 移动开始。
    pub fn movement(actor: Entity, process: Entity) -> Self {
        Self {
            actor,
            process,
            kind: ProcessKind::Move,
        }
    }

    /// 投射物开始。
    pub fn projectile(actor: Entity, process: Entity) -> Self {
        Self {
            actor,
            process,
            kind: ProcessKind::Projectile,
        }
    }
}

impl ProcessFinished {
    /// 自然完成。
    pub fn finished(actor: Entity, process: Entity, kind: ProcessKind) -> Self {
        Self {
            actor,
            process,
            kind,
            interrupted: false,
        }
    }

    /// 被打断/中止。
    pub fn interrupted(actor: Entity, process: Entity, kind: ProcessKind) -> Self {
        Self {
            actor,
            process,
            kind,
            interrupted: true,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{ProcessFinished, ProcessKind, ProcessStarted};
    use bevy::prelude::Entity;

    #[test]
    fn started_and_finished_constructors_set_kind_and_flags() {
        let (actor, process) = (Entity::PLACEHOLDER, Entity::PLACEHOLDER);
        assert_eq!(ProcessStarted::cast(actor, process).kind, ProcessKind::Cast);
        assert_eq!(
            ProcessStarted::movement(actor, process).kind,
            ProcessKind::Move
        );
        assert_eq!(
            ProcessStarted::projectile(actor, process).kind,
            ProcessKind::Projectile
        );
        assert!(!ProcessFinished::finished(actor, process, ProcessKind::Cast).interrupted);
        assert!(ProcessFinished::interrupted(actor, process, ProcessKind::Cast).interrupted);
    }
}
