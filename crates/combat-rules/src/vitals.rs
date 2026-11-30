//! 资源池：生命 / 耐力 / 法力（**内容层接线**）。
//!
//! - 池机制（当前值 / 派生上限 / 夹取）在 `resource` crate；
//! - 上限公式与三个池的语义在 `combat::pools`（`Health` / `Mana` / `Stamina` + `VitalsParams`）；
//! - 本模块只负责"内容侧的两件事"：
//!   1. 给配置生成的实体挂三件套（[`bundle`]），并在首次上限重算后填满（`FillOnSpawn`）；
//!   2. 按依赖顺序注册重算与填充系统（[`systems`]）。
//!
//! **上限是派生的，不是配置字段**：`data/npcs/*.npc.scn.json` 不写 `health.max`，
//! 生物之间的血量差异来自主属性（体质/意志/魔力）。

use bevy::ecs::prelude::*;
use bevy::ecs::schedule::{IntoScheduleConfigs, ScheduleConfigs};
use bevy::ecs::system::ScheduleSystem;

use recompute::Final;
use resource::{Current, FillOnSpawn, Max, Pool, recompute_pool_system};
use value::Milli;

pub use combat::{Health, Mana, Stamina};

/// 三个池的初始化 bundle（当前值 0，随后由 `fill_new_pools` 填满）。
///
/// 不能在生成时直接写满：上限由池的重算系统算出，此刻还是 0，
/// 直接写当前值会被重算系统截断到 0。
pub fn bundle() -> impl Bundle + Clone {
    (
        <Health as Pool>::bundle(Milli::ZERO),
        FillOnSpawn::<Health>::default(),
        <Stamina as Pool>::bundle(Milli::ZERO),
        FillOnSpawn::<Stamina>::default(),
        <Mana as Pool>::bundle(Milli::ZERO),
        FillOnSpawn::<Mana>::default(),
    )
}

/// 三个池的重算 + 填充，按依赖顺序串联。
///
/// 顺序：先算上限（`recompute_pool_system` 会截断当前值），再填满新池。
///
/// 需要宿主先准备好 `Assets<combat::VitalsParams>`（上限公式参数）。
pub fn systems() -> ScheduleConfigs<ScheduleSystem> {
    (
        recompute_pool_system::<Health>,
        recompute_pool_system::<Stamina>,
        recompute_pool_system::<Mana>,
        resource::fill_new_pools::<Health>,
        resource::fill_new_pools::<Stamina>,
        resource::fill_new_pools::<Mana>,
    )
        .chain()
}

// ---------------------------------------------------------------------------
// 测试 / 工具用：固定上限的池（绕过派生链，直接写三件套）
// ---------------------------------------------------------------------------

/// 当前值 + 固定上限的池。
fn fixed_pool<P: Pool + Clone>(current: i32, max: i32) -> impl Bundle + Clone {
    (
        Current::<P>::new(Milli::from_int(current)),
        Max::<P>::new(),
        Final::<Max<P>>::new(Milli::from_int(max)),
    )
}

/// 当前值 30、上限 60 这样的"受伤"生命池（表现层测试用）。
pub fn pool_with(current: i32, max: i32) -> impl Bundle + Clone {
    fixed_pool::<Health>(current, max)
}

/// 上限给定的生命池。
///
/// 实体**不要**同时带主属性——池上限重算的查询会要求 `Final<Constitution>`，
/// 缺它时不会被覆盖；带上就会被派生上限覆盖掉。
pub fn fixed_health(hp: i32) -> impl Bundle + Clone {
    fixed_pool::<Health>(hp, hp)
}

/// 上限给定的耐力池（同上，别带 `Willpower`）。
pub fn fixed_stamina(amount: i32) -> impl Bundle + Clone {
    fixed_pool::<Stamina>(amount, amount)
}

/// 上限给定的法力池（同上，别带 `Magic` / `Willpower`）。
pub fn fixed_mana(amount: i32) -> impl Bundle + Clone {
    fixed_pool::<Mana>(amount, amount)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::attributes::{self, AttributesProps};
    use bevy::ecs::schedule::Schedule;

    /// 建一个只有属性链 + 资源池的 world。
    fn run(world: &mut World) {
        let mut schedule = Schedule::default();
        schedule.add_systems((attributes::recompute_systems(), systems()).chain());
        schedule.run(world);
    }

    fn spawn_actor(world: &mut World, constitution: i32) -> Entity {
        attributes::init_assets(world);
        world.init_resource::<bevy::asset::Assets<combat::VitalsParams>>();
        let entity = attributes::spawn_block(
            world,
            AttributesProps {
                constitution,
                ..AttributesProps::default()
            },
            crate::components::CombatStats::default(),
        );
        world.entity_mut(entity).insert(bundle());
        entity
    }

    #[test]
    fn health_max_derives_from_constitution() {
        let mut world = World::new();
        let entity = spawn_actor(&mut world, 10);
        run(&mut world);

        assert_eq!(
            world
                .get::<Final<Max<Health>>>(entity)
                .expect("生命上限")
                .value()
                .to_int(),
            60,
            "25 + 3.5×10"
        );
        assert_eq!(
            world
                .get::<Current<Health>>(entity)
                .expect("当前生命")
                .current()
                .to_int(),
            60,
            "新池从满开始"
        );
    }

    #[test]
    fn constitution_change_rescales_and_clamps() {
        let mut world = World::new();
        let entity = spawn_actor(&mut world, 10);
        run(&mut world);

        // 扣到 10，再把体质改成 20（上限 95）：当前值保持 10，不被截断。
        world
            .get_mut::<Current<Health>>(entity)
            .expect("当前生命")
            .mut_current()
            .clone_from(&Milli::from_int(10));
        if let Some(mut stats) = world.get_mut::<combat::Constitution>(entity) {
            *stats = combat::Constitution::new(Milli::from_int(20));
        }
        run(&mut world);

        assert_eq!(
            world
                .get::<Final<Max<Health>>>(entity)
                .expect("生命上限")
                .value()
                .to_int(),
            95,
            "25 + 3.5×20"
        );
        assert_eq!(
            world
                .get::<Current<Health>>(entity)
                .expect("当前生命")
                .current()
                .to_int(),
            10,
            "上限变大不改变当前值"
        );
    }
}
