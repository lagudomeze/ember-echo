//! 瞬时效果（Effect）：技能"这一刻结算什么"的纯数据 + 统一结算系统。
//!
//! 执行层（施法/投射物）只写 [`Effect`] 消息，不直接写伤害/状态消息；
//! [`settle_effects`] 是唯一的结算入口，把 Effect 翻译成既有管线消息：
//!
//! | Effect | 落地消息 | 后续消费 |
//! |---|---|---|
//! | [`Effect::Damage`] | `DamageEvent` | `damage_system`（命中/暴击/护甲/抗性/平减） |
//! | [`Effect::ApplyStatus`] | `ApplyEffect` | `apply_effects_system`（强度对抗/叠层） |
//!
//! 这样"伤害公式"仍只有一条（`damage_stages`），Effect 只是**入口数据**。

use bevy::asset::Handle;
use bevy::prelude::*;
use value::Milli;

use content_data::loaders::damage_loader::{DamageTypeAsset, PowerKind};
use content_data::loaders::effect_loader::EffectAsset;

use crate::combat::systems::{ApplyEffect, DamageEvent};
use crate::effects::{EffectInstance, EffectOf};

/// 一次「对目标造成伤害」的结算请求（伤害公式在 `damage_system` 里）。
#[derive(Debug, Clone)]
pub struct DamageEffect {
    /// 伤害来源（用于日志/归因；持续伤害可为 `None`）。
    pub source: Option<Entity>,
    pub target: Entity,
    /// 命中判定前的基础伤害（定点）。
    pub amount: Milli,
    pub damage_type: Option<Handle<DamageTypeAsset>>,
    /// `true` = 走命中/暴击/护甲；`false` = 只吃抗性/平减（DoT、真实伤害）。
    pub is_attack: bool,
    /// 是否忽略掩体减伤。
    pub ignores_cover: bool,
}

/// 一次「给目标施加状态」的结算请求（强度对抗/叠层在 `apply_effects_system` 里）。
#[derive(Debug, Clone)]
pub struct StatusApply {
    pub target: Entity,
    /// 施加者的强度（走 `Potency` 对抗目标该系豁免）。
    pub power: Milli,
    pub kind: PowerKind,
    pub effect: Handle<EffectAsset>,
    pub stacks: u8,
}

/// 一次「移除目标身上的某个状态」的结算请求（触发器"命中重置"等用）。
#[derive(Debug, Clone)]
pub struct RemoveStatus {
    pub target: Entity,
    pub effect: Handle<EffectAsset>,
}

/// 瞬时效果：执行层产出，[`settle_effects`] 统一结算。
#[derive(Message, Debug, Clone)]
pub enum Effect {
    Damage(DamageEffect),
    ApplyStatus(StatusApply),
    RemoveStatus(RemoveStatus),
}

/// 统一结算：`Effect` → 既有管线消息（伤害/状态各只有一条入口）。
pub fn settle_effects(
    mut effects: MessageReader<Effect>,
    mut damage: MessageWriter<DamageEvent>,
    mut apply_effect: MessageWriter<ApplyEffect>,
    instances: Query<(Entity, &EffectInstance, &EffectOf)>,
    mut commands: Commands,
) {
    for effect in effects.read() {
        match effect {
            Effect::Damage(hit) => {
                damage.write(DamageEvent {
                    source: hit.source,
                    target: hit.target,
                    amount: hit.amount,
                    damage_type: hit.damage_type.clone(),
                    is_attack: hit.is_attack,
                    ignores_cover: hit.ignores_cover,
                });
            }
            Effect::ApplyStatus(apply) => {
                apply_effect.write(ApplyEffect {
                    target: apply.target,
                    effect: apply.effect.clone(),
                    stacks: apply.stacks,
                    power: apply.power,
                    kind: apply.kind,
                });
            }
            Effect::RemoveStatus(remove) => {
                // 移除目标身上所有匹配该效果的实例（重置类触发要求"清干净"）。
                for (entity, instance, effect_of) in &instances {
                    if effect_of.0 == remove.target && instance.effect == remove.effect {
                        commands.entity(entity).despawn();
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use bevy::ecs::message::MessageRegistry;
    use bevy::prelude::*;

    use super::{DamageEffect, Effect, StatusApply, settle_effects};
    use crate::combat::systems::{ApplyEffect, DamageEvent};
    use content_data::loaders::damage_loader::PowerKind;
    use value::Milli;

    /// 结算后的观测快照（测试用：把消息拷成资源再断言）。
    #[derive(Resource, Default)]
    struct Settled {
        damage: Vec<(Entity, Milli)>,
        applied: Vec<(Entity, u8)>,
    }

    fn collect(
        mut damage: MessageReader<DamageEvent>,
        mut apply: MessageReader<ApplyEffect>,
        mut settled: ResMut<Settled>,
    ) {
        for event in damage.read() {
            settled.damage.push((event.target, event.amount));
        }
        for event in apply.read() {
            settled.applied.push((event.target, event.stacks));
        }
    }

    #[test]
    fn settle_translates_effect_to_pipeline_messages() {
        let mut world = World::new();
        MessageRegistry::register_message::<Effect>(&mut world);
        MessageRegistry::register_message::<DamageEvent>(&mut world);
        MessageRegistry::register_message::<ApplyEffect>(&mut world);
        world.init_resource::<Settled>();

        let target = world.spawn_empty().id();
        let other = world.spawn_empty().id();
        world.write_message(Effect::Damage(DamageEffect {
            source: None,
            target,
            amount: Milli::from_int(12),
            damage_type: None,
            is_attack: true,
            ignores_cover: false,
        }));
        world.write_message(Effect::ApplyStatus(StatusApply {
            target: other,
            power: Milli::from_int(10),
            kind: PowerKind::Spell,
            effect: Handle::default(),
            stacks: 2,
        }));

        let mut schedule = Schedule::default();
        schedule.add_systems((settle_effects, collect).chain());
        schedule.run(&mut world);

        let settled = world.resource::<Settled>();
        assert_eq!(settled.damage, vec![(target, Milli::from_int(12))]);
        assert_eq!(settled.applied, vec![(other, 2)]);
    }

    #[test]
    fn damage_effect_keeps_flags_for_attack_pipeline() {
        // 纯数据校验：DoT 走 `is_attack=false` + 忽略掩体，与既有规则一致。
        let effect = DamageEffect {
            source: None,
            target: Entity::PLACEHOLDER,
            amount: Milli::from_int(3),
            damage_type: None,
            is_attack: false,
            ignores_cover: true,
        };
        assert!(!effect.is_attack);
        assert!(effect.ignores_cover);
    }
}
