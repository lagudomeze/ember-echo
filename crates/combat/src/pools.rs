//! 生命 / 法力 / 精力，以及可选的扣费。

use core::marker::PhantomData;

use bevy_asset::Asset;
use bevy_ecs::{prelude::*, query::QueryData};
use bevy_reflect::TypePath;
use bevy_scene::{Scene, SceneComponent, bsn};
use recompute::Final;
use resource::{Current, Max, Pool, PoolMut};
use serde::Deserialize;
use value::{Factor, Milli};

/// 池上限的公式参数。
#[derive(Asset, TypePath, Deserialize, Debug, Clone, Copy)]
pub struct VitalsParams {
    pub health_base: Milli,
    pub health_per_con: Factor,
    pub mana_base: Milli,
    pub mana_per_mag: Factor,
    pub mana_per_wil: Factor,
    pub stamina_base: Milli,
    pub stamina_per_wil: Factor,
}

impl Default for VitalsParams {
    fn default() -> Self {
        Self {
            health_base: Milli::from_int(25),
            health_per_con: Factor::from_percent(350),
            mana_base: Milli::from_int(50),
            mana_per_mag: Factor::from_percent(300),
            mana_per_wil: Factor::from_percent(200),
            stamina_base: Milli::from_int(100),
            stamina_per_wil: Factor::from_percent(200),
        }
    }
}

/// 池的场景参数。
#[derive(Debug, Clone, Default)]
pub struct PoolProps {
    pub current: i32,
    pub params_path: String,
}

/// 生命池。
#[derive(SceneComponent, Debug, Clone, Default)]
#[scene(PoolProps)]
pub struct Health;

impl Health {
    fn scene(props: PoolProps) -> impl Scene {
        let current = Milli::from_int(props.current);
        let path = props.params_path;
        bsn! {
            Max::<Self> {handle:path}
            Current::<Self> { current: current }
            Final::<Max<Self>>{value: 100 }
        }
    }
}

/// 法力池。
#[derive(Debug, Clone, Default, SceneComponent)]
#[scene(PoolProps)]
pub struct Mana;

impl Mana {
    fn scene(props: PoolProps) -> impl Scene {
        let current = Milli::from_int(props.current);
        let path = props.params_path;
        bsn! {
            Max::<Self> {handle:path}
            Current::<Self> { current: current }
            Final::<Max<Self>>{value: 100 }
        }
    }
}

/// 精力池。
#[derive(Debug, Clone, Default, SceneComponent)]
#[scene(PoolProps)]
pub struct Stamina;

impl Stamina {
    fn scene(props: PoolProps) -> impl Scene {
        let current = Milli::from_int(props.current);
        let path = props.params_path;
        bsn! {
            Max::<Self> {handle:path}
            Current::<Self> { current: current }
            Final::<Max<Self>>{value: 100 }
        }
    }
}

/// 修改来源（职业 / 种族 / 天赋 / 装备）。
#[derive(Component, Debug, Clone, Copy)]
#[relationship(relationship_target = Modifiers)]
pub struct ModifierOf(pub Entity);

/// 角色 → 修改来源集合。
#[derive(Component, Debug, Clone, Default)]
#[relationship_target(relationship = ModifierOf)]
#[component(on_remove = adjust::restore_empty::<Modifiers>)]
pub struct Modifiers(Vec<Entity>);

type ConChanged = Changed<Final<crate::stats::Constitution>>;
type MagWilChanged = Or<(
    Changed<Final<crate::stats::Magic>>,
    Changed<Final<crate::stats::Willpower>>,
)>;
type WilChanged = Changed<Final<crate::stats::Willpower>>;

impl Pool for Health {
    type MaxSources = (Modifiers,);
    type MaxInput = crate::stats::StatsView;
    type MaxFilter = ConChanged;
    type MaxParams = VitalsParams;

    fn max_base<'w, 's>(
        input: &<Self::MaxInput as QueryData>::Item<'w, 's>,
        params: Option<&VitalsParams>,
    ) -> Milli {
        let params = params.copied().unwrap_or_default();
        params.health_base + input.constitution.value() * params.health_per_con
    }
}

impl Pool for Mana {
    type MaxSources = (Modifiers,);
    type MaxInput = crate::stats::StatsView;
    type MaxFilter = MagWilChanged;
    type MaxParams = VitalsParams;

    fn max_base<'w, 's>(
        input: &<Self::MaxInput as QueryData>::Item<'w, 's>,
        params: Option<&VitalsParams>,
    ) -> Milli {
        let params = params.copied().unwrap_or_default();
        params.mana_base
            + input.magic.value() * params.mana_per_mag
            + input.willpower.value() * params.mana_per_wil
    }
}

impl Pool for Stamina {
    type MaxSources = (Modifiers,);
    type MaxInput = crate::stats::StatsView;
    type MaxFilter = WilChanged;
    type MaxParams = VitalsParams;

    fn max_base<'w, 's>(
        input: &<Self::MaxInput as QueryData>::Item<'w, 's>,
        params: Option<&VitalsParams>,
    ) -> Milli {
        let params = params.copied().unwrap_or_default();
        params.stamina_base + input.willpower.value() * params.stamina_per_wil
    }
}

/// 某个池的扣费数量。
#[derive(Component, Debug, Clone, Copy)]
pub struct Cost<T: Pool> {
    amount: Milli,
    marker: PhantomData<T>,
}

impl<T: Pool> Cost<T> {
    pub const fn new(amount: Milli) -> Self {
        Self {
            amount,
            marker: PhantomData,
        }
    }

    pub const fn amount(&self) -> Milli {
        self.amount
    }
}

impl<T: Pool> Default for Cost<T> {
    fn default() -> Self {
        Self::new(Milli::ZERO)
    }
}

/// 三个池的当前值。
#[derive(QueryData)]
#[query_data(mutable)]
pub struct PoolsView {
    pub health: PoolMut<Health>,
    pub mana: PoolMut<Mana>,
    pub stamina: PoolMut<Stamina>,
}

/// 一个实体上所有可能的扣费；没有对应组件的为 `None`。
#[derive(QueryData)]
pub struct CostsView {
    pub health: Option<&'static Cost<Health>>,
    pub mana: Option<&'static Cost<Mana>>,
    pub stamina: Option<&'static Cost<Stamina>>,
}

/// 扣费失败的原因。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Insufficient {
    Health { required: Milli, available: Milli },
    Mana { required: Milli, available: Milli },
    Stamina { required: Milli, available: Milli },
}

impl CostsViewItem<'_, '_> {
    /// 先全部检查，再一起扣；失败时不扣任何资源。
    pub fn deduct(&self, pools: &mut PoolsViewItem<'_, '_>) -> Result<(), Insufficient> {
        if let Some(cost) = self.health {
            let available = pools.health.current();
            if available < cost.amount() {
                return Err(Insufficient::Health {
                    required: cost.amount(),
                    available,
                });
            }
        }
        if let Some(cost) = self.mana {
            let available = pools.mana.current();
            if available < cost.amount() {
                return Err(Insufficient::Mana {
                    required: cost.amount(),
                    available,
                });
            }
        }
        if let Some(cost) = self.stamina {
            let available = pools.stamina.current();
            if available < cost.amount() {
                return Err(Insufficient::Stamina {
                    required: cost.amount(),
                    available,
                });
            }
        }

        if let Some(cost) = self.health {
            pools.health.spend(cost.amount());
        }
        if let Some(cost) = self.mana {
            pools.mana.spend(cost.amount());
        }
        if let Some(cost) = self.stamina {
            pools.stamina.spend(cost.amount());
        }
        Ok(())
    }
}
