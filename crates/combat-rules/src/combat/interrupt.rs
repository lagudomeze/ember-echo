//! 打断：只有「前摇中 + 可打断 + 类别匹配」的施法会被打断。
//!
//! **不修改天赋实例的等级**，打断只影响本次施法；按资产的打断惩罚冷却写进
//! 实例的 `CooldownRemaining`。

use crate::action::ActionOf;
use bevy::prelude::*;
use value::Milli;

use crate::combat::cast::{CastInterrupted, CastPhase, CastState};
use crate::combat::talent_instance::CooldownRemaining;
pub use talent::InterruptClass;
use talent::TalentParts;

/// 打断尝试。`class` 是发出打断的类别（由反应技/专用打断技决定）。
#[derive(Message, Debug, Clone)]
pub struct InterruptEvent {
    pub target: Entity,
    pub class: InterruptClass,
    /// v1：保留数值，用于以后做「打断强度 vs 抗打断」；当前类别匹配即成功。
    pub power: Milli,
    /// 忽略类别匹配（伤害打断阈值用它：够痛就能打断，不看伤害系别）。
    pub ignore_class: bool,
}

/// 打断系统：按目标当前 action 的 `CastState` 匹配类别，成功则 despawn action + 进入打断惩罚冷却。
pub fn interrupt_system(
    mut attempts: MessageReader<InterruptEvent>,
    mut actions: Query<(Entity, &ActionOf, &mut CastState)>,
    talents: Query<TalentParts>,
    mut cooldowns: Query<&mut CooldownRemaining>,
    mut commands: Commands,
    mut interrupted: MessageWriter<CastInterrupted>,
    mut process_finished: MessageWriter<crate::skill::ProcessFinished>,
) {
    for attempt in attempts.read() {
        let Some((action, mut cast)) = actions
            .iter_mut()
            .find(|(_, action_of, _)| action_of.0 == attempt.target)
            .map(|(entity, _, cast)| (entity, cast))
        else {
            continue;
        };
        if cast.phase != CastPhase::Windup || !cast.interruptible {
            continue;
        }
        // 类别匹配：None = 不可打断；其他必须完全一致（除非显式要求忽略类别）。
        if cast.interrupt_class == InterruptClass::None {
            continue;
        }
        if !attempt.ignore_class && cast.interrupt_class != attempt.class {
            continue;
        }
        let Some(talent) = cast.talent.take() else {
            continue;
        };
        // 取消执行：despawn action 实体，并移除行动者身上的通用 Action 调度。
        commands.entity(action).despawn();
        commands.entity(attempt.target).remove::<combat::Action>();

        // 打断惩罚冷却（实例参数）；不改技能等级。
        if let Some(parts) = talents.get(talent).ok()
            && let Ok(mut cooldown) = cooldowns.get_mut(talent)
        {
            cooldown.0 = parts.interrupt_cooldown();
        }
        process_finished.write(crate::skill::ProcessFinished::interrupted(
            attempt.target,
            action,
            crate::skill::ProcessKind::Cast,
        ));
        interrupted.write(CastInterrupted {
            actor: attempt.target,
            talent,
            class: attempt.class,
        });
    }
}

/// 便捷构造：打断一个目标。
pub fn interrupt_event(target: Entity, class: InterruptClass, power: Milli) -> InterruptEvent {
    InterruptEvent {
        target,
        class,
        power,
        ignore_class: false,
    }
}
