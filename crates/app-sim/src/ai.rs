//! 敌人 AI：`AiBrain` + `Assets<AiProfileAsset>` → 移动/施法意图。
//!
//! 只做**行为编排**，不碰规则数值：
//! - 追击到 `preferred_range`、远程保持距离、低于 `flee_hp_pct` 后退；
//! - 每 [`DECISION_INTERVAL`] 秒决策一次：冷却好且目标在技能 `range` 内 → 发 `CastRequest`
//!   （按 `AiSkill.priority` 取最高优先级的可用技能）；
//! - 移动统一写 `MoveRequest`，由 gameplay 的 `apply_moves` 做碰撞/占用/边界校验
//!   （与玩家同一套格规则）；路径用 24×16 规模可接受的 BFS（`next_path_step`），
//!   单位占用与体素不可走格都作为墙，避免近战怪卡在水池/树木另一侧。
//!
//! 计时器放 `Resource<AiTimers>`（`HashMap<Entity, ..>`），**不新增 ECS 组件**。

use core::time::Duration;
use std::collections::{HashMap, HashSet, VecDeque};

use bevy::prelude::*;
use combat::Health;
use combat_rules::action::ActionOf;
use combat_rules::combat::cast::CastRequest;
use combat_rules::combat::react::{ReactChoice, ReactWindow};
use combat_rules::combat::talent_instance::{
    CooldownRemaining, ReactReady, TalentList, TalentSource,
};
use combat_rules::components::ActionGauge;
use combat_rules::components::AiBrain;
use combat_rules::effects::Frozen;
use content_data::loaders::ai_loader::AiProfileAsset;
use resource::PoolView;
use rng::{Chance, Random};
use spatial::{Footprint, TilePos, chebyshev};
use talent::TalentParts;
use value::Milli;
use voxel::query::VoxelWorld;

use crate::gameplay::{AppSet, ArenaBounds, Dead, MoveRequest, direction_toward};
use app_core::Player;

/// AI 决策间隔（秒）。任务约定 0.5s。
pub const DECISION_INTERVAL: f32 = 0.5;
/// 被挡后侧向绕行几拍（BFS 失败时的兜底；每拍 0.5s）。
pub const DETOUR_STEPS: u32 = 4;

/// 每个敌人的决策计时与卡墙绕行状态。
#[derive(Resource, Debug, Default)]
pub struct AiTimers {
    /// 下次决策的绝对仿真时刻。
    pub next_decision: HashMap<Entity, f32>,
    /// 上一次"发出移动请求"时的位置，用来判断那一步是否真的走成了。
    pub pending_move_pos: HashMap<Entity, TilePos>,
    /// 连续被挡次数。
    pub blocked_streak: HashMap<Entity, u32>,
    /// 正在执行的侧向绕行：(方向, 剩余拍数)。
    pub detour: HashMap<Entity, (TilePos, u32)>,
    /// 每个单位已经对哪个反应窗口掷过骰（`source_cast` + 到期时刻，避免同一窗口逐帧重复判定）。
    pub react_attempted: HashMap<Entity, (Entity, Duration)>,
}

pub struct AiPlugin;

impl Plugin for AiPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<AiTimers>()
            .add_systems(FixedUpdate, ai_decide_system.in_set(AppSet::Decide))
            // 反应判定放 `Update`：反应窗口暂停期间 `FixedUpdate` 整条冻结，
            // 若挂在固定步长上，怪物会跟着玩家一起被冻住、永远等不到选择。
            // 这里写出的 `ReactChoice` 是缓冲消息，暂停解除后由 content 统一消费。
            .add_systems(Update, ai_react_system);
    }
}

