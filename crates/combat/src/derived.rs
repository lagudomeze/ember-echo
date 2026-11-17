//! 二级属性：由基础属性 + 修正值派生。

use adjust::EntitySpec;
use bevy_asset::{Asset, Handle};
use bevy_ecs::{prelude::*, query::QueryData, schedule::Schedule};
use bevy_reflect::TypePath;
use bevy_scene::{Scene, SceneComponent, bsn};
use recompute::{Computable, Final, recompute_system};
use serde::Deserialize;
use value::{Factor, Milli};

use crate::stats::{Constitution, Cunning, Dexterity, Magic, Strength, Willpower};

/// 二级属性公式的配置。默认值就是当前的基准数值，后续可以由配置覆盖。
#[derive(Asset, TypePath, Deserialize, Debug, Clone, Copy)]
pub struct DerivedParams {
    pub accuracy_base: Milli,
    pub accuracy_per_dex: Factor,
    pub evasion_base: Milli,
    pub evasion_per_dex: Factor,
    pub armor_per_str: Factor,
    pub physical_power_base: Milli,
    pub physical_power_per_str: Factor,
    pub spell_power_base: Milli,
    pub spell_power_per_mag: Factor,
    pub mind_power_base: Milli,
    pub mind_power_per_cun: Factor,
    pub mind_power_per_wil: Factor,
    pub physical_save_base: Milli,
    pub physical_save_per_con: Factor,
    pub physical_save_per_str: Factor,
    pub spell_save_base: Milli,
    pub spell_save_per_mag: Factor,
    pub spell_save_per_wil: Factor,
    pub mind_save_base: Milli,
    pub mind_save_per_cun: Factor,
    pub mind_save_per_wil: Factor,
}

impl Default for DerivedParams {
    fn default() -> Self {
        Self {
            accuracy_base: Milli::from_int(15),
            accuracy_per_dex: Factor::from_percent(60),
            evasion_base: Milli::from_int(8),
            evasion_per_dex: Factor::from_percent(50),
            armor_per_str: Factor::from_percent(30),
            physical_power_base: Milli::from_int(10),
            physical_power_per_str: Factor::from_percent(80),
            spell_power_base: Milli::from_int(10),
            spell_power_per_mag: Factor::from_percent(80),
            mind_power_base: Milli::from_int(10),
            mind_power_per_cun: Factor::from_percent(60),
            mind_power_per_wil: Factor::from_percent(20),
            physical_save_base: Milli::from_int(10),
            physical_save_per_con: Factor::from_percent(40),
            physical_save_per_str: Factor::from_percent(20),
            spell_save_base: Milli::from_int(10),
            spell_save_per_mag: Factor::from_percent(40),
            spell_save_per_wil: Factor::from_percent(20),
            mind_save_base: Milli::from_int(10),
            mind_save_per_cun: Factor::from_percent(40),
            mind_save_per_wil: Factor::from_percent(20),
        }
    }
}

/// 二级属性场景的参数：配置资产句柄。
#[derive(Debug, Clone, Default)]
pub struct DerivedProps {
    pub params_path: String,
}

type DexChanged = Changed<Final<Dexterity>>;
type StrChanged = Changed<Final<Strength>>;
type MagChanged = Changed<Final<Magic>>;
type CunWilChanged = Or<(Changed<Final<Cunning>>, Changed<Final<Willpower>>)>;
type ConStrChanged = Or<(Changed<Final<Constitution>>, Changed<Final<Strength>>)>;
type MagWilChanged = Or<(Changed<Final<Magic>>, Changed<Final<Willpower>>)>;

/// 命中。
#[derive(Component, Debug, Clone, FromTemplate)]
pub struct Accuracy {
    pub params: Handle<DerivedParams>,
}

impl Computable for Accuracy {
    type Input = &'static Final<Dexterity>;
    type InputFilter = DexChanged;
    type Params = DerivedParams;

    fn handle(&self) -> Option<&Handle<Self::Params>> {
        Some(&self.params)
    }

    fn compute_base<'w, 's>(
        input: &<Self::Input as QueryData>::Item<'w, 's>,
        params: Option<&DerivedParams>,
    ) -> Milli {
        let params = params.copied().unwrap_or_default();
        params.accuracy_base + input.value() * params.accuracy_per_dex
    }
}

