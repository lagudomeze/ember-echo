//! 场景：加载体素森林空地、按波次生成玩家/敌人、死亡清理与胜负判定。
//!
//! 数据全部来自 `data/`（M1 可玩切片 §1）：
//! - `voxel/forest_clearing.voxel.scn.json`：24×16 森林空地，走 `VoxelSource → VoxelWorld`；
//! - `npcs/player_pyromancer.npc.scn.json` + `npcs/wolf|goblin_archer|shield_guard`：
//!   走 NPC 场景 loader（`ScenePatchInstance`），实体上的组件由 loader 异步补齐。
//!
//! 生成顺序（全部限时/条件判断，绝不 `unwrap` 资产）：
//! 1. Startup 只发起资产加载并把体素 handle 塞进 `VoxelSource`；
//! 2. `VoxelWorld` 装好后（`world.len() > 0`）生成玩家与第 1 波；
//! 3. 第 1 波清空（或 25s 兜底）后生成第 2 波；两波清空 → `cleared`；玩家死 → `failed`。

use bevy::prelude::*;
use bevy::scene::{ScenePatch, ScenePatchInstance};
use combat::Health;
use content::combat::talent_instance::TalentList;
use content::loaders::talent_loader::TalentParts;
use content_asset::{npc_path, voxel_path};
use resource::PoolView;
use spatial::{Footprint, TilePos};
use voxel::loader::VoxelAsset;
use voxel::query::VoxelWorld;
use voxel::systems::{VoxelSource, install_loaded_voxels};

use crate::gameplay::{AppSet, ArenaBounds};
use app_core::display::display_name;
use app_core::{ArenaState, CombatLog, Player};
use app_visuals::{RenderUnit, UnitLook};

// ---------------------------------------------------------------------------
// 场景常量（M1 可玩切片 §1）
// ---------------------------------------------------------------------------

/// 玩家出生格。
pub const PLAYER_SPAWN: TilePos = TilePos::new(3, 12);
/// 第 1 波：2 只狼。
pub const WOLF_SPAWNS: [TilePos; 2] = [TilePos::new(18, 3), TilePos::new(21, 8)];
/// 第 2 波：哥布林弓手 + 盾卫。
pub const GOBLIN_SPAWN: TilePos = TilePos::new(20, 13);
pub const SHIELD_SPAWN: TilePos = TilePos::new(12, 2);
/// 第 1 波清空后最多等这么久（秒）就放第 2 波，避免卡关。
pub const WAVE2_FALLBACK_DELAY: f32 = 25.0;

// ---------------------------------------------------------------------------
// 资源 / 组件
// ---------------------------------------------------------------------------

/// 场景资产句柄与生成进度。
#[derive(Resource, Default)]
pub struct ArenaAssets {
    pub voxel: Option<Handle<VoxelAsset>>,
    pub player: Option<Handle<ScenePatch>>,
    pub wolf: Option<Handle<ScenePatch>>,
    pub goblin_archer: Option<Handle<ScenePatch>>,
    pub shield_guard: Option<Handle<ScenePatch>>,
    /// 玩家与第 1 波是否已经生成（体素装好之后才可能为 true）。
    pub player_spawned: bool,
}

/// 场景就绪标记：玩家实体的 `Health/TalentList` 已由 NPC loader 补齐、
/// 天赋实例参数已 apply、体素已装载。
///
/// headless 用它判断"场景真的加载出来了"（否则非 0 退出）。
#[derive(Resource, Debug, Default)]
pub struct SceneReady {
    pub ready: bool,
}

/// 波次计时。
#[derive(Resource, Debug, Default)]
pub struct WaveTracker {
    pub wave1_started_at: Option<f32>,
    pub wave2_spawned: bool,
}

/// 敌人标记（app 本地；不代表游戏权威状态，只给清理/统计用）。
#[derive(Component, Debug, Clone, Copy)]
pub struct Enemy;

// ---------------------------------------------------------------------------
// 插件
// ---------------------------------------------------------------------------

pub struct ArenaPlugin;

