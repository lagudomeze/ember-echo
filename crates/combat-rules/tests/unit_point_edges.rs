//! Unit/Point 与 Ground/Point 的目标边界回归（issue #40 清单第 4 项）。
//!
//! 覆盖：
//! - `resolve_target_hits` 的 `Targeting::Unit + TargetShape::Point` 早退分支：
//!   锁定目标存活且在候选集合才命中；已死或已消失（despawn）不命中，
//!   也不会回退成"按格打候选集合里的其他单位"。
//! - Ground+Point 的格子边界：只命中中心格，邻格不命中。
//! - 面积分支的阵营规则：自己与同阵营站在中心格也不误伤。
//! - 候选缺 `Footprint`（`pos: None`）时只跳过、不 panic。
//! - 射程只在施法开始校验：锁定后目标走出射程，前摇结束仍按实体结算。
//!
//! 不测：
//! - 投射物飞行时长/衰减/变体（见 `combat_pipeline.rs`）。
//! - `shape_tiles` 的预警几何（`projectile.rs` 内已有单测）与线/锥朝向（#40 另一项）。
//! - 输入层选敌（`app-sim` 自己筛敌人，不在本 crate）。
//!
//! Unit+Point 早退分支按函数文档**刻意不查阵营**：锁定的同阵营/自己目标会被命中。
//! 这与 `faction_allows` 上"同阵营（含自己）永不误伤"的口径只在面积分支一致；
//! 该冲突按 #40 只记录在报告里，不在此文件锁定成期望行为。

use bevy::prelude::*;
use combat_rules::attributes::Level;
use combat_rules::combat::cast::CastRequest;
use combat_rules::combat::projectile::{DEFAULT_RINGS, HitCandidate, resolve_target_hits};
use combat_rules::combat::talent_instance::spawn_talent_instance;
use combat_rules::combat::{build_schedule, build_world, step, step_n};
use combat_rules::components::{Facing, Faction};
use combat_rules::vitals::{Health, fixed_health, fixed_mana, fixed_stamina};
use resource::Current;
use spatial::{Footprint, TilePos};
use talent::{
    CooldownFrom, InterruptClass, ResourceCost, ScalingCurve, TalentCooldown, TalentCost,
    TalentDamage, TalentKind, TalentKindComp, TalentLevels, TalentLevelsComp, TalentTargeting,
    TalentTiming, TargetShape, Targeting, TargetingSpec,
};

// ---------------------------------------------------------------------------
// 夹具
// ---------------------------------------------------------------------------

/// Point 形状与朝向无关，这里显式给一个朝向只为满足签名；
/// 换成任意方向都不影响本文件的期望值（朝向只影响线/锥）。
const POINT_FACING: Facing = Facing::new(1, 0);

/// 目标规格：射程按用例给，其余默认（Chebyshev 距离）。
fn spec(mode: Targeting, shape: TargetShape, range: u32) -> TargetingSpec {
    TargetingSpec {
        mode,
        shape,
        range,
        ..TargetingSpec::default()
    }
}

/// 形状结算的候选单位；`pos: None` 表示该实体没有 `Footprint`。
fn candidate(entity: Entity, pos: Option<TilePos>, dead: bool, faction: Faction) -> HitCandidate {
    HitCandidate {
        entity,
        pos,
        dead,
        faction: Some(faction),
    }
}

/// 施法者/目标夹具（与 `cast_flow.rs` 的 `spawn_caster` 同形，只保留用到的组件）。
///
/// 蓝/耐力池是必需的：`cast_start_system` 会对 `ResourceCost` 调 `try_spend`，
/// 没有对应池子时视为"付不起"而拒绝施法。
fn spawn_fighter(world: &mut World, faction: Faction, tile: TilePos) -> Entity {
    world
        .spawn((
            Level::default(),
            fixed_health(100),
            fixed_mana(100),
            fixed_stamina(100),
            faction,
            Footprint::single(tile),
        ))
        .id()
}

/// Unit+Point 伤害技能实例：20 点伤害、0.2s 前摇、5s 冷却（同 `cast_flow.rs` 的 `add_talent`）。
fn spawn_unit_point_blast(world: &mut World, actor: Entity) -> Entity {
    spawn_talent_instance(
        world,
        actor,
        "unit_point_blast",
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
            TalentLevelsComp(TalentLevels::default()),
        ),
    )
}

/// 目标当前血量（集成测试读池）。
fn hp(world: &World, entity: Entity) -> i32 {
    world
        .get::<Current<Health>>(entity)
        .expect("Health")
        .current()
        .to_int()
}

// ---------------------------------------------------------------------------
// 1. Unit + Point 早退分支
// ---------------------------------------------------------------------------

/// 锁定目标存活且在候选集合 → 只命中它一次；同格的其他敌对单位不连坐
/// （早退分支不是"按格命中"）。
#[test]
fn unit_point_locked_alive_target_hits_once() {
    let mut world = World::new();
    let caster = world.spawn_empty().id();
    let target = world.spawn_empty().id();
    let bystander = world.spawn_empty().id();
    let center = TilePos::new(1, 0);

    let hits = resolve_target_hits(
        caster,
        Some(Faction::Player),
        spec(Targeting::Unit, TargetShape::Point, 1),
        0,
        center,
        POINT_FACING,
        Some(target),
        DEFAULT_RINGS,
        [
            candidate(target, Some(center), false, Faction::Hostile),
            candidate(bystander, Some(center), false, Faction::Hostile),
        ],
    );

    assert_eq!(
        hits,
        vec![(target, 1.0)],
        "Unit+Point 应只命中锁定目标（同格旁观者不连坐），实际 {hits:?}"
    );
}

