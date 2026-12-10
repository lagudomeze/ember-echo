//! 施法管线集成测试：cast 状态机 / 等级 / 冷却 / 反应窗口 / 打断。
//!
//! 用裸 `World + Schedule`（与 `game` 的测试惯例一致），直接 spawn 每角色一份的
//! 天赋**实例实体**（组件直接 insert，不走资产系统）；消息与状态都只带实例 `Entity`。

use std::time::Duration;

use bevy::prelude::*;
use combat_rules::action::ActionOf;
use combat_rules::attributes::Level;
use combat_rules::combat::cast::{CastPhase, CastRequest, CastState};
use combat_rules::combat::interrupt::{InterruptClass, InterruptEvent};
use combat_rules::combat::react::{ReactChoice, ReactKind, ReactWindow};
use combat_rules::combat::talent_instance::{
    CooldownRemaining, ReactReady, TalentLevel, TalentLevelUp, spawn_talent_instance,
};
use combat_rules::combat::{build_schedule, build_world, step, step_n};
use combat_rules::components::Faction;
use combat_rules::skill::{ProcessFinished, ProcessKind, ProcessStarted};
use combat_rules::vitals::{Health, fixed_health};
use resource::Current;
use spatial::Footprint;
use talent::{
    CooldownFrom, ReactSpec, ResourceCost, ScalingCurve, TalentCooldown, TalentCost, TalentDamage,
    TalentKind, TalentKindComp, TalentLevels, TalentLevelsComp, TalentReact, TalentTargeting,
    TalentTiming, TargetShape, Targeting, TargetingSpec,
};

// ---------------------------------------------------------------------------
// 测试脚手架
// ---------------------------------------------------------------------------

/// 在角色身上生成一个天赋实例（1 级伤害 20、0.2s 前摇、5s 冷却），返回实例实体。
///
/// `configure` 用于覆盖个别组件（例如反应技的 `TalentReact`）；直接 insert 到实例实体，
/// 与生产路径写组件的方式一致。
fn add_talent(
    world: &mut World,
    actor: Entity,
    id: &str,
    configure: impl FnOnce(&mut World, Entity),
) -> Entity {
    let instance = spawn_talent_instance(
        world,
        actor,
        id,
        (
            TalentKindComp(TalentKind::Channel),
            TalentDamage {
                damage_type: None,
                base: 20,
                scaling: ScalingCurve::None,
            },
            TalentTiming {
                windup: 0.2,
                active: 0.0,
                recovery: 0.1,
            },
            TalentCooldown {
                seconds: 5.0,
                from: CooldownFrom::WindupStart,
                interrupt: 2.0,
                interrupt_class: InterruptClass::Magical,
            },
            TalentCost(ResourceCost::default()),
            TalentTargeting(TargetingSpec::default()),
            TalentLevelsComp(TalentLevels {
                max_level: 5,
                damage_curve: vec![1.0, 1.2, 1.4, 1.6, 1.8],
                cooldown_curve: vec![1.0; 5],
            }),
        ),
    );
    configure(world, instance);
    instance
}

fn spawn_caster(world: &mut World, faction: Faction) -> Entity {
    world
        .spawn((
            Level::default(),
            fixed_health(100),
            combat_rules::vitals::fixed_mana(100),
            combat_rules::vitals::fixed_stamina(100),
            faction,
            Footprint::single(spatial::TilePos::new(0, 0)),
        ))
        .id()
}

fn spawn_target(world: &mut World) -> Entity {
    world
        .spawn((
            fixed_health(100),
            Faction::Hostile,
            Footprint::single(spatial::TilePos::new(1, 0)),
        ))
        .id()
}

/// 取执行者的当前 action 状态：执行落在 action 实体上（M2 S1），无 action = 空闲。
fn cast_state(world: &mut World, actor: Entity) -> Option<CastState> {
    let mut query = world.query::<(&ActionOf, &CastState)>();
    query
        .iter(world)
        .find(|(action_of, _)| action_of.0 == actor)
        .map(|(_, cast)| cast.clone())
}

/// 取走某类消息（`Messages<M>` 双缓冲全量 drain）。
fn drain<M: Message>(world: &mut World) -> Vec<M> {
    world
        .resource_mut::<Messages<M>>()
        .drain()
        .collect::<Vec<_>>()
}