impl Plugin for ArenaPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<ArenaAssets>()
            .init_resource::<SceneReady>()
            .init_resource::<WaveTracker>()
            .init_resource::<ArenaState>()
            .init_resource::<CombatLog>()
            .add_systems(Startup, load_scene_assets)
            .add_systems(
                Update,
                (
                    spawn_arena.after(install_loaded_voxels),
                    wave_progress,
                    check_scene_ready,
                )
                    .chain(),
            )
            .add_systems(
                FixedUpdate,
                despawn_defeated_enemies.in_set(AppSet::Observe),
            );
    }
}

// ---------------------------------------------------------------------------
// 启动：只发起加载（异步），不等待、不 unwrap
// ---------------------------------------------------------------------------

fn load_scene_assets(
    asset_server: Res<AssetServer>,
    mut assets: ResMut<ArenaAssets>,
    mut voxel_source: ResMut<VoxelSource>,
) {
    let voxel: Handle<VoxelAsset> = asset_server.load(voxel_path("forest_clearing"));
    voxel_source.handles.push(voxel.clone());
    assets.voxel = Some(voxel);

    let player: Handle<ScenePatch> = asset_server.load(npc_path("player_pyromancer"));
    let wolf: Handle<ScenePatch> = asset_server.load(npc_path("wolf"));
    let goblin: Handle<ScenePatch> = asset_server.load(npc_path("goblin_archer"));
    let shield: Handle<ScenePatch> = asset_server.load(npc_path("shield_guard"));

    assets.player = Some(player);
    assets.wolf = Some(wolf);
    assets.goblin_archer = Some(goblin);
    assets.shield_guard = Some(shield);
}

// ---------------------------------------------------------------------------
// 生成
// ---------------------------------------------------------------------------

/// 生成单位实体：`ScenePatchInstance` 会在资产（含依赖）就绪后把 NPC 组件补到**根实体**上。
///
/// `Footprint` 先放好，这样在资产加载完成之前，移动/AI 已能按格行动（组件缺失时系统自然跳过）。
fn spawn_unit(
    commands: &mut Commands,
    patch: Handle<ScenePatch>,
    pos: TilePos,
    look: UnitLook,
    name: &'static str,
    enemy: bool,
) -> Entity {
    let mut entity = commands.spawn((
        ScenePatchInstance(patch),
        Footprint::single(pos),
        RenderUnit(look),
        Name::new(name),
    ));
    if enemy {
        entity.insert(Enemy);
    }
    entity.id()
}

/// 体素装好后生成玩家 + 第 1 波，并按体素包围盒写入 `ArenaBounds`。
fn spawn_arena(
    mut commands: Commands,
    mut assets: ResMut<ArenaAssets>,
    world: Res<VoxelWorld>,
    mut state: ResMut<ArenaState>,
    mut tracker: ResMut<WaveTracker>,
    mut log: ResMut<CombatLog>,
    time: Res<Time>,
) {
    if assets.player_spawned || world.is_empty() {
        return;
    }

    // 可移动边界 = 已装载体素格子的包围盒（数据驱动，不硬编码 24×16）。
    let mut min = TilePos::new(i32::MAX, i32::MAX);
    let mut max = TilePos::new(i32::MIN, i32::MIN);
    for (pos, _) in world.cells() {
        min.x = min.x.min(pos.x);
        min.y = min.y.min(pos.y);
        max.x = max.x.max(pos.x);
        max.y = max.y.max(pos.y);
    }
    commands.insert_resource(ArenaBounds { min, max });

    if let Some(player_patch) = assets.player.clone() {
        // 玩家也走 NPC 场景 loader（M1 过渡）；关键组件由 loader 补齐。
        commands.spawn((
            ScenePatchInstance(player_patch),
            Footprint::single(PLAYER_SPAWN),
            Player,
            RenderUnit(UnitLook::Player),
            Name::new("余烬法师"),
        ));
    }
    if let Some(wolf_patch) = assets.wolf.clone() {
        for spawn in WOLF_SPAWNS {
            spawn_unit(
                &mut commands,
                wolf_patch.clone(),
                spawn,
                UnitLook::Wolf,
                "狼",
                true,
            );
        }
    }

    assets.player_spawned = true;
    state.wave = 1;
    tracker.wave1_started_at = Some(time.elapsed_secs());
    let bounds = format!("({},{})-({},{})", min.x, min.y, max.x, max.y);
    log.push(
        app_core::LogKind::System,
        format!("Scene ready: Forest Clearing, bounds {bounds}"),
    );
    log.push(
        app_core::LogKind::System,
        "Wave 1: 2 wolves enter the clearing",
    );
}

