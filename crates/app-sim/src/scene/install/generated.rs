//! 程序化地图装配：按 seed 生成体素，并拼出 6 波场景（主题变体 + 深度追加敌人）。
//!
//! 波次密度按可走面积计算（每 1000 可走格 0.5 → 2.0 只，随波次递增），
//! 刷新点落在「视口外、但 1–2 个行动回合可达」的环带内，Boss 与护卫落在开阔区。

use std::collections::{HashMap, HashSet, VecDeque};

use bevy::prelude::*;
use combat_rules::combat::surface::Surface;
use content_data::loaders::scenario_loader::{ScenarioAsset, SpawnSpec, WaveSpec};
use content_data::loaders::surface_loader::SurfaceAsset;
use spatial::TilePos;
use voxel::loader::VoxelAsset;
use voxel::systems::VoxelSource;

use super::super::{
    ArenaAssets, boss_for_act, is_boss_npc, second_boss_for, theme_for_act, third_boss_for,
};
use super::load_scene_npcs;

/// 程序化场地默认格数（宽, 高）：≥90×51，约 3 倍 1920×1080 视口。
pub(crate) const GENERATED_ARENA_TILES: (u32, u32) = (90, 51);

/// 波次数（与手写两幕一致）。
const WAVE_COUNT: usize = 6;
/// Boss 波下标（0 起）。
const BOSS_WAVE_INDEX: usize = 5;
/// 每波密度（以 1/4 只为单位）：每 1000 可走格 0.5 → 2.0 只，随波次递增。
const WAVE_DENSITY_QUARTERS: [usize; WAVE_COUNT] = [2, 4, 5, 6, 7, 8];
/// 任何波至少 2 只敌人（首波不为空）。
const MIN_WAVE_ENEMIES: usize = 2;
/// 刷新环带（相对上一波落点的 4 向 BFS 步数）：视口外但 1–2 个行动回合可接战。
const SPAWN_MIN_BFS_STEPS: u32 = 12;
const SPAWN_MAX_BFS_STEPS: u32 = 22;
/// 1920×1080 视口半宽/半高（格）：64px 格，30×16.875 格，留 1 格安全边。
const LOGICAL_VIEW_SAFE_DX: i32 = 16;
const LOGICAL_VIEW_SAFE_DY: i32 = 9;
/// 波次推进时相对玩家累计前进的最少 BFS 步数。
const WAVE_ADVANCE_STEPS: u32 = 6;
/// 4 向邻格（与寻路/步数统计一致）。
const CARDINAL_STEPS: [(i32, i32); 4] = [(1, 0), (-1, 0), (0, 1), (0, -1)];

/// 按可走格面积计算第 `wave_index` 波（0 起）的基础敌人数。
fn wave_enemy_count(walkable_tiles: usize, wave_index: usize) -> usize {
    let index = wave_index.min(WAVE_COUNT - 1);
    let quarters = WAVE_DENSITY_QUARTERS[index];
    let count = walkable_tiles.saturating_mul(quarters).saturating_add(2000) / 4000;
    count.max(MIN_WAVE_ENEMIES)
}

/// 切比雪夫距离（含边界）。
fn chebyshev(a: TilePos, b: TilePos) -> i32 {
    (a.x - b.x).abs().max((a.y - b.y).abs())
}

/// 一组格子的几何中心（用于判断视口外，避免把整波刷进画面）。
fn centroid(points: &[TilePos]) -> [f32; 2] {
    if points.is_empty() {
        return [0.0, 0.0];
    }
    let sum_x: i64 = points.iter().map(|point| i64::from(point.x)).sum();
    let sum_y: i64 = points.iter().map(|point| i64::from(point.y)).sum();
    let len = points.len() as f64;
    [(sum_x as f64 / len) as f32, (sum_y as f64 / len) as f32]
}

