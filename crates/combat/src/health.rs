//! 生命池的扣血视图与死亡标记。
//!
//! 生命上限的公式在 [`crate::pools`]（`Health` 的 `Pool` 实现），这里只负责
//! “把伤害从当前值里扣掉”和“谁已经死了”。死亡后果由上层生活周期系统决定。

use bevy_ecs::prelude::*;
use bevy_ecs::query::QueryData;
use resource::PoolMut;
use value::Milli;

use crate::pools::Health;

/// 死亡标记：伤害跳过、清理系统负责后续处理。
#[derive(Component, Debug, Clone, Copy, Default)]
pub struct Dead;

/// 扣血视图：生命池 + 死亡标记。
#[derive(QueryData)]
#[query_data(mutable)]
pub struct HealthMut {
    pub pool: PoolMut<Health>,
    pub dead: Has<Dead>,
}

impl HealthMutItem<'_, '_> {
    /// 扣血；返回**是否击杀**（从正数降到 0）。已死亡实体不再扣血。
    pub fn apply(&mut self, amount: Milli) -> bool {
        if self.dead {
            return false;
        }
        self.pool.take(amount)
    }
}

#[cfg(test)]
mod tests {
    use resource::Pool;

    use super::*;

    fn spawn_health(world: &mut World, current: Milli) -> Entity {
        world.spawn(Health::bundle(current)).id()
    }

    #[test]
    fn apply_clamps_and_reports_kill() {
        let mut world = World::new();
        let entity = spawn_health(&mut world, Milli::from_int(10));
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
        assert!(!item.apply(Milli::from_int(1)), "已空的血池不会再报击杀");
    }

    #[test]
    fn dead_entities_ignore_damage() {
        let mut world = World::new();
        let entity = spawn_health(&mut world, Milli::from_int(10));
        world.entity_mut(entity).insert(Dead);

        let mut query = world.query::<HealthMut>();
        let mut item = query.get_mut(&mut world, entity).unwrap();
        assert!(!item.apply(Milli::from_int(5)));
        assert_eq!(item.pool.current(), Milli::from_int(10));
    }
}
