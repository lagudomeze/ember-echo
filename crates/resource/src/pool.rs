//! 资源池：当前值 + 派生上限。

use core::marker::PhantomData;

use adjust::EntitySpec;
use bevy_ecs::{
    prelude::*,
    query::{QueryData, QueryFilter, ReadOnlyQueryData},
};
use recompute::{
    Asset, Assets, Computable, ComputedFilter, ComputedMut, Final, Handle, HandleTemplate,
};
use value::Milli;

/// 池上限的标记；`Max<Hp>` 与 `Max<Mana>` 是不同类型。
#[derive(Component, Debug, Clone)]
pub struct Max<P: Pool> {
    marker: PhantomData<P>,
    pub handle: Handle<P::MaxParams>,
}

pub struct MaxTemplate<P: Pool> {
    pub handle: HandleTemplate<P::MaxParams>,
}

impl<P: Pool> Default for MaxTemplate<P> {
    fn default() -> Self {
        Self {
            handle: Default::default(),
        }
    }
}

impl<P: Pool> Template for MaxTemplate<P> {
    type Output = Max<P>;

    fn build_template(
        &self,
        context: &mut bevy_ecs::template::TemplateContext,
    ) -> Result<Self::Output> {
        let handle = self.handle.build_template(context)?;

        Ok(Self::Output {
            marker: Default::default(),
            handle,
        })
    }

    fn clone_template(&self) -> Self {
        Self {
            handle: self.handle.clone_template(),
        }
    }
}

impl<P: Pool> FromTemplate for Max<P> {
    type Template = MaxTemplate<P>;
}

impl<P: Pool> Max<P> {
    #[expect(
        clippy::new_without_default,
        reason = "Max has a custom FromTemplate; adding Default would conflict with the blanket impl"
    )]
    pub fn new() -> Self {
        Self {
            marker: PhantomData,
            handle: Handle::<P::MaxParams>::default(),
        }
    }
}

/// 池的描述符。实现者是 ZST；上限公式写在它自己的 [`Pool::max_base`] 里。
pub trait Pool: Component {
    /// 上限修正来源（装备/天赋/状态）。
    type MaxSources: EntitySpec;
    type MaxInput: ReadOnlyQueryData;
    type MaxFilter: QueryFilter;
    type MaxParams: Asset + Clone;

    fn max_base<'w, 's>(
        input: &<Self::MaxInput as QueryData>::Item<'w, 's>,
        params: Option<&Self::MaxParams>,
    ) -> Milli;

    /// 初始化三件套：当前值 + 上限标记 + 上限缓存。
    fn bundle(current: Milli) -> impl Bundle + Clone
    where
        Self: Sized + Clone,
    {
        (
            Current::<Self>::new(current),
            Max::<Self>::new(),
            Final::<Max<Self>>::new(Milli::ZERO),
        )
    }
}

impl<P: Pool> Computable for Max<P> {
    type Input = P::MaxInput;
    type InputFilter = P::MaxFilter;
    type Params = P::MaxParams;

    #[inline]
    fn handle(&self) -> Option<&Handle<Self::Params>> {
        Some(&self.handle)
    }

    #[inline]
    fn compute_base<'w, 's>(
        input: &<Self::Input as QueryData>::Item<'w, 's>,
        params: Option<&Self::Params>,
    ) -> Milli {
        P::max_base(input, params)
    }
}

/// 当前值。
#[derive(Component, Debug, Clone, Copy)]
pub struct Current<P: Pool> {
    pub current: Milli,
    marker: PhantomData<P>,
}

impl<P: Pool> Default for Current<P> {
    fn default() -> Self {
        Self::new(Milli::ZERO)
    }
}

impl<P: Pool> Current<P> {
    pub const fn new(current: Milli) -> Self {
        Self {
            current,
            marker: PhantomData,
        }
    }

    pub const fn current(&self) -> Milli {
        self.current
    }

    pub fn mut_current(&mut self) -> &mut Milli {
        &mut self.current
    }
}

/// 上限的脏条件：输入变化 或 修正来源集合变化。
pub type PoolMaxFilter<P> = ComputedFilter<Max<P>, <P as Pool>::MaxSources>;

/// 重算上限，并把 current 截到新上限。
#[derive(QueryData)]
#[query_data(mutable)]
pub struct PoolMaxMut<P: Pool> {
    max: ComputedMut<Max<P>, <P as Pool>::MaxSources>,
    current: &'static mut Current<P>,
}