/// 怪物反应：窗口对应的反应技可用时，按 `reaction_chance` 掷骰写 `ReactChoice`。
///
/// 每个窗口只掷一次（`AiTimers::react_attempted`），避免按帧重复判定把概率放大。
fn ai_react_system(
    mut timers: ResMut<AiTimers>,
    brains: Query<(Entity, &AiBrain, Option<&ReactWindow>), Without<Player>>,
    sources: Query<&TalentSource>,
    states: Query<(&ReactReady, &CooldownRemaining)>,
    profiles: Res<Assets<AiProfileAsset>>,
    mut random: Option<ResMut<Random>>,
    mut choices: MessageWriter<ReactChoice>,
) {
    for (entity, brain, window) in &brains {
        let Some(window) = window else {
            timers.react_attempted.remove(&entity);
            continue;
        };
        let Some(profile) = profiles.get(&brain.profile) else {
            continue;
        };
        // 窗口实例的句柄必须登记在档案的反应技列表里。
        let Some(source) = sources.get(window.talent).ok() else {
            continue;
        };
        if !profile
            .reaction_talents
            .iter()
            .any(|talent| talent.id() == source.0.id())
        {
            continue;
        }
        let Ok((ready, cooldown)) = states.get(window.talent) else {
            continue;
        };
        if !ready.0 || cooldown.0 > 0.0 {
            continue;
        }
        if timers.react_attempted.get(&entity) == Some(&(window.source_cast, window.expires_at)) {
            continue;
        }
        timers
            .react_attempted
            .insert(entity, (window.source_cast, window.expires_at));

        let chance =
            Chance::from_percent((profile.reaction_chance.clamp(0.0, 1.0) * 100.0).round() as i32);
        let reacts = match random.as_mut() {
            Some(rng) => chance.roll(rng.rng()),
            // 无随机源（极简测试）时只有必定触发才反应，保持确定性。
            None => profile.reaction_chance >= 1.0,
        };
        if reacts {
            choices.write(ReactChoice {
                actor: entity,
                kind: window.allowed,
            });
        }
    }
}

/// 四邻域 BFS：返回从 `start` 走向 `goal` 的**下一格**（不含 start）。
///
/// - `walls`：单位占用（地形不可走由 `world.is_walkable` 回答）；
/// - `goal` 本身不要求可走（调用方通常把目标格从 walls 里移除）。
///
/// 网格很小（24×16），每个敌人每 0.5s 跑一次 BFS 完全可接受。
pub fn next_path_step(
    start: TilePos,
    goal: TilePos,
    bounds: ArenaBounds,
    world: &VoxelWorld,
    walls: &HashSet<TilePos>,
) -> Option<TilePos> {
    if start == goal {
        return None;
    }
    let mut visited: HashSet<TilePos> = HashSet::new();
    let mut came_from: HashMap<TilePos, TilePos> = HashMap::new();
    let mut queue: VecDeque<TilePos> = VecDeque::new();
    visited.insert(start);
    queue.push_back(start);

    let in_bounds = |pos: TilePos| bounds.contains(pos);
    // 固定邻域顺序（上右下左），保证同输入同路径（无随机）。
    const STEPS: [(i32, i32); 4] = [(0, -1), (1, 0), (0, 1), (-1, 0)];

    while let Some(current) = queue.pop_front() {
        if current == goal {
            // 回溯 path 的第二步。
            let mut node = goal;
            while let Some(&previous) = came_from.get(&node) {
                if previous == start {
                    return Some(node);
                }
                node = previous;
            }
            return None;
        }
        for (dx, dy) in STEPS {
            let next = current.offset(dx, dy);
            if next != goal {
                if !in_bounds(next) || walls.contains(&next) || !world.is_walkable(next) {
                    continue;
                }
            } else if !in_bounds(next) {
                continue;
            }
            if !visited.insert(next) {
                continue;
            }
            came_from.insert(next, current);
            queue.push_back(next);
        }
    }
    None
}

/// AI 决策需要读的敌人状态：档案、天赋实例、生命、位置、当前施法。
type EnemyAiSource<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static AiBrain,
        &'static TalentList,
        PoolView<Health>,
        &'static Footprint,
    ),
    Without<Player>,
>;

