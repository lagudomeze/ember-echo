//! 消息：激活、触发、伤害结果。

use bevy_ecs::prelude::*;
use value::Milli;

/// 玩家/AI 请求启动一个天赋。
#[derive(Message, Debug, Clone)]
pub struct UseTalent {
    pub caster: Entity,
    pub talent: Entity,
    pub target: Option<Entity>,
}

/// 一次触发：容器（天赋/投射物/状态）执行自己的效果。
#[derive(Message, Debug, Clone)]
pub struct Triggered {
    pub container: Entity,
    pub caster: Entity,
    pub targets: Vec<Entity>,
}

/// 伤害结果，给 UI/日志/死亡系统。
#[derive(Message, Debug, Clone)]
pub struct DamageResolved {
    pub source: Entity,
    pub target: Entity,
    pub amount: Milli,
}
