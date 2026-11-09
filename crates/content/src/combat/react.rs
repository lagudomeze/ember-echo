//! 反应窗口：敌人前摇时，高等级反应技给附近单位开一个可插入的窗口。

use bevy::asset::Handle;
use bevy::prelude::*;

pub use crate::loaders::talent_loader::ReactKind;
use crate::loaders::talent_loader::TalentAsset;

/// 一个已经打开的反应窗口。
#[derive(Component, Debug, Clone)]
pub struct ReactWindow {
    /// 正在前摇的敌人（被打断/反制的目标）。
    pub source_cast: Entity,
    /// 窗口到期时刻（秒，仿真时间）。
    pub expires_at: f32,
    /// 这个窗口允许哪种反应。
    pub allowed: ReactKind,
    /// 窗口来自哪条反应技（扣冷却/资源用）。
    pub talent: Handle<TalentAsset>,
}

/// 玩家/AI 在窗口内触发反应。
#[derive(Message, Debug, Clone)]
pub struct ReactChoice {
    pub actor: Entity,
    pub kind: ReactKind,
}

/// 反制/闪避/反射的观测消息。`kind` 表示发生的是哪种反应。
#[derive(Message, Debug, Clone)]
pub struct CounterEvent {
    pub actor: Entity,
    pub target: Entity,
    pub kind: ReactKind,
}