/// 存活玩家的位置与生命（AI 的追击/施法目标）。
type PlayerFootprints<'w, 's> =
    Query<'w, 's, (Entity, &'static Footprint, PoolView<Health>), (With<Player>, Without<Dead>)>;

/// 决策：撤退 / 施法 / 走位 三选一。
#[expect(
    clippy::too_many_arguments,
    reason = "AI 决策要同时读时间/技能书/地形/边界并写两类消息"
)]
fn ai_decide_system(
    time: Res<Time<Fixed>>,
    mut timers: ResMut<AiTimers>,
    enemies: EnemyAiSource,
    players: PlayerFootprints,
    actions: Query<&ActionOf>,
    gauges: Query<&ActionGauge>,
    frozen: Query<(), With<Frozen>>,
    profiles: Res<Assets<AiProfileAsset>>,
    talents: Query<TalentParts>,
    sources: Query<&TalentSource>,
    cooldowns: Query<&CooldownRemaining>,
    world: Res<VoxelWorld>,
    bounds: Option<Res<ArenaBounds>>,
    footprints: Query<&Footprint>,
    mut moves: MessageWriter<MoveRequest>,
    mut casts: MessageWriter<CastRequest>,
) {
    let now = time.elapsed_secs();
    let Ok((player_entity, player_footprint, player_health)) = players.single() else {
        return;
    };
    if player_health.is_empty() {
        return;
    }
    let player_pos = player_footprint.origin;

    // 本帧的单位占用（每只敌人寻路时再把自己/目标格移除）。
    let occupied: HashSet<TilePos> = footprints
        .iter()
        .map(|footprint| footprint.origin)
        .collect();

    // 正在执行 action 的单位本拍不决策（权威守卫在 cast_start_system，这里只是减少无效请求）。
    let busy: HashSet<Entity> = actions.iter().map(|action_of| action_of.0).collect();
    for (entity, brain, list, health, footprint) in &enemies {
        if health.is_empty() {
            continue;
        }
        // 冻结/控制中：完全不出手。
        if frozen.contains(entity) {
            continue;
        }
        // 行动槽没满：本拍不出手（移动/施法都算一次行动；反应系统不在此节流）。
        if gauges.get(entity).is_ok_and(|gauge| !gauge.ready()) {
            continue;
        }
        let next_decision = timers.next_decision.get(&entity).copied().unwrap_or(0.0);
        if now < next_decision {
            continue;
        }
        timers.next_decision.insert(entity, now + DECISION_INTERVAL);

        let Some(profile) = profiles.get(&brain.profile) else {
            continue;
        };
        let pos = footprint.origin;
        let distance = chebyshev(pos, player_pos);
        let hp_pct = if health.max() > Milli::ZERO {
            health.ratio().to_f32_for_display()
        } else {
            0.0
        };

        // 上一次移动请求是否原地没动（被树/石/水/占用挡住）。
        let pending = timers.pending_move_pos.remove(&entity);
        let blocked = pending == Some(pos);
        if blocked {
            *timers.blocked_streak.entry(entity).or_insert(0) += 1;
        } else {
            timers.blocked_streak.remove(&entity);
        }

        // 施法中：只推进计时器，不发移动/施法意图（相位推进由 content 的 cast_tick 负责）。
        if busy.contains(&entity) {
            continue;
        }

        // 1) 低血量撤退（flee_hp_pct = 0 表示不撤退）。
        if profile.flee_hp_pct > 0.0 && hp_pct <= profile.flee_hp_pct {
            let away = direction_toward(player_pos, pos);
            if away != TilePos::new(0, 0) {
                issue_move(&mut timers, &mut moves, entity, pos, away);
            }
            continue;
        }

        // 2) 技能：距离在实例射程内、冷却好、参数已就绪 → 取 priority 最高者。
        // 射程以实例的 `targeting.range` 为准，避免 AI 与权威侧各用一份数据。
        let mut best_skill: Option<(usize, Entity)> = None;
        for (index, skill) in profile.skills.iter().enumerate() {
            // 档案按句柄引用技能；实例上同步写入的 `TalentSource` 是句柄映射。
            let Some(&instance) = list.collection().iter().find(|&&instance| {
                sources
                    .get(instance)
                    .is_ok_and(|source| source.0.id() == skill.talent.id())
            }) else {
                continue;
            };
            let Some(parts) = talents.get(instance).ok() else {
                continue;
            };
            if distance > parts.targeting_spec().range.max(1) {
                continue;
            }
            if cooldowns
                .get(instance)
                .is_ok_and(|cooldown| cooldown.0 > 0.0)
            {
                continue;
            }
            let better =
                best_skill.is_none_or(|(best, _)| skill.priority > profile.skills[best].priority);
            if better {
                best_skill = Some((index, instance));
            }
        }
        if let Some((_, instance)) = best_skill {
            casts.write(CastRequest {
                actor: entity,
                talent: instance,
                target: Some(player_entity),
                target_pos: Some(player_pos),
            });
            continue;
        }

        // 3) 走位：追击 / 拉开距离 / 原地待机。
        let preferred = profile.preferred_range.max(0) as u32;
        let desired = if distance > preferred {
            // BFS 路径；没有边界资源（极早期帧）或找不到路时退回贪心。
            bounds
                .as_deref()
                .and_then(|bounds| {
                    let mut walls = occupied.clone();
                    walls.remove(&pos);
                    walls.remove(&player_pos);
                    next_path_step(pos, player_pos, *bounds, &world, &walls)
                        .map(|next| direction_toward(pos, next))
                })
                .filter(|dir| *dir != TilePos::new(0, 0))
                .unwrap_or_else(|| direction_toward(pos, player_pos))
        } else if distance + 1 < preferred {
            direction_toward(player_pos, pos)
        } else {
            TilePos::new(0, 0)
        };
        if desired == TilePos::new(0, 0) {
            continue;
        }

        // 贪心被挡 → 侧向绕行几拍兜底（BFS 正常时基本用不到）。
        let mut dir = desired;
        if let Some((detour_dir, remaining)) = timers.detour.get(&entity).copied() {
            if remaining > 0 {
                dir = detour_dir;
                timers.detour.insert(entity, (detour_dir, remaining - 1));
            } else {
                timers.detour.remove(&entity);
            }
        } else if blocked {
            let flip_first = entity.index_u32() % 2 == 0;
            let detour_dir = if flip_first {
                TilePos::new(desired.y, -desired.x)
            } else {
                TilePos::new(-desired.y, desired.x)
            };
            timers.detour.insert(entity, (detour_dir, DETOUR_STEPS - 1));
            timers.blocked_streak.insert(entity, 0);
            dir = detour_dir;
        }
        if dir != TilePos::new(0, 0) {
            issue_move(&mut timers, &mut moves, entity, pos, dir);
        }
    }
}

