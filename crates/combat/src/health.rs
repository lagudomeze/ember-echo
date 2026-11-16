//! 生命池与死亡标记。

use bevy_ecs::prelude::*;
use bevy_ecs::query::QueryData;
use recompute::NoParams;
use resource::{Pool, PoolMut};
use value::Milli;

/// 生命池的描述符。
#[derive(Component, Debug, Clone, Copy, Default)]
pub struct Health;

/// v0 的最大生命输入（后续改为从 CON 派生）。
#[derive(Component, Debug, Clone, Copy, Default)]
pub struct BaseMaxHealth(pub Milli);

impl Pool for Health {
    type MaxSources = ();
    type MaxInput = &'static BaseMaxHealth;
    type MaxFilter = Changed<BaseMaxHealth>;
    type MaxParams = NoParams;

    fn max_base<'w, 's>(
        input: &<Self::MaxInput as QueryData>::Item<'w, 's>,
        _params: &NoParams,
    ) -> Milli {
        input.0
    }
}

/// 死亡标记；后续伤害跳过。
#[derive(Component, Debug, Clone, Copy, Default)]
pub struct Dead;

/// 扣血视图：池 + 死亡状态。
#[derive(QueryData)]
#[query_data(mutable)]
pub struct HealthMut {
    pub pool: PoolMut<Health>,
    pub dead: Has<Dead>,
}

impl HealthMutItem<'_, '_> {
    /// 扣血；返回是否击杀。
    pub fn apply(&mut self, amount: Milli) -> bool {
        if self.dead {
            return false;
        }
        self.pool.take(amount)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn apply_clamps_and_reports_kill() {
        let mut world = World::new();
        let entity = world
            .spawn((
                Health::bundle(Milli::from_int(10)),
                BaseMaxHealth(Milli::from_int(10)),
            ))
            .id();
        let mut query = world.query::<HealthMut>();

        {
            let mut item = query.get_mut(&mut world, entity).unwrap();
            assert!(!item.apply(Milli::from_int(4)));
            assert_eq!(item.pool.current(), Milli::from_int(6));
        }

        let mut query = world.query::<HealthMut>();
        let mut item = query.get_mut(&mut world, entity).unwrap();
        assert!(item.apply(Milli::from_int(100)));
        assert_eq!(item.pool.current(), Milli::ZERO);
    }

    #[test]
    fn dead_entities_ignore_damage() {
        let mut world = World::new();
        let entity = world
            .spawn((
                Health::bundle(Milli::from_int(10)),
                BaseMaxHealth(Milli::from_int(10)),
                Dead,
            ))
            .id();
        let mut query = world.query::<HealthMut>();
        let mut item = query.get_mut(&mut world, entity).unwrap();
        assert!(!item.apply(Milli::from_int(5)));
        assert_eq!(item.pool.current(), Milli::from_int(10));
    }
}