/// 1920×1080 视口外判定：以锚点为中心的视口半宽 15 格、半高 8.4375 格。
fn outside_view(anchor: [f32; 2], pos: TilePos) -> bool {
    let dx = (pos.x as f32 - anchor[0]).abs();
    let dy = (pos.y as f32 - anchor[1]).abs();
    dx >= LOGICAL_VIEW_SAFE_DX as f32 || dy >= LOGICAL_VIEW_SAFE_DY as f32
}

/// 从若干源格出发在可走区做 4 向 BFS，返回每格最少步数。
fn bfs_steps(walkable: &HashSet<TilePos>, sources: &[TilePos]) -> HashMap<TilePos, u32> {
    let mut steps = HashMap::new();
    let mut queue = VecDeque::new();
    for &source in sources {
        if walkable.contains(&source) && !steps.contains_key(&source) {
            steps.insert(source, 0);
            queue.push_back(source);
        }
    }
    while let Some(pos) = queue.pop_front() {
        let current = steps.get(&pos).copied().unwrap_or(0);
        for (dx, dy) in CARDINAL_STEPS {
            let next = pos.offset(dx, dy);
            if walkable.contains(&next) && !steps.contains_key(&next) {
                steps.insert(next, current + 1);
                queue.push_back(next);
            }
        }
    }
    steps
}

/// 检查以 `center` 为中心、半径 `radius` 的方形区域内可走格数。
fn open_tile_count(walkable: &HashSet<TilePos>, center: TilePos, radius: i32) -> usize {
    let mut count = 0;
    for dy in -radius..=radius {
        for dx in -radius..=radius {
            if walkable.contains(&TilePos::new(center.x + dx, center.y + dy)) {
                count += 1;
            }
        }
    }
    count
}

/// 方形区域满格时的可走格数。
fn required_open(radius: i32) -> usize {
    let side = (radius * 2 + 1) as usize;
    side * side
}

/// 在候选池中按间距挑选 `count` 个点（间距 3 → 2 → 1 逐级放松，绝不扎堆）。
fn pick_spread(candidates: &[TilePos], count: usize) -> Vec<TilePos> {
    for spacing in [3, 2, 1] {
        let mut chosen = Vec::with_capacity(count.min(candidates.len()));
        for &candidate in candidates {
            if chosen.len() >= count {
                break;
            }
            if chosen
                .iter()
                .all(|&other| chebyshev(candidate, other) >= spacing)
            {
                chosen.push(candidate);
            }
        }
        if chosen.len() >= count {
            return chosen;
        }
    }
    Vec::new()
}

/// 相对 Boss 的 8 方向扇区编号（顺时针，从正东开始），用于让护卫均匀分布。
fn direction_sector(origin: TilePos, pos: TilePos) -> u8 {
    let dx = (pos.x - origin.x).signum();
    let dy = (pos.y - origin.y).signum();
    match (dx, dy) {
        (1, 0) => 0,
        (1, 1) => 1,
        (0, 1) => 2,
        (-1, 1) => 3,
        (-1, 0) => 4,
        (-1, -1) => 5,
        (0, -1) => 6,
        (1, -1) => 7,
        _ => 0,
    }
}

/// 刷新点规划器：共享可走格与相对玩家起点的 BFS 距离。
struct SpawnPlanner<'a> {
    walkable: &'a [TilePos],
    walkable_set: &'a HashSet<TilePos>,
    player_steps: &'a HashMap<TilePos, u32>,
    player: TilePos,
}

