//! 资源池：生命 / 耐力 / 法力。
//!
//! 三个池都走 `prototype::resource::Pool`：
//!
//! ```text
//! Health   ZST 描述符（只定义上限公式）
//! Current<Health>        当前值
//! Max<Health>            上限标记
//! Final<Max<Health>>     上限最终值（UI / 伤害管线读这里）
//! ```
//!
//! **上限是派生的，不是配置字段**：`data/npcs/*.npc.scn.json` 不再写 `health.max`，
//! 生物之间的血量差异来自主属性（体质/意志/魔力）与之后的修正关系
//! （职业、种族、装备 → `Adjust<Max<Health>>`）。
//!
//! 基准常数（`BASE_*`）是所有生物共用的保底值，不是平衡旋钮：
//! 想调某种怪的血量，改它的 CON 或给它挂一条 `Adjust<Max<Health>>`。
//!
//! 上限修正的扩展方式：`Pool::MaxAdjustSources` 是元组，现在是 `()`，
//! 之后加职业/种族/装备只需把关系类型塞进去，`Adjust<Max<Health>>` 自动生效
//! （`Pool::recompute` 会同时重算上限并截断当前值）。

use core::marker::PhantomData;

use bevy::ecs::query::QueryData;
use bevy::ecs::schedule::{IntoScheduleConfigs, ScheduleConfigs};
use bevy::ecs::system::ScheduleSystem;
use bevy::prelude::*;

use prototype::resource::{Pool, PoolBundle, PoolViewMut};
use prototype::value::{Factor, Value};

use crate::attributes::{Constitution, Magic, Willpower};

/// 生命基准：`25 + 3.5 × CON`。
pub const BASE_HEALTH: i32 = 25;
/// 每点体质的生命。
pub const HEALTH_PER_CON: i32 = 350;
/// 耐力基准：`100 + 2 × WIL`。
pub const BASE_STAMINA: i32 = 100;
/// 每点意志的耐力。
pub const STAMINA_PER_WIL: i32 = 200;
/// 法力基准：`50 + 3 × MAG + 2 × WIL`。
pub const BASE_MANA: i32 = 50;
/// 每点魔力的法力。
pub const MANA_PER_MAG: i32 = 300;
/// 每点意志的法力。
pub const MANA_PER_WIL: i32 = 200;

/// 生命池。
#[derive(Component, Default, Debug, Clone, Copy, PartialEq, Eq)]
pub struct Health;

impl Pool for Health {
    type MaxInputSources = (Constitution,);
    // 之后接职业/种族/装备修正时，把关系类型加进这个元组即可。
    type MaxAdjustSources = ();
    type MaxParams = prototype::computed::NoParams;

    fn max_base<'w, 's>(
        inputs: <<Self::MaxInputSources as prototype::computed::InputSources>::QueryData as QueryData>::Item<'w, 's>,
        _params: &Self::MaxParams,
    ) -> Value {
        let (con,) = inputs;
        scale_add(BASE_HEALTH, *con.val(), HEALTH_PER_CON)
    }
}

/// 耐力池。
#[derive(Component, Default, Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stamina;

impl Pool for Stamina {
    type MaxInputSources = (Willpower,);
    type MaxAdjustSources = ();
    type MaxParams = prototype::computed::NoParams;

    fn max_base<'w, 's>(
        inputs: <<Self::MaxInputSources as prototype::computed::InputSources>::QueryData as QueryData>::Item<'w, 's>,
        _params: &Self::MaxParams,
    ) -> Value {
        let (wil,) = inputs;
        scale_add(BASE_STAMINA, *wil.val(), STAMINA_PER_WIL)
    }
}

/// 法力池。
#[derive(Component, Default, Debug, Clone, Copy, PartialEq, Eq)]
pub struct Mana;

impl Pool for Mana {
    type MaxInputSources = (Magic, Willpower);
    type MaxAdjustSources = ();
    type MaxParams = prototype::computed::NoParams;

    fn max_base<'w, 's>(
        inputs: <<Self::MaxInputSources as prototype::computed::InputSources>::QueryData as QueryData>::Item<'w, 's>,
        _params: &Self::MaxParams,
    ) -> Value {
        let (mag, wil) = inputs;
        let from_mag = multiply(*mag.val(), MANA_PER_MAG);
        let from_wil = multiply(*wil.val(), MANA_PER_WIL);
        Value::from_raw(
            Value::from_int(BASE_MANA)
                .raw()
                .saturating_add(from_mag.raw())
                .saturating_add(from_wil.raw()),
        )
    }
}

fn multiply(value: Value, percent: i32) -> Value {
    Value::from_raw(Factor::new(percent).apply(value.raw()))
}

fn scale_add(base: i32, value: Value, percent: i32) -> Value {
    Value::from_raw(
        Value::from_int(base)
            .raw()
            .saturating_add(multiply(value, percent).raw()),
    )
}

// ---------------------------------------------------------------------------
// 生成：池从满开始
// ---------------------------------------------------------------------------

/// 标记：这个池在第一次上限重算后被填满（配置生成的单位从满血开始）。
///
/// 每个池一个标记，所以三个池的填充互不干扰。
#[derive(Component, Clone, Copy)]
pub struct FillOnSpawn<P: Pool>(PhantomData<P>);

impl<P: Pool> Default for FillOnSpawn<P> {
    fn default() -> Self {
        Self(PhantomData)
    }
}