/// 闪避。
#[derive(Component, Debug, Clone, FromTemplate)]
pub struct Evasion {
    pub params: Handle<DerivedParams>,
}

impl Computable for Evasion {
    type Input = &'static Final<Dexterity>;
    type InputFilter = DexChanged;
    type Params = DerivedParams;

    fn handle(&self) -> Option<&Handle<Self::Params>> {
        Some(&self.params)
    }

    fn compute_base<'w, 's>(
        input: &<Self::Input as QueryData>::Item<'w, 's>,
        params: Option<&DerivedParams>,
    ) -> Milli {
        let params = params.copied().unwrap_or_default();
        params.evasion_base + input.value() * params.evasion_per_dex
    }
}

/// 护甲。
#[derive(Component, Debug, Clone, FromTemplate)]
pub struct Armor {
    pub params: Handle<DerivedParams>,
}

impl Computable for Armor {
    type Input = &'static Final<Strength>;
    type InputFilter = StrChanged;
    type Params = DerivedParams;

    fn handle(&self) -> Option<&Handle<Self::Params>> {
        Some(&self.params)
    }

    fn compute_base<'w, 's>(
        input: &<Self::Input as QueryData>::Item<'w, 's>,
        params: Option<&DerivedParams>,
    ) -> Milli {
        let params = params.copied().unwrap_or_default();
        input.value() * params.armor_per_str
    }
}

/// 物理强度。
#[derive(Component, Debug, Clone, FromTemplate)]
pub struct PhysicalPower {
    pub params: Handle<DerivedParams>,
}

impl Computable for PhysicalPower {
    type Input = &'static Final<Strength>;
    type InputFilter = StrChanged;
    type Params = DerivedParams;

    fn handle(&self) -> Option<&Handle<Self::Params>> {
        Some(&self.params)
    }

    fn compute_base<'w, 's>(
        input: &<Self::Input as QueryData>::Item<'w, 's>,
        params: Option<&DerivedParams>,
    ) -> Milli {
        let params = params.copied().unwrap_or_default();
        params.physical_power_base + input.value() * params.physical_power_per_str
    }
}

/// 法术强度。
#[derive(Component, Debug, Clone, FromTemplate)]
pub struct SpellPower {
    pub params: Handle<DerivedParams>,
}

impl Computable for SpellPower {
    type Input = &'static Final<Magic>;
    type InputFilter = MagChanged;
    type Params = DerivedParams;

    fn handle(&self) -> Option<&Handle<Self::Params>> {
        Some(&self.params)
    }

    fn compute_base<'w, 's>(
        input: &<Self::Input as QueryData>::Item<'w, 's>,
        params: Option<&DerivedParams>,
    ) -> Milli {
        let params = params.copied().unwrap_or_default();
        params.spell_power_base + input.value() * params.spell_power_per_mag
    }
}

/// 精神强度。
#[derive(Component, Debug, Clone, FromTemplate)]
pub struct MindPower {
    pub params: Handle<DerivedParams>,
}

impl Computable for MindPower {
    type Input = (&'static Final<Cunning>, &'static Final<Willpower>);
    type InputFilter = CunWilChanged;
    type Params = DerivedParams;

    fn handle(&self) -> Option<&Handle<Self::Params>> {
        Some(&self.params)
    }

    fn compute_base<'w, 's>(
        input: &<Self::Input as QueryData>::Item<'w, 's>,
        params: Option<&DerivedParams>,
    ) -> Milli {
        let params = params.copied().unwrap_or_default();
        let (cunning, willpower) = *input;
        params.mind_power_base
            + cunning.value() * params.mind_power_per_cun
            + willpower.value() * params.mind_power_per_wil
    }
}

/// 物理豁免。
#[derive(Component, Debug, Clone, FromTemplate)]
pub struct PhysicalSave {
    pub params: Handle<DerivedParams>,
}

impl Computable for PhysicalSave {
    type Input = (&'static Final<Strength>, &'static Final<Constitution>);
    type InputFilter = ConStrChanged;
    type Params = DerivedParams;

    fn handle(&self) -> Option<&Handle<Self::Params>> {
        Some(&self.params)
    }

