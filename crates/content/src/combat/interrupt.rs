//! 打断：只有「前摇中 + 可打断 + 类别匹配」的施法会被打断。
//!
//! **不修改 `TalentBook` 的等级**，打断只影响本次施法；按资产的打断惩罚冷却进入冷却。

use bevy::prelude::*;
use prototype::action::Deadline;

use crate::combat::cast::{CastInterrupted, CastPhase, CastState};
use crate::combat::talent_book::TalentBook;
pub use crate::loaders::talent_loader::InterruptClass;
use crate::loaders::talent_loader::TalentAsset;

/// 打断尝试。`class` 是发出打断的类别（由反应技/专用打断技决定）。
#[derive(Message, Debug, Clone)]
pub struct InterruptEvent {
    pub target: Entity,
    pub class: InterruptClass,
    /// v1：保留数值，用于以后做「打断强度 vs 抗打断」；当前类别匹配即成功。
    pub power: i32,
    /// 忽略类别匹配（伤害打断阈值用它：够痛就能打断，不看伤害系别）。
    pub ignore_class: bool,
}

/// 打断系统：匹配目标 `CastState` 的类别，成功则取消施法 + 进入打断惩罚冷却。
pub fn interrupt_system(
    mut attempts: MessageReader<InterruptEvent>,
    mut casts: Query<&mut CastState>,
    mut books: Query<&mut TalentBook>,
    assets: Res<Assets<TalentAsset>>,
    mut commands: Commands,
    mut interrupted: MessageWriter<CastInterrupted>,
) {
    for attempt in attempts.read() {
        let Ok(mut cast) = casts.get_mut(attempt.target) else {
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
        cast.phase = CastPhase::Idle;
        cast.interruptible = false;
        commands.entity(attempt.target).remove::<Deadline>();

        // 打断惩罚冷却（资产字段）；不改技能等级。
        if let Some(asset) = assets.get(&talent)
            && let Ok(mut book) = books.get_mut(attempt.target)
            && let Some(entry) = book.entry_mut(&talent)
        {
            entry.cooldown_remaining = asset.interrupt_cooldown;
        }
        interrupted.write(CastInterrupted {
            actor: attempt.target,
            talent,
            class: attempt.class,
        });
    }
}

/// 便捷构造：打断一个目标。
pub fn interrupt_event(target: Entity, class: InterruptClass, power: i32) -> InterruptEvent {
    InterruptEvent {
        target,
        class,
        power,
        ignore_class: false,
    }
}

/// 让外部（测试/其它领域）能拿到目标当前可打断类别。
pub fn interrupt_class_of(cast: &CastState) -> InterruptClass {
    cast.interrupt_class
}
