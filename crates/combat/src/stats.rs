//! 六项基础属性。

use std::marker::PhantomData;

use adjust::EntitySpec;
use bevy_ecs::schedule::{IntoScheduleConfigs, Schedule, ScheduleConfigs};
use bevy_ecs::system::ScheduleSystem;
use bevy_ecs::{prelude::*, query::QueryData};
use bevy_scene::{Scene, SceneComponent, bsn};
use recompute::{Computable, Final, NoParams, recompute_system};
use value::Milli;

/// 基础属性的场景参数。
#[derive(Component, Debug, Clone, Copy, Default)]
pub struct Stat<T: StatTag> {
    marker: PhantomData<T>,
    value: Milli,
}

impl<T: StatTag> Stat<T> {
    pub const fn new(value: Milli) -> Self {
        Self {
            marker: PhantomData,
            value,
        }
    }
}

pub trait StatTag: 'static + Send + Sync {}

impl<T> Computable for Stat<T>
where
    T: StatTag,
{
    type Input = &'static Self;

    type InputFilter = Changed<Self>;

    // maybe to configfile
    type Params = NoParams;

    #[inline]
    fn compute_base<'w, 's>(
        input: &<Self::Input as QueryData>::Item<'w, 's>,
        _: Option<&Self::Params>,
    ) -> Milli {
        input.value
    }
}

macro_rules! tags {
    ($($T:ident),*) => {
        $(
            #[derive(Debug, Clone, Copy, Default)]
            pub struct $T;
            impl StatTag for $T {}

        )*
    };
}

tags!(
    StrengthTag,
    DexterityTag,
    ConstitutionTag,
    MagicTag,
    WillpowerTag,
    CunningTag
);

/// 力量。
pub type Strength = Stat<StrengthTag>;
/// 敏捷。
pub type Dexterity = Stat<DexterityTag>;
/// 体质。
pub type Constitution = Stat<ConstitutionTag>;
/// 魔法。
pub type Magic = Stat<MagicTag>;
/// 意志。
pub type Willpower = Stat<WillpowerTag>;
/// 狡诈。
pub type Cunning = Stat<CunningTag>;

#[derive(SceneComponent, Debug, Clone, Copy, Default)]
#[scene(StatsProps)]
pub struct Stats;

#[derive(Debug, Default)]
pub struct StatsProps {
    pub strength: i32,
    pub dexterity: i32,
    pub constitution: i32,
    pub magic: i32,
    pub willpower: i32,
    pub cunning: i32,
}

impl Stats {
    pub fn scene(props: StatsProps) -> impl Scene {
        let StatsProps {
            strength,
            dexterity,
            constitution,
            magic,
            willpower,
            cunning,
        } = props;
        let strength = Milli::from_int(strength);
        let dexterity = Milli::from_int(dexterity);
        let constitution = Milli::from_int(constitution);
        let magic = Milli::from_int(magic);
        let willpower = Milli::from_int(willpower);
        let cunning = Milli::from_int(cunning);
        bsn! {
            Stat::<StrengthTag> { value: strength }
            Final::<Strength>
            Stat::<DexterityTag> { value: dexterity }
            Final::<Dexterity>
            Stat::<ConstitutionTag> { value: constitution }
            Final::<Constitution>
            Stat::<MagicTag> { value: magic }
            Final::<Magic>
            Stat::<WillpowerTag> { value: willpower }
            Final::<Willpower>
            Stat::<CunningTag> { value: cunning }
            Final::<Cunning>
        }
    }
}

/// 角色等级：伤害成长曲线与制造需求的输入。
///
/// 它**不是**属性（没有修正来源、不参与对抗计算），只是角色身上的标量；
/// 放在 `combat` 是因为战斗成长与制造门槛共用同一个"等级"概念。
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Level(pub u32);

impl Default for Level {
    fn default() -> Self {
        // 等级从 1 起：`Level::default()` 必须是 1，否则制造需求的等级门槛会被静默放宽。
        Self(1)
    }
}

/// 六项基础属性的最终值。
#[derive(QueryData)]
pub struct StatsView {
    pub strength: &'static Final<Strength>,
    pub dexterity: &'static Final<Dexterity>,
    pub constitution: &'static Final<Constitution>,
    pub magic: &'static Final<Magic>,
    pub willpower: &'static Final<Willpower>,
    pub cunning: &'static Final<Cunning>,
}

/// 六项基础属性的重算系统链，可直接交给 `App::add_systems`。
///
/// `R` 是修正来源（装备/天赋/状态）的关系组，例如 `(Equipment,)`；没有修正来源时用 `()`。
pub fn stats_systems<R>() -> ScheduleConfigs<ScheduleSystem>
where
    R: 'static,
    R: EntitySpec,
{
    (
        recompute_system::<Strength, R>,
        recompute_system::<Dexterity, R>,
        recompute_system::<Constitution, R>,
        recompute_system::<Magic, R>,
        recompute_system::<Willpower, R>,
        recompute_system::<Cunning, R>,
    )
        .chain()
}

/// 注册六项基础属性的重算系统（`Schedule` 版本）。
///
/// 必须排在 [`crate::add_derived_systems`] 之前。
pub fn add_stats_systems<R>(schedule: &mut Schedule)
where
    R: 'static,
    R: EntitySpec,
{
    schedule.add_systems(stats_systems::<R>());
}

#[cfg(test)]
mod tests {
    use bevy_app::{App, TaskPoolPlugin};
    use bevy_asset::{AssetPlugin, Assets};
    use bevy_scene::{ScenePlugin, WorldSceneExt};

    use super::*;

    fn setup() -> (App, Schedule, Entity) {
        let mut app = App::new();
        app.add_plugins((
            TaskPoolPlugin::default(),
            AssetPlugin::default(),
            ScenePlugin,
        ));
        app.init_resource::<Assets<NoParams>>();
        app.finish();
        app.cleanup();

        let entity = app
            .world_mut()
            .spawn_scene(bsn! {
                @Stats {
                    @strength: 20,
                    @dexterity: 18,
                    @constitution: 16,
                    @magic: 14,
                    @willpower: 12,
                    @cunning: 10
                }
            })
            .expect("spawn scene failed")
            .id();
        let mut schedule = Schedule::default();
        add_stats_systems::<()>(&mut schedule);
        (app, schedule, entity)
    }

    #[test]
    fn attributes_are_recomputed_into_final_values() {
        let (mut app, mut schedule, entity) = setup();
        schedule.run(app.world_mut());

        assert_eq!(
            app.world().get::<Final<Strength>>(entity).unwrap().value(),
            Milli::from_int(20)
        );
        assert_eq!(
            app.world().get::<Final<Dexterity>>(entity).unwrap().value(),
            Milli::from_int(18)
        );
        assert_eq!(
            app.world().get::<Final<Cunning>>(entity).unwrap().value(),
            Milli::from_int(10)
        );
    }

    #[test]
    fn stats_view_reads_final_values() {
        let (mut app, mut schedule, entity) = setup();
        schedule.run(app.world_mut());

        let world = app.world_mut();
        let mut query = world.query::<StatsView>();
        let view = query.get(world, entity).unwrap();
        assert_eq!(view.strength.value(), Milli::from_int(20));
        assert_eq!(view.willpower.value(), Milli::from_int(12));
    }
}
