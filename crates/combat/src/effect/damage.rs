//! 伤害效果：具体伤害类型是普通组件，触发计算在各自的 [`Effect::trigger`] 里。
//!
//! **不配置“用哪个属性”**：二级属性已经按语义定死——
//! 物理伤害读 `physical_power`，火焰伤害读 `spell_power`，精神伤害读 `mind_power`。
//! 组件只带**这个技能自己的数据**（基础值、段数），公式里的属性项由伤害类型决定。
//!
//! | 组件 | 命中 | 属性项 | 减伤 |
//! |---|---|---|---|
//! | [`PhysicalDamage`] | 命中 vs 闪避 | `physical_power × 80%` | 护甲（受 50% 韧性封顶） |
//! | [`FireDamage`] | 必中 | `spell_power × 80%` | 不吃护甲（抗性表未建模前 = 无减伤） |
//!
//! 两者共用同一条结果消息 [`DamageTriggered`]：计算不同、落地相同。

use bevy_ecs::prelude::*;
use bevy_ecs::schedule::Schedule;
use rng::Chance;
use value::{Factor, Milli};

use super::{Effect, TriggerContext, trigger_on_complete};
use crate::derived::{DerivedViewItem, accuracy, armor, evasion, physical_power, spell_power};
use crate::health::{Dead, HealthMut};

/// 属性 → 伤害的固定折算：`1 点强度 = 0.8 伤害`。
const POWER_COEF: Factor = Factor::from_percent(80);

/// 物理伤害：命中 vs 闪避，护甲减伤。
#[derive(Component, Debug, Clone, Default)]
pub struct PhysicalDamage {
    /// 技能自身的基础伤害。
    pub base: Milli,
    /// 段数；每段独立掷命中、独立结算。
    pub hits: u8,
}

/// 火焰伤害：必中，不吃护甲（抗性表未建模前不减免）。
#[derive(Component, Debug, Clone, Default)]
pub struct FireDamage {
    /// 技能自身的基础伤害。
    pub base: Milli,
    /// 段数；每段独立结算。
    pub hits: u8,
}

/// 一次伤害触发：所有伤害类型共用的结果消息。
///
/// 每个 effect 在自己的 `trigger` 里算好「目标 → 实际伤害」，落地只在这里做一次。
#[derive(Message, Debug, Clone, PartialEq, Eq)]
pub struct DamageTriggered {
    pub source: Entity,
    /// 每段：`(目标, 实际伤害)`；`hits > 1` 时同一目标会出现多次。
    pub hits: Vec<(Entity, Milli)>,
}

/// 段数至少 1。
fn segments(hits: u8) -> u8 {
    hits.max(1)
}

/// 命中率：`clamp(50% + (命中 − 闪避), 5%, 95%)`。
fn hit_chance(attacker: &DerivedViewItem<'_, '_>, defender: &DerivedViewItem<'_, '_>) -> Chance {
    let diff = accuracy(attacker) - evasion(defender);
    let ratio = (Milli::from_percent(50) + diff * Factor::from_percent(1))
        .max(Milli::from_percent(5))
        .min(Milli::from_percent(95));
    Chance::from_ratio(ratio)
}

/// 护甲减伤：`伤害 − min(max(0, 护甲), 伤害 × 50%)`。
fn armor_reduction(damage: Milli, defender: &DerivedViewItem<'_, '_>) -> Milli {
    let damage = damage.max(Milli::ZERO);
    let cap = damage * Factor::from_percent(50);
    (damage - armor(defender).max(Milli::ZERO).min(cap)).max(Milli::ZERO)
}

impl Effect for FireDamage {
    type TriggerMessage = DamageTriggered;

    fn trigger(&self, ctx: &mut TriggerContext<'_, '_, '_>) -> DamageTriggered {
        let mut hits = Vec::new();
        let Ok(source) = ctx.stats.get(ctx.source) else {
            return DamageTriggered {
                source: ctx.source,
                hits,
            };
        };

        // 火焰 = 法术：属性项固定读 spell_power。
        let amount = self.base + spell_power(&source) * POWER_COEF;
        for &target in ctx.targets {
            for _ in 0..segments(self.hits) {
                hits.push((target, amount));
            }
        }
        DamageTriggered {
            source: ctx.source,
            hits,
        }
    }
}

