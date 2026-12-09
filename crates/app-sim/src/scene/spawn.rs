//! 单位/波次/Boss 生成：NPC patch → 实体、精英词缀、召唤与 Boss 阶段。

use std::collections::HashSet;

use bevy::prelude::*;
use bevy::scene::{ScenePatch, ScenePatchInstance};
use combat::Health;
use combat_rules::combat::cast::CastState;
use combat_rules::combat::systems::ApplyEffect;
use combat_rules::stat_modifiers::{StatOp, insert_stat_modifier};
use content_data::loaders::damage_loader;
use content_data::loaders::scenario_loader::SpawnSpec;
use resource::PoolView;
use spatial::{Footprint, TilePos};
use voxel::query::VoxelWorld;

use crate::gameplay::{ArenaBounds, SummonRequest};
use app_core::display::display_name;
use app_core::{
    ArenaState, Boss, BossPhase, ClassChoice, CombatLog, Difficulty, Elite, EliteAffix, Player,
    RunPlan, act_enemy_power_stacks, elite_affix_for,
};
use app_visuals::{RenderUnit, UnitLook};

use super::{
    ArenaAssets, ChallengeMods, Enemy, PendingDespawn, WaveTracker, look_for_npc, player_look,
    summon_tiles,
};

/// 生成单位实体：`ScenePatchInstance` 会在资产（含依赖）就绪后把 NPC 组件补到**根实体**上。
///
/// `Footprint` 先放好，这样在资产加载完成之前，移动/AI 已能按格行动（组件缺失时系统自然跳过）。
pub(crate) fn spawn_unit(
    commands: &mut Commands,
    patch: Handle<ScenePatch>,
    spawn: &SpawnSpec,
    look: UnitLook,
    enemy: bool,
) -> Entity {
    let pos = TilePos::new(spawn.at[0], spawn.at[1]);
    let mut entity = commands.spawn((
        ScenePatchInstance(patch),
        Footprint::single(pos),
        RenderUnit(look),
        // 临时名字：NPC loader 会用内容里的 Name 覆盖它。
        Name::new(spawn.npc.clone()),
    ));
    if enemy {
        entity.insert(Enemy);
    }
    if spawn.boss {
        entity.insert((Boss, BossPhase(1)));
    }
    if spawn.npc.ends_with("_elite") {
        entity.insert(Elite);
    }
    entity.id()
}

