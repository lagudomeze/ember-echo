//! 资源：**池**与**刻度**。
//!
//! ## 池是 ZST + 三个组件
//!
//! ```text
//! Hp                  ZST 描述符（上限公式写在它的 `Computeable` 里）
//! Current<Hp>        当前值组件
//! Max<Hp>             上限类型标记（复用 `Hp` 的公式）
//! Final<Max<Hp>>     上限的最终值（对抗/UI 读这里）
//! ```
//!
//! 业务只实现 [`Pool`]（+ 一次 `Computeable`），调用 `Hp::bundle(current)`
//! 得到三件套；重算走 [`PoolMaxMut::recompute`]（重算上限的同时截断 current）。
//!
//! ## 资源类型（按 <https://te4.org/wiki/Resources>）
//!
//! - [`Pool`]：Life / Mana / Stamina / Vim / Psi / Souls / Steam / Air /
//!   Positive / Negative energy / Feedback / Hate。
//! - [`Gauge`]：Equilibrium（目标 0）、Paradox（目标由 Spacetime Tuning 设定）。
//!
//! **速率、回复、衰减都不在机制层**：`GaugeValue` 只存 current/target；
//! `Pool` 只负责“current 不能超过 Final<Max>”与状态访问。

use core::marker::PhantomData;

use bevy::ecs::bundle::Bundle;
use bevy::ecs::component::Component;
use bevy::ecs::query::{QueryData, ReadOnlyQueryData};

use prototype::base::Final;
use prototype::relationship::EntityIter;
use prototype::util::{Computeable, ComputedFilter, ComputedMut};
use prototype::value::Value;

/// 池的上限类型标记。`Max<Hp>` 与 `Max<Mana>` 是不同类型。
#[derive(Component, Clone, Copy)]
pub struct Max<P: Pool> {
    marker: PhantomData<P>,
}

impl<P: Pool> Max<P> {
    pub const fn new() -> Self {
        Self {
            marker: PhantomData,
        }
    }
}

impl<P: Pool> Default for Max<P> {
    fn default() -> Self {
        Self::new()
    }
}

// ---------------------------------------------------------------------------
// Pool：ZST 描述符
// ---------------------------------------------------------------------------

/// 池的描述符。实现者是 ZST；上限公式由它自己的 `Computeable` 实现提供，
/// 实体上的标记 `Max<Self>` 通过 blanket impl 复用同一份公式。
pub trait Pool: Component {
    type MaxAdjustSources: ReadOnlyQueryData;

    /// 初始化三件套：当前值 + 上限标记 + 上限缓存（上限由重算系统写入）。
    fn bundle(current: Value) -> impl Bundle + Clone
    where
        Self: Sized + Clone,
    {
        (
            Current::<Self>::new(current),
            Max::<Self>::default(),
            Final::<Max<Self>>::default(),
        )
    }
}

/// 池的当前值组件。
#[derive(Component, Copy, Clone)]
pub struct Current<P: Pool> {
    current: Value,
    marker: PhantomData<P>,
}

impl<P: Pool> Current<P> {
    pub const fn new(current: Value) -> Self {
        Self {
            current,
            marker: PhantomData,
        }
    }

    pub const fn current(&self) -> Value {
        self.current
    }

    pub fn mut_current(&mut self) -> &mut Value {
        &mut self.current
    }
}

/// 池上限的脏条件：输入变化 或 修正来源集合变化。
pub type PoolMaxFilter<P> = ComputedFilter<Max<P>, <P as Pool>::MaxAdjustSources>;

/// 重算视图：上限（含修正）+ 当前值（只给重算系统用）。
#[derive(QueryData)]
#[query_data(mutable)]
pub struct PoolMaxMut<P: Pool>
where
    Max<P>: Computeable,
{
    max: ComputedMut<Max<P>, <P as Pool>::MaxAdjustSources>,
    current: &'static mut Current<P>,
}

impl<'w, 's, P: Pool> PoolMaxMutItem<'w, 's, P>
where
    Max<P>: Computeable,
    <<<P as Pool>::MaxAdjustSources as QueryData>::ReadOnly as QueryData>::Item<'w, 's>: EntityIter,
{
    /// 重算上限，并把 current 截到新上限（两件事是一个原子操作）。
    pub fn recompute(&mut self) {
        self.max.recompute();

        let max = PoolMut::<P>::clamp_max(*self.max.val());
        let next = PoolMut::<P>::clamp_zero_max(self.current.current(), max);
        if self.current.current() != next {
            *self.current.mut_current() = next;
        }
    }
}