    fn compute_base<'w, 's>(
        input: &<Self::Input as QueryData>::Item<'w, 's>,
        params: Option<&DerivedParams>,
    ) -> Milli {
        let params = params.copied().unwrap_or_default();
        let (strength, constitution) = *input;
        params.physical_save_base
            + constitution.value() * params.physical_save_per_con
            + strength.value() * params.physical_save_per_str
    }
}

/// 法术豁免。
#[derive(Component, Debug, Clone, FromTemplate)]
pub struct SpellSave {
    pub params: Handle<DerivedParams>,
}

impl Computable for SpellSave {
    type Input = (&'static Final<Magic>, &'static Final<Willpower>);
    type InputFilter = MagWilChanged;
    type Params = DerivedParams;

    fn handle(&self) -> Option<&Handle<Self::Params>> {
        Some(&self.params)
    }

    fn compute_base<'w, 's>(
        input: &<Self::Input as QueryData>::Item<'w, 's>,
        params: Option<&DerivedParams>,
    ) -> Milli {
        let params = params.copied().unwrap_or_default();
        let (magic, willpower) = *input;
        params.spell_save_base
            + magic.value() * params.spell_save_per_mag
            + willpower.value() * params.spell_save_per_wil
    }
}

/// 精神豁免。
#[derive(Component, Debug, Clone, FromTemplate)]
pub struct MindSave {
    pub params: Handle<DerivedParams>,
}

impl Computable for MindSave {
    type Input = (&'static Final<Cunning>, &'static Final<Willpower>);
    type InputFilter = CunWilChanged;
    type Params = DerivedParams;

    fn handle(&self) -> Option<&Handle<Self::Params>> {
        Some(&self.params)
    }

    fn compute_base<'w, 's>(
        input: &<Self::Input as QueryData>::Item<'w, 's>,
        params: Option<&DerivedParams>,
    ) -> Milli {
        let params = params.copied().unwrap_or_default();
        let (cunning, willpower) = *input;
        params.mind_save_base
            + cunning.value() * params.mind_save_per_cun
            + willpower.value() * params.mind_save_per_wil
    }
}

/// 九项二级属性一起生成。
#[derive(SceneComponent, Debug, Clone, Default)]
#[scene(DerivedProps)]
pub struct DerivedStats;

impl DerivedStats {
    fn scene(props: DerivedProps) -> impl Scene {
        let path = props.params_path;
        bsn! {
            Accuracy { params: {path.clone()} }
            Final::<Accuracy>
            Evasion { params: {path.clone()} }
            Final::<Evasion>
            Armor { params: {path.clone()} }
            Final::<Armor>
            PhysicalPower { params: {path.clone()} }
            Final::<PhysicalPower>
            SpellPower { params: {path.clone()} }
            Final::<SpellPower>
            MindPower { params: {path.clone()} }
            Final::<MindPower>
            PhysicalSave { params: {path.clone()} }
            Final::<PhysicalSave>
            SpellSave { params: {path.clone()} }
            Final::<SpellSave>
            MindSave { params: path }
            Final::<MindSave>
        }
    }
}

/// 九项二级属性的最终值。
#[derive(QueryData)]
pub struct DerivedView {
    pub accuracy: &'static Final<Accuracy>,
    pub evasion: &'static Final<Evasion>,
    pub armor: &'static Final<Armor>,
    pub physical_power: &'static Final<PhysicalPower>,
    pub spell_power: &'static Final<SpellPower>,
    pub mind_power: &'static Final<MindPower>,
    pub physical_save: &'static Final<PhysicalSave>,
    pub spell_save: &'static Final<SpellSave>,
    pub mind_save: &'static Final<MindSave>,
}

/// 注册九项二级属性的重算系统；`R` 是修正来源（装备/天赋/状态）的关系组。
///
/// 输入是基础属性的 `Final`，必须排在 [`crate::add_stats_systems`] 之后；
/// 需要先插入 `Assets<DerivedParams>` 资源。
pub fn add_derived_systems<R: EntitySpec + 'static>(schedule: &mut Schedule) {
    schedule.add_systems((
        recompute_system::<Accuracy, R>,
        recompute_system::<Evasion, R>,
        recompute_system::<Armor, R>,
        recompute_system::<PhysicalPower, R>,
        recompute_system::<SpellPower, R>,
        recompute_system::<MindPower, R>,
        recompute_system::<PhysicalSave, R>,
        recompute_system::<SpellSave, R>,
        recompute_system::<MindSave, R>,
    ));
}