impl SpawnPlanner<'_> {
    /// 过滤候选格并按确定性顺序排序（距离上一波由近到远、再按行列）。
    fn pool(
        &self,
        steps_from_prev: &HashMap<TilePos, u32>,
        anchor: [f32; 2],
        player_floor: u32,
        band: (u32, u32),
        require_outside_view: bool,
        blocked: &HashSet<TilePos>,
    ) -> Vec<TilePos> {
        let mut pool = self
            .walkable
            .iter()
            .copied()
            .filter(|&pos| {
                if pos == self.player || blocked.contains(&pos) {
                    return false;
                }
                let prev_steps = steps_from_prev.get(&pos).copied().unwrap_or(u32::MAX);
                if prev_steps < band.0 || prev_steps > band.1 {
                    return false;
                }
                let player_steps = self.player_steps.get(&pos).copied().unwrap_or(0);
                if player_steps < player_floor {
                    return false;
                }
                if require_outside_view && !outside_view(anchor, pos) {
                    return false;
                }
                true
            })
            .collect::<Vec<_>>();
        pool.sort_by_key(|pos| {
            (
                steps_from_prev.get(pos).copied().unwrap_or(u32::MAX),
                self.player_steps.get(pos).copied().unwrap_or(u32::MAX),
                pos.y,
                pos.x,
            )
        });
        pool
    }

    /// 普通波：在环带内挑选分散落点；条件过紧时逐级放宽，保证不失败。
    fn place_wave(
        &self,
        steps_from_prev: &HashMap<TilePos, u32>,
        anchor: [f32; 2],
        player_floor: u32,
        count: usize,
        blocked: &HashSet<TilePos>,
    ) -> Vec<TilePos> {
        const TIERS: [((u32, u32), bool); 5] = [
            ((SPAWN_MIN_BFS_STEPS, SPAWN_MAX_BFS_STEPS), true),
            ((10, 26), true),
            ((10, 26), false),
            ((8, 30), false),
            ((0, u32::MAX), false),
        ];
        for (band, require_view) in TIERS {
            let pool = self.pool(
                steps_from_prev,
                anchor,
                player_floor,
                band,
                require_view,
                blocked,
            );
            if pool.len() >= count {
                let chosen = pick_spread(&pool, count);
                if chosen.len() == count {
                    return chosen;
                }
            }
        }
        let pool = self.pool(steps_from_prev, anchor, 0, (0, u32::MAX), false, blocked);
        pick_spread(&pool, count)
    }

    /// Boss 波：先在开阔区（5×5 可走优先）落 Boss，再在其周围环形布置护卫。
    fn place_boss_wave(
        &self,
        steps_from_prev: &HashMap<TilePos, u32>,
        anchor: [f32; 2],
        player_floor: u32,
        count: usize,
        blocked: &HashSet<TilePos>,
    ) -> Vec<TilePos> {
        const TIERS: [((u32, u32), bool, i32); 6] = [
            ((SPAWN_MIN_BFS_STEPS, SPAWN_MAX_BFS_STEPS), true, 2),
            ((10, 26), true, 2),
            ((10, 26), false, 2),
            ((8, 30), false, 2),
            ((8, 30), false, 1),
            ((0, u32::MAX), false, 0),
        ];
        for (band, require_view, open_radius) in TIERS {
            let pool = self.pool(
                steps_from_prev,
                anchor,
                player_floor,
                band,
                require_view,
                blocked,
            );
            let boss = pool.into_iter().find(|&pos| {
                open_radius == 0
                    || open_tile_count(self.walkable_set, pos, open_radius)
                        == required_open(open_radius)
            });
            if let Some(boss) = boss {
                let escorts = self.place_escorts(boss, count.saturating_sub(1), blocked);
                let mut positions = Vec::with_capacity(1 + escorts.len());
                positions.push(boss);
                positions.extend(escorts);
                return positions;
            }
        }
        let pool = self.pool(steps_from_prev, anchor, 0, (0, u32::MAX), false, blocked);
        let boss = pool
            .first()
            .copied()
            .or_else(|| self.walkable.first().copied())
            .unwrap_or(self.player);
        let escorts = self.place_escorts(boss, count.saturating_sub(1), blocked);
        let mut positions = Vec::with_capacity(1 + escorts.len());
        positions.push(boss);
        positions.extend(escorts);
        positions
    }

    /// 在 Boss 周围挑选护卫落点：优先 5×5 开阔格，按扇区均匀环绕，留出绕后空间。
    fn place_escorts(
        &self,
        boss: TilePos,
        count: usize,
        blocked: &HashSet<TilePos>,
    ) -> Vec<TilePos> {
        if count == 0 {
            return Vec::new();
        }
        const TIERS: [(i32, i32, i32); 5] = [
            (2, 8, 2),
            (2, 10, 2),
            (2, 12, 1),
            (2, 16, 0),
            (1, i32::MAX, 0),
        ];
        for (min_ring, max_ring, open_radius) in TIERS {
            let mut pool = self
                .walkable
                .iter()
                .copied()
                .filter(|&pos| {
                    if pos == self.player || pos == boss || blocked.contains(&pos) {
                        return false;
                    }
                    let ring = chebyshev(pos, boss);
                    if ring < min_ring || ring > max_ring {
                        return false;
                    }
                    if open_radius > 0
                        && open_tile_count(self.walkable_set, pos, open_radius)
                            != required_open(open_radius)
                    {
                        return false;
                    }
                    true
                })
                .collect::<Vec<_>>();
            pool.sort_by_key(|&pos| {
                (
                    chebyshev(pos, boss),
                    direction_sector(boss, pos),
                    pos.y,
                    pos.x,
                )
            });
            if pool.len() >= count {
                let chosen = pick_spread(&pool, count);
                if chosen.len() == count {
                    return chosen;
                }
            }
        }
        let pool = self
            .walkable
            .iter()
            .copied()
            .filter(|&pos| pos != self.player && pos != boss && !blocked.contains(&pos))
            .collect::<Vec<_>>();
        pick_spread(&pool, count)
    }
}