/// 波次推进：第 1 波清空（或超时）→ 第 2 波；两波清空 → CLEAR。
fn wave_progress(
    mut commands: Commands,
    assets: Res<ArenaAssets>,
    mut state: ResMut<ArenaState>,
    mut tracker: ResMut<WaveTracker>,
    enemies: Query<Entity, With<Enemy>>,
    time: Res<Time>,
    mut log: ResMut<CombatLog>,
) {
    if !assets.player_spawned || state.failed {
        return;
    }
    let now = time.elapsed_secs();
    let wave1_elapsed = tracker
        .wave1_started_at
        .map_or(0.0, |started| now - started);
    let alive = enemies.iter().count();

    if !tracker.wave2_spawned {
        // 波 1 至少过 0.2s 才允许"清空"判定（防止生成命令尚未生效的极早期帧误判）。
        if wave1_elapsed < 0.2 {
            return;
        }
        if alive == 0 || wave1_elapsed >= WAVE2_FALLBACK_DELAY {
            if let (Some(goblin), Some(shield)) =
                (assets.goblin_archer.clone(), assets.shield_guard.clone())
            {
                spawn_unit(
                    &mut commands,
                    goblin,
                    GOBLIN_SPAWN,
                    UnitLook::GoblinArcher,
                    "哥布林弓手",
                    true,
                );
                spawn_unit(
                    &mut commands,
                    shield,
                    SHIELD_SPAWN,
                    UnitLook::ShieldGuard,
                    "盾卫",
                    true,
                );
            }
            tracker.wave2_spawned = true;
            state.wave = 2;
            log.push(
                app_core::LogKind::System,
                "Wave 2: Goblin Archer and Shield Guard join",
            );
        }
        // 第 2 波刚生成时 Commands 还未落地，本帧不判 CLEAR。
        return;
    }

    if alive == 0 && !state.cleared {
        state.cleared = true;
        log.push(
            app_core::LogKind::System,
            "CLEAR! The forest clearing is safe",
        );
    }
}

/// 场景就绪：玩家已有非空 `TalentList`，且所有实例的参数组件都已 apply。
fn check_scene_ready(
    assets: Res<ArenaAssets>,
    world: Res<VoxelWorld>,
    players: Query<(PoolView<Health>, &TalentList), With<Player>>,
    talents: Query<TalentParts>,
    mut ready: ResMut<SceneReady>,
    mut log: ResMut<CombatLog>,
) {
    if ready.ready || !assets.player_spawned || world.is_empty() {
        return;
    }
    let player_loaded = players.iter().any(|(_, list)| {
        !list.is_empty()
            && list
                .collection()
                .iter()
                .all(|&instance| talents.get(instance).is_ok())
    });
    if player_loaded {
        ready.ready = true;
        log.push(app_core::LogKind::System, "Character and talents loaded");
    }
}

// ---------------------------------------------------------------------------
// 死亡清理
// ---------------------------------------------------------------------------