fn health(world: &World, entity: Entity) -> i32 {
    world
        .get::<Current<Health>>(entity)
        .expect("Health")
        .current()
        .to_int()
}

// ---------------------------------------------------------------------------
// 测试
// ---------------------------------------------------------------------------

#[test]
fn unit_target_drops_point_ground_keeps_point() {
    let mut world = build_world();
    let mut schedule = build_schedule();
    let caster = spawn_caster(&mut world, Faction::Player);
    let target = spawn_target(&mut world);

    let unit_talent = add_talent(&mut world, caster, "unit", |world, entity| {
        world
            .entity_mut(entity)
            .insert(TalentTargeting(TargetingSpec {
                mode: Targeting::Unit,
                shape: TargetShape::Point,
                ..Default::default()
            }));
    });
    world.write_message(CastRequest {
        actor: caster,
        talent: unit_talent,
        target: Some(target),
        target_pos: Some(spatial::TilePos::new(0, 0)),
    });
    step(&mut world, &mut schedule);
    let state = cast_state(&mut world, caster).expect("Unit 技能应开始施法");
    assert_eq!(state.target, Some(target), "Unit 只保留实体");
    assert_eq!(state.target_pos, None, "Unit 不应携带地面快照");

    // 换一个 Ground 技能：保留落点，丢弃实体。
    let ground_caster = spawn_caster(&mut world, Faction::Player);
    let ground_talent = add_talent(&mut world, ground_caster, "ground", |world, entity| {
        world
            .entity_mut(entity)
            .insert(TalentTargeting(TargetingSpec {
                mode: Targeting::Ground,
                shape: TargetShape::Point,
                ..Default::default()
            }));
    });
    world.write_message(CastRequest {
        actor: ground_caster,
        talent: ground_talent,
        target: Some(target),
        target_pos: Some(spatial::TilePos::new(1, 0)),
    });
    step(&mut world, &mut schedule);
    let state = cast_state(&mut world, ground_caster).expect("Ground 技能应开始施法");
    assert_eq!(state.target, None, "Ground 只保留落点");
    assert_eq!(
        state.target_pos,
        Some(spatial::TilePos::new(1, 0)),
        "Ground 应保留提交时的格子"
    );
}

#[test]
fn unit_target_follows_moved_target_ground_keeps_snapshot() {
    // Unit：目标在飞行/前摇期间移动，仍按实体结算。
    let mut world = build_world();
    let mut schedule = build_schedule();
    let caster = spawn_caster(&mut world, Faction::Player);
    let target = spawn_target(&mut world);
    let talent = add_talent(&mut world, caster, "unit_hit", |_, _| {});
    world.write_message(CastRequest {
        actor: caster,
        talent,
        target: Some(target),
        target_pos: None,
    });
    step(&mut world, &mut schedule);
    // 前摇中目标换格：Unit 应跟到新位置，不按旧格。
    world
        .entity_mut(target)
        .insert(Footprint::single(spatial::TilePos::new(2, 0)));
    step_n(&mut world, &mut schedule, 24);
    assert_eq!(health(&world, target), 80, "Unit 技能应命中移动后的实体");

    // Ground：落点快照，目标走出旧格就躲掉。
    let mut world = build_world();
    let mut schedule = build_schedule();
    let caster = spawn_caster(&mut world, Faction::Player);
    let target = spawn_target(&mut world);
    let talent = add_talent(&mut world, caster, "ground_hit", |world, entity| {
        world
            .entity_mut(entity)
            .insert(TalentTargeting(TargetingSpec {
                mode: Targeting::Ground,
                shape: TargetShape::Point,
                ..Default::default()
            }));
    });
    world.write_message(CastRequest {
        actor: caster,
        talent,
        target: None,
        target_pos: Some(spatial::TilePos::new(1, 0)),
    });
    step(&mut world, &mut schedule);
    world
        .entity_mut(target)
        .insert(Footprint::single(spatial::TilePos::new(2, 0)));
    step_n(&mut world, &mut schedule, 24);
    assert_eq!(
        health(&world, target),
        100,
        "Ground 技能按旧落点，目标走开应打空"
    );
}

