//! 施法状态机：所有施法者共用。
//!
//! 资产只给 `windup / active / recovery` 时长；`CastPhase` 是纯运行时状态，**绝不出现在资产里**。
//! 施法管线独立于伤害管线：这里只推进相位、发观测消息，伤害由 `talent_effect_system`
//! 走 `DamageEvent`（或先发射 `Projectile`）。

use core::time::Duration;

use bevy::asset::Handle;
use bevy::prelude::*;
use prototype::spatial::TilePos;

use crate::loaders::talent_loader::{InterruptClass, TalentAsset};

/// 施法相位。
///
/// `Cooldown` 仅作为语义占位：v1 的冷却记在 `TalentBook` 条目上，`CastState` 到 `Idle` 即结束。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CastPhase {
    #[default]
    Idle,
    Windup,
    Active,
    Recovery,
    Cooldown,
}

/// 施法状态机（挂在施法者实体上）。
#[derive(Component, Debug, Clone)]
pub struct CastState {
    pub phase: CastPhase,
    pub talent: Option<Handle<TalentAsset>>,
    /// 本次施法的目标实体（单位目标技能）。
    pub target: Option<Entity>,
    /// 本次施法的地面目标格（地面目标/投射物落点）。
    pub target_pos: Option<TilePos>,
    /// 从开始施法累计的秒数。
    pub elapsed: f32,
    pub windup: f32,
    pub active: f32,
    pub recovery: f32,
    pub interrupt_class: InterruptClass,
    /// 前摇期间为 true（可打断窗口）。
    pub interruptible: bool,
}

impl CastState {
    /// 从资产快照出一次施法（资产字段拷贝进运行时，施法过程不再查资产）。
    pub fn from_talent(
        talent: &TalentAsset,
        handle: Handle<TalentAsset>,
        target: Option<Entity>,
        target_pos: Option<TilePos>,
    ) -> Self {
        Self {
            phase: CastPhase::Windup,
            talent: Some(handle),
            target,
            target_pos,
            elapsed: 0.0,
            windup: talent.windup,
            active: talent.active,
            recovery: talent.recovery,
            interrupt_class: talent.interrupt_class,
            interruptible: true,
        }
    }

    /// 命中时点（秒）。
    pub fn hit_at(&self) -> f32 {
        self.windup + self.active
    }

    /// 总动作时长（秒）。
    pub fn total_duration(&self) -> f32 {
        self.hit_at() + self.recovery
    }

    pub fn is_busy(&self) -> bool {
        self.phase != CastPhase::Idle
    }
}

// ---------------------------------------------------------------------------
// 消息（只观测 / 只做系统间交接，不承载因果）
// ---------------------------------------------------------------------------

/// 输入意图：请求开始一次施法。
#[derive(Message, Debug, Clone)]
pub struct CastRequest {
    pub actor: Entity,
    pub talent: Handle<TalentAsset>,
    /// 单位目标（锁定型技能）。
    pub target: Option<Entity>,
    /// 地面目标格（地面目标/落点型技能）；`None` = 跟随单位目标位置。
    pub target_pos: Option<TilePos>,
}

/// 施法开始（react_system 消费它给附近单位开反应窗口）。
#[derive(Message, Debug, Clone)]
pub struct CastStarted {
    pub actor: Entity,
    pub talent: Handle<TalentAsset>,
    pub target: Option<Entity>,
    pub target_pos: Option<TilePos>,
}

/// 效果生效帧（talent_effect_system 消费它结算伤害/状态/发射投射物）。
#[derive(Message, Debug, Clone)]
pub struct CastActivated {
    pub actor: Entity,
    pub talent: Handle<TalentAsset>,
    pub target: Option<Entity>,
    pub target_pos: Option<TilePos>,
}

/// 施法完整结束（后摇结束，冷却锚点之一）。
#[derive(Message, Debug, Clone)]
pub struct CastFinished {
    pub actor: Entity,
    pub talent: Handle<TalentAsset>,
}

/// 施法被打断。
#[derive(Message, Debug, Clone)]
pub struct CastInterrupted {
    pub actor: Entity,
    pub talent: Handle<TalentAsset>,
    pub class: InterruptClass,
}

/// 把 `Time<Fixed>` 的累计时长换成秒（资产/组件用 f32 秒）。
pub fn now_secs(time: &Time<Fixed>) -> f32 {
    time.elapsed().as_secs_f32()
}

/// 把秒数换成 `Duration`（给后续绝对时刻调度留的桥）。
pub fn secs(value: f32) -> Duration {
    Duration::from_secs_f32(value.max(0.0))
}
