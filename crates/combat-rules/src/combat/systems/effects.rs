//! 状态效果：施加/叠层、周期 tick、到期清场。

use bevy::prelude::*;
use bevy::time::Fixed;
use combat::contest::Potency;
use combat::time::{Deadline, Due, Expired, ExpiresAt};
use combat::{DerivedView, Health};
use resource::PoolMut;
use value::Factor;

use crate::combat::cast::secs;
use crate::combat::effect_runtime;
use crate::effects::{EffectInstance, EffectOf, Effects};
use content_data::loaders::damage_loader::PowerKind;
use content_data::loaders::effect_loader::EffectAsset;

use super::{ApplyEffect, DamageEvent};

/// 施加/叠加状态效果：**每个效果是一个实体**。
///
/// 流程：强度对抗（`Potency`）→ 叠层合并 → 刷新 `ExpiresAt` / 重排 `Deadline`。
/// 完全抵抗时**不创建**效果；时长按倍率缩放（基准时长来自效果资产）。
pub fn apply_effects_system(
    time: Res<Time<Fixed>>,
    mut commands: Commands,
    mut requests: MessageReader<ApplyEffect>,
    assets: Res<Assets<EffectAsset>>,
    targets: Query<&Effects>,
    saves: Query<DerivedView>,
    instances: Query<(&EffectInstance, Option<&Expired>)>,
) {
    let now = time.elapsed();
    for request in requests.read() {
        let Some(asset) = assets.get(&request.effect) else {
            continue;
        };
        let target = request.target;

        // ① 强度对抗：强度 vs 该系豁免；完全抵抗则不施加。
        let factor = match saves.get(target) {
            Ok(view) => {
                let save = match request.kind {
                    PowerKind::Physical => view.physical_save.value(),
                    PowerKind::Spell => view.spell_save.value(),
                    PowerKind::Mind => view.mind_save.value(),
                };
                effect_runtime::SaveCheck::factor(request.power, save)
            }
            // 目标没有派生值（测试木桩）时视为无豁免。
            Err(_) => Factor::ONE,
        };
        if factor == <effect_runtime::SaveCheck as Potency>::MIN {
            continue;
        }

        let duration = effect_runtime::scale_seconds(asset.duration, factor);
        let stacks = request.stacks.max(1);
        let interval = effect_runtime::interval_of(asset);

        // ② 已有效果：合并层数并刷新时长。
        let existing = targets.get(target).ok().and_then(|effects| {
            effects
                .collection()
                .iter()
                .find(|effect| {
                    instances.get(**effect).is_ok_and(|(instance, expired)| {
                        instance.effect.id() == request.effect.id() && expired.is_none()
                    })
                })
                .copied()
        });

        if let Some(entity) = existing {
            let current = instances
                .get(entity)
                .map_or(stacks, |(instance, _)| instance.stacks);
            let merged =
                effect_runtime::stack_rule(asset.stacking).merge(current, stacks, asset.max_stacks);
            commands.entity(entity).insert((
                EffectInstance {
                    effect: request.effect.clone(),
                    stacks: merged,
                },
                ExpiresAt::after(now, secs(duration)),
            ));
            if interval > 0.0 {
                commands
                    .entity(entity)
                    .insert(Deadline::after(now, secs(interval)));
            }
            continue;
        }

        // ③ 新效果实体。
        let mut entity = commands.spawn((
            EffectInstance {
                effect: request.effect.clone(),
                stacks: stacks.min(asset.max_stacks.max(1)),
            },
            EffectOf(target),
            ExpiresAt::after(now, secs(duration)),
        ));
        if interval > 0.0 {
            entity.insert(Deadline::after(now, secs(interval)));
        }
    }
}

/// 周期 tick：消费 `Due`，对到期的效果实体结算一次并排下一拍。
pub fn tick_effects_system(
    time: Res<Time<Fixed>>,
    due: Res<Due>,
    assets: Res<Assets<EffectAsset>>,
    mut effects: Query<(&EffectInstance, &EffectOf), Without<Expired>>,
    mut pools: Query<PoolMut<Health>>,
    mut commands: Commands,
    mut damage: MessageWriter<DamageEvent>,
) {
    let now = time.elapsed();
    for (_, entity) in &due.deadlines {
        let Ok((instance, effect_of)) = effects.get_mut(*entity) else {
            continue;
        };
        let Some(asset) = assets.get(&instance.effect) else {
            continue;
        };
        let Ok(mut pool) = pools.get_mut(effect_of.0) else {
            continue;
        };

        if let Some(event) =
            effect_runtime::tick_event(asset, instance.stacks, pool.current(), pool.max())
        {
            match event {
                effect_runtime::StatusTickEvent::Damage {
                    damage_type,
                    amount,
                } => {
                    damage.write(DamageEvent {
                        source: None,
                        target: effect_of.0,
                        amount,
                        damage_type: Some(damage_type),
                        // 持续伤害不走命中/暴击/护甲，只吃抗性/平减。
                        is_attack: false,
                        // 持续伤害不因掩体减伤（规则层决定；v1 固定）。
                        ignores_cover: true,
                    });
                }
                effect_runtime::StatusTickEvent::Heal { amount } => {
                    pool.restore(amount);
                }
            }
        }

        // 排下一拍：仍是绝对时刻，不会因漏步累积误差。
        let interval = effect_runtime::interval_of(asset);
        if interval > 0.0 {
            commands
                .entity(*entity)
                .insert(Deadline::after(now, secs(interval)));
        } else {
            commands.entity(*entity).remove::<Deadline>();
        }
    }
}

/// 到期效果清场：`expire_deadlines` 打上 `Expired` 后由这里 despawn。
pub fn cleanup_expired_effects(
    mut commands: Commands,
    expired: Query<Entity, (With<EffectInstance>, With<Expired>)>,
) {
    for entity in &expired {
        commands.entity(entity).despawn();
    }
}