// ---------------------------------------------------------------------------
// View / 系统
// ---------------------------------------------------------------------------

/// 只读视图：current + 最终 max。
#[derive(QueryData)]
pub struct PoolView<P: Pool> {
    pub value: &'static Current<P>,
    pub max: &'static Final<Max<P>>,
}

impl<'w, 's, P: Pool> PoolViewItem<'w, 's, P> {
    pub fn current(&self) -> Value {
        self.value.current()
    }

    pub fn max(&self) -> Value {
        *self.max.val()
    }

    pub fn ratio(&self) -> Value {
        PoolMut::<P>::ratio(self.current(), self.max())
    }

    /// 当前值为 0（"空了"）。
    pub fn is_empty(&self) -> bool {
        self.current().raw() <= 0
    }

    /// 当前值达到上限。
    pub fn is_full(&self) -> bool {
        self.current().raw() >= self.max().raw()
    }
}

/// 可变视图：current 可写，max 只读；所有修改都会被 `[0, max]` 夹取。
///
/// 与 [`PoolMaxMut`] 分开：重算要求实体的公式输入组件存在，而"只花/恢复当前值"
/// 不需要，不能被重算的匹配条件绑住（固定上限的工具单位就没有属性块）。
#[derive(QueryData)]
#[query_data(mutable)]
pub struct PoolMut<P: Pool> {
    pub current: &'static mut Current<P>,
    pub max: &'static Final<Max<P>>,
}

impl<P: Pool> PoolMut<P> {
    /// 上限至少为 0。
    pub fn clamp_max(max: Value) -> Value {
        if max.raw() < 0 { Value::ZERO } else { max }
    }

    /// 当前值夹到 `[0, max]`。
    pub fn clamp_zero_max(value: Value, max: Value) -> Value {
        if value.raw() < 0 {
            Value::ZERO
        } else if value.raw() > max.raw() {
            max
        } else {
            value
        }
    }

    /// `current / max`（上限非正时为 0）。
    pub fn ratio(current: Value, max: Value) -> Value {
        let max = Self::clamp_max(max);
        if max.raw() <= 0 {
            return Value::ZERO;
        }
        Value::from_raw(
            ((current.raw() as i64).saturating_mul(Value::SCALE as i64) / max.raw() as i64) as i32,
        )
    }
}

impl<'w, 's, P: Pool> PoolMutItem<'w, 's, P> {
    pub fn current(&self) -> Value {
        self.current.current()
    }

    pub fn max(&self) -> Value {
        *self.max.val()
    }

    pub fn ratio(&self) -> Value {
        PoolMut::<P>::ratio(self.current(), self.max())
    }

    pub fn set_current(&mut self, current: Value) {
        let current = PoolMut::<P>::clamp_zero_max(current, PoolMut::<P>::clamp_max(self.max()));
        *self.current.mut_current() = current;
    }

    pub fn spend(&mut self, amount: Value) -> bool {
        if amount.raw() < 0 {
            return false;
        }
        let current = self.current.current();
        if current < amount {
            return false;
        }
        *self.current.mut_current() = Value::from_raw(current.raw() - amount.raw());
        true
    }

    pub fn restore(&mut self, amount: Value) -> Value {
        if amount.raw() <= 0 {
            return Value::ZERO;
        }
        let max = PoolMut::<P>::clamp_max(self.max());
        let before = self.current.current();
        let next = before.raw().saturating_add(amount.raw()).min(max.raw());
        *self.current.mut_current() = Value::from_raw(next);
        Value::from_raw(next - before.raw())
    }

    pub fn fill(&mut self) {
        *self.current.mut_current() = PoolMut::<P>::clamp_max(self.max());
    }

    pub fn is_empty(&self) -> bool {
        self.current().raw() <= 0
    }

    pub fn is_full(&self) -> bool {
        self.current().raw() >= self.max().raw()
    }
}

// ---------------------------------------------------------------------------
// Gauge
// ---------------------------------------------------------------------------

/// 无上限的刻度：只存 current / target，不定义"怎么移动"。
/// Gauge 是 ZST 描述符；数据在 [`GaugeValue`]。
pub trait Gauge: Component {
    fn bundle(current: Value, target: Value) -> GaugeValue<Self>
    where
        Self: Sized,
    {
        GaugeValue::new(current, target)
    }
}