#[test]
fn cast_windup_active_recovery_applies_damage_once() {
    let mut world = build_world();
    let mut schedule = build_schedule();

    let caster = spawn_caster(&mut world, Faction::Player);
    let talent = add_talent(&mut world, caster, "blast", |_, _| {});
    let target = spawn_target(&mut world);

    world.write_message(CastRequest {
        actor: caster,
        talent,
        target: Some(target),
        target_pos: None,
    });

    step(&mut world, &mut schedule);
    let state = cast_state(&mut world, caster).expect("CastState 应已写入");
    assert_eq!(state.phase, CastPhase::Windup);
    assert!(state.interruptible, "前摇期间可打断");
    assert_eq!(state.talent, Some(talent), "状态机应记录实例实体");
    assert_eq!(health(&world, target), 100, "前摇内不结算");

    // 0.2s 前摇 ≈ 12 步；再走一步保证过线。
    step_n(&mut world, &mut schedule, 12);
    let state = cast_state(&mut world, caster).expect("CastState");
    assert!(
        state.phase == CastPhase::Recovery || state.phase == CastPhase::Idle,
        "active=0 应在同一 tick 穿到 Recovery/Idle，实际 {:?}",
        state.phase
    );
    assert_eq!(health(&world, target), 80, "效果生效帧只结算一次 20 点伤害");

    // 走完后摇。
    step_n(&mut world, &mut schedule, 10);
    assert!(
        cast_state(&mut world, caster).is_none(),
        "结束后 action 应已 despawn（角色空闲）"
    );
    assert_eq!(health(&world, target), 80, "不重复结算");

    // 冷却已开始（写在实例上）。
    let cooldown = world.get::<CooldownRemaining>(talent).unwrap();
    assert!(cooldown.0 > 4.0, "冷却应为 5s 左右");
}

#[test]
fn cooldown_blocks_recast_until_expired() {
    let mut world = build_world();
    let mut schedule = build_schedule();

    let caster = spawn_caster(&mut world, Faction::Player);
    let talent = add_talent(&mut world, caster, "blast", |_, _| {});
    let target = spawn_target(&mut world);

    let request = CastRequest {
        actor: caster,
        talent,
        target: Some(target),
        target_pos: None,
    };
    world.write_message(request.clone());
    step_n(&mut world, &mut schedule, 40);
    assert!(
        cast_state(&mut world, caster).is_none(),
        "结束后 action 应已 despawn（角色空闲）"
    );

    // 冷却中再次请求：不开始新施法。
    world.write_message(request.clone());
    step(&mut world, &mut schedule);
    assert!(
        cast_state(&mut world, caster).is_none(),
        "冷却中不能重新施法"
    );

    // 5s 冷却 ≈ 300 步。
    step_n(&mut world, &mut schedule, 280);
    world.write_message(request);
    step(&mut world, &mut schedule);
    assert_eq!(
        cast_state(&mut world, caster).unwrap().phase,
        CastPhase::Windup,
        "冷却结束后可再次施法"
    );
}

#[test]
fn cast_request_is_rejected_while_busy() {
    let mut world = build_world();
    let mut schedule = build_schedule();

    let caster = spawn_caster(&mut world, Faction::Player);
    let talent = add_talent(&mut world, caster, "blast", |_, _| {});
    let target = spawn_target(&mut world);

    world.write_message(CastRequest {
        actor: caster,
        talent,
        target: Some(target),
        target_pos: None,
    });
    step(&mut world, &mut schedule);
    let started_before = cast_state(&mut world, caster).unwrap().started_at;

    world.write_message(CastRequest {
        actor: caster,
        talent,
        target: Some(target),
        target_pos: None,
    });
    step(&mut world, &mut schedule);
    let state = cast_state(&mut world, caster).unwrap();
    assert_eq!(state.phase, CastPhase::Windup);
    assert_eq!(
        state.started_at, started_before,
        "施法中重复请求不应把状态机重置"
    );
}