/// 待检查阵亡的敌人：实体 + 生命池 + 显示名。
type DefeatedEnemies<'w, 's> =
    Query<'w, 's, (Entity, PoolView<Health>, Option<&'static Name>), With<Enemy>>;

/// 敌人 HP 归零 → 写日志并 despawn（玩家死亡由 gameplay 的 `handle_player_death` 处理）。
fn despawn_defeated_enemies(
    mut commands: Commands,
    enemies: DefeatedEnemies,
    footprints: Query<&Footprint>,
    mut log: ResMut<CombatLog>,
    mut defeated: MessageWriter<app_core::UnitDefeated>,
) {
    for (entity, health, name) in &enemies {
        if !health.is_empty() {
            continue;
        }
        let name = name.map_or_else(|| "Enemy".to_string(), |name| display_name(name.as_str()));
        log.push(app_core::LogKind::Kill, format!("{name} defeated"));
        // despawn 之前广播：渲染层要位置播死亡爆散，HUD 要播"击倒"提示。
        if let Ok(footprint) = footprints.get(entity) {
            defeated.write(app_core::UnitDefeated {
                unit: entity,
                pos: footprint.origin,
                hostile: true,
                name: display_name(&name),
            });
        }
        commands.entity(entity).despawn();
    }
}

// ---------------------------------------------------------------------------
// 测试：波次状态机（headless 600 帧打不完 4 只怪，这里直接操控 Health 验证状态迁移）
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use bevy::asset::AssetPlugin;
    use bevy::scene::ScenePlugin;
    use bevy::time::TimeUpdateStrategy;
    use resource::Current;
    use value::Milli;

    use super::*;
    use crate::gameplay::Dead;

    fn test_app() -> App {
        let mut app = App::new();
        app.add_plugins((
            MinimalPlugins,
            AssetPlugin {
                file_path: app_core::data_dir_string(),
                ..default()
            },
            ScenePlugin,
            content::ContentPlugin,
        ));
        app.insert_resource(Time::<Fixed>::from_hz(60.0))
            .insert_resource(TimeUpdateStrategy::FixedTimesteps(1));
        app.add_plugins(crate::LogicPlugin);
        app.finish();
        app.cleanup();
        app
    }

    /// 限时推进 App 直到条件成立（绝不死等）。
    fn drive_until(app: &mut App, timeout: Duration, mut condition: impl FnMut(&mut App) -> bool) {
        let started = Instant::now();
        loop {
            app.update();
            if condition(app) {
                return;
            }
            assert!(started.elapsed() < timeout, "等待条件超时（{timeout:?}）");
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    fn enemy_entities(app: &mut App) -> Vec<Entity> {
        let mut query = app.world_mut().query_filtered::<Entity, With<Enemy>>();
        query.iter(app.world()).collect()
    }

    /// 等这些单位的生命池初始化完成（生成后的第一个固定步会填满）。
    fn wait_until_alive(app: &mut App, entities: &[Entity]) {
        drive_until(app, Duration::from_secs(5), |app| {
            entities.iter().all(|entity| {
                app.world()
                    .get::<Current<Health>>(*entity)
                    .is_some_and(|health| health.current() > Milli::ZERO)
            })
        });
    }

    fn zero_health(app: &mut App, entities: &[Entity]) {
        for entity in entities {
            if let Some(mut health) = app
                .world_mut()
                .entity_mut(*entity)
                .get_mut::<Current<Health>>()
            {
                *health.mut_current() = Milli::ZERO;
            }
        }
    }

    #[test]
    fn waves_advance_to_wave2_and_clear() {
        let mut app = test_app();
        drive_until(&mut app, Duration::from_secs(10), |app| {
            app.world().resource::<SceneReady>().ready
        });

        // 波 1：2 只狼。
        let wave1 = enemy_entities(&mut app);
        assert_eq!(wave1.len(), 2, "第 1 波应生成 2 只狼");
        wait_until_alive(&mut app, &wave1);
        zero_health(&mut app, &wave1);

        drive_until(&mut app, Duration::from_secs(5), |app| {
            app.world().resource::<ArenaState>().wave == 2
        });
        let wave2 = enemy_entities(&mut app);
        assert_eq!(wave2.len(), 2, "第 2 波应生成哥布林弓手 + 盾卫");

        wait_until_alive(&mut app, &wave2);
        zero_health(&mut app, &wave2);
        drive_until(&mut app, Duration::from_secs(5), |app| {
            app.world().resource::<ArenaState>().cleared
        });
        assert!(
            enemy_entities(&mut app).is_empty(),
            "清空后敌人应已 despawn"
        );
        assert!(!app.world().resource::<ArenaState>().failed);
    }

    #[test]
    fn player_death_marks_failed() {
        let mut app = test_app();
        drive_until(&mut app, Duration::from_secs(10), |app| {
            app.world().resource::<SceneReady>().ready
        });
        let player = {
            let mut query = app.world_mut().query_filtered::<Entity, With<Player>>();
            query.iter(app.world()).next().expect("玩家应已生成")
        };
        app.world_mut()
            .entity_mut(player)
            .get_mut::<Current<Health>>()
            .expect("玩家 Health 应由 NPC loader 补齐")
            .mut_current()
            .clone_from(&Milli::ZERO);

        drive_until(&mut app, Duration::from_secs(5), |app| {
            app.world().resource::<ArenaState>().failed
        });
        assert!(!app.world().resource::<ArenaState>().cleared);
        assert!(app.world().entity(player).contains::<Dead>());
    }
}