/// 幕数缩放：第 3/4/5 幕新生成的敌人附带 `empower` 层数（攻防递增）。
pub(crate) fn act_enemy_scaling(
    arena: Res<ArenaState>,
    difficulty: Res<Difficulty>,
    mut commands: Commands,
    pending: Query<Entity, (With<Enemy>, Without<ActScaled>)>,
) {
    let stacks = act_enemy_power_stacks(arena.act).saturating_add(difficulty.enemy_stacks_bonus());
    if stacks == 0 {
        return;
    }
    // 直接写属性修正（而不是挂计时状态）：幕数缩放在整波内恒定，
    // 不依赖效果资产加载，也不会被豁免检定挡掉。
    let bonus = 2.0 * f32::from(stacks);
    for enemy in &pending {
        let mut entity = commands.entity(enemy);
        insert_stat_modifier(&mut entity, "strength", StatOp::Add, bonus);
        insert_stat_modifier(&mut entity, "armor", StatOp::Add, bonus);
        entity.try_insert(ActScaled);
    }
}
/// 词缀的属性修正（槽位固定两项；与 `EliteAffix` 一一对应）。
pub(crate) fn affix_stats(affix: EliteAffix) -> [(&'static str, f32); 2] {
    match affix {
        EliteAffix::Empowered => [("strength", 2.0), ("armor", 2.0)],
        EliteAffix::Rallying => [("strength", 3.0), ("armor", 1.0)],
        EliteAffix::Vital => [("constitution", 4.0), ("armor", 1.0)],
        EliteAffix::Swift => [("dexterity", 4.0), ("strength", 1.0)],
        EliteAffix::Hardened => [("armor", 3.0), ("willpower", 2.0)],
        EliteAffix::Bloodthirsty => [("strength", 2.0), ("constitution", 2.0)],
        EliteAffix::Volatile => [("strength", 2.0), ("dexterity", 2.0)],
        EliteAffix::Warded => [("willpower", 4.0), ("armor", 2.0)],
    }
}

/// 精英词缀：新生成的精英按实体种子获得一个增益（确定性，回放一致）。
///
/// 第 6 幕起（无尽深度）精英是「深层精英」：再叠一个不同的第二词缀，威胁更高。
pub(crate) fn apply_elite_affixes(
    mut commands: Commands,
    pending: Query<(Entity, &Name), (With<Elite>, Without<Affixed>)>,
    arena: Res<ArenaState>,
    mut log: ResMut<CombatLog>,
) {
    let deep = arena.act >= 6;
    for (entity, name) in &pending {
        let seed = entity.to_bits() as u32;
        let affix = elite_affix_for(seed);
        let mut entity_commands = commands.entity(entity);
        for (stat, value) in affix_stats(affix) {
            insert_stat_modifier(&mut entity_commands, stat, StatOp::Add, value);
        }
        entity_commands.try_insert(Affixed);
        entity_commands.try_insert(app_core::EliteAffixVisual(affix));
        let mut label = affix.label().to_string();
        if deep {
            // 第二词缀：深层专属 8 档池，相邻种子起扫到与第一档不同的那个。
            let second = (1..=8)
                .map(|offset| app_core::elite_affix_for_deep(seed.wrapping_add(offset)))
                .find(|candidate| *candidate != affix)
                .unwrap_or(app_core::elite_affix_for_deep(seed.wrapping_add(1)));
            if second != affix {
                for (stat, value) in affix_stats(second) {
                    insert_stat_modifier(&mut entity_commands, stat, StatOp::Add, value);
                }
                entity_commands.try_insert(app_core::EliteAffixVisualSecond(second));
                label = format!("{label}+{}", second.label());
            }
        }
        log.push(
            app_core::LogKind::System,
            format!("AFFIX: {} gains {}", display_name(name.as_str()), label),
        );
    }
}
/// 已应用幕数缩放的敌人（避免 `Added<Enemy>` 因资产未就绪而漏标）。
#[derive(Component, Debug, Clone, Copy)]
pub(crate) struct ActScaled;

/// 已应用精英词缀的敌人。
#[derive(Component)]
pub(crate) struct Affixed;

/// 召唤请求 → 在施法者周围生成 NPC（AI 档案 `summons` 行为 / Boss 阶段援军共用）。
pub(crate) fn handle_summons(
    mut requests: MessageReader<SummonRequest>,
    assets: Res<ArenaAssets>,
    world: Res<VoxelWorld>,
    footprints: Query<&Footprint>,
    mut commands: Commands,
    mut log: ResMut<CombatLog>,
) {
    if requests.is_empty() {
        return;
    }
    let mut occupied: HashSet<TilePos> = footprints
        .iter()
        .map(|footprint| footprint.origin)
        .collect();
    for request in requests.read() {
        let origin = footprints
            .get(request.caster)
            .ok()
            .map(|footprint| footprint.origin)
            .unwrap_or(TilePos::new(0, 0));
        let Some(patch) = assets.npc_patch(&request.npc) else {
            continue;
        };
        let tiles = summon_tiles(
            origin,
            request.radius,
            usize::from(request.count),
            &occupied,
            |pos| world.is_walkable(pos),
        );
        let mut spawned = 0;
        for pos in tiles {
            occupied.insert(pos);
            let spawn = SpawnSpec {
                npc: request.npc_id.clone(),
                at: [pos.x, pos.y],
                boss: false,
            };
            spawn_unit(
                &mut commands,
                patch.clone(),
                &spawn,
                look_for_npc(&request.npc_id),
                true,
            );
            spawned += 1;
        }
        if spawned > 0 {
            log.push(
                app_core::LogKind::System,
                format!("SUMMON: +{spawned} {}", request.npc_id),
            );
        }
    }
}

/// Boss 阶段机制：血量跌破 66% / 33% 时触发一次（召唤援军 / 狂暴）。
pub(crate) fn boss_phase_system(
    mut commands: Commands,
    assets: Res<ArenaAssets>,
    world: Res<VoxelWorld>,
    difficulty: Res<Difficulty>,
    mut bosses: Query<(Entity, PoolView<Health>, &mut BossPhase), With<Boss>>,
    footprints: Query<&Footprint>,
    mut effects: MessageWriter<ApplyEffect>,
    mut sfx: MessageWriter<crate::gameplay::BossPhaseChanged>,
    mut log: ResMut<CombatLog>,
    mut converged_act: Local<Option<usize>>,
    mut apotheosis_act: Local<Option<usize>>,
    mut apotheosis_sfx: MessageWriter<app_core::TriadApotheosis>,
) {
    // 三 Boss 联动需要在可变遍历中拿到全体 Boss：先收集实体（不可变借用到此结束）。
    let boss_entities: Vec<Entity> = bosses.iter().map(|(entity, _, _)| entity).collect();
    for (entity, health, mut phase) in &mut bosses {
        let max = health.max().to_f32().max(1.0);
        let percent = health.current().to_f32() / max;
        let want = if percent <= 0.33 {
            3
        } else if percent <= 0.66 {
            2
        } else {
            1
        };
        if want <= phase.0 {
            continue;
        }
        phase.0 = want;
        sfx.write(crate::gameplay::BossPhaseChanged { phase: want });
        let origin = footprints
            .get(entity)
            .ok()
            .map(|footprint| footprint.origin)
            .unwrap_or(TilePos::new(0, 0));
        match want {
            2 => {
                effects.write(ApplyEffect {
                    target: entity,
                    effect: assets.boss_buff.clone(),
                    stacks: 1,
                    power: value::Milli::from_int(500),
                    kind: damage_loader::PowerKind::Spell,
                });
                // 在 Boss 周围 2 格内找最多 2 个空位召唤弓手精英。
                let occupied: HashSet<TilePos> = footprints
                    .iter()
                    .map(|footprint| footprint.origin)
                    .collect();
                let mut summoned = 0;
                'ring: for dy in -2..=2 {
                    for dx in -2..=2 {
                        if dx == 0 && dy == 0 {
                            continue;
                        }
                        let pos = TilePos::new(origin.x + dx, origin.y + dy);
                        if occupied.contains(&pos) || !world.is_walkable(pos) {
                            continue;
                        }
                        let Some(patch) = assets.npc("goblin_archer_elite") else {
                            break 'ring;
                        };
                        let spawn = SpawnSpec {
                            npc: "goblin_archer_elite".to_string(),
                            at: [pos.x, pos.y],
                            boss: false,
                        };
                        spawn_unit(&mut commands, patch, &spawn, UnitLook::GoblinArcher, true);
                        summoned += 1;
                        if summoned >= 2 + difficulty.boss_summon_extra() {
                            break 'ring;
                        }
                    }
                }
                log.push(
                    app_core::LogKind::System,
                    format!("BOSS PHASE 2 - the warlord calls for aid! (+{summoned} archers)"),
                );
            }
            3 => {
                effects.write(ApplyEffect {
                    target: entity,
                    effect: assets.reward_empower.clone(),
                    stacks: 1,
                    power: value::Milli::from_int(500),
                    kind: damage_loader::PowerKind::Spell,
                });
                log.push(
                    app_core::LogKind::System,
                    "BOSS PHASE 3 - ENRAGED!".to_string(),
                );
                // 三 Boss 联动（第 50 幕起）：任一 Boss 进入阶段 3 → 全队压迫 +2 层。
                if assets.act_index >= 49 {
                    for &ally in &boss_entities {
                        effects.write(ApplyEffect {
                            target: ally,
                            effect: assets.boss_buff.clone(),
                            stacks: 2,
                            power: value::Milli::from_int(500),
                            kind: damage_loader::PowerKind::Spell,
                        });
                    }
                    log.push(
                        app_core::LogKind::System,
                        "TRIAD LINK - ALL BOSSES SURGE".to_string(),
                    );
                }
            }
            _ => {}
        }
    }

    // 三王共鸣（第 50 幕起·第二段）：三个 Boss 全部进入阶段 3 时，全队 +3 层压迫并召唤怨灵。
    // 每幕只触发一次（`converged_act` 记住幕次）。
    if assets.act_index >= 49 && *converged_act != Some(assets.act_index) {
        let phases: Vec<u8> = bosses.iter().map(|(_, _, phase)| phase.0).collect();
        if triad_all_enraged(&phases) {
            *converged_act = Some(assets.act_index);
            for &ally in &boss_entities {
                effects.write(ApplyEffect {
                    target: ally,
                    effect: assets.boss_buff.clone(),
                    stacks: 3,
                    power: value::Milli::from_int(500),
                    kind: damage_loader::PowerKind::Spell,
                });
            }
            let origin = boss_entities
                .first()
                .and_then(|entity| footprints.get(*entity).ok())
                .map(|footprint| footprint.origin)
                .unwrap_or(TilePos::new(0, 0));
            let occupied: HashSet<TilePos> = footprints
                .iter()
                .map(|footprint| footprint.origin)
                .collect();
            let mut summoned = 0;
            'converge: for dy in -3i32..=3 {
                for dx in -3i32..=3 {
                    if dx.abs() + dy.abs() != 3 {
                        continue;
                    }
                    let pos = TilePos::new(origin.x + dx, origin.y + dy);
                    if occupied.contains(&pos) || !world.is_walkable(pos) {
                        continue;
                    }
                    let Some(patch) = assets.npc("void_wraith") else {
                        break 'converge;
                    };
                    let spawn = SpawnSpec {
                        npc: "void_wraith".to_string(),
                        at: [pos.x, pos.y],
                        boss: false,
                    };
                    spawn_unit(&mut commands, patch, &spawn, UnitLook::GoblinArcher, true);
                    summoned += 1;
                    if summoned >= 3 {
                        break 'converge;
                    }
                }
            }
            log.push(
                app_core::LogKind::System,
                format!("TRIAD CONVERGENCE - FINAL FORM (+{summoned} wraiths)"),
            );
        }
    }

    // 三王共鸣后的终极技（第三段）：共鸣已发生且任一 Boss 血量 <20% 时，
    // 全体 +5 层压迫并再召唤 2 只怨灵，每幕一次。
    if assets.act_index >= 49
        && *apotheosis_act != Some(assets.act_index)
        && converged_act.is_some()
    {
        let min_hp_ratio = bosses
            .iter()
            .map(|(_, health, _)| {
                let max = health.max().to_f32().max(1.0);
                health.current().to_f32() / max
            })
            .fold(1.0_f32, f32::min);
        if triad_apotheosis_ready(converged_act.is_some(), min_hp_ratio) {
            *apotheosis_act = Some(assets.act_index);
            apotheosis_sfx.write(app_core::TriadApotheosis);
            for &ally in &boss_entities {
                effects.write(ApplyEffect {
                    target: ally,
                    effect: assets.boss_buff.clone(),
                    stacks: 5,
                    power: value::Milli::from_int(500),
                    kind: damage_loader::PowerKind::Spell,
                });
            }
            let origin = boss_entities
                .first()
                .and_then(|entity| footprints.get(*entity).ok())
                .map(|footprint| footprint.origin)
                .unwrap_or(TilePos::new(0, 0));
            let occupied: HashSet<TilePos> = footprints
                .iter()
                .map(|footprint| footprint.origin)
                .collect();
            let mut summoned = 0;
            'apotheosis: for dy in -3i32..=3 {
                for dx in -3i32..=3 {
                    if dx.abs() + dy.abs() != 2 {
                        continue;
                    }
                    let pos = TilePos::new(origin.x + dx, origin.y + dy);
                    if occupied.contains(&pos) || !world.is_walkable(pos) {
                        continue;
                    }
                    let Some(patch) = assets.npc("void_wraith") else {
                        break 'apotheosis;
                    };
                    let spawn = SpawnSpec {
                        npc: "void_wraith".to_string(),
                        at: [pos.x, pos.y],
                        boss: false,
                    };
                    spawn_unit(&mut commands, patch, &spawn, UnitLook::GoblinArcher, true);
                    summoned += 1;
                    if summoned >= 2 {
                        break 'apotheosis;
                    }
                }
            }
            log.push(
                app_core::LogKind::System,
                format!("TRIAD APOTHEOSIS - THE END APPROACHES (+{summoned} wraiths)"),
            );
        }
    }
}

