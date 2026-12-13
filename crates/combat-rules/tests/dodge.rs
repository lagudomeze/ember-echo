//! Dodge 反应：位移到背离来源的相邻空格；没地方躲时不扣费、不动、只关窗口。
//!
//! 闪避的成本在数据里是 `reaction_points`（v1 不建模、永远够用），所以测试给反应技配
//! Mana 成本——这是唯一能观测「失败时没扣费」的资源池。窗口直接挂组件，不走施法管线。

use std::collections::BTreeMap;
use std::time::Duration;

use bevy::prelude::*;
use combat_rules::attributes::Level;
use combat_rules::combat::react::{CounterEvent, ReactChoice, ReactKind, ReactWindow};
use combat_rules::combat::talent_instance::{CooldownRemaining, spawn_talent_instance};
use combat_rules::combat::{build_schedule, build_world, step};
use combat_rules::components::{Facing, Faction};
use combat_rules::skill::{DisplaceMode, DisplacementApplied};
use combat_rules::vitals::{Mana, fixed_health, fixed_mana, fixed_stamina};
use resource::Current;
use spatial::{Footprint, TilePos};
use talent::{
    ReactSpec, ResourceCost, ResourceKind, TalentKind, TalentKindComp, TalentLevels,
    TalentLevelsComp, TalentReact,
};
use voxel::loader::{VoxelAsset, VoxelCellSpec, VoxelMaterial, VoxelMaterialClass, VoxelShape};
use voxel::query::VoxelWorld;

/// 与 `dodge.talent.scn.json` 同形（反应点 → 换成可观测的 Mana，1 级扣 10）。
const DODGE_MANA_COST: i32 = 10;
const DODGE_COOLDOWN: f32 = 3.0;

/// 只铺墙的内联体素世界：没装载的格子默认可走。
fn arena(walls: &[[i32; 2]]) -> VoxelWorld {
    let mut materials = BTreeMap::new();
    materials.insert(
        "wall".to_string(),
        VoxelMaterial {
            class: VoxelMaterialClass::Solid,
            color: "#333333".to_string(),
            occluder: true,
            cover: 0.0,
            structure_hp: 100,
            height: None,
        },
    );
    let cells = walls
        .iter()
        .map(|pos| VoxelCellSpec {
            pos: *pos,
            material: "wall".to_string(),
        })
        .collect();
    let asset = VoxelAsset {
        id: "dodge_test".to_string(),
        shape: VoxelShape::Chunk,
        origin: [0, 0],
        size: [8, 3],
        materials,
        cells,
        volumes: Vec::new(),
    };
    let mut world = VoxelWorld::new();
    world.install(&asset);
    world
}

fn spawn_unit(world: &mut World, at: TilePos) -> Entity {
    world
        .spawn((
            Level::default(),
            fixed_health(100),
            fixed_mana(100),
            fixed_stamina(100),
            Faction::Player,
            Footprint::single(at),
            Facing::default(),
        ))
        .id()
}

fn add_dodge_talent(world: &mut World, reactor: Entity) -> Entity {
    spawn_talent_instance(
        world,
        reactor,
        "dodge",
        (
            TalentKindComp(TalentKind::Reaction),
            TalentReact(ReactSpec {
                kind: ReactKind::Dodge,
                unlock_level: 1,
                window: 0.5,
                cost: ResourceCost {
                    kind: ResourceKind::Mana,
                    base: DODGE_MANA_COST,
                    per_level: 0.0,
                },
                cooldown: DODGE_COOLDOWN,
            }),
            TalentLevelsComp(TalentLevels {
                max_level: 1,
                damage_curve: vec![1.0],
                cooldown_curve: vec![1.0],
            }),
        ),
    )
}

/// 直接把窗口挂到反应者身上（窗口本身由 `react_system` 在生产路径开）。
fn open_window(world: &mut World, reactor: Entity, source: Entity, talent: Entity) {
    world.entity_mut(reactor).insert(ReactWindow {
        source_cast: source,
        expires_at: Duration::from_secs(60),
        allowed: ReactKind::Dodge,
        talent,
    });
}

fn play_dodge(world: &mut World, schedule: &mut Schedule, reactor: Entity) {
    world.write_message(ReactChoice {
        actor: reactor,
        kind: ReactKind::Dodge,
    });
    step(world, schedule);
}

fn pos(world: &World, entity: Entity) -> TilePos {
    world.get::<Footprint>(entity).expect("Footprint").origin
}

fn mana(world: &World, entity: Entity) -> i32 {
    world
        .get::<Current<Mana>>(entity)
        .expect("Mana")
        .current()
        .to_int()
}

fn cooldown(world: &World, talent: Entity) -> f32 {
    world.get::<CooldownRemaining>(talent).expect("Cooldown").0
}

fn drain<M: Message>(world: &mut World) -> Vec<M> {
    world
        .resource_mut::<Messages<M>>()
        .drain()
        .collect::<Vec<_>>()
}