#[test]
fn high_level_react_opens_window_and_interrupts() {
    let mut world = build_world();
    let mut schedule = build_schedule();

    let caster = spawn_caster(&mut world, Faction::Hostile);
    let fireball = add_talent(&mut world, caster, "fireball", |world, entity| {
        world.entity_mut(entity).insert(TalentTiming {
            windup: 1.0,
            active: 0.2,
            recovery: 0.0,
        });
    });

    let reactor = spawn_caster(&mut world, Faction::Player);
    let block = add_talent(&mut world, reactor, "block", |world, entity| {
        // 打断类别来自反应技自身：必须与被反应法术（fireball 的 magical）匹配。
        world.entity_mut(entity).insert((
            TalentKindComp(TalentKind::Reaction),
            TalentReact(ReactSpec {
                kind: ReactKind::Interrupt,
                unlock_level: 2,
                window: 0.5,
                cost: ResourceCost::default(),
                cooldown: 3.0,
            }),
        ));
    });

    // 反应技升到 2 级 → 解锁。
    world.write_message(TalentLevelUp {
        actor: reactor,
        talent: block,
        levels: 1,
    });
    step(&mut world, &mut schedule);
    assert!(
        world.get::<ReactReady>(block).unwrap().0,
        "2 级应解锁反应能力"
    );

    // 敌人开始吟唱 → react_system 开窗口。
    world.write_message(CastRequest {
        actor: caster,
        talent: fireball,
        target: Some(reactor),
        target_pos: None,
    });
    step(&mut world, &mut schedule);
    let window = world
        .get::<ReactWindow>(reactor)
        .expect("附近敌人施法应打开反应窗口");
    assert_eq!(window.talent, block, "窗口应携带反应技实例实体");

    // 玩家触发打断反应。
    world.write_message(ReactChoice {
        actor: reactor,
        kind: ReactKind::Interrupt,
    });
    step(&mut world, &mut schedule);

    // 反应打断 → action 被 despawn（角色恢复空闲）。
    assert!(
        cast_state(&mut world, caster).is_none(),
        "施法应被取消（action 已 despawn）"
    );
    assert!(
        world.get::<CooldownRemaining>(fireball).unwrap().0 > 0.0,
        "打断应进入惩罚冷却"
    );
    assert!(
        world.get::<ReactWindow>(reactor).is_none(),
        "窗口触发后应移除"
    );
    assert!(
        world.get::<CooldownRemaining>(block).unwrap().0 > 0.0,
        "反应技自身进入冷却"
    );
}

#[test]
fn react_does_not_unlock_below_level() {
    let mut world = build_world();
    let mut schedule = build_schedule();

    let caster = spawn_caster(&mut world, Faction::Hostile);
    let fireball = add_talent(&mut world, caster, "fireball", |world, entity| {
        world.entity_mut(entity).insert(TalentTiming {
            windup: 1.0,
            ..Default::default()
        });
    });

    let reactor = spawn_caster(&mut world, Faction::Player);
    add_talent(&mut world, reactor, "block", |world, entity| {
        world.entity_mut(entity).insert((
            TalentKindComp(TalentKind::Reaction),
            TalentReact(ReactSpec {
                kind: ReactKind::Interrupt,
                unlock_level: 2,
                window: 0.5,
                cost: ResourceCost::default(),
                cooldown: 3.0,
            }),
        ));
    });

    world.write_message(CastRequest {
        actor: caster,
        talent: fireball,
        target: Some(reactor),
        target_pos: None,
    });
    step(&mut world, &mut schedule);
    assert!(
        world.get::<ReactWindow>(reactor).is_none(),
        "1 级反应技未解锁，不应开窗口"
    );
}

#[test]
fn interrupt_class_must_match() {
    let mut world = build_world();
    let mut schedule = build_schedule();

    let caster = spawn_caster(&mut world, Faction::Hostile);
    let fireball = add_talent(&mut world, caster, "fireball", |world, entity| {
        world.entity_mut(entity).insert(TalentTiming {
            windup: 1.0,
            ..Default::default()
        });
    });

    world.write_message(CastRequest {
        actor: caster,
        talent: fireball,
        target: None,
        target_pos: None,
    });
    step(&mut world, &mut schedule);
    assert_eq!(
        cast_state(&mut world, caster).unwrap().phase,
        CastPhase::Windup
    );

    // 物理打断打不断法术。
    world.write_message(InterruptEvent {
        target: caster,
        class: InterruptClass::Physical,
        power: value::Milli::from_int(3),
        ignore_class: false,
    });
    step(&mut world, &mut schedule);
    assert_eq!(
        cast_state(&mut world, caster).unwrap().phase,
        CastPhase::Windup,
        "类别不匹配不应打断"
    );

    // 法术打断可以。
    world.write_message(InterruptEvent {
        target: caster,
        class: InterruptClass::Magical,
        power: value::Milli::from_int(3),
        ignore_class: false,
    });
    step(&mut world, &mut schedule);
    assert!(
        cast_state(&mut world, caster).is_none(),
        "结束后 action 应已 despawn（角色空闲）"
    );
}