/// 三个池的初始化 bundle（当前值 0，随后由 [`fill_new_pools`] 填满）。
///
/// 不能在生成时直接写满：上限由 `Pool::recompute` 算出，此刻还是 0，
/// 直接写当前值会被重算系统截断到 0。
pub fn bundle() -> impl Bundle + Clone {
    (
        Health::bundle(Value::ZERO),
        FillOnSpawn::<Health>::default(),
        Stamina::bundle(Value::ZERO),
        FillOnSpawn::<Stamina>::default(),
        Mana::bundle(Value::ZERO),
        FillOnSpawn::<Mana>::default(),
    )
}

/// 新建的池从满开始：填一次，然后移除标记。
///
/// 必须在 `P::recompute` **之后**运行（否则上限仍是 0）。
/// 只对带 [`FillOnSpawn`] 的实体生效——手工构造的池（测试里的固定数值）
/// 不会被覆盖。
pub fn fill_new_pools<P: Pool>(
    mut commands: Commands,
    mut query: Query<(Entity, PoolViewMut<P>), With<FillOnSpawn<P>>>,
) {
    for (entity, mut view) in &mut query {
        view.fill();
        commands.entity(entity).remove::<FillOnSpawn<P>>();
    }
}

/// 三个池的重算 + 填充，按依赖顺序串联。
///
/// 顺序：先算上限（`recompute` 会截断当前值），再填满新池。
pub fn systems() -> ScheduleConfigs<ScheduleSystem> {
    (
        Health::recompute,
        Stamina::recompute,
        Mana::recompute,
        fill_new_pools::<Health>,
        fill_new_pools::<Stamina>,
        fill_new_pools::<Mana>,
    )
        .chain()
}

/// 测试/工具用：当前值 30、上限 60 这样的"受伤"池。
pub fn pool_with(current: i32, max: i32) -> PoolBundle<Health> {
    Health::bundle(Value::from_int(current)).with_max(Value::from_int(max))
}

/// 测试/工具用：上限给定的生命池。
///
/// 实体**不要**同时带 `Constitution`——`Pool::recompute` 的查询要求
/// `Final<Constitution>` 存在，缺它时这次写入不会被覆盖。
pub fn fixed_health(hp: i32) -> PoolBundle<Health> {
    let value = Value::from_int(hp);
    Health::bundle(value).with_max(value)
}

/// 测试/工具用：上限给定的耐力池（同上，别带 `Willpower`）。
pub fn fixed_stamina(amount: i32) -> PoolBundle<Stamina> {
    let value = Value::from_int(amount);
    Stamina::bundle(value).with_max(value)
}

/// 测试/工具用：上限给定的法力池（同上，别带 `Magic`/`Willpower`）。
pub fn fixed_mana(amount: i32) -> PoolBundle<Mana> {
    let value = Value::from_int(amount);
    Mana::bundle(value).with_max(value)
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::ecs::schedule::Schedule;
    use prototype::base::Final;
    use prototype::resource::{Current, Max};

    use crate::attributes::{self, AttributesProps};

    /// 建一个只有属性链 + 资源池的世界。
    fn world() -> World {
        let mut world = World::new();
        attributes::ensure_params(&mut world);
        world
    }

    fn run(world: &mut World) {
        let mut schedule = Schedule::default();
        schedule.add_systems((attributes::recompute_systems(), systems()).chain());
        schedule.run(world);
    }

    #[test]
    fn health_max_derives_from_constitution() {
        let mut world = world();
        let entity = attributes::spawn_block(
            &mut world,
            AttributesProps {
                constitution: 10,
                ..AttributesProps::default()
            },
            crate::components::CombatStats::default(),
        );
        world.entity_mut(entity).insert(bundle());
        run(&mut world);

        let max = world
            .get::<Final<Max<Health>>>(entity)
            .expect("生命上限")
            .val()
            .to_int();
        assert_eq!(max, 60, "25 + 3.5×10");
        assert_eq!(
            world
                .get::<Current<Health>>(entity)
                .unwrap()
                .current()
                .to_int(),
            60,
            "新池从满开始"
        );
    }

    #[test]
    fn constitution_change_rescales_and_clamps() {
        let mut world = world();
        let entity = attributes::spawn_block(
            &mut world,
            AttributesProps {
                constitution: 20,
                ..AttributesProps::default()
            },
            crate::components::CombatStats::default(),
        );
        world.entity_mut(entity).insert(bundle());
        run(&mut world);
        assert_eq!(
            world
                .get::<Current<Health>>(entity)
                .unwrap()
                .current()
                .to_int(),
            95,
            "25 + 3.5×20"
        );

        // 把体质调到 0：上限掉到 25，当前值被自动截断。
        if let Some(mut raw) = world.get_mut::<prototype::base::Raw<Constitution>>(entity) {
            raw.set(Value::from_int(0));
        }
        run(&mut world);
        let max = world
            .get::<Final<Max<Health>>>(entity)
            .unwrap()
            .val()
            .to_int();
        assert_eq!(max, 25);
        assert_eq!(
            world
                .get::<Current<Health>>(entity)
                .unwrap()
                .current()
                .to_int(),
            25,
            "上限变小后当前值自动截断"
        );
    }

    #[test]
    fn fixed_health_ignores_the_derivation_chain() {
        let mut world = world();
        let entity = world.spawn(fixed_health(100)).id();
        run(&mut world);
        assert_eq!(
            world
                .get::<Final<Max<Health>>>(entity)
                .unwrap()
                .val()
                .to_int(),
            100,
            "没有 Constitution 时不参与重算"
        );
    }
}