impl<'w, 's, P: Pool> PoolMaxMutItem<'w, 's, P> {
    pub fn recompute(&mut self, assets: &Assets<P::MaxParams>) {
        self.max.recompute(assets);
        let max = PoolMut::<P>::clamp_max(self.max.value());
        let next = PoolMut::<P>::clamp_zero_max(self.current.current(), max);
        if self.current.current() != next {
            *self.current.mut_current() = next;
        }
    }
}

/// 重算系统。
pub fn recompute_pool_system<P: Pool>(
    assets: Res<Assets<P::MaxParams>>,
    mut query: Query<PoolMaxMut<P>, PoolMaxFilter<P>>,
) {
    for mut item in &mut query {
        item.recompute(&assets);
    }
}

/// 只读视图：current + 最终 max。
#[derive(QueryData)]
pub struct PoolView<P: Pool> {
    value: &'static Current<P>,
    max: &'static Final<Max<P>>,
}

impl<'w, 's, P: Pool> PoolViewItem<'w, 's, P> {
    pub fn current(&self) -> Milli {
        self.value.current()
    }

    pub fn max(&self) -> Milli {
        self.max.value()
    }

    pub fn ratio(&self) -> Milli {
        PoolMut::<P>::ratio(self.current(), self.max())
    }

    pub fn is_empty(&self) -> bool {
        self.current() <= Milli::ZERO
    }

    pub fn is_full(&self) -> bool {
        self.current() >= self.max()
    }
}

/// 可写视图：current 可写，max 只读；所有修改都夹到 `[0, max]`。
#[derive(QueryData)]
#[query_data(mutable)]
pub struct PoolMut<P: Pool> {
    current: &'static mut Current<P>,
    max: &'static Final<Max<P>>,
}

impl<P: Pool> PoolMut<P> {
    pub fn clamp_max(max: Milli) -> Milli {
        max.max(Milli::ZERO)
    }

    pub fn clamp_zero_max(value: Milli, max: Milli) -> Milli {
        value.max(Milli::ZERO).min(Self::clamp_max(max))
    }

    pub fn ratio(current: Milli, max: Milli) -> Milli {
        let max = Self::clamp_max(max);
        if max <= Milli::ZERO {
            return Milli::ZERO;
        }
        Milli::from_f32(current.to_f32_for_display() / max.to_f32_for_display())
    }
}

impl<'w, 's, P: Pool> PoolMutItem<'w, 's, P> {
    pub fn current(&self) -> Milli {
        self.current.current()
    }

    pub fn max(&self) -> Milli {
        self.max.value()
    }

    pub fn ratio(&self) -> Milli {
        PoolMut::<P>::ratio(self.current(), self.max())
    }

    pub fn set_current(&mut self, current: Milli) {
        let max = PoolMut::<P>::clamp_max(self.max());
        *self.current.mut_current() = PoolMut::<P>::clamp_zero_max(current, max);
    }

    pub fn spend(&mut self, amount: Milli) -> bool {
        // 0 点消耗是合法的（免费技能/反应技）：请求"花 0"应该成功。
        if amount < Milli::ZERO {
            return false;
        }
        let current = self.current();
        if current < amount {
            return false;
        }
        *self.current.mut_current() = current - amount;
        true
    }

    pub fn restore(&mut self, amount: Milli) -> Milli {
        if amount <= Milli::ZERO {
            return Milli::ZERO;
        }
        let max = PoolMut::<P>::clamp_max(self.max());
        let before = self.current();
        let next = (before + amount).min(max);
        *self.current.mut_current() = next;
        next - before
    }

    pub fn fill(&mut self) {
        *self.current.mut_current() = PoolMut::<P>::clamp_max(self.max());
    }

    /// 扣血/扣资源；返回是否击杀（从正数降到 0）。
    pub fn take(&mut self, amount: Milli) -> bool {
        if amount <= Milli::ZERO {
            return false;
        }
        let before = self.current();
        let after = (before - amount).max(Milli::ZERO);
        *self.current.mut_current() = after;
        before > Milli::ZERO && after == Milli::ZERO
    }

    pub fn is_empty(&self) -> bool {
        self.current() <= Milli::ZERO
    }

    pub fn is_full(&self) -> bool {
        self.current() >= self.max()
    }
}

// ---------------------------------------------------------------------------
// 新池填满
// ---------------------------------------------------------------------------

/// 标记：这个池在第一次上限重算后被填满（配置生成的角色从满血开始）。
///
/// 每个池一个标记，所以三个池的填充互不干扰；手工构造的固定数值池不带这个标记，
/// 不会被覆盖。
#[derive(Component, Debug, Clone, Copy)]
pub struct FillOnSpawn<P: Pool>(PhantomData<P>);

impl<P: Pool> Default for FillOnSpawn<P> {
    fn default() -> Self {
        Self(PhantomData)
    }
}