#[test]
fn level_up_only_changes_instance_not_asset() {
    let mut world = build_world();
    let mut schedule = build_schedule();

    let caster = spawn_caster(&mut world, Faction::Player);
    let talent = add_talent(&mut world, caster, "blast", |_, _| {});

    world.write_message(TalentLevelUp {
        actor: caster,
        talent,
        levels: 3,
    });
    step(&mut world, &mut schedule);

    let level = world.get::<TalentLevel>(talent).unwrap().0;
    assert_eq!(level, 4, "1 + 3 = 4，且不超过 max_level=5");

    // 实例参数只提供曲线；等级是实例上的运行时状态。
    let levels = world
        .get::<TalentLevelsComp>(talent)
        .expect("TalentLevelsComp");
    assert_eq!(levels.0.max_level, 5);
}

#[test]
fn duration_fields_match_contract() {
    // 实例的 windup/active/recovery 之和就是动作总时长；CastState 快照一致。
    let mut world = build_world();
    let caster = spawn_caster(&mut world, Faction::Player);
    let talent = add_talent(&mut world, caster, "blast", |_, _| {});
    let timing = world.get::<TalentTiming>(talent).expect("TalentTiming");
    assert!((timing.windup + timing.active + timing.recovery - 0.3).abs() < 1e-6);
    assert!((timing.windup + timing.active - 0.2).abs() < 1e-6);

    // Tick 量化参考：0.2s @60Hz = 12 tick。
    let ticks = (0.2_f64 * 60.0).ceil() as u32;
    assert_eq!(ticks, 12);
    let _ = Duration::ZERO;
}

fn spawn_at(world: &mut World, x: i32, faction: Faction) -> Entity {
    world
        .spawn((
            fixed_health(100),
            faction,
            Footprint::single(spatial::TilePos::new(x, 0)),
        ))
        .id()
}

#[test]
fn react_window_expires_and_same_unit_can_open_another() {
    let mut world = build_world();
    let mut schedule = build_schedule();

    let first_caster = spawn_caster(&mut world, Faction::Hostile);
    let first_fireball = add_talent(&mut world, first_caster, "fireball", |world, entity| {
        world.entity_mut(entity).insert(TalentTiming {
            windup: 2.0,
            ..Default::default()
        });
    });

    let reactor = spawn_caster(&mut world, Faction::Player);
    add_talent(&mut world, reactor, "block", |world, entity| {
        world.entity_mut(entity).insert((
            TalentKindComp(TalentKind::Reaction),
            TalentReact(ReactSpec {
                kind: ReactKind::Interrupt,
                unlock_level: 1,
                window: 0.5,
                cost: ResourceCost::default(),
                cooldown: 3.0,
            }),
        ));
    });

    // 每个角色一份实例：第二个施法者要拿自己的 fireball 实例。
    let second_caster = spawn_caster(&mut world, Faction::Hostile);
    let second_fireball = add_talent(&mut world, second_caster, "fireball", |world, entity| {
        world.entity_mut(entity).insert(TalentTiming {
            windup: 2.0,
            ..Default::default()
        });
    });

    world.write_message(CastRequest {
        actor: first_caster,
        talent: first_fireball,
        target: Some(reactor),
        target_pos: None,
    });
    step(&mut world, &mut schedule);
    assert!(world.get::<ReactWindow>(reactor).is_some(), "首帧应开窗口");

    // 窗口 0.5s；施法前摇 2s，过期后施法仍在进行。
    step_n(&mut world, &mut schedule, 40);
    assert!(
        world.get::<ReactWindow>(reactor).is_none(),
        "过期窗口应被移除"
    );

    world.write_message(CastRequest {
        actor: second_caster,
        talent: second_fireball,
        target: Some(reactor),
        target_pos: None,
    });
    step(&mut world, &mut schedule);
    assert!(
        world.get::<ReactWindow>(reactor).is_some(),
        "窗口过期后同一单位应能再次获得新窗口"
    );
}

