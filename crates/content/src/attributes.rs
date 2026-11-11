//! 六项主属性 → 二级战斗数值的派生链。
//!
//! ```text
//! Raw<Strength> … ──(BaseStat::recompute)──> Final<Strength> …
//!                                              │
//!                                              └─(Computed::recompute)─> Final<Accuracy> …
//!                                                                         │
//!                                                                         └─ sync_combat_stats
//!                                                                            → CombatStats（伤害管线的 i32 快照）
//! ```
//!
//! **数据只写输入**：`data/npcs/*.npc.scn.json` 的 `attributes` 只给六项主属性，
//! 命中/闪避/护甲/强度/豁免一律由公式算出。改平衡性只改主属性，不再有
//! "同一份数值手算两遍"的问题。
//!
//! 公式与 `combat-flows`（ToME4 验证夹具）保持一致；想改平衡就去改这里的 impl，
//! 而不是在数据里覆盖输出值。
//!
//! 调度顺序见 [`recompute_systems`]：**先**全部主属性，**再**全部派生值
//! （派生值读的是 `Final<主属性>`，顺序反了会读到上一帧的值）。

use bevy::ecs::component::Component;
use bevy::ecs::schedule::{IntoScheduleConfigs, ScheduleConfigs};
use bevy::ecs::system::ScheduleSystem;
use bevy::prelude::*;
use bevy::scene::Scene;
use serde::Deserialize;

use prototype::base::{BaseStat, Final};
use prototype::computed::{Computed, InputSources, NoParams};
use prototype::value::{Factor, Value};

use crate::asset::{bundle_scene, component_scene};
use crate::components::CombatStats;

// ---------------------------------------------------------------------------
// 六项主属性（ZST marker + Raw + Final）
// ---------------------------------------------------------------------------