/// 按波次给出基础敌人名单（数量由可走面积决定）。
fn base_roster(wave_index: usize, count: usize, boss_id: &str) -> Vec<String> {
    match wave_index {
        0 | 2 => (0..count).map(|_| "wolf".to_string()).collect(),
        1 => (0..count)
            .map(|index| {
                if index % 2 == 0 {
                    "goblin_archer".to_string()
                } else {
                    "shield_guard".to_string()
                }
            })
            .collect(),
        3 => ["goblin_archer_elite", "ember_acolyte", "shield_guard_elite"]
            .into_iter()
            .cycle()
            .take(count)
            .map(str::to_string)
            .collect(),
        4 => [
            "shield_guard_elite",
            "goblin_archer_elite",
            "wolf_elite",
            "ember_acolyte",
        ]
        .into_iter()
        .cycle()
        .take(count)
        .map(str::to_string)
        .collect(),
        5 => {
            let total = count.max(1);
            let escorts = ["goblin_archer_elite", "shield_guard_elite"];
            let mut roster = Vec::with_capacity(total);
            roster.push(boss_id.to_string());
            for index in 1..total {
                roster.push(escorts[(index - 1) % escorts.len()].to_string());
            }
            roster
        }
        _ => Vec::new(),
    }
}

/// 按主题与幕深度追加敌人（保留原有深层节奏，只负责名单不负责坐标）。
fn append_wave_extras(
    roster: &mut Vec<String>,
    wave_index: usize,
    theme: voxel::generator::ArenaTheme,
    act_index: usize,
    boss_id: &str,
) {
    match wave_index {
        1 => {
            match theme {
                voxel::generator::ArenaTheme::Ember => roster.push("ember_hound".to_string()),
                voxel::generator::ArenaTheme::Frost => roster.push("frost_wisp".to_string()),
                voxel::generator::ArenaTheme::Ruin => roster.push("goblin_shaman".to_string()),
                voxel::generator::ArenaTheme::Void => roster.push("abyss_spawn".to_string()),
                voxel::generator::ArenaTheme::Verdant => {}
            }
            if act_index >= 14 {
                // 第 15 幕起：主题波也混入深渊爬行者（高速心智压力）。
                roster.push("abyss_spawn".to_string());
            }
            if act_index >= 23 {
                // 第 24 幕起：主题波加入深渊圣堂武士（高护甲前排）。
                roster.push("abyss_templar".to_string());
            }
            if act_index >= 28 {
                // 第 29 幕起：主题波加入虚空织法者（后排持续伤害）。
                roster.push("void_weaver".to_string());
            }
        }
        3 => {
            match theme {
                voxel::generator::ArenaTheme::Ember => roster.push("ember_hound".to_string()),
                voxel::generator::ArenaTheme::Frost => roster.push("frost_wisp".to_string()),
                voxel::generator::ArenaTheme::Ruin => roster.push("ruin_sentinel".to_string()),
                voxel::generator::ArenaTheme::Void => {
                    roster.push("abyss_stalker".to_string());
                    roster.push("void_wraith".to_string());
                }
                voxel::generator::ArenaTheme::Verdant => {}
            }
            if act_index >= 14 {
                roster.push("abyss_spawn".to_string());
            }
            if act_index >= 23 {
                roster.push("abyss_templar".to_string());
            }
            if act_index >= 28 {
                roster.push("void_weaver".to_string());
            }
        }
        5 => {
            if act_index >= 5 {
                roster.push("ember_hound".to_string());
            }
            if act_index >= 7 {
                roster.push("frost_wisp".to_string());
            }
            if act_index >= 9 {
                // 深渊（第 10 幕起）：Boss 波追加心智 AoE 使者。
                roster.push("abyss_herald".to_string());
            }
            if act_index >= 14 {
                // 深渊之下（第 15 幕起）：Boss 波再加一只高速爬行者。
                roster.push("abyss_spawn".to_string());
            }
            if act_index >= 12 {
                // 深渊深层：深渊猎手（近远双修）。
                roster.push("abyss_stalker".to_string());
            }
            if act_index >= 19 {
                // 双护卫（第 20 幕起）：再补一组猎犬 + 爬行者 + 怨灵。
                roster.push("ember_hound".to_string());
                roster.push("void_wraith".to_string());
                roster.push("abyss_spawn".to_string());
            }
            if act_index >= 29 {
                // 终局（第 30 幕起）：双 Boss（主 Boss 的轮换搭档）。
                roster.push(second_boss_for(boss_id).to_string());
            }
            if act_index >= 33 {
                // 第 34 幕起：Boss 波再补一名深渊圣堂武士（高护甲前排）。
                roster.push("abyss_templar".to_string());
            }
            if act_index >= 38 {
                // 第 39 幕起：Boss 波再补一名虚空织法者（后排诅咒）。
                roster.push("void_weaver".to_string());
            }
            if act_index >= 49 {
                // 核心形态（第 50 幕起）：三 Boss 同场，终局分水岭。
                roster.push(third_boss_for(boss_id, second_boss_for(boss_id)).to_string());
            }
        }
        _ => {}
    }
}