/// 锁定目标已死 → 无命中；也不能回退成"按格打候选集合里的活人"。
#[test]
fn unit_point_dead_locked_target_misses() {
    let mut world = World::new();
    let caster = world.spawn_empty().id();
    let target = world.spawn_empty().id();
    let live_bystander = world.spawn_empty().id();
    let center = TilePos::new(1, 0);

    let hits = resolve_target_hits(
        caster,
        Some(Faction::Player),
        spec(Targeting::Unit, TargetShape::Point, 1),
        0,
        center,
        POINT_FACING,
        Some(target),
        DEFAULT_RINGS,
        [
            candidate(target, Some(center), true, Faction::Hostile),
            candidate(live_bystander, Some(center), false, Faction::Hostile),
        ],
    );

    assert!(
        hits.is_empty(),
        "锁定目标已死应判空，且不得回退成按格命中旁观者，实际 {hits:?}"
    );
}

/// 锁定目标已 despawn（不在候选集合）→ 无命中。
#[test]
fn unit_point_missing_locked_target_misses() {
    let mut world = World::new();
    let caster = world.spawn_empty().id();
    let despawned = world.spawn_empty().id();
    world.entity_mut(despawned).despawn();
    let live_bystander = world.spawn_empty().id();
    let center = TilePos::new(1, 0);

    let hits = resolve_target_hits(
        caster,
        Some(Faction::Player),
        spec(Targeting::Unit, TargetShape::Point, 1),
        0,
        center,
        POINT_FACING,
        Some(despawned),
        DEFAULT_RINGS,
        [candidate(
            live_bystander,
            Some(center),
            false,
            Faction::Hostile,
        )],
    );

    assert!(
        hits.is_empty(),
        "锁定目标已消失应判空（不回退按格命中），实际 {hits:?}"
    );
}

// ---------------------------------------------------------------------------
// 2/4. Ground + Point：中心格 / 邻格 / 阵营 / 缺 Footprint
// ---------------------------------------------------------------------------

/// Ground+Point 只命中中心格：邻格敌人、同阵营、自己都不命中。
#[test]
fn ground_point_hits_center_tile_only_and_skips_friendly_and_self() {
    let mut world = World::new();
    let caster = world.spawn_empty().id();
    let center_enemy = world.spawn_empty().id();
    let adjacent_enemy = world.spawn_empty().id();
    let friendly = world.spawn_empty().id();
    let center = TilePos::new(2, 2);

    let hits = resolve_target_hits(
        caster,
        Some(Faction::Player),
        spec(Targeting::Ground, TargetShape::Point, 3),
        0,
        center,
        POINT_FACING,
        None,
        DEFAULT_RINGS,
        [
            candidate(center_enemy, Some(center), false, Faction::Hostile),
            candidate(
                adjacent_enemy,
                Some(TilePos::new(2, 3)),
                false,
                Faction::Hostile,
            ),
            candidate(friendly, Some(center), false, Faction::Player),
            candidate(caster, Some(center), false, Faction::Player),
        ],
    );

    assert_eq!(
        hits,
        vec![(center_enemy, 1.0)],
        "Ground+Point 只应命中中心格敌人（邻格/同阵营/自己除外），实际 {hits:?}"
    );
}

/// 候选缺 `Footprint`（`pos: None`）只跳过，不 panic；同格有格子的敌人照常命中。
#[test]
fn candidate_without_footprint_is_skipped_without_panic() {
    let mut world = World::new();
    let caster = world.spawn_empty().id();
    let no_footprint = world.spawn_empty().id();
    let center_enemy = world.spawn_empty().id();
    let center = TilePos::new(0, 0);

    let hits = resolve_target_hits(
        caster,
        Some(Faction::Player),
        spec(Targeting::Ground, TargetShape::Point, 1),
        0,
        center,
        POINT_FACING,
        None,
        DEFAULT_RINGS,
        [
            candidate(no_footprint, None, false, Faction::Hostile),
            candidate(center_enemy, Some(center), false, Faction::Hostile),
        ],
    );

    assert_eq!(
        hits,
        vec![(center_enemy, 1.0)],
        "缺 Footprint 的候选应被跳过且不 panic，实际 {hits:?}"
    );
}

// ---------------------------------------------------------------------------
// 3. 射程只在前摇开始校验
// ---------------------------------------------------------------------------

/// 锁定后目标移动仍结算：`cast.rs` 只在施法开始校验射程，
/// 前摇结束按实体当前位置结算（对 `cast_flow.rs` 的 1→2 格移动再加一档：
/// 这里直接走出 range=1 到 4 格外）。
#[test]
fn unit_target_leaving_range_during_windup_still_hits() {
    let mut world = build_world();
    let mut schedule = build_schedule();
    let caster = spawn_fighter(&mut world, Faction::Player, TilePos::new(0, 0));
    let talent = spawn_unit_point_blast(&mut world, caster);
    // 1 格 = range 临界，施法请求必须被接受。
    let target = spawn_fighter(&mut world, Faction::Hostile, TilePos::new(1, 0));

    world.write_message(CastRequest {
        actor: caster,
        talent,
        target: Some(target),
        target_pos: None,
    });
    step(&mut world, &mut schedule);

    // 0.2s 前摇（≈12 tick）内走到 4 格外。
    world
        .entity_mut(target)
        .insert(Footprint::single(TilePos::new(4, 0)));
    step_n(&mut world, &mut schedule, 24);

    assert_eq!(
        hp(&world, target),
        80,
        "射程只在施法开始校验；锁定后目标移动仍按实体结算 20 点"
    );
}
