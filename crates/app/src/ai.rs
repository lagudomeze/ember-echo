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

use std::collections::{HashMap, HashSet, VecDeque};

use bevy::prelude::*;
use content::combat::cast::{CastRequest, CastState};
use content::combat::talent_book::TalentBook;
use content::components::{AiBrain, Health};
use content::loaders::ai_loader::AiProfileAsset;
use content::loaders::talent_loader::TalentAsset;
use content::voxel::query::VoxelWorld;
use prototype::spatial::{Footprint, TilePos, chebyshev};

use crate::Player;
use crate::gameplay::{AppSet, ArenaBounds, Dead, MoveRequest, direction_toward};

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
}

pub struct AiPlugin;

impl Plugin for AiPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<AiTimers>()
            .add_systems(FixedUpdate, ai_decide_system.in_set(AppSet::Decide));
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

/// 决策：撤退 / 施法 / 走位 三选一。
#[allow(clippy::too_many_arguments)]
fn ai_decide_system(
    time: Res<Time<Fixed>>,
    mut timers: ResMut<AiTimers>,
    enemies: Query<
        (
            Entity,
            &AiBrain,
            &TalentBook,
            &Health,
            &Footprint,
            Option<&CastState>,
        ),
        Without<Player>,
    >,
    players: Query<(Entity, &Footprint, &Health), (With<Player>, Without<Dead>)>,
    profiles: Res<Assets<AiProfileAsset>>,
    talents: Res<Assets<TalentAsset>>,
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
    if player_health.is_dead() {
        return;
    }
    let player_pos = player_footprint.origin;

    // 本帧的单位占用（每只敌人寻路时再把自己/目标格移除）。
    let occupied: HashSet<TilePos> = footprints
        .iter()
        .map(|footprint| footprint.origin)
        .collect();

    for (entity, brain, book, health, footprint, cast) in &enemies {
        if health.is_dead() {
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
        let hp_pct = if health.max > 0 {
            health.current as f32 / health.max as f32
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
        if cast.is_some_and(CastState::is_busy) {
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

        // 2) 技能：距离在技能 range 内、冷却好、资产已加载 → 取 priority 最高者。
        let mut best_skill: Option<usize> = None;
        for (index, skill) in profile.skills.iter().enumerate() {
            let skill_range = skill.range.max(1) as u32;
            if distance > skill_range {
                continue;
            }
            let Some(entry) = book.entry(&skill.talent) else {
                continue;
            };
            if entry.cooldown_remaining > 0.0 {
                continue;
            }
            if talents.get(&skill.talent).is_none() {
                continue;
            }
            let better =
                best_skill.map_or(true, |best| skill.priority > profile.skills[best].priority);
            if better {
                best_skill = Some(index);
            }
        }
        if let Some(index) = best_skill {
            let talent = profile.skills[index].talent.clone();
            casts.write(CastRequest {
                actor: entity,
                talent,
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