/// 波次日志文案。
fn wave_log(wave_index: usize, enemy_count: usize, boss_title: &str) -> String {
    match wave_index {
        0 => format!("Wave 1: {enemy_count} wolves enter the dark"),
        1 => "Wave 2: Goblin Archer and Shield Guard emerge".to_string(),
        2 => format!("Wave 3: the pack circles - {enemy_count} wolves"),
        3 => "Wave 4: elite archers pin you down".to_string(),
        4 => "Wave 5: final guard - elites hold the line".to_string(),
        5 => format!("Wave 6: the {boss_title} rises in the open arena"),
        _ => format!("Wave {}", wave_index + 1),
    }
}

/// 装配程序化洞窟场景：生成体素资产 + 按面积与节奏规划出生点/怪物点。
pub(crate) fn install_generated_scene(
    commands: &mut Commands,
    asset_server: &AssetServer,
    seed: u64,
    act_index: usize,
    voxel_assets: &mut Assets<VoxelAsset>,
    assets: &mut ArenaAssets,
    voxel_source: &mut VoxelSource,
) {
    let theme = theme_for_act(act_index);
    assets.theme = theme;
    // 场地尺寸按 YT-31/YT-35 拍板：约 3 倍 1920×1080 视口（90×51 格 = 5760×3264 世界像素）。
    // 大地图靠相机跟随 + 夹取保证玩家始终在画面内。
    let arena = voxel::generator::generate_arena_themed(
        seed,
        voxel::generator::ArenaStyle::from_seed(seed),
        theme,
        GENERATED_ARENA_TILES.0,
        GENERATED_ARENA_TILES.1,
    );
    let player = arena.player;
    let style = arena.style;
    let walkable = &arena.walkable;

    // 岸边水洼：贴着液体格的可走格自动铺「water」地表（上限 16 处），
    // 让程序化地形带上元素玩法（电击命中水洼 → 带电地表 + 濡湿）。
    let water = arena.water_tiles.iter().copied().collect::<HashSet<_>>();
    let puddles = walkable
        .iter()
        .copied()
        .filter(|pos| {
            (-1..=1)
                .any(|dy| (-1..=1).any(|dx| water.contains(&TilePos::new(pos.x + dx, pos.y + dy))))
        })
        .take(16)
        .collect::<Vec<_>>();
    // 岸边地表跟随主题：草地→水、火山→火（岩浆岸边烧伤）、冰窟→冰面。
    let water_surface: Handle<SurfaceAsset> =
        asset_server.load(content_asset::surface_path(arena.liquid_surface));
    for pos in puddles {
        commands.spawn(Surface {
            asset: water_surface.clone(),
            pos,
        });
    }

    let walkable_set: HashSet<TilePos> = walkable.iter().copied().collect();
    let player_steps = bfs_steps(&walkable_set, &[player]);
    let planner = SpawnPlanner {
        walkable,
        walkable_set: &walkable_set,
        player_steps: &player_steps,
        player,
    };

    // 程序化地图从第 3 幕开始（1/2 幕是手写图）：Boss 按幕换成不同主题。
    let (boss_id, boss_title) = boss_for_act(act_index);
    let mut waves = Vec::with_capacity(WAVE_COUNT);
    let mut previous_positions = vec![player];
    let mut previous_anchor = [player.x as f32, player.y as f32];
    let mut previous_steps = player_steps.clone();
    let mut player_floor = 0_u32;
    for wave_index in 0..WAVE_COUNT {
        let base_count = wave_enemy_count(walkable.len(), wave_index);
        let mut roster = base_roster(wave_index, base_count, boss_id);
        append_wave_extras(&mut roster, wave_index, theme, act_index, boss_id);
        let blocked = previous_positions
            .iter()
            .copied()
            .collect::<HashSet<TilePos>>();
        let positions = if wave_index == BOSS_WAVE_INDEX {
            planner.place_boss_wave(
                &previous_steps,
                previous_anchor,
                player_floor,
                roster.len(),
                &blocked,
            )
        } else {
            planner.place_wave(
                &previous_steps,
                previous_anchor,
                player_floor,
                roster.len(),
                &blocked,
            )
        };
        let enemies = roster
            .into_iter()
            .zip(positions.iter().copied())
            .map(|(npc, pos)| {
                let boss = is_boss_npc(&npc);
                SpawnSpec {
                    npc,
                    at: [pos.x, pos.y],
                    boss,
                }
            })
            .collect::<Vec<_>>();
        let log = wave_log(wave_index, enemies.len(), boss_title);
        waves.push(WaveSpec { log, enemies });
        if !positions.is_empty() {
            previous_anchor = centroid(&positions);
            previous_steps = bfs_steps(&walkable_set, &positions);
            let min_player_steps = positions
                .iter()
                .filter_map(|pos| player_steps.get(pos).copied())
                .min()
                .unwrap_or(player_floor);
            player_floor = min_player_steps.saturating_add(WAVE_ADVANCE_STEPS);
            previous_positions = positions;
        }
    }

    let handle = voxel_assets.add(arena.asset);
    voxel_source.handles.push(handle.clone());
    assets.voxel = Some(handle);

    let scenario = ScenarioAsset {
        id: format!("gen:{seed}"),
        name: format!(
            "Procedural {} / {} (seed {seed})",
            style.label(),
            theme.label()
        ),
        voxel: "procedural".to_string(),
        player: SpawnSpec {
            npc: "player_pyromancer".to_string(),
            at: [player.x, player.y],
            boss: false,
        },
        waves,
    };
    load_scene_npcs(asset_server, &scenario, assets);
    assets.scenario_data = Some(scenario);
}