#[cfg(test)]
mod tests {
    use super::*;
    use adjust::{Adjust, restore_empty};
    use bevy_app::App;
    use bevy_asset::Assets;
    use bevy_scene::WorldSceneExt;

    use crate::stats::{Stats, add_stats_systems};
    use crate::test_support;

    #[derive(Component)]
    #[relationship(relationship_target = Gears)]
    struct GearOf(Entity);

    #[derive(Component, Default)]
    #[relationship_target(relationship = GearOf)]
    #[component(on_remove = restore_empty::<Gears>)]
    struct Gears(Vec<Entity>);

    fn setup() -> (App, Schedule, Schedule, Entity, Handle<DerivedParams>) {
        let mut app = test_support::app();
        let handle = test_support::load::<DerivedParams>(&mut app, "config/derived.json");

        let entity = app
            .world_mut()
            .spawn_scene(bsn! {
                @Stats {
                    @strength: 20,
                    @dexterity: 20,
                    @constitution: 10,
                    @magic: 10,
                    @willpower: 10,
                    @cunning: 10
                }
                @DerivedStats { @params_path: "config/derived.json" }
            })
            .expect("spawn scene failed")
            .id();
        app.world_mut().entity_mut(entity).insert(Gears::default());

        let mut stats = Schedule::default();
        add_stats_systems::<()>(&mut stats);
        let mut derived = Schedule::default();
        add_derived_systems::<(Gears,)>(&mut derived);
        (app, stats, derived, entity, handle)
    }

    #[test]
    fn derived_values_follow_base_stats() {
        let (mut app, mut stats, mut derived, entity, _) = setup();
        stats.run(app.world_mut());
        derived.run(app.world_mut());

        // accuracy = 15 + 0.6×20 = 27
        assert_eq!(
            app.world().get::<Final<Accuracy>>(entity).unwrap().value(),
            Milli::from_int(27)
        );
        // evasion = 8 + 0.5×20 = 18
        assert_eq!(
            app.world().get::<Final<Evasion>>(entity).unwrap().value(),
            Milli::from_int(18)
        );
        // armor = 0.3×20 = 6
        assert_eq!(
            app.world().get::<Final<Armor>>(entity).unwrap().value(),
            Milli::from_int(6)
        );
        // physical power = 10 + 0.8×20 = 26
        assert_eq!(
            app.world()
                .get::<Final<PhysicalPower>>(entity)
                .unwrap()
                .value(),
            Milli::from_int(26)
        );
        // mind power = 10 + 0.6×10 + 0.2×10 = 18
        assert_eq!(
            app.world().get::<Final<MindPower>>(entity).unwrap().value(),
            Milli::from_int(18)
        );
    }

    #[test]
    fn modifiers_are_collected_from_relations() {
        let (mut app, mut stats, mut derived, entity, _) = setup();
        app.world_mut()
            .spawn((GearOf(entity), Adjust::<Accuracy>::flat(Milli::from_int(3))));
        app.world_mut().flush();

        stats.run(app.world_mut());
        derived.run(app.world_mut());

        assert_eq!(
            app.world().get::<Final<Accuracy>>(entity).unwrap().value(),
            Milli::from_int(30),
            "27 + 3"
        );
    }

    #[test]
    fn params_can_override_formulas() {
        let (mut app, mut stats, mut derived, entity, handle) = setup();
        app.world_mut()
            .resource_mut::<Assets<DerivedParams>>()
            .get_mut(&handle)
            .unwrap()
            .accuracy_base = Milli::from_int(10);
        app.world_mut()
            .resource_mut::<Assets<DerivedParams>>()
            .get_mut(&handle)
            .unwrap()
            .accuracy_per_dex = Factor::from_percent(100);

        stats.run(app.world_mut());
        derived.run(app.world_mut());

        assert_eq!(
            app.world().get::<Final<Accuracy>>(entity).unwrap().value(),
            Milli::from_int(30),
            "10 + 1.0×20"
        );
    }
}
