//! v0 的运行时组件。

use bevy_ecs::prelude::*;
use value::Factor;

/// 天赋：每角色一份。
#[derive(Component, Debug, Clone, Default)]
pub struct Talent {
    pub id: String,
    pub level: u8,
    pub cost: u32,
    pub cooldown: u32,
}

/// 天赋 → 角色。
#[derive(Component, Debug, Clone, Copy)]
#[relationship(relationship_target = Talents)]
pub struct TalentOf(pub Entity);

/// 角色 → 天赋集合（Bevy 自动维护）。
#[derive(Component, Debug, Clone, Default)]
#[relationship_target(relationship = TalentOf)]
#[component(on_remove = adjust::restore_empty::<Talents>)]
pub struct Talents(Vec<Entity>);

/// 启动这个天赋需要什么参数。
#[derive(Component, Debug, Clone, Copy, Default)]
pub struct ActivationSpec {
    pub target: TargetMode,
    pub range: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TargetMode {
    #[default]
    None,
    Unit,
}

/// 施加状态（buff/debuff）。
#[derive(Component, Debug, Clone, Copy, Default)]
pub struct StatusApply {
    pub status: StatusSpec,
}

#[derive(Debug, Clone, Copy)]
pub struct StatusSpec {
    /// 攻击强度加成（×1.2 = +20%）。
    pub attack_incr: Factor,
    /// 持续回合数。
    pub duration: u32,
}

impl Default for StatusSpec {
    fn default() -> Self {
        Self {
            attack_incr: Factor::ONE,
            duration: 1,
        }
    }
}

/// 发射投射物。
#[derive(Component, Debug, Clone, Copy, Default)]
pub struct ProjectileSpawn {
    /// 飞行的回合数。
    pub speed: u32,
}

/// 飞行中的投射物。
#[derive(Component, Debug, Clone)]
pub struct Projectile {
    pub source: Entity,
    pub to: Pos,
    pub ticks: u32,
    pub radius: u32,
    /// 已经发过命中触发，等待 cleanup。
    pub fired: bool,
}

/// 位置（Chebyshev 距离）。
#[derive(Component, Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Pos {
    pub x: i32,
    pub y: i32,
}

/// 范围目标选取。
#[derive(Component, Debug, Clone, Copy, Default)]
pub struct AreaTargeting {
    pub radius: u32,
}

/// 状态 → 持有者。
#[derive(Component, Debug, Clone, Copy)]
#[relationship(relationship_target = Statuses)]
pub struct StatusOf(pub Entity);

/// 持有者 → 状态集合。
#[derive(Component, Debug, Clone, Default)]
#[relationship_target(relationship = StatusOf)]
#[component(on_remove = adjust::restore_empty::<Statuses>)]
pub struct Statuses(Vec<Entity>);

/// 状态到期回合。
#[derive(Component, Debug, Clone, Copy, Default)]
pub struct ExpiresAt {
    pub turn: u64,
}