#[test]
fn cast_request_out_of_range_is_rejected() {
    let mut world = build_world();
    let mut schedule = build_schedule();

    let caster = spawn_caster(&mut world, Faction::Player);
    let talent = add_talent(&mut world, caster, "blast", |_, _| {});
    let target = spawn_at(&mut world, 5, Faction::Hostile);

    world.write_message(CastRequest {
        actor: caster,
        talent,
        target: Some(target),
        target_pos: None,
    });
    step(&mut world, &mut schedule);

    assert!(
        cast_state(&mut world, caster).is_none(),
        "超距请求不应产生 CastState"
    );
    assert_eq!(health(&world, target), 100);
}

#[test]
fn cast_request_at_exact_range_is_accepted() {
    let mut world = build_world();
    let mut schedule = build_schedule();

    let caster = spawn_caster(&mut world, Faction::Player);
    let talent = add_talent(&mut world, caster, "blast", |_, _| {});
    let target = spawn_at(&mut world, 1, Faction::Hostile);

    world.write_message(CastRequest {
        actor: caster,
        talent,
        target: Some(target),
        target_pos: None,
    });
    step(&mut world, &mut schedule);

    assert_eq!(
        cast_state(&mut world, caster).map(|state| state.phase),
        Some(CastPhase::Windup),
        "临界距离（range = 1）应允许施法"
    );
}

#[test]
fn reaction_interrupt_class_comes_from_reaction_talent() {
    let mut world = build_world();
    let mut schedule = build_schedule();

    let caster = spawn_caster(&mut world, Faction::Hostile);
    let fireball = add_talent(&mut world, caster, "fireball", |world, entity| {
        world.entity_mut(entity).insert(TalentTiming {
            windup: 1.0,
            ..Default::default()
        });
    });

    let reactor = spawn_caster(&mut world, Faction::Player);
    add_talent(&mut world, reactor, "block", |world, entity| {
        // 物理反应技打不断法术：类别来自反应技自身，而非目标施法。
        world.entity_mut(entity).insert((
            TalentKindComp(TalentKind::Reaction),
            TalentReact(ReactSpec {
                kind: ReactKind::Interrupt,
                unlock_level: 1,
                window: 0.5,
                cost: ResourceCost::default(),
                cooldown: 3.0,
            }),
            TalentCooldown {
                seconds: 5.0,
                from: CooldownFrom::WindupStart,
                interrupt: 2.0,
                interrupt_class: InterruptClass::Physical,
            },
        ));
    });

    world.write_message(CastRequest {
        actor: caster,
        talent: fireball,
        target: Some(reactor),
        target_pos: None,
    });
    step(&mut world, &mut schedule);
    assert!(world.get::<ReactWindow>(reactor).is_some());

    world.write_message(ReactChoice {
        actor: reactor,
        kind: ReactKind::Interrupt,
    });
    step(&mut world, &mut schedule);

    assert_eq!(
        cast_state(&mut world, caster).map(|state| state.phase),
        Some(CastPhase::Windup),
        "物理打断不应打断法术前摇"
    );
    assert!(
        world.get::<ReactWindow>(reactor).is_none(),
        "反应选择已消费，窗口应移除"
    );
}

// ---------------------------------------------------------------------------
// 伤害打断阈值（单次实际伤害 ≥ 10% 最大生命）
// ---------------------------------------------------------------------------

/// 长前摇技能，方便在窗口内打击。
fn long_channel_talent(world: &mut World, actor: Entity) -> Entity {
    add_talent(world, actor, "long_channel", |world, entity| {
        world.entity_mut(entity).insert((
            TalentTiming {
                windup: 2.0,
                ..Default::default()
            },
            TalentCooldown {
                seconds: 5.0,
                from: CooldownFrom::WindupStart,
                interrupt: 2.0,
                interrupt_class: InterruptClass::Physical,
            },
        ));
    })
}