/// 三王共鸣判定：至少 3 个 Boss 且全部进入阶段 3。
pub(crate) fn triad_all_enraged(phases: &[u8]) -> bool {
    phases.len() >= 3 && phases.iter().all(|phase| *phase >= 3)
}

/// 终极技判定：共鸣已发生，且（任一）Boss 血量低于 20%。
pub(crate) fn triad_apotheosis_ready(converged: bool, min_hp_ratio: f32) -> bool {
    converged && min_hp_ratio < 0.2
}
/// 压力测试用：在玩家周围空地生成 `count` 个敌人（狼），返回实际生成数。
///
/// 只给 `--stress` 用；正常游玩不会调用。生成失败（资产未加载/找不到空地）返回 0。
pub fn spawn_stress_enemies(
    commands: &mut Commands,
    assets: &ArenaAssets,
    world: &VoxelWorld,
    players: &[TilePos],
    count: u32,
) -> usize {
    let Some(patch) = assets.npc("wolf") else {
        return 0;
    };
    let center = players.first().copied().unwrap_or(TilePos::new(0, 0));
    // 地图包围盒（体素已有格子范围），避免刷到地图外。
    let mut min = TilePos::new(i32::MAX, i32::MAX);
    let mut max = TilePos::new(i32::MIN, i32::MIN);
    for (pos, _) in world.cells() {
        min = TilePos::new(min.x.min(pos.x), min.y.min(pos.y));
        max = TilePos::new(max.x.max(pos.x), max.y.max(pos.y));
    }
    let occupied: HashSet<TilePos> = players.iter().copied().collect();
    // 半径逐圈放大，直到凑够数量或扫完地图。
    let mut spawned = 0;
    let mut radius = 2u8;
    while spawned < count as usize && radius <= 12 {
        let want = count as usize - spawned;
        let tiles = summon_tiles(center, radius, want, &occupied, |pos| {
            pos.x >= min.x
                && pos.y >= min.y
                && pos.x <= max.x
                && pos.y <= max.y
                && world.is_walkable(pos)
        });
        for pos in tiles {
            let spawn = SpawnSpec {
                npc: "wolf".to_string(),
                at: [pos.x, pos.y],
                boss: false,
            };
            spawn_unit(commands, patch.clone(), &spawn, UnitLook::Wolf, true);
            spawned += 1;
        }
        radius += 2;
    }
    spawned
}

