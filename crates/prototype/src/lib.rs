//! # prototype —— 抽象机制层
//!
//! 本 crate **只提供机制**：trait、泛型、常量模板与通用系统。
//! 不定义任何游戏的具体类型——没有 HP、没有"命中"、没有"状态属于单位"。
//!
//! ## 模块
//!
//! | 概念 | 模块 | 提供什么 |
//! |---|---|---|
//! | ② 值 | [`value`] | `Value` / `Factor` / `Bounds`、四种修正、`Accumulator`、属性规格 |
//! | ②′ 基础属性 | [`resolve`] | `BaseStat` / `Raw<T>` / `Final<T>` / `Adjust<T>` |
//! | ②″ 二级属性 | [`derived`] | `Computed` / `InputSources`（从其他 `Final` 计算，不存 raw） |
//! | ③ 时 | [`time`] | `ExpiresAt` / `Expired` / `expire_deadlines`（Bevy `Time<Fixed>` 固定步长） |
//! | ④ 位 | [`spatial`] | `TilePos` / `Shape` / `Footprint` / 视线 |
//! | ⑤ 属 | [`relationship`] | `restore_empty` 钩子（空集合不删除目标组件） |
//! | ⑥ 机 | [`random`] | `Random` / `Dice` / `Chance` |
//! | ⑦ 资源 | [`resource`] | `Pool` / `Gauge` / `Raw` |
//! | ⑧ 动作 | [`action`] | `Deadline` / `DecisionSlot` / 到期扫描 / 槽位空即暂停 |
//! | 战斗判定 | [`combat`] | `Contest` / `Potency` / `ScaledDuration` / `Falloff` |
//!
//! ## 约束
//!
//! - **不自研数值、时钟、随机**：数值用定点 [`value::Value`]，时钟用 Bevy
//!   原生 `Time<Fixed>` / `Time<Virtual>` / `Time<Real>`，随机用 `rand`。
//! - **不定义游戏内容**：语义类型（命中/闪避/强度/豁免）、具体规则类型、
//!   每种效果多久——全部由上层实现。
//! - 逻辑不用浮点：所有中间计算走 [`value::Value`]（1.0 = 1000）。

pub use bevy_ecs as __bevy_ecs;
pub mod action;
pub mod combat;
pub mod random;
pub mod relationship;
pub mod resource;
pub mod spatial;
pub mod time;
pub mod value;

pub mod derived;
pub mod resolve;


/// 常用导出。
pub mod prelude {
    pub use crate::action::{
        Deadline, DecisionSlot, Due, SimFlow, collect_due, is_advancing, pause_when_slot_empty,
        resume,
    };
    pub use crate::combat::{
        Contest, DurationFactor, Falloff, Potency, ScaledDuration, apply_scaled_durations,
    };
    pub use crate::derived::{Computed, InputSources, NoParams};
    pub use crate::random::{Chance, Dice, DiceStats, Random};
    pub use crate::resolve::{Adjust, AdjustSources, BaseStat, Final, Raw};
    pub use crate::resource::{
        Current, Gauge, GaugeValue, GaugeView, GaugeViewMut, Max, Pool, PoolBundle, PoolView,
        PoolViewMut,
    };
    pub use crate::spatial::{Footprint, Shape, TilePos, chebyshev, line_of_sight, manhattan};
    pub use crate::time::{DEFAULT_SIM_HZ, Expired, ExpiresAt, expire_deadlines, fixed_clock};
    pub use crate::value::{
        Accumulator, AccumulatorDefaultSpec, AccumulatorSpec, AttributeSpec, Bounds, Factor, Flat,
        Increased, Modifier, More, Set, Value,
    };
    pub use bevy_time::{Fixed, Real, Time, Virtual};
}

pub use prelude::*;

#[cfg(test)]
mod integration {
    //! 机制层的组合测试：证明这些机制离开 game 层也能跑。

    use crate::prelude::*;
    use bevy_ecs::prelude::*;

    #[test]
    fn deadlines_are_usable_without_game_layer() {
        use core::time::Duration;

        let mut world = World::new();
        world.insert_resource(fixed_clock());
        let e = world
            .spawn(ExpiresAt::after(Duration::ZERO, Duration::from_millis(50)))
            .id();

        let mut schedule = bevy_ecs::schedule::Schedule::default();
        schedule.add_systems(expire_deadlines);

        // 推 3 步 ≈ 50ms
        for _ in 0..3 {
            let step = world.resource::<Time<Fixed>>().timestep();
            world.resource_mut::<Time<Fixed>>().advance_by(step);
            schedule.run(&mut world);
        }
        assert!(world.get::<Expired>(e).is_some());
    }

    #[test]
    fn random_is_seeded() {
        use rand::Rng;
        let mut a = Random::from_seed(1);
        let mut b = Random::from_seed(1);
        assert_eq!(a.random_range(0..1000), b.random_range(0..1000));
    }
}