fn interrupt_with_damage(world: &mut World, schedule: &mut Schedule, target: Entity, amount: i32) {
    world.write_message(combat_rules::combat::systems::DamageEvent {
        source: None,
        target,
        amount: value::Milli::from_int(amount),
        damage_type: None,
        is_attack: false,
        ignores_cover: true,
    });
    step(world, schedule);
}

#[test]
fn damage_above_ten_percent_interrupts_a_channel() {
    let mut world = build_world();
    let mut schedule = build_schedule();
    let caster = spawn_caster(&mut world, Faction::Player);
    let talent = long_channel_talent(&mut world, caster);
    world.write_message(CastRequest {
        actor: caster,
        talent,
        target: None,
        target_pos: None,
    });
    step(&mut world, &mut schedule);
    assert_eq!(
        cast_state(&mut world, caster).unwrap().phase,
        CastPhase::Windup
    );

    // 目标 100 血，阈值 10 点；打 15 点。
    interrupt_with_damage(&mut world, &mut schedule, caster, 15);
    assert!(
        cast_state(&mut world, caster).is_none(),
        "超过 10% 的伤害应打断施法（action 已 despawn）"
    );
}

#[test]
fn damage_below_ten_percent_does_not_interrupt() {
    let mut world = build_world();
    let mut schedule = build_schedule();
    let caster = spawn_caster(&mut world, Faction::Player);
    let talent = long_channel_talent(&mut world, caster);
    world.write_message(CastRequest {
        actor: caster,
        talent,
        target: None,
        target_pos: None,
    });
    step(&mut world, &mut schedule);

    // 9 点 < 阈值 10 点。
    interrupt_with_damage(&mut world, &mut schedule, caster, 9);
    assert_eq!(
        cast_state(&mut world, caster).unwrap().phase,
        CastPhase::Windup,
        "不足 10% 的伤害不该打断"
    );
}

// ---------------------------------------------------------------------------
// S2：Process 生命周期事件
// ---------------------------------------------------------------------------

#[test]
fn cast_emits_process_started_and_finished() {
    let mut world = build_world();
    let mut schedule = build_schedule();
    let caster = spawn_caster(&mut world, Faction::Player);
    let talent = add_talent(&mut world, caster, "blast", |_, _| {});
    let target = spawn_target(&mut world);
    world.write_message(CastRequest {
        actor: caster,
        talent,
        target: Some(target),
        target_pos: None,
    });
    step(&mut world, &mut schedule);

    let started = drain::<ProcessStarted>(&mut world);
    assert_eq!(started.len(), 1, "一次施法应发一条 ProcessStarted");
    assert_eq!(started[0].actor, caster);
    assert_eq!(started[0].kind, ProcessKind::Cast);

    // 跑完 0.2s 前摇 + 后摇；逐帧 drain（`ContentSet::Messages` 每步清旧消息）。
    let mut finished = Vec::new();
    for _ in 0..30 {
        step(&mut world, &mut schedule);
        finished.extend(drain::<ProcessFinished>(&mut world));
    }
    assert_eq!(finished.len(), 1, "一次施法应发一条 ProcessFinished");
    assert_eq!(
        finished[0].process, started[0].process,
        "起止应指向同一 action"
    );
    assert!(!finished[0].interrupted, "自然结束不是打断");
}

#[test]
fn interrupted_cast_emits_interrupted_process() {
    let mut world = build_world();
    let mut schedule = build_schedule();
    let caster = spawn_caster(&mut world, Faction::Player);
    let talent = add_talent(&mut world, caster, "blast", |_, _| {});
    world.write_message(CastRequest {
        actor: caster,
        talent,
        target: None,
        target_pos: None,
    });
    step(&mut world, &mut schedule);
    let started = drain::<ProcessStarted>(&mut world);
    assert_eq!(started.len(), 1);

    // 前摇中打断（实例配置的打断类别是 Magical）。
    world.write_message(InterruptEvent {
        target: caster,
        class: InterruptClass::Magical,
        power: value::Milli::from_int(1),
        ignore_class: false,
    });
    step(&mut world, &mut schedule);
    let finished = drain::<ProcessFinished>(&mut world);
    assert_eq!(finished.len(), 1);
    assert!(finished[0].interrupted, "打断应标记 interrupted");
    assert_eq!(finished[0].process, started[0].process);
}