/// 记录"移动请求发出时的位置"（下一次决策用来判断是否被挡），并写消息。
fn issue_move(
    timers: &mut AiTimers,
    moves: &mut MessageWriter<MoveRequest>,
    entity: Entity,
    pos: TilePos,
    dir: TilePos,
) {
    timers.pending_move_pos.insert(entity, pos);
    moves.write(MoveRequest { actor: entity, dir });
}

#[cfg(test)]
mod tests {
    use super::*;
    use combat_rules::attributes::Level;
    use combat_rules::combat::cast::CastRequest;
    use combat_rules::combat::react::ReactKind;
    use combat_rules::components::Faction;
    use talent::{
        CooldownFrom, InterruptClass, ReactSpec, ResourceCost, ScalingCurve, TalentCooldown,
        TalentDamage, TalentKind, TalentKindComp, TalentLevels, TalentLevelsComp, TalentReact,
        TalentTargeting, TalentTiming, TargetingSpec,
    };

    /// 生成一个角色 + 其天赋实例（同步落地，测试不需要资产系统）。
    fn spawn_talent_actor(
        world: &mut World,
        id: &str,
        kind: TalentKind,
        windup: f32,
        interrupt_class: InterruptClass,
        react: Option<ReactSpec>,
        faction: Faction,
    ) -> (Entity, Entity) {
        let entity = world
            .spawn((
                Level::default(),
                combat_rules::vitals::fixed_mana(100),
                combat_rules::vitals::fixed_stamina(100),
                faction,
                Footprint::single(TilePos::new(0, 0)),
            ))
            .id();
        let instance = combat_rules::combat::spawn_talent_instance(
            world,
            entity,
            id,
            (
                TalentKindComp(kind),
                TalentTiming {
                    windup,
                    active: 0.0,
                    recovery: 0.0,
                },
                TalentDamage {
                    damage_type: None,
                    base: 0,
                    scaling: ScalingCurve::None,
                },
                TalentCooldown {
                    seconds: 0.0,
                    from: CooldownFrom::WindupStart,
                    interrupt: 0.0,
                    interrupt_class,
                },
                TalentLevelsComp(TalentLevels {
                    max_level: 5,
                    damage_curve: vec![1.0; 5],
                    cooldown_curve: vec![1.0; 5],
                }),
                TalentTargeting(TargetingSpec {
                    range: 10,
                    ..Default::default()
                }),
            ),
        );
        if let Some(react) = react {
            world.entity_mut(instance).insert(TalentReact(react));
        }
        (entity, instance)
    }