/// 无上限刻度的数据组件。
#[derive(Component, Clone, Copy)]
pub struct GaugeValue<P: Gauge> {
    current: Value,
    target: Value,
    marker: PhantomData<P>,
}

impl<P: Gauge> GaugeValue<P> {
    pub const fn new(current: Value, target: Value) -> Self {
        Self {
            current,
            target,
            marker: PhantomData,
        }
    }

    pub const fn current(&self) -> Value {
        self.current
    }

    pub const fn target(&self) -> Value {
        self.target
    }

    pub fn mut_current(&mut self) -> &mut Value {
        &mut self.current
    }

    pub fn mut_target(&mut self) -> &mut Value {
        &mut self.target
    }
}

/// 只读刻度视图。
#[derive(QueryData)]
pub struct GaugeView<P: Gauge> {
    pub value: &'static GaugeValue<P>,
}

impl<'w, 's, P: Gauge> GaugeViewItem<'w, 's, P> {
    pub fn current(&self) -> Value {
        self.value.current()
    }

    pub fn target(&self) -> Value {
        self.value.target()
    }

    pub fn diff(&self) -> Value {
        Value::from_raw(self.target().raw().saturating_sub(self.current().raw()))
    }

    pub fn distance(&self) -> Value {
        let diff = self.target().raw() as i64 - self.current().raw() as i64;
        Value::from_raw(diff.unsigned_abs().min(i32::MAX as u64) as i32)
    }

    pub fn is_at_target(&self) -> bool {
        self.current().raw() == self.target().raw()
    }
}

/// 可写刻度视图：上层决定每回合移动多少。
#[derive(QueryData)]
#[query_data(mutable)]
pub struct GaugeViewMut<P: Gauge> {
    pub value: &'static mut GaugeValue<P>,
}

impl<'w, 's, P: Gauge> GaugeViewMutItem<'w, 's, P> {
    pub fn current(&self) -> Value {
        self.value.current()
    }

    pub fn target(&self) -> Value {
        self.value.target()
    }

    pub fn set_current(&mut self, current: Value) {
        *self.value.mut_current() = current;
    }

    pub fn add(&mut self, delta: Value) {
        let current = self.value.current();
        *self.value.mut_current() = Value::from_raw(current.raw().saturating_add(delta.raw()));
    }

    pub fn set_target(&mut self, target: Value) {
        *self.value.mut_target() = target;
    }

    pub fn diff(&self) -> Value {
        Value::from_raw(self.target().raw().saturating_sub(self.current().raw()))
    }

    pub fn distance(&self) -> Value {
        let diff = self.target().raw() as i64 - self.current().raw() as i64;
        Value::from_raw(diff.unsigned_abs().min(i32::MAX as u64) as i32)
    }

    pub fn is_at_target(&self) -> bool {
        self.current().raw() == self.target().raw()
    }
}