macro_rules! primary_stat {
    ($(#[$meta:meta])* $name:ident) => {
        $(#[$meta])*
        #[derive(Component, Default, Debug, Clone, Copy, PartialEq, Eq)]
        pub struct $name;

        impl BaseStat for $name {
            // 装备实体（`EquipOf` 关系）上的 `Adjust<Self>` 自动参与重算。
            type AdjustSources = (crate::equipment::Equipment,);
        }
    };
}

primary_stat! {
    /// 力量：护甲、物理强度。
    Strength
}

primary_stat! {
    /// 敏捷：命中、闪避。
    Dexterity
}

primary_stat! {
    /// 体质：最大生命、物理豁免。
    Constitution
}

primary_stat! {
    /// 魔力：法术强度、法术豁免。
    Magic
}

primary_stat! {
    /// 意志：精神强度、法术/精神豁免。
    Willpower
}

primary_stat! {
    /// 灵巧：精神强度、精神豁免。
    Cunning
}

/// 角色等级：伤害成长曲线与制造需求的输入。
///
/// 它**不是** [`BaseStat`]：没有修正来源，也不参与对抗计算。
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Level(pub u32);

impl Default for Level {
    fn default() -> Self {
        // 等级从 1 起：`Level::default()` 必须是 1，否则制造需求的等级门槛会被静默放宽。
        Self(1)
    }
}

// ---------------------------------------------------------------------------
// 二级属性（只派生，不存原始值）
// ---------------------------------------------------------------------------

macro_rules! derived_stat {
    ($(#[$meta:meta])* $name:ident, inputs = ($($input:ty),+), |$($arg:ident),+| $body:expr) => {
        $(#[$meta])*
        #[derive(Component, Default, Debug, Clone, Copy)]
        pub struct $name;

        impl Computed for $name {
            type AdjustSources = (crate::equipment::Equipment,);
            type InputSources = ($($input,)+);
            type Params = NoParams;

            fn base<'w, 's>(
                inputs: <<Self::InputSources as InputSources>::QueryData as bevy::ecs::query::QueryData>::Item<'w, 's>,
                _params: &NoParams,
            ) -> Value {
                let ($($arg,)+) = inputs;
                $body
            }
        }
    };
}

derived_stat! {
    /// 命中：`15 + 0.6 × DEX`。
    Accuracy, inputs = (Dexterity), |dex| {
        add(Value::from_int(15), scale(*dex.val(), 60))
    }
}

derived_stat! {
    /// 闪避：`8 + 0.5 × DEX`。
    Evasion, inputs = (Dexterity), |dex| {
        add(Value::from_int(8), scale(*dex.val(), 50))
    }
}

derived_stat! {
    /// 护甲：`0.3 × STR`。
    Armor, inputs = (Strength), |str| {
        scale(*str.val(), 30)
    }
}

derived_stat! {
    /// 物理强度：`10 + 0.8 × STR`。
    PhysicalPower, inputs = (Strength), |str| {
        add(Value::from_int(10), scale(*str.val(), 80))
    }
}

derived_stat! {
    /// 法术强度：`10 + 0.8 × MAG`。
    SpellPower, inputs = (Magic), |mag| {
        add(Value::from_int(10), scale(*mag.val(), 80))
    }
}

derived_stat! {
    /// 精神强度：`10 + 0.6 × CUN + 0.2 × WIL`。
    MindPower, inputs = (Cunning, Willpower), |cun, wil| {
        add(
            add(Value::from_int(10), scale(*cun.val(), 60)),
            scale(*wil.val(), 20),
        )
    }
}

derived_stat! {
    /// 物理豁免：`10 + 0.4 × CON + 0.2 × STR`。
    PhysicalSave, inputs = (Constitution, Strength), |con, str| {
        add(
            add(Value::from_int(10), scale(*con.val(), 40)),
            scale(*str.val(), 20),
        )
    }
}

derived_stat! {
    /// 法术豁免：`10 + 0.4 × MAG + 0.2 × WIL`。
    SpellSave, inputs = (Magic, Willpower), |mag, wil| {
        add(
            add(Value::from_int(10), scale(*mag.val(), 40)),
            scale(*wil.val(), 20),
        )
    }
}

derived_stat! {
    /// 精神豁免：`10 + 0.4 × CUN + 0.2 × WIL`。
    MindSave, inputs = (Cunning, Willpower), |cun, wil| {
        add(
            add(Value::from_int(10), scale(*cun.val(), 40)),
            scale(*wil.val(), 20),
        )
    }
}

/// `value × percent%`，全程定点（`scale(v, 60)` = `v × 0.6`）。
fn scale(value: Value, percent: i32) -> Value {
    Value::from_raw(Factor::new(percent).apply(value.raw()))
}

fn add(left: Value, right: Value) -> Value {
    Value::from_raw(left.raw().saturating_add(right.raw()))
}

// ---------------------------------------------------------------------------
// 配置 → 场景
// ---------------------------------------------------------------------------

/// `attributes` 指令的配置形态。
///
/// `magic` / `cunning` 可省略（默认 10）：现有数据只写了四项，补上后公式统一。
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
pub struct AttributesProps {
    #[serde(default = "AttributesProps::default_level")]
    pub level: u32,
    #[serde(default = "AttributesProps::default_attribute")]
    pub strength: i32,
    #[serde(default = "AttributesProps::default_attribute")]
    pub dexterity: i32,
    #[serde(default = "AttributesProps::default_attribute")]
    pub constitution: i32,
    #[serde(default = "AttributesProps::default_attribute")]
    pub magic: i32,
    #[serde(default = "AttributesProps::default_attribute")]
    pub willpower: i32,
    #[serde(default = "AttributesProps::default_attribute")]
    pub cunning: i32,
}

impl Default for AttributesProps {
    fn default() -> Self {
        Self {
            level: Self::default_level(),
            strength: Self::default_attribute(),
            dexterity: Self::default_attribute(),
            constitution: Self::default_attribute(),
            magic: Self::default_attribute(),
            willpower: Self::default_attribute(),
            cunning: Self::default_attribute(),
        }
    }
}

impl AttributesProps {
    fn default_level() -> u32 {
        1
    }

    fn default_attribute() -> i32 {
        10
    }
}

/// 把 `attributes` 配置展开成一个场景：`Level` + 六项主属性 + 九个二级属性。
///
/// 不是单个组件，因此不用 `SceneComponent`；`NpcComp::Attributes` 直接调用这里。
pub fn scene(props: AttributesProps) -> impl Scene {
    (
        // `AdjustSources = (Equipment,)` 要求关系目标组件存在（可以为空集合），
        // 否则属性重算的查询根本匹配不到这个实体。
        component_scene(crate::equipment::Equipment::default()),
        bundle_scene(Level(props.level)),
        (
            bundle_scene(Strength::bundle(Value::from_int(props.strength))),
            bundle_scene(Dexterity::bundle(Value::from_int(props.dexterity))),
            bundle_scene(Constitution::bundle(Value::from_int(props.constitution))),
            bundle_scene(Magic::bundle(Value::from_int(props.magic))),
            bundle_scene(Willpower::bundle(Value::from_int(props.willpower))),
            bundle_scene(Cunning::bundle(Value::from_int(props.cunning))),
        ),
        (
            bundle_scene(Accuracy.bundle()),
            bundle_scene(Evasion.bundle()),
            bundle_scene(Armor.bundle()),
            bundle_scene(PhysicalPower.bundle()),
            bundle_scene(SpellPower.bundle()),
            bundle_scene(MindPower.bundle()),
            bundle_scene(PhysicalSave.bundle()),
            bundle_scene(SpellSave.bundle()),
            bundle_scene(MindSave.bundle()),
        ),
    )
}

/// 在 `World` 里生成一个带完整属性块的实体（无头测试/工具用）。
///
/// 分两次 `insert`：Bevy 的 `Bundle` 元组上限是 15 个元素，而这里是
/// 1 个等级 + 6 个主属性 bundle + 9 个派生 bundle + 1 个快照。
pub fn spawn_block(world: &mut World, props: AttributesProps, stats: CombatStats) -> Entity {
    let entity = world
        .spawn((
            crate::equipment::Equipment::default(),
            Level(props.level),
            Strength::bundle(Value::from_int(props.strength)),
            Dexterity::bundle(Value::from_int(props.dexterity)),
            Constitution::bundle(Value::from_int(props.constitution)),
            Magic::bundle(Value::from_int(props.magic)),
            Willpower::bundle(Value::from_int(props.willpower)),
            Cunning::bundle(Value::from_int(props.cunning)),
            stats,
        ))
        .id();
    world.entity_mut(entity).insert((
        Accuracy.bundle(),
        Evasion.bundle(),
        Armor.bundle(),
        PhysicalPower.bundle(),
        SpellPower.bundle(),
        MindPower.bundle(),
        PhysicalSave.bundle(),
        SpellSave.bundle(),
        MindSave.bundle(),
    ));
    entity
}

// ---------------------------------------------------------------------------
// 调度：先主属性，再派生值，最后同步快照
// ---------------------------------------------------------------------------

/// 全部重算系统，**按依赖顺序**串成一条链。
///
/// 顺序不能反：派生值读 `Final<主属性>`，读的是上一帧结束时的值。
pub fn recompute_systems() -> ScheduleConfigs<ScheduleSystem> {
    (
        Strength::recompute,
        Dexterity::recompute,
        Constitution::recompute,
        Magic::recompute,
        Willpower::recompute,
        Cunning::recompute,
        Accuracy::recompute,
        Evasion::recompute,
        Armor::recompute,
        PhysicalPower::recompute,
        SpellPower::recompute,
        MindPower::recompute,
        PhysicalSave::recompute,
        SpellSave::recompute,
        MindSave::recompute,
        sync_combat_stats,
    )
        .chain()
}

/// 伤害管线快照所需的九项派生值 + 目标组件。
type DerivedStatsView<'w, 's> = Query<
    'w,
    's,
    (
        &'static Final<Accuracy>,
        &'static Final<Evasion>,
        &'static Final<Armor>,
        &'static Final<PhysicalPower>,
        &'static Final<SpellPower>,
        &'static Final<MindPower>,
        &'static Final<PhysicalSave>,
        &'static Final<SpellSave>,
        &'static Final<MindSave>,
        &'static mut CombatStats,
    ),
>;

/// 把 [`Final<派生值>`] 同步进 [`CombatStats`]（伤害管线的 i32 快照）。
///
/// `CombatStats` 是**缓存**，唯一事实来源是上面的 `Final` 链；
/// 这里只做 `Value → i32` 的类型收口，不含任何公式。
pub fn sync_combat_stats(mut query: DerivedStatsView) {
    for (
        accuracy,
        evasion,
        armor,
        physical_power,
        spell_power,
        mind_power,
        physical_save,
        spell_save,
        mind_save,
        mut stats,
    ) in &mut query
    {
        let next = CombatStats {
            accuracy: accuracy.val().to_int(),
            evasion: evasion.val().to_int(),
            armor: armor.val().to_int(),
            physical_power: physical_power.val().to_int(),
            spell_power: spell_power.val().to_int(),
            mind_power: mind_power.val().to_int(),
            physical_save: physical_save.val().to_int(),
            spell_save: spell_save.val().to_int(),
            mind_save: mind_save.val().to_int(),
            // 以下是"旋钮"，不是派生值：由配置或装备直接给。
            ..*stats
        };
        if next != *stats {
            *stats = next;
        }
    }
}

/// 保证 `NoParams` 存在（`Computed::recompute` 需要它作为 `Res` 参数）。
pub fn ensure_params(world: &mut World) {
    if !world.contains_resource::<NoParams>() {
        world.insert_resource(NoParams);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::ecs::schedule::Schedule;

    #[test]
    fn formulas_match_documented_curve() {
        // 与 data 无关注释里的公式表一致：15 + 0.6×DEX 等。
        assert_eq!(scale(Value::from_int(10), 60), Value::from_int(6));
        assert_eq!(
            add(Value::from_int(15), scale(Value::from_int(10), 60)),
            Value::from_int(21)
        );
    }

    #[test]
    fn props_default_to_ten() {
        let props = AttributesProps::default();
        assert_eq!(props.strength, 10);
        assert_eq!(props.magic, 10);
        assert_eq!(props.level, 1);
    }

    fn props(str_: i32, dex: i32, con: i32, mag: i32, wil: i32, cun: i32) -> AttributesProps {
        AttributesProps {
            level: 1,
            strength: str_,
            dexterity: dex,
            constitution: con,
            magic: mag,
            willpower: wil,
            cunning: cun,
        }
    }

    #[test]
    fn recompute_chain_derives_combat_stats() {
        let mut world = World::new();
        ensure_params(&mut world);
        let entity = spawn_block(
            &mut world,
            props(14, 12, 10, 10, 6, 10),
            CombatStats::default(),
        );

        let mut schedule = Schedule::default();
        schedule.add_systems(recompute_systems());
        schedule.run(&mut world);

        let stats = *world.get::<CombatStats>(entity).expect("CombatStats");
        assert_eq!(stats.accuracy, 22, "15 + 0.6×12 = 22.2 → 22");
        assert_eq!(stats.evasion, 14, "8 + 0.5×12 = 14");
        assert_eq!(stats.armor, 4, "0.3×14 = 4.2 → 4");
        assert_eq!(stats.physical_power, 21, "10 + 0.8×14 = 21.2 → 21");
        assert_eq!(stats.spell_power, 18, "10 + 0.8×10");
        assert_eq!(stats.mind_power, 17, "10 + 0.6×10 + 0.2×6 = 17.2 → 17");
        assert_eq!(stats.physical_save, 17, "10 + 0.4×10 + 0.2×14 = 16.8 → 17");
        assert_eq!(stats.spell_save, 15, "10 + 0.4×10 + 0.2×6 = 15.2 → 15");
        assert_eq!(stats.mind_save, 15, "10 + 0.4×10 + 0.2×6 = 15.2 → 15");
    }

    #[test]
    fn knobs_survive_the_sync() {
        let mut world = World::new();
        ensure_params(&mut world);
        let knobs = CombatStats {
            hardiness: 0.45,
            crit_chance: 0.2,
            crit_mult: 1.8,
            speed: 1.5,
            armor_pen: 3,
            ..CombatStats::default()
        };
        let entity = spawn_block(&mut world, props(0, 0, 0, 0, 0, 0), knobs);

        let mut schedule = Schedule::default();
        schedule.add_systems(recompute_systems());
        schedule.run(&mut world);

        let stats = *world.get::<CombatStats>(entity).unwrap();
        assert_eq!(stats.hardiness, 0.45, "旋钮不被派生链覆盖");
        assert_eq!(stats.crit_mult, 1.8);
        assert_eq!(stats.speed, 1.5);
        assert_eq!(stats.armor_pen, 3);
        assert_eq!(stats.accuracy, 15, "主属性 0 → 15 + 0");
    }
}