/// 精英狩猎词条：某只普通敌人是否升为精英（确定性哈希，同 seed 同结果）。
pub(crate) fn should_spawn_elite(
    wave_index: usize,
    index: usize,
    at_x: i32,
    elite_chance: f32,
) -> bool {
    if elite_chance <= 0.0 {
        return false;
    }
    let roll = (wave_index as u32)
        .wrapping_mul(7_919)
        .wrapping_add((index as u32).wrapping_mul(104_729))
        .wrapping_add(at_x.unsigned_abs())
        % 100;
    roll < (elite_chance * 100.0).round() as u32
}
/// 生成一波敌人（`wave_index` 0 起）。
pub(crate) fn spawn_wave(
    commands: &mut Commands,
    assets: &ArenaAssets,
    world: &VoxelWorld,
    extra: u8,
    wave_index: usize,
    elite_chance: f32,
) -> usize {
    let Some(scenario) = assets.scenario_data.as_ref() else {
        return 0;
    };
    let Some(wave) = scenario.wave(wave_index) else {
        return 0;
    };
    let mut spawned = 0;
    for (index, spawn) in wave.enemies.iter().enumerate() {
        let Some(patch) = assets.npc(&spawn.npc) else {
            continue;
        };
        let look = look_for_npc(&spawn.npc);
        let entity = spawn_unit(commands, patch, spawn, look, true);
        // 挑战词条「精英狩猎」：按确定性哈希把部分普通敌人升为精英（Boss 不参与）。
        if !spawn.boss && should_spawn_elite(wave_index, index, spawn.at[0], elite_chance) {
            commands.entity(entity).insert(Elite);
        }
        spawned += 1;
    }
    // 挑战词条「虫群」：每波额外刷 `extra` 只狼（找波次中心附近的空可走格）。
    if extra > 0
        && let Some(patch) = assets.npc("wolf")
    {
        let center = wave
            .enemies
            .first()
            .map(|spawn| TilePos::new(spawn.at[0], spawn.at[1]))
            .unwrap_or(TilePos::new(0, 0));
        // 已占用格：本波所有预设敌人位置（避免叠在同格）。
        let occupied: HashSet<TilePos> = wave
            .enemies
            .iter()
            .map(|spawn| TilePos::new(spawn.at[0], spawn.at[1]))
            .collect();
        // 地图包围盒（体素里已有的格子范围），避免刷到地图外。
        let mut min = TilePos::new(i32::MAX, i32::MAX);
        let mut max = TilePos::new(i32::MIN, i32::MIN);
        for (pos, _) in world.cells() {
            min = TilePos::new(min.x.min(pos.x), min.y.min(pos.y));
            max = TilePos::new(max.x.max(pos.x), max.y.max(pos.y));
        }
        let tiles = summon_tiles(center, 4, usize::from(extra), &occupied, |pos| {
            pos.x >= min.x
                && pos.y >= min.y
                && pos.x <= max.x
                && pos.y <= max.y
                && world.is_walkable(pos)
        });
        for pos in tiles {
            let spawn = SpawnSpec {
                npc: "wolf".to_string(),
                at: [pos.x, pos.y],
                boss: false,
            };
            spawn_unit(commands, patch.clone(), &spawn, UnitLook::Wolf, true);
            spawned += 1;
        }
    }
    spawned
}