// ---------------------------------------------------------------------------
// 测试
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::ecs::prelude::*;
    use bevy::ecs::schedule::Schedule;

    use crate::attributes::BaseStat;
    use prototype::base::Adjust;
    use prototype::value::Factor;

    fn v(n: i32) -> Value {
        Value::from_int(n)
    }

    #[derive(Component)]
    #[relationship(relationship_target = Gears)]
    struct GearOf(Entity);

    #[derive(Component, Default)]
    #[relationship_target(relationship = GearOf)]
    struct Gears(Vec<Entity>);

    #[derive(Component, Default, Clone)]
    struct Constitution;

    impl BaseStat for Constitution {}

    #[derive(Component, Clone, Copy)]
    struct Hp;

    /// 公式写在池描述符自己的 `Computeable` 上；`Max<Hp>` 自动复用。
    impl Computeable for Max<Hp> {
        type Input = (&'static Final<Constitution>,);
        type InputFilter = Changed<Final<Constitution>>;

        fn compute_base<'w, 's>(input: &<Self::Input as QueryData>::Item<'w, 's>) -> Value {
            let (con,) = input;
            Value::from_raw(25_000 + Factor::new(350).apply(con.val().raw()))
        }
    }

    impl Pool for Hp {
        type MaxAdjustSources = (&'static Gears,);
    }

    fn recompute_hp(mut query: Query<PoolMaxMut<Hp>, PoolMaxFilter<Hp>>) {
        for mut view in &mut query {
            view.recompute();
        }
    }

    fn world() -> World {
        World::new()
    }

    fn schedule() -> Schedule {
        let mut schedule = Schedule::default();
        schedule.add_systems(recompute_hp);
        schedule
    }

    fn spawn_hp(world: &mut World, con: i32) -> Entity {
        world
            .spawn((
                Hp::bundle(v(100)),
                Gears::default(),
                Constitution::bundle(v(con)),
            ))
            .id()
    }

    #[test]
    fn current_is_clamped_to_resolved_max() {
        let mut world = world();
        let entity = spawn_hp(&mut world, 10); // 25 + 3.5×10 = 60
        let mut schedule = schedule();
        schedule.run(&mut world);

        let value = world.get::<Current<Hp>>(entity).unwrap();
        assert_eq!(value.current(), v(60), "100 被截到 60");

        let max = world.get::<Final<Max<Hp>>>(entity).unwrap();
        assert_eq!(*max.val(), v(60));
    }

    #[test]
    fn max_modifier_goes_through_derived() {
        let mut world = world();
        let entity = spawn_hp(&mut world, 10);

        world.spawn((GearOf(entity), Adjust::<Max<Hp>>::Flat(v(20), PhantomData)));
        world.flush();

        let mut schedule = schedule();
        schedule.run(&mut world);

        assert_eq!(
            *world.get::<Final<Max<Hp>>>(entity).unwrap().val(),
            v(80),
            "60（CON）+ 20（装备）"
        );
        assert_eq!(
            world.get::<Current<Hp>>(entity).unwrap().current(),
            v(80),
            "当前值被最终上限截断"
        );
    }

    #[test]
    fn pool_view_reads_final_values() {
        let mut world = world();
        spawn_hp(&mut world, 10);
        let mut schedule = schedule();
        schedule.run(&mut world);

        let mut query = world.query::<PoolView<Hp>>();
        let view = query.single(&world).unwrap();
        assert_eq!(view.current(), v(60));
        assert_eq!(view.max(), v(60));
        assert_eq!(view.ratio(), Value::ONE);
    }

    #[test]
    fn pool_view_mut_spends_restores_and_clamps() {
        let mut world = world();
        spawn_hp(&mut world, 10);
        let mut schedule = schedule();
        schedule.run(&mut world);

        let mut query = world.query::<PoolMut<Hp>>();
        let mut view = query.single_mut(&mut world).unwrap();
        assert!(view.spend(v(30)));
        assert_eq!(view.current(), v(30));
        assert_eq!(view.restore(v(100)), v(30), "恢复到 max 60");
        assert!(view.is_full());

        view.set_current(v(999));
        assert_eq!(view.current(), v(60), "set_current 被上限夹取");
        view.set_current(v(-10));
        assert_eq!(view.current(), Value::ZERO, "set_current 被下限夹取");
    }

    #[test]
    fn bundle_has_exactly_three_components() {
        let mut world = world();
        let entity = spawn_hp(&mut world, 10);
        assert!(world.get::<Current<Hp>>(entity).is_some());
        assert!(world.get::<Max<Hp>>(entity).is_some());
        assert!(world.get::<Final<Max<Hp>>>(entity).is_some());
    }

    #[test]
    fn gauge_diff_is_signed_and_viewmut_writes() {
        #[derive(Component)]
        struct Paradox;
        impl Gauge for Paradox {}

        let mut world = World::new();
        let entity = world.spawn(Paradox::bundle(v(10), v(30))).id();

        {
            let mut query = world.query::<GaugeViewMut<Paradox>>();
            let mut gauge = query.single_mut(&mut world).unwrap();
            assert_eq!(gauge.diff(), v(20));
            assert_eq!(gauge.distance(), v(20));

            gauge.set_current(v(40));
            assert_eq!(gauge.diff(), v(-10));
            assert_eq!(gauge.distance(), v(10));

            gauge.add(v(-20));
            assert_eq!(gauge.current(), v(20));
            gauge.set_target(v(100));
            assert_eq!(gauge.target(), v(100));
        }

        let mut query = world.query::<GaugeView<Paradox>>();
        let read = query.single(&world).unwrap();
        assert_eq!(read.current(), v(20));
        assert_eq!(read.target(), v(100));
        assert!(!read.is_at_target());
        assert_eq!(read.distance(), v(80));
        assert!(world.get::<GaugeValue<Paradox>>(entity).is_some());
    }
}
