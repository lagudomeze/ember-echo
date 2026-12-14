//! 程序化地图装配：按 seed 生成体素，并拼出 5 波场景（主题变体 + 深度追加敌人）。

use std::collections::HashSet;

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

/// 装配程序化洞窟场景：生成体素资产 + 从可走连通区挑出生点/怪物点。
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
    // 可走格按 BFS（离玩家由近到远）排序：怪物点取后段，保证分散。
    let walkable = &arena.walkable;
    let pick = |fraction: f32| {
        let index = ((walkable.len().saturating_sub(1)) as f32 * fraction) as usize;
        walkable[index.min(walkable.len().saturating_sub(1))]
    };
    let at = |pos: TilePos| [pos.x, pos.y];
    let spawn = |npc: &str, fraction: f32| SpawnSpec {
        npc: npc.to_string(),
        at: at(pick(fraction)),
        boss: is_boss_npc(npc),
    };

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
    let handle = voxel_assets.add(arena.asset);
    voxel_source.handles.push(handle.clone());
    assets.voxel = Some(handle);

    // 程序化地图从第 3 幕开始（1/2 幕是手写图）：Boss 按幕换成不同主题。
    let (boss_id, boss_title) = boss_for_act(act_index);
    // 5 波递增难度：狼群 → 弓手/盾卫 → 混合，最后一波 4 个敌人。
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
            at: at(player),
            boss: false,
        },
        waves: vec![
            WaveSpec {
                log: "Wave 1: 2 wolves enter the dark".to_string(),
                enemies: vec![spawn("wolf", 0.50), spawn("wolf", 0.62)],
            },
            WaveSpec {
                log: "Wave 2: Goblin Archer and Shield Guard emerge".to_string(),
                enemies: {
                    let mut enemies =
                        vec![spawn("goblin_archer", 0.72), spawn("shield_guard", 0.85)];
                    // 主题变体：火山混火猎犬、冰窟混霜灵、废墟混盾卫（各有战术身份）。
                    match theme {
                        voxel::generator::ArenaTheme::Ember => {
                            enemies.push(spawn("ember_hound", 0.65));
                        }
                        voxel::generator::ArenaTheme::Frost => {
                            enemies.push(spawn("frost_wisp", 0.78));
                        }
                        voxel::generator::ArenaTheme::Ruin => {
                            enemies.push(spawn("goblin_shaman", 0.68));
                        }
                        voxel::generator::ArenaTheme::Void => {
                            enemies.push(spawn("abyss_spawn", 0.60));
                        }
                        voxel::generator::ArenaTheme::Verdant => {}
                    }
                    if act_index >= 14 {
                        // 第 15 幕起：主题波也混入深渊爬行者（高速心智压力）。
                        enemies.push(spawn("abyss_spawn", 0.55));
                    }
                    if act_index >= 23 {
                        // 第 24 幕起：主题波加入深渊圣堂武士（高护甲前排）。
                        enemies.push(spawn("abyss_templar", 0.45));
                    }
                    if act_index >= 28 {
                        // 第 29 幕起：主题波加入虚空织法者（后排持续伤害）。
                        enemies.push(spawn("void_weaver", 0.72));
                    }
                    enemies
                },
            },
            WaveSpec {
                log: "Wave 3: the pack circles - 3 wolves".to_string(),
                enemies: vec![
                    spawn("wolf", 0.90),
                    spawn("wolf", 0.95),
                    spawn("wolf", 0.99),
                ],
            },
            WaveSpec {
                log: "Wave 4: elite archers pin you down".to_string(),
                enemies: {
                    let mut enemies = vec![
                        spawn("goblin_archer_elite", 0.55),
                        spawn("ember_acolyte", 0.80),
                        spawn("shield_guard_elite", 0.93),
                    ];
                    match theme {
                        voxel::generator::ArenaTheme::Ember => {
                            enemies.push(spawn("ember_hound", 0.62));
                        }
                        voxel::generator::ArenaTheme::Frost => {
                            enemies.push(spawn("frost_wisp", 0.70));
                        }
                        voxel::generator::ArenaTheme::Ruin => {
                            enemies.push(spawn("ruin_sentinel", 0.72));
                        }
                        voxel::generator::ArenaTheme::Void => {
                            enemies.push(spawn("abyss_stalker", 0.75));
                            enemies.push(spawn("void_wraith", 0.68));
                        }
                        voxel::generator::ArenaTheme::Verdant => {}
                    }
                    if act_index >= 14 {
                        // 第 15 幕起：主题波也混入深渊爬行者（高速心智压力）。
                        enemies.push(spawn("abyss_spawn", 0.55));
                    }
                    if act_index >= 23 {
                        // 第 24 幕起：主题波加入深渊圣堂武士（高护甲前排）。
                        enemies.push(spawn("abyss_templar", 0.45));
                    }
                    if act_index >= 28 {
                        // 第 29 幕起：主题波加入虚空织法者（后排持续伤害）。
                        enemies.push(spawn("void_weaver", 0.72));
                    }
                    enemies
                },
            },
            WaveSpec {
                log: "Wave 5: final guard - elites hold the line".to_string(),
                enemies: vec![
                    spawn("shield_guard_elite", 0.60),
                    spawn("goblin_archer_elite", 0.75),
                    spawn("wolf_elite", 0.88),
                    spawn("ember_acolyte", 0.97),
                ],
            },
            WaveSpec {
                log: format!("Wave 6: the {} rises", boss_title),
                enemies: {
                    let mut enemies = vec![
                        spawn(boss_id, 0.70),
                        spawn("goblin_archer_elite", 0.50),
                        spawn("shield_guard_elite", 0.95),
                    ];
                    // 深层（第 6 幕起）Boss 带额外护卫：越深越难清场。
                    if act_index >= 5 {
                        enemies.push(spawn("ember_hound", 0.42));
                    }
                    if act_index >= 7 {
                        enemies.push(spawn("frost_wisp", 0.35));
                    }
                    if act_index >= 9 {
                        // 深渊（第 10 幕起）：Boss 波追加心智 AoE 使者。
                        enemies.push(spawn("abyss_herald", 0.30));
                    }
                    if act_index >= 14 {
                        // 深渊之下（第 15 幕起）：Boss 波再加一只高速爬行者。
                        enemies.push(spawn("abyss_spawn", 0.50));
                    }
                    if act_index >= 12 {
                        // 深渊深层：深渊猎手（近远双修）。
                        enemies.push(spawn("abyss_stalker", 0.60));
                    }
                    if act_index >= 19 {
                        // 双护卫（第 20 幕起）：再补一组猎犬 + 爬行者 + 怨灵。
                        enemies.push(spawn("ember_hound", 0.88));
                        enemies.push(spawn("void_wraith", 0.90));
                        enemies.push(spawn("abyss_spawn", 0.92));
                    }
                    if act_index >= 29 {
                        // 终局（第 30 幕起）：双 Boss（主 Boss 的轮换搭档）。
                        enemies.push(spawn(second_boss_for(boss_id), 0.97));
                    }
                    if act_index >= 33 {
                        // 第 34 幕起：Boss 波再补一名深渊圣堂武士（高护甲前排）。
                        enemies.push(spawn("abyss_templar", 0.85));
                    }
                    if act_index >= 38 {
                        // 第 39 幕起：Boss 波再补一名虚空织法者（后排诅咒）。
                        enemies.push(spawn("void_weaver", 0.62));
                    }
                    if act_index >= 49 {
                        // 核心形态（第 50 幕起）：三 Boss 同场，终局分水岭。
                        enemies.push(spawn(
                            third_boss_for(boss_id, second_boss_for(boss_id)),
                            0.99,
                        ));
                    }
                    enemies
                },
            },
        ],
    };
    load_scene_npcs(asset_server, &scenario, assets);
    assets.scenario_data = Some(scenario);
}