/// 体素装好后生成玩家 + 第 1 波，并按体素包围盒写入 `ArenaBounds`。
pub(crate) fn spawn_arena(
    mut commands: Commands,
    mut assets: ResMut<ArenaAssets>,
    plan: Res<RunPlan>,
    world: Res<VoxelWorld>,
    mut state: ResMut<ArenaState>,
    mut tracker: ResMut<WaveTracker>,
    mut players: Query<(Entity, &mut Footprint), (With<Player>, Without<PendingDespawn>)>,
    pending: Query<Entity, (With<Player>, With<PendingDespawn>)>,
    choice: Option<Res<ClassChoice>>,
    challenges: Option<Res<ChallengeMods>>,
    mut log: ResMut<CombatLog>,
    time: Res<Time>,
) {
    if assets.player_spawned || world.is_empty() {
        return;
    }
    let Some(scenario) = assets.scenario_data.clone() else {
        return;
    };
    // 职业决定用哪个玩家 NPC 数据（场景里的 player.npc 只是默认值）。
    let class = choice.map_or(app_core::PlayerClass::Pyromancer, |choice| choice.0);
    let player_npc = class.npc_id().to_string();
    let Some(player_patch) = assets.npc(&player_npc) else {
        return;
    };

    // 可移动边界 = 已装载体素格子的包围盒（数据驱动，不硬编码地图尺寸）。
    let mut min = TilePos::new(i32::MAX, i32::MAX);
    let mut max = TilePos::new(i32::MIN, i32::MIN);
    for (pos, _) in world.cells() {
        min.x = min.x.min(pos.x);
        min.y = min.y.min(pos.y);
        max.x = max.x.max(pos.x);
        max.y = max.y.max(pos.y);
    }
    commands.insert_resource(ArenaBounds { min, max });

    // 玩家也走 NPC 场景 loader（M1 过渡）；关键组件由 loader 补齐。
    // 幕切换时玩家实体已存在：只把它传送到新地图出生点（不重复生成，避免两个 Player）。
    let player_at = TilePos::new(scenario.player.at[0], scenario.player.at[1]);
    // 重开时旧玩家先进入宽限期（`PendingDespawn`）：等它真正销毁后再生成新玩家，
    // 否则会同时存在两个 `Player`，`single()` 全部失败。
    if let Some(player) = pending.iter().next() {
        // 把旧玩家留在原地（已隐藏），等 flush_pending_despawns 销毁后本系统再继续。
        commands.entity(player).insert(Visibility::Hidden);
        return;
    }
    if let Ok((player, mut footprint)) = players.single_mut() {
        footprint.origin = player_at;
        commands.entity(player).remove::<CastState>();
    } else {
        let player = spawn_unit(
            &mut commands,
            player_patch,
            &scenario.player,
            player_look(class),
            false,
        );
        commands.entity(player).insert(Player);
    }
    let extra_enemies = challenges.as_deref().map_or(0, |mods| mods.extra_enemies);
    let elite_chance = challenges.as_deref().map_or(0.0, |mods| mods.elite_chance);
    spawn_wave(
        &mut commands,
        &assets,
        &world,
        extra_enemies,
        0,
        elite_chance,
    );

    assets.player_spawned = true;
    tracker.spawned_waves = 1;
    state.total_waves = scenario.wave_count() as u32;
    state.act = (assets.act_index + 1) as u32;
    state.theme = assets.theme.label().to_string();
    state.act_count = plan.acts.len() as u32;
    tracker.wave_started_at = Some(time.elapsed_secs());
    state.wave = 1;

    if let Some(wave) = scenario.wave(0)
        && !wave.log.is_empty()
    {
        log.push(app_core::LogKind::System, wave.log.clone());
    }
}
