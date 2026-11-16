//! 配置驱动的伤害公式。

use value::{Accumulator, Factor, Milli};

use crate::stats::StatViewItem;

/// 从 `StatView` 读一个派生值；缺失返回 `None`。
pub type StatRead = for<'w, 's> fn(&StatViewItem<'w, 's>) -> Option<Milli>;

/// 伤害公式：常量 + 读属性的修正项。
#[derive(Clone, Default)]
pub struct DamageFormula {
    pub parts: Vec<Part>,
}

/// 公式片段。
#[derive(Clone, Copy)]
pub enum Part {
    /// 常量项。
    Const(Milli),
    /// `+= stat × coef`
    Flat { stat: StatRead, coef: Factor },
    /// `+= stat（作为倍率） × coef`，加法百分比。
    Incr { stat: StatRead, coef: Factor },
    /// `×= stat（作为倍率） × coef`，乘法百分比。
    More { stat: StatRead, coef: Factor },
}

impl DamageFormula {
    pub fn evaluate(&self, stats: &StatViewItem<'_, '_>) -> Milli {
        let mut accumulator = Accumulator::new();
        for part in &self.parts {
            match *part {
                Part::Const(value) => accumulator.add_flat(value),
                Part::Flat { stat, coef } => {
                    let value = (stat)(stats).unwrap_or(Milli::ZERO);
                    accumulator.add_flat(value * coef);
                }
                Part::Incr { stat, coef } => {
                    let value = (stat)(stats).map(Factor::from_ratio).unwrap_or(Factor::ONE);
                    accumulator.add_incr(value * coef);
                }
                Part::More { stat, coef } => {
                    let value = (stat)(stats).map(Factor::from_ratio).unwrap_or(Factor::ONE);
                    accumulator.mul_more(value * coef);
                }
            }
        }
        accumulator.apply(Milli::ZERO)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stats::{PhysicalPower, SpellPower, StatView, mind_power, spell_power};
    use bevy_ecs::prelude::*;
    use recompute::Final;

    fn with_stats(f: impl Fn(&StatViewItem<'_, '_>)) {
        let mut world = World::new();
        world.spawn((
            Final::<SpellPower>::new(Milli::from_int(42)),
            Final::<PhysicalPower>::new(Milli::from_int(30)),
        ));
        let mut query = world.query_filtered::<StatView, With<Final<SpellPower>>>();
        for item in query.iter(&world) {
            f(&item);
        }
    }

    #[test]
    fn const_and_flat_scale_with_stats() {
        let formula = DamageFormula {
            parts: vec![
                Part::Const(Milli::from_int(10)),
                Part::Flat {
                    stat: spell_power,
                    coef: Factor::from_percent(80),
                },
            ],
        };
        with_stats(|stats| {
            // 10 + 42 × 0.8 = 43.6
            assert_eq!(formula.evaluate(stats), Milli::from_f32(43.6));
        });
    }

    #[test]
    fn missing_stats_are_neutral() {
        let formula = DamageFormula {
            parts: vec![
                Part::Const(Milli::from_int(10)),
                Part::More {
                    stat: mind_power,
                    coef: Factor::ONE,
                },
            ],
        };
        with_stats(|stats| {
            // 精神强度缺失 → More 用 ×1.0，不改变结果
            assert_eq!(formula.evaluate(stats), Milli::from_int(10));
        });
    }
}
