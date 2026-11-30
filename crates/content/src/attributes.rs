//! 六项主属性 → 二级战斗数值：**内容层接线**。
//!
//! 公式与重算机制都在 `combat` crate：
//!
//! ```text
//! combat::Stats（六项主属性）──recompute──> Final<主属性>
//!        └─ combat::DerivedStats（九项二级属性）──recompute──> Final<派生值>
//!                                                    │
//!                                                    └─ sync_combat_stats
//!                                                       → CombatStats（伤害管线的 i32 快照）
//! ```
//!
//! 本模块只做三件事：
//!
//! 1. 把 `attributes` 配置展开成实体（[`scene`] / [`spawn_block`]）；
//! 2. 按依赖顺序注册重算系统链（[`recompute_systems`]）；
//! 3. 把 `Final<派生值>` 收口成 i32 快照 [`CombatStats`]，供整数伤害管线使用。
//!
//! **数据只写输入**：`data/npcs/*.npc.scn.json` 的 `attributes` 只给六项主属性，
//! 命中/闪避/护甲/强度/豁免一律由 `combat::DerivedParams` 的公式算出（配置见
//! `combat/assets/config/derived.json`；没有配置资产时用默认值）。

use bevy::asset::{Assets, Handle};
use bevy::ecs::schedule::{IntoScheduleConfigs, ScheduleConfigs};
use bevy::ecs::system::ScheduleSystem;
use bevy::prelude::*;
use bevy::scene::Scene;
use serde::Deserialize;

use combat::{DerivedParams, DerivedView, Modifiers};
use recompute::{Final, NoParams};
use value::Milli;

use crate::components::CombatStats;
use crate::equipment::Equipment;
use content_asset::bundle_scene;

/// 主属性与二级属性的最终值类型：公式在 `combat`，这里只 re-export 方便上层引用。
pub use combat::{
    Accuracy, Armor, Constitution, Cunning, Dexterity, Evasion, Magic, MindPower, MindSave,
    PhysicalPower, PhysicalSave, SpellPower, SpellSave, Strength, Willpower,
};

/// 角色等级：伤害成长曲线与制造需求的输入。
///
/// 它不是属性（没有修正来源、不参与对抗计算），只是内容层的标量。
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Level(pub u32);

impl Default for Level {
    fn default() -> Self {
        // 等级从 1 起：`Level::default()` 必须是 1，否则制造需求的等级门槛会被静默放宽。
        Self(1)
    }
}

// ---------------------------------------------------------------------------
// 配置 → 实体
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

/// 属性重算的修正来源关系组：装备实体上的 `Adjust<属性>`。
type EquipmentSources = (Equipment,);

/// 属性块（不含 [`CombatStats`] 快照）。
///
/// 包含：
/// - 关系目标 `Equipment` / `Modifiers`（重算查询要匹配到它们，可以为空集合）；
/// - `Level`；
/// - 六项主属性（`Stat<...>` + `Final<...>`）；
/// - 九项二级属性（查询参数默认，公式在 `combat`）。
fn bundle(props: AttributesProps) -> impl Bundle + Clone {
    // 派生公式参数：没有配置资产时 `Assets::get` 返回 `None`，走 `DerivedParams::default()`。
    let params = Handle::<DerivedParams>::default();

    (
        Equipment::default(),
        Modifiers::default(),
        Level(props.level),
        (
            Strength::new(Milli::from_int(props.strength)),
            Final::<Strength>::new(Milli::ZERO),
            Dexterity::new(Milli::from_int(props.dexterity)),
            Final::<Dexterity>::new(Milli::ZERO),
            Constitution::new(Milli::from_int(props.constitution)),
            Final::<Constitution>::new(Milli::ZERO),
            Magic::new(Milli::from_int(props.magic)),
            Final::<Magic>::new(Milli::ZERO),
            Willpower::new(Milli::from_int(props.willpower)),
            Final::<Willpower>::new(Milli::ZERO),
            Cunning::new(Milli::from_int(props.cunning)),
            Final::<Cunning>::new(Milli::ZERO),
        ),
        (
            Accuracy {
                params: params.clone(),
            },
            Final::<Accuracy>::new(Milli::ZERO),
            Evasion {
                params: params.clone(),
            },
            Final::<Evasion>::new(Milli::ZERO),
            Armor {
                params: params.clone(),
            },
            Final::<Armor>::new(Milli::ZERO),
            PhysicalPower {
                params: params.clone(),
            },
            Final::<PhysicalPower>::new(Milli::ZERO),
            SpellPower {
                params: params.clone(),
            },
            Final::<SpellPower>::new(Milli::ZERO),
        ),
        (
            MindPower {
                params: params.clone(),
            },
            Final::<MindPower>::new(Milli::ZERO),
            PhysicalSave {
                params: params.clone(),
            },
            Final::<PhysicalSave>::new(Milli::ZERO),
            SpellSave {
                params: params.clone(),
            },
            Final::<SpellSave>::new(Milli::ZERO),
            MindSave { params },
            Final::<MindSave>::new(Milli::ZERO),
        ),
    )
}

