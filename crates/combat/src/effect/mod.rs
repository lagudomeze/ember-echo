//! 效果：`Effect` trait + 触发上下文 + 触发器驱动。
//!
//! ## 设计
//!
//! 每个 effect 是一个**具体组件**，实现 [`Effect`]：
//!
//! - 关联类型 `TriggerMessage` 是它自己的触发消息（每个 effect 决定消息形状）；
//! - `trigger(&self, ctx)` 在 effect **内部**完成触发计算（伤害算公式/命中，状态算层数……），
//!   返回消息；消费端只认消息类型，不认识 effect 组件。
//!
//! ```text
//! Action 完成 ──> trigger_on_complete::<FireDamage>
//!                    │ 命中/公式在 FireDamage::trigger 里算
//!                    ▼
//!                DamageTriggered（消息）
//!                    │
//!                    ▼
//!                damage_apply_system（扣血、发观测消息）
//! ```
//!
//! ## 组合（v1 现状）
//!
//! 触发器驱动是**按 effect 类型实例化**的泛型系统：`trigger_on_complete::<E>`。
//! 注册时把「触发器 × effect」显式列出来（`add_damage_effect_systems`）。
//! 优点：零运行时分派、每个 effect 的触发时机一目了然。
//! 代价：新增 effect 要补注册行；触发种类多起来后注册表会变长。
//!
//! 后续可能的方向（尚未确定）：触发器改为产出一条通用 pulse，effect 按自己的
//! `trigger` 条件消费；或引入 `TriggerScope`。v1 先不做，等真实需求。

mod damage;

pub use damage::{
    DamageTriggered, FireDamage, PhysicalDamage, add_damage_effect_systems, damage_apply_system,
};

use bevy_ecs::prelude::*;
use rng::Random;
use spatial::TilePos;

use crate::action::{ActionTriggered, TargetIntent};
use crate::derived::DerivedView;

/// 触发计算的输入：effect 的 [`Effect::trigger`] 需要的一切都在这里。
///
/// 字段都是公开的；effect 实现里直接读（`ctx.stats.get(...)`、`ctx.rng`），
/// 不要包方法——那会让「读 stats」和「掷骰」的借用互相打架。
pub struct TriggerContext<'a, 'w, 's> {
    /// 发起者（取攻方派生值 / 归属判定）。
    pub source: Entity,
    /// 已解析的目标列表。
    pub targets: &'a [Entity],
    /// 地面效果的位置（`TargetIntent::Point` 时非空）。
    pub position: Option<TilePos>,
    /// 派生值查询：攻守双方都从这里读。
    pub stats: &'a Query<'w, 's, DerivedView>,
    /// 随机源：命中 / 暴击在这里掷。
    pub rng: &'a mut Random,
}

/// 一切效果的共同契约。
///
/// 实现者是**具体组件**；`trigger` 返回的 `TriggerMessage` 由消费系统读取。
pub trait Effect: Component {
    /// 被触发时产出的消息（每个 effect 自己定义）。
    type TriggerMessage: Message;

    /// 从触发上下文构造消息；触发计算在 effect 内部完成。
    fn trigger(&self, ctx: &mut TriggerContext<'_, '_, '_>) -> Self::TriggerMessage;
}

/// 「动作完成即触发」标记：挂在 payload 实体上，与 effect 组件同实体。
#[derive(Component, Debug, Clone, Copy, Default)]
pub struct OnComplete;

/// 把 `TargetIntent` 解析成目标实体列表（v0：Point 的空间查询尚未接入）。
fn resolve_targets(targeting: TargetIntent, actor: Entity) -> Vec<Entity> {
    match targeting {
        TargetIntent::SelfOnly => vec![actor],
        TargetIntent::Unit(target) => vec![target],
        TargetIntent::Point(_) => Vec::new(),
    }
}

/// 动作完成时，让 payload 上的 `E` 自己算触发消息。
///
/// 每种 effect 注册一个实例：`trigger_on_complete::<FireDamage>`。
pub fn trigger_on_complete<E: Effect>(
    mut actions: MessageReader<ActionTriggered>,
    effects: Query<(&OnComplete, &E)>,
    stats: Query<DerivedView>,
    mut rng: ResMut<Random>,
    mut messages: MessageWriter<E::TriggerMessage>,
) {
    for action in actions.read() {
        let Ok((_marker, effect)) = effects.get(action.payload) else {
            continue;
        };

        let target_intent = action.targeting;
        let targets = resolve_targets(target_intent, action.actor);
        let position = match target_intent {
            TargetIntent::Point(point) => Some(point),
            _ => None,
        };
        let mut ctx = TriggerContext {
            source: action.actor,
            targets: &targets,
            position,
            stats: &stats,
            rng: &mut rng,
        };
        messages.write(effect.trigger(&mut ctx));
    }
}