    #[test]
    fn monster_with_full_reaction_chance_interrupts_player_cast() {
        let mut world = combat_rules::combat::build_world();
        world.init_resource::<Assets<AiProfileAsset>>();
        world.init_resource::<AiTimers>();
        let mut content_schedule = combat_rules::combat::build_schedule();

        // 玩家施法（法术，可被 magical 打断）。
        let (caster, fireball) = spawn_talent_actor(
            &mut world,
            "fireball",
            TalentKind::Channel,
            1.0,
            InterruptClass::Magical,
            None,
            Faction::Player,
        );

        // 怪物反应技：magical 打断。
        let block_react = ReactSpec {
            kind: ReactKind::Interrupt,
            unlock_level: 1,
            window: 0.5,
            cost: ResourceCost::default(),
            cooldown: 3.0,
        };
        let (reactor, block) = spawn_talent_actor(
            &mut world,
            "block",
            TalentKind::Reaction,
            0.5,
            InterruptClass::Magical,
            Some(block_react),
            Faction::Hostile,
        );
        let block_handle = world
            .get::<TalentSource>(block)
            .expect("实例应带 TalentSource")
            .0
            .clone();

        let profile = world
            .resource_mut::<Assets<AiProfileAsset>>()
            .add(AiProfileAsset {
                id: "test".into(),
                name: "测试怪".into(),
                aggression: 1.0,
                preferred_range: 1,
                flee_hp_pct: 0.0,
                reaction_chance: 1.0,
                skills: vec![],
                reaction_talents: vec![block_handle],
            });
        world.entity_mut(reactor).insert(AiBrain { profile });

        // 玩家起手 → react_system 给怪物开窗口。
        world.write_message(CastRequest {
            actor: caster,
            talent: fireball,
            target: Some(reactor),
            target_pos: None,
        });
        combat_rules::combat::step(&mut world, &mut content_schedule);
        assert!(
            world.get::<ReactWindow>(reactor).is_some(),
            "怪物应获得反应窗口"
        );

        // AI 反应系统（Update 语义）写 ReactChoice。
        let mut ai_schedule = Schedule::default();
        ai_schedule.add_systems(ai_react_system);
        ai_schedule.run(&mut world);

        // content 消费选择并执行打断。
        combat_rules::combat::step(&mut world, &mut content_schedule);

        // 打断 = action 实体被 despawn；角色身上不再有施法状态。
        let mut actions = world.query::<&ActionOf>();
        assert!(
            actions.iter(&world).next().is_none(),
            "怪物反应应真正打断玩家施法（action 已 despawn）"
        );
        assert!(
            world.get::<ReactWindow>(reactor).is_none(),
            "反应窗口应被消费"
        );
    }
}