/// 新池从满开始：填一次，然后移除标记。
///
/// 必须排在池上限重算**之后**运行——否则上限还是 0，填完立刻被夹回 0。
pub fn fill_new_pools<P: Pool>(
    mut commands: Commands,
    mut query: Query<(Entity, PoolMut<P>), With<FillOnSpawn<P>>>,
) {
    for (entity, mut view) in &mut query {
        view.fill();
        commands.entity(entity).remove::<FillOnSpawn<P>>();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use adjust::{Adjust, restore_empty};
    use bevy_ecs::schedule::Schedule;
    use recompute::NoParams;

    #[derive(Component, Debug, Clone, Copy)]
    struct Hp;

    #[derive(Component, Debug, Clone, Copy, Default)]
    struct BaseMaxHealth(Milli);

    #[derive(Component)]
    #[relationship(relationship_target = Gears)]
    struct GearOf(Entity);

    #[derive(Component, Default)]
    #[relationship_target(relationship = GearOf)]
    #[component(on_remove = restore_empty::<Gears>)]
    struct Gears(Vec<Entity>);

    impl Pool for Hp {
        type MaxSources = (Gears,);
        type MaxInput = &'static BaseMaxHealth;
        type MaxFilter = Changed<BaseMaxHealth>;
        type MaxParams = NoParams;

        fn max_base<'w, 's>(
            input: &<Self::MaxInput as QueryData>::Item<'w, 's>,
            _params: Option<&Self::MaxParams>,
        ) -> Milli {
            input.0
        }
    }

    fn setup(current: Milli, max: Milli) -> (World, Schedule, Entity) {
        let mut world = World::new();
        world.init_resource::<Assets<NoParams>>();
        let entity = world
            .spawn((Hp::bundle(current), BaseMaxHealth(max), Gears::default()))
            .id();
        let mut schedule = Schedule::default();
        schedule.add_systems(recompute_pool_system::<Hp>);
        (world, schedule, entity)
    }

    #[test]
    fn current_is_clamped_to_max() {
        let (mut world, mut schedule, entity) = setup(Milli::from_int(100), Milli::from_int(60));
        schedule.run(&mut world);

        assert_eq!(
            world.get::<Current<Hp>>(entity).unwrap().current(),
            Milli::from_int(60)
        );
        assert_eq!(
            world.get::<Final<Max<Hp>>>(entity).unwrap().value(),
            Milli::from_int(60)
        );
    }

    #[test]
    fn max_modifier_goes_through_derived() {
        let (mut world, mut schedule, entity) = setup(Milli::from_int(100), Milli::from_int(60));
        world.spawn((GearOf(entity), Adjust::<Max<Hp>>::flat(Milli::from_int(20))));
        world.flush();

        schedule.run(&mut world);

        assert_eq!(
            world.get::<Final<Max<Hp>>>(entity).unwrap().value(),
            Milli::from_int(80)
        );
        assert_eq!(
            world.get::<Current<Hp>>(entity).unwrap().current(),
            Milli::from_int(80)
        );
    }

    #[test]
    fn view_and_mut_clamp_spend_and_restore() {
        let (mut world, mut schedule, _entity) = setup(Milli::from_int(100), Milli::from_int(60));
        schedule.run(&mut world);

        let mut query = world.query::<PoolView<Hp>>();
        let view = query.single(&world).unwrap();
        assert_eq!(view.current(), Milli::from_int(60));
        assert_eq!(view.max(), Milli::from_int(60));
        assert!(view.is_full());

        let mut query = world.query::<PoolMut<Hp>>();
        let mut view = query.single_mut(&mut world).unwrap();
        assert!(view.spend(Milli::from_int(30)));
        assert_eq!(view.current(), Milli::from_int(30));
        assert_eq!(view.restore(Milli::from_int(100)), Milli::from_int(30));
        assert!(view.is_full());
        assert!(view.take(Milli::from_int(100)));
        assert!(view.is_empty());
    }

    #[test]
    fn zero_cost_spend_succeeds_and_negative_cost_fails() {
        let (mut world, mut schedule, _entity) = setup(Milli::from_int(100), Milli::from_int(60));
        schedule.run(&mut world);

        let mut query = world.query::<PoolMut<Hp>>();
        let mut view = query.single_mut(&mut world).unwrap();
        // 免费技能/反应技：消耗 0 必须成功，否则"零消耗"会被当成资源不足。
        assert!(view.spend(Milli::ZERO), "0 点消耗应成功");
        assert_eq!(view.current(), Milli::from_int(60), "0 点消耗不改当前值");
        assert!(!view.spend(-Milli::from_int(1)), "负数消耗非法");
    }
}