/// 把 `attributes` 配置展开成一个场景。
///
/// 不是单个组件，因此不用 `SceneComponent`；`NpcComp::Attributes` 直接调用这里。
pub fn scene(props: AttributesProps) -> impl Scene {
    bundle_scene(bundle(props))
}

/// 在 `World` 里生成一个带完整属性块的实体（无头测试/工具用）。
///
/// `stats` 是伤害管线的 i32 快照；派生字段会被 [`sync_combat_stats`] 覆盖。
pub fn spawn_block(world: &mut World, props: AttributesProps, stats: CombatStats) -> Entity {
    let entity = world.spawn(bundle(props)).id();
    world.entity_mut(entity).insert(stats);
    entity
}

// ---------------------------------------------------------------------------
// 调度：先主属性，再派生值，最后同步快照
// ---------------------------------------------------------------------------

/// 全部重算系统，**按依赖顺序**串成一条链。
///
/// 顺序不能反：派生值读 `Final<主属性>`，读的是上一帧结束时的值。
///
/// 需要宿主先准备好两个资产资源：
/// `Assets<NoParams>`（主属性公式无参数）与 `Assets<DerivedParams>`（派生公式参数）。
pub fn recompute_systems() -> ScheduleConfigs<ScheduleSystem> {
    (
        combat::stats_systems::<EquipmentSources>(),
        combat::derived_systems::<EquipmentSources>(),
        sync_combat_stats,
    )
        .chain()
}

/// 把派生值的 `Final` 同步进 [`CombatStats`]（伤害管线的 i32 快照）。
///
/// `CombatStats` 是**缓存**，唯一事实来源是 `Final` 链；这里只做
/// `Milli → i32` 的类型收口，不含任何公式，旋钮字段原样保留。
pub fn sync_combat_stats(mut query: Query<(DerivedView, &'static mut CombatStats)>) {
    for (view, mut stats) in &mut query {
        let next = CombatStats {
            accuracy: view.accuracy.value().to_int(),
            evasion: view.evasion.value().to_int(),
            armor: view.armor.value().to_int(),
            physical_power: view.physical_power.value().to_int(),
            spell_power: view.spell_power.value().to_int(),
            mind_power: view.mind_power.value().to_int(),
            physical_save: view.physical_save.value().to_int(),
            spell_save: view.spell_save.value().to_int(),
            mind_save: view.mind_save.value().to_int(),
            // 以下是"旋钮"，不是派生值：由配置或装备直接给。
            ..*stats
        };
        if next != *stats {
            *stats = next;
        }
    }
}

/// 测试/工具用：给 `World` 装上重算系统需要的资产资源。
pub fn init_assets(world: &mut World) {
    world.init_resource::<Assets<NoParams>>();
    world.init_resource::<Assets<DerivedParams>>();
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::ecs::schedule::Schedule;

    fn run(world: &mut World) {
        let mut schedule = Schedule::default();
        schedule.add_systems(recompute_systems());
        schedule.run(world);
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
    fn props_default_to_ten() {
        let props = AttributesProps::default();
        assert_eq!(props.strength, 10);
        assert_eq!(props.magic, 10);
        assert_eq!(props.level, 1);
    }

    #[test]
    fn recompute_chain_derives_combat_stats() {
        let mut world = World::new();
        init_assets(&mut world);
        let entity = spawn_block(
            &mut world,
            props(14, 12, 10, 10, 6, 10),
            CombatStats::default(),
        );
        run(&mut world);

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
        init_assets(&mut world);
        let knobs = CombatStats {
            hardiness: 0.45,
            crit_chance: 0.2,
            crit_mult: 1.8,
            speed: 1.5,
            armor_pen: 3,
            ..CombatStats::default()
        };
        let entity = spawn_block(&mut world, props(0, 0, 0, 0, 0, 0), knobs);
        run(&mut world);

        let stats = *world.get::<CombatStats>(entity).expect("CombatStats");
        assert_eq!(stats.hardiness, 0.45, "旋钮不被派生链覆盖");
        assert_eq!(stats.crit_mult, 1.8);
        assert_eq!(stats.speed, 1.5);
        assert_eq!(stats.armor_pen, 3);
        assert_eq!(stats.accuracy, 15, "主属性 0 → 15 + 0");
    }
}