impl Effect for PhysicalDamage {
    type TriggerMessage = DamageTriggered;

    fn trigger(&self, ctx: &mut TriggerContext<'_, '_, '_>) -> DamageTriggered {
        let mut hits = Vec::new();
        let Ok(source) = ctx.stats.get(ctx.source) else {
            return DamageTriggered {
                source: ctx.source,
                hits,
            };
        };

        // 物理：属性项固定读 physical_power，再掷命中、过护甲。
        let base = self.base + physical_power(&source) * POWER_COEF;
        for &target in ctx.targets {
            let Ok(target_stats) = ctx.stats.get(target) else {
                continue;
            };
            let chance = hit_chance(&source, &target_stats);
            for _ in 0..segments(self.hits) {
                if !chance.roll(ctx.rng.rng()) {
                    continue;
                }
                hits.push((target, armor_reduction(base, &target_stats)));
            }
        }
        DamageTriggered {
            source: ctx.source,
            hits,
        }
    }
}

/// 伤害落地：扣血、必要时标 `Dead`。表现层要显示伤害数字时再发观测消息。
pub fn damage_apply_system(
    mut triggered: MessageReader<DamageTriggered>,
    mut health: Query<HealthMut>,
    mut commands: Commands,
) {
    for event in triggered.read() {
        for &(target, amount) in &event.hits {
            let Ok(mut target_health) = health.get_mut(target) else {
                continue;
            };
            if target_health.dead {
                continue;
            }
            if target_health.apply(amount) {
                commands.entity(target).insert(Dead);
            }
        }
    }
}

/// 注册伤害类的触发驱动与落地系统。
///
/// v1 的组合方式是显式注册「触发器 × effect」：新增伤害类型时在这里加一行
/// `trigger_on_complete::<新类型>`。
pub fn add_damage_effect_systems(schedule: &mut Schedule) {
    schedule.add_systems(
        (
            trigger_on_complete::<FireDamage>,
            trigger_on_complete::<PhysicalDamage>,
            damage_apply_system,
        )
            .chain(),
    );
}

#[cfg(test)]
mod tests {
    use recompute::Final;
    use value::Milli;

    use super::*;
    use crate::derived::{
        Accuracy, Armor, DerivedView, Evasion, MindPower, MindSave, PhysicalPower, PhysicalSave,
        SpellPower, SpellSave,
    };

    fn with_stats(f: impl FnOnce(&DerivedViewItem<'_, '_>)) {
        let mut world = World::new();
        let entity = world
            .spawn((
                Final::<Accuracy>::new(Milli::from_int(20)),
                Final::<Evasion>::new(Milli::from_int(10)),
                Final::<Armor>::new(Milli::from_int(5)),
                Final::<PhysicalPower>::new(Milli::ZERO),
                Final::<SpellPower>::new(Milli::ZERO),
                Final::<MindPower>::new(Milli::ZERO),
                Final::<PhysicalSave>::new(Milli::ZERO),
                Final::<SpellSave>::new(Milli::ZERO),
                Final::<MindSave>::new(Milli::ZERO),
            ))
            .id();
        let mut query = world.query::<DerivedView>();
        let view = query.get(&world, entity).unwrap();
        f(&view);
    }

    #[test]
    fn hit_chance_is_linear_and_clamped() {
        with_stats(|defender| {
            assert_eq!(
                hit_chance(defender, defender).display_percent(),
                60,
                "20 vs 10：50 + 10 = 60%"
            );
        });
    }

    #[test]
    fn armor_reduction_caps_at_half_damage() {
        with_stats(|defender| {
            // 40 − min(5, 20) = 35
            assert_eq!(
                armor_reduction(Milli::from_int(40), defender),
                Milli::from_int(35)
            );
            // 4 − min(5, 2) = 2
            assert_eq!(
                armor_reduction(Milli::from_int(4), defender),
                Milli::from_int(2)
            );
        });
    }
}