#[test]
fn dodge_moves_one_tile_away_from_source() {
    let mut world = build_world();
    let mut schedule = build_schedule();
    world.insert_resource(VoxelWorld::new());
    let reactor = spawn_unit(&mut world, TilePos::new(0, 0));
    // 来源在北面邻格（正被占据）：往北躲不可能，应选最远的南面邻格。
    let source = spawn_unit(&mut world, TilePos::new(0, 1));
    let talent = add_dodge_talent(&mut world, reactor);
    open_window(&mut world, reactor, source, talent);

    let before = spatial::chebyshev(pos(&world, source), pos(&world, reactor));
    play_dodge(&mut world, &mut schedule, reactor);

    let after_pos = pos(&world, reactor);
    assert_eq!(
        after_pos,
        TilePos::new(0, -1),
        "来源 (0,1)、反应者 (0,0)：应躲到最远的南邻格"
    );
    let after = spatial::chebyshev(pos(&world, source), after_pos);
    assert!(
        after > before,
        "位移应背离来源：切比雪夫距离 {before} → {after}"
    );
    assert_eq!(
        mana(&world, reactor),
        100 - DODGE_MANA_COST,
        "闪避扣 10 点蓝"
    );
    assert!(
        (cooldown(&world, talent) - DODGE_COOLDOWN).abs() < 0.1,
        "闪避进入 3s 冷却，实际 {}",
        cooldown(&world, talent)
    );
    assert_eq!(
        *world.get::<Facing>(reactor).expect("Facing"),
        Facing::new(0, -1),
        "朝向应指向落点"
    );
    assert!(
        world.get::<ReactWindow>(reactor).is_none(),
        "成功后窗口关闭"
    );

    let displaced = drain::<DisplacementApplied>(&mut world);
    assert_eq!(displaced.len(), 1, "闪避应发一条位移事件");
    let event = &displaced[0];
    assert_eq!(
        (event.actor, event.target),
        (reactor, reactor),
        "actor/target 都是反应者"
    );
    assert_eq!(
        (event.from, event.to, event.blocked, event.mode),
        (
            TilePos::new(0, 0),
            TilePos::new(0, -1),
            false,
            DisplaceMode::PushAway
        ),
        "位移事件应描述 1 格背离位移"
    );
    let counters = drain::<CounterEvent>(&mut world);
    assert_eq!(counters.len(), 1, "闪避仍须给表现层一条反馈信号");
    assert_eq!(
        (counters[0].actor, counters[0].target, counters[0].kind),
        (reactor, source, ReactKind::Dodge),
        "反馈信号描述反应者向来源闪避"
    );
}

#[test]
fn no_room_surrounded_by_units_keeps_resources_and_position() {
    let mut world = build_world();
    let mut schedule = build_schedule();
    world.insert_resource(VoxelWorld::new());
    let reactor = spawn_unit(&mut world, TilePos::new(0, 0));
    for at in [(0, 1), (1, 0), (0, -1), (-1, 0)] {
        spawn_unit(&mut world, TilePos::new(at.0, at.1));
    }
    let source = spawn_unit(&mut world, TilePos::new(3, 0));
    let talent = add_dodge_talent(&mut world, reactor);
    open_window(&mut world, reactor, source, talent);

    play_dodge(&mut world, &mut schedule, reactor);

    assert!(
        world.get::<ReactWindow>(reactor).is_none(),
        "躲不掉也要关窗，避免窗口永久挂着"
    );
    assert_eq!(pos(&world, reactor), TilePos::new(0, 0), "不能位移");
    assert_eq!(
        mana(&world, reactor),
        100,
        "失败不扣反应点/资源（用 Mana 成本观测）"
    );
    assert_eq!(cooldown(&world, talent), 0.0, "失败不进冷却");
    assert!(
        drain::<DisplacementApplied>(&mut world).is_empty(),
        "失败不发位移事件"
    );
    assert!(
        drain::<CounterEvent>(&mut world).is_empty(),
        "失败不发表现层反馈"
    );
}

#[test]
fn walls_around_reactor_are_not_room() {
    let mut world = build_world();
    let mut schedule = build_schedule();
    world.insert_resource(arena(&[[0, 1], [1, 0], [0, -1], [-1, 0]]));
    let reactor = spawn_unit(&mut world, TilePos::new(0, 0));
    let source = spawn_unit(&mut world, TilePos::new(3, 0));
    let talent = add_dodge_talent(&mut world, reactor);
    open_window(&mut world, reactor, source, talent);

    play_dodge(&mut world, &mut schedule, reactor);

    assert_eq!(
        pos(&world, reactor),
        TilePos::new(0, 0),
        "四周是墙，不能位移"
    );
    assert_eq!(mana(&world, reactor), 100, "不可走格不算空位，不扣费");
    assert_eq!(cooldown(&world, talent), 0.0, "失败不进冷却");
    assert!(world.get::<ReactWindow>(reactor).is_none(), "失败也关窗");
    assert!(
        drain::<CounterEvent>(&mut world).is_empty(),
        "失败不发表现层反馈"
    );
}

#[test]
fn missing_voxel_world_fails_without_spending() {
    let mut world = build_world();
    let mut schedule = build_schedule();
    // 故意不插 `VoxelWorld`：没有几何信息就不能判断可走，按失败处理。
    let reactor = spawn_unit(&mut world, TilePos::new(0, 0));
    let source = spawn_unit(&mut world, TilePos::new(3, 0));
    let talent = add_dodge_talent(&mut world, reactor);
    open_window(&mut world, reactor, source, talent);

    play_dodge(&mut world, &mut schedule, reactor);

    assert_eq!(pos(&world, reactor), TilePos::new(0, 0), "无体素世界不位移");
    assert_eq!(mana(&world, reactor), 100, "无体素世界不扣费");
    assert_eq!(cooldown(&world, talent), 0.0, "无体素世界不进冷却");
    assert!(world.get::<ReactWindow>(reactor).is_none(), "失败也关窗");
    assert!(
        drain::<CounterEvent>(&mut world).is_empty(),
        "失败不发表现层反馈"
    );
}
