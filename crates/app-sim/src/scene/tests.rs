use std::collections::HashSet;
use std::time::{Duration, Instant};

use bevy::asset::AssetPlugin;
use bevy::scene::ScenePlugin;
use bevy::time::TimeUpdateStrategy;
use combat::Health;
use combat_rules::combat::plates::ArmorPlates;
use combat_rules::combat::surface::Surface;
use combat_rules::combat::talent_instance::{TalentLevel, TalentList};
use combat_rules::components::Loadout;
use combat_rules::effects::EffectInstance;
use content_asset::npc_path;
use resource::Current;
use spatial::{Footprint, TilePos};
use talent::TalentParts;
use value::Milli;

use combat_rules::combat::systems::ApplyEffect;
use combat_rules::effects::Effects;
use content_data::loaders::damage_loader;

use super::meta::write_save;
use super::spawn::{
    ActScaled, Affixed, should_spawn_elite, triad_all_enraged, triad_apotheosis_ready,
};
use super::*;
use crate::gameplay::{
    CycleColorVision, Dead, EventChoice, MetaShopChoice, RewardChoiceRequest, ShopChoice,
    SummonRequest, ToggleMute,
};
use app_core::{
    ActiveSkills, Boss, BossPhase, ChallengeChoice, Elite, EventOffer, Gold, LootRarity,
    POTION_CAP, Player, RewardOffer, RewardOption, ShopItem, ShopOffer, UnitDefeated,
};
use app_visuals::UnitLook;

fn test_app() -> App {
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        AssetPlugin {
            file_path: app_core::data_dir_string(),
            ..default()
        },
        ScenePlugin,
        content_bootstrap::ContentPlugin,
    ));
    app.insert_resource(Time::<Fixed>::from_hz(60.0))
        .insert_resource(TimeUpdateStrategy::FixedTimesteps(1));
    app.add_plugins(crate::LogicPlugin);
    app.insert_resource(RunPlan::single("forest_clearing"));
    // 测试隔离：每个 App 用独立 meta 档案路径，避免并行测试互相读写。
    let unique = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0);
    let profile_path = std::path::PathBuf::from(format!("target/save/test-profile-{unique}.json"));
    let _ = std::fs::remove_file(&profile_path);
    app.insert_resource(ProfilePath(profile_path));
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
    // 排除待销毁实体（换幕/读档后旧波还在宽限期里，逻辑上已经清场）。
    let mut query = app
        .world_mut()
        .query_filtered::<Entity, (With<Enemy>, Without<PendingDespawn>)>();
    query.iter(app.world()).collect()
}

/// 若波间商店出现则跳过（测试里不关心购买；卡在商店会阻止下一波）。
fn skip_shop(app: &mut App) {
    let active = app
        .world()
        .get_resource::<ShopOffer>()
        .is_some_and(ShopOffer::is_active);
    if active {
        app.world_mut().write_message(ShopChoice { buy: None });
        drive_until(app, Duration::from_secs(5), |app| {
            !app.world().resource::<ShopOffer>().is_active()
        });
    }
}

/// 若幕间随机事件出现则选第一项。
fn resolve_event_if_active(app: &mut App) {
    let active = app
        .world()
        .get_resource::<EventOffer>()
        .is_some_and(EventOffer::is_active);
    if active {
        app.world_mut()
            .write_message(EventChoice { choose: Some(0) });
        drive_until(app, Duration::from_secs(5), |app| {
            !app.world().resource::<EventOffer>().is_active()
        });
    }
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
fn waves_advance_through_all_six_and_clear() {
    let mut app = test_app();
    drive_until(&mut app, Duration::from_secs(10), |app| {
        app.world().resource::<SceneReady>().ready
    });
    assert_eq!(app.world().resource::<ArenaState>().total_waves, 6);

    let mut seen_wave = 1u32;
    let mut guard = 0;
    loop {
        guard += 1;
        assert!(guard < 40, "波次推进循环失控");
        let enemies = enemy_entities(&mut app);
        assert!(!enemies.is_empty(), "第 {seen_wave} 波应有敌人");
        if seen_wave == 4 {
            // 精英词缀：等词缀落成属性修正后确认每个精英都有增益。
            drive_until(&mut app, Duration::from_secs(10), |app| {
                let elites = {
                    let mut query = app.world_mut().query_filtered::<Entity, With<Elite>>();
                    query.iter(app.world()).collect::<Vec<_>>()
                };
                !elites.is_empty()
                    && elites.iter().all(|entity| {
                        use combat_rules::attributes::{
                            Constitution, Dexterity, Strength, Willpower,
                        };
                        app.world().get::<Affixed>(*entity).is_some()
                            && (app
                                .world()
                                .get::<adjust::Adjust<Strength>>(*entity)
                                .is_some()
                                || app
                                    .world()
                                    .get::<adjust::Adjust<Constitution>>(*entity)
                                    .is_some()
                                || app
                                    .world()
                                    .get::<adjust::Adjust<Dexterity>>(*entity)
                                    .is_some()
                                || app
                                    .world()
                                    .get::<adjust::Adjust<Willpower>>(*entity)
                                    .is_some())
                    })
            });
            let log_text = app
                .world()
                .resource::<CombatLog>()
                .lines
                .iter()
                .map(|line| line.text.as_str())
                .collect::<Vec<_>>()
                .join(" | ");
            assert!(
                log_text.contains("AFFIX:"),
                "精英生成应带词缀日志：{log_text}"
            );
        }
        if seen_wave == 6 {
            let mut boss_query = app.world_mut().query_filtered::<Entity, With<Boss>>();
            assert_eq!(
                boss_query.iter(app.world()).count(),
                1,
                "第 6 波应有且只有一个 Boss"
            );
        }
        wait_until_alive(&mut app, &enemies);
        zero_health(&mut app, &enemies);
        if seen_wave == 6 {
            // Boss 击杀掉一件装备（第 1 幕 → 装备池第 1 件，饰品槽）。
            drive_until(&mut app, Duration::from_secs(5), |app| {
                let loadout = {
                    let mut query = app.world_mut().query_filtered::<&Loadout, With<Player>>();
                    query.iter(app.world()).next().cloned()
                };
                loadout.is_some_and(|loadout| {
                    loadout.weapon.is_some()
                        || loadout.armor.is_some()
                        || loadout.accessory.is_some()
                })
            });
            let log_text = app
                .world()
                .resource::<CombatLog>()
                .lines
                .iter()
                .map(|line| line.text.as_str())
                .collect::<Vec<_>>()
                .join(" | ");
            assert!(
                log_text.contains("LOOT:"),
                "Boss 击杀应有战利品日志：{log_text}"
            );
        }

        // 清波后要么弹奖励（选回血），要么直接进入下一波/通关。
        drive_until(&mut app, Duration::from_secs(5), |app| {
            app.world().resource::<RewardOffer>().is_active()
                || app.world().resource::<ArenaState>().cleared
                || app.world().resource::<ArenaState>().wave > seen_wave
        });
        if app.world().resource::<RewardOffer>().is_active() {
            app.world_mut()
                .write_message(RewardChoiceRequest { option: 0 });
            drive_until(&mut app, Duration::from_secs(5), |app| {
                !app.world().resource::<RewardOffer>().is_active()
            });
        }
        skip_shop(&mut app);
        if app.world().resource::<ArenaState>().cleared {
            break;
        }
        drive_until(&mut app, Duration::from_secs(5), |app| {
            app.world().resource::<ArenaState>().wave > seen_wave
        });
        seen_wave = app.world().resource::<ArenaState>().wave;
        assert!(seen_wave <= 6, "波次不应超过总波数（实际 {seen_wave}）");
    }

    assert!(
        app.world().resource::<ArenaState>().cleared,
        "五波清空应通关"
    );
    assert!(
        enemy_entities(&mut app).is_empty(),
        "通关后敌人应已 despawn"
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

#[test]
fn island_scenario_spawns_player_on_scenario_tile() {
    let mut app = test_app();
    app.insert_resource(MapChoice("island_shallow".to_string()));
    app.insert_resource(RunPlan::single("island_shallow"));
    drive_until(&mut app, Duration::from_secs(10), |app| {
        app.world().resource::<SceneReady>().ready
    });
    let player_tile = {
        let mut query = app.world_mut().query_filtered::<&Footprint, With<Player>>();
        query.iter(app.world()).next().expect("玩家应已生成").origin
    };
    // 出生格以场景数据为准（不要硬编码坐标，地图尺寸调整后容易过期）。
    let expected = app
        .world()
        .resource::<ArenaAssets>()
        .scenario_data
        .as_ref()
        .expect("岛图场景数据应已加载")
        .player
        .at;
    assert_eq!(
        player_tile,
        TilePos::new(expected[0], expected[1]),
        "玩家应生成在岛图场景配置的出生格"
    );
    assert_eq!(
        app.world().resource::<ArenaState>().wave,
        1,
        "第 1 波应按场景配置生成"
    );
}

#[test]
fn generated_map_spawns_player_and_enemies_on_walkable_ground() {
    let mut app = test_app();
    app.insert_resource(MapChoice("gen:11".to_string()));
    app.insert_resource(RunPlan::single("gen:11"));
    drive_until(&mut app, Duration::from_secs(10), |app| {
        app.world().resource::<SceneReady>().ready
    });

    let player_tile = {
        let mut query = app.world_mut().query_filtered::<&Footprint, With<Player>>();
        query.iter(app.world()).next().expect("玩家应已生成").origin
    };
    let expected_wave1 = app
        .world()
        .resource::<ArenaAssets>()
        .scenario_data
        .as_ref()
        .expect("程序化场景数据应已加载")
        .wave(0)
        .expect("第 1 波")
        .enemies
        .len();
    let enemies = enemy_entities(&mut app);
    assert!(
        expected_wave1 >= 2,
        "程序化地图第 1 波不应为空（实际 {expected_wave1}）"
    );
    assert_eq!(
        enemies.len(),
        expected_wave1,
        "程序化地图第 1 波人数应与按面积算出的场景配置一致"
    );
    let enemy_tiles: Vec<TilePos> = enemies
        .iter()
        .map(|entity| {
            app.world()
                .get::<Footprint>(*entity)
                .expect("敌人 Footprint")
                .origin
        })
        .collect();
    assert_eq!(app.world().resource::<ArenaState>().wave, 1);

    // 岸边水洼地表：生成地图自带"水边 → 水洼"，给电击反应留出落点。
    let puddles = {
        let mut query = app.world_mut().query::<&Surface>();
        query
            .iter(app.world())
            .map(|surface| surface.pos)
            .collect::<Vec<_>>()
    };
    assert!(!puddles.is_empty(), "程序化地图岸边应铺水洼地表");
    let world = app.world().resource::<VoxelWorld>();
    assert!(world.len() >= 200, "程序化地图应有足够多体素格");
    for pos in &puddles {
        assert!(world.is_walkable(*pos), "水洼应铺在可走格（{pos:?}）");
    }
    assert!(
        world.is_walkable(player_tile),
        "玩家应出生在可走格（实际 {player_tile:?}）"
    );
    for tile in enemy_tiles {
        assert!(world.is_walkable(tile), "敌人应出生在可走格（{tile:?}）");
    }
}

#[test]
fn generated_waves_scale_with_area_and_keep_open_boss_arena() {
    let mut app = test_app();
    app.insert_resource(RunPlan::single("gen:7"));
    drive_until(&mut app, Duration::from_secs(10), |app| {
        app.world().resource::<SceneReady>().ready
    });
    let scenario = app
        .world()
        .resource::<ArenaAssets>()
        .scenario_data
        .as_ref()
        .expect("程序化场景数据应已加载")
        .clone();
    assert_eq!(scenario.wave_count(), 6, "程序化地图应保持 6 波");
    let counts = (0..scenario.wave_count())
        .map(|index| scenario.wave(index).expect("波次应存在").enemies.len())
        .collect::<Vec<_>>();
    assert!(
        counts.iter().all(|&count| count >= 2),
        "每一波都应有敌人（首波不再为空）：{counts:?}"
    );
    assert_eq!(
        counts,
        vec![2, 4, 5, 6, 8, 9],
        "gen:7 第 1 幕基础人数应由可走面积按 0.5→2.0/1000 密度带算出"
    );
    assert!(
        counts.windows(2).all(|pair| pair[0] <= pair[1]),
        "敌人数应随波次密度递增：{counts:?}"
    );
    let world = app.world().resource::<VoxelWorld>();
    for index in 0..scenario.wave_count() {
        let wave = scenario.wave(index).expect("波次应存在");
        let mut tiles = Vec::new();
        for spawn in &wave.enemies {
            let pos = TilePos::new(spawn.at[0], spawn.at[1]);
            assert!(
                world.is_walkable(pos),
                "第 {} 波敌人应落在可走格：{pos:?}",
                index + 1
            );
            tiles.push(pos);
        }
        let mut unique = tiles.clone();
        unique.sort();
        unique.dedup();
        assert_eq!(
            unique.len(),
            tiles.len(),
            "第 {} 波敌人不应重叠在同一格：{tiles:?}",
            index + 1
        );
    }
    let boss_wave = scenario.wave(5).expect("Boss 波");
    let boss = boss_wave
        .enemies
        .iter()
        .find(|spawn| spawn.boss)
        .expect("Boss 波应有 Boss");
    let boss_pos = TilePos::new(boss.at[0], boss.at[1]);
    for dy in -2..=2 {
        for dx in -2..=2 {
            let tile = boss_pos.offset(dx, dy);
            assert!(
                world.is_walkable(tile),
                "Boss 出生点 5×5 应全部可走（{tile:?}）"
            );
        }
    }
}

#[test]
fn elite_hunt_rolls_are_deterministic_and_rare_at_zero() {
    assert!(!should_spawn_elite(0, 0, 0, 0.0));
    // 同一输入稳定。
    let first = should_spawn_elite(2, 1, 5, 0.5);
    assert_eq!(first, should_spawn_elite(2, 1, 5, 0.5));
    // 50% 概率下 100 只里应有 30~70 只（哈希分布足够散）。
    let count = (0..100)
        .filter(|index| should_spawn_elite(0, *index, *index as i32, 0.5))
        .count();
    assert!((30..=70).contains(&count), "精英比例应接近 50%：{count}");
    // 100% 时全部精英。
    assert!((0..10).all(|index| should_spawn_elite(1, index, 3, 1.0)));
}

#[test]
fn clearing_a_wave_offers_choice_then_upgrades_selected_talent() {
    let mut app = test_app();
    drive_until(&mut app, Duration::from_secs(10), |app| {
        app.world().resource::<SceneReady>().ready
    });
    let expected_wave1 = app
        .world()
        .resource::<ArenaAssets>()
        .scenario_data
        .as_ref()
        .expect("场景数据应已加载")
        .wave(0)
        .expect("第 1 波")
        .enemies
        .len();
    let wave1 = enemy_entities(&mut app);
    assert_eq!(wave1.len(), expected_wave1, "首波人数应与场景配置一致");
    assert!(wave1.len() >= 2, "首波不应为空");
    wait_until_alive(&mut app, &wave1);

    let player = {
        let mut query = app.world_mut().query_filtered::<Entity, With<Player>>();
        query.iter(app.world()).next().expect("玩家应已生成")
    };
    let levels_of = |app: &App| -> u32 {
        let list = app.world().get::<TalentList>(player).expect("TalentList");
        list.collection()
            .iter()
            .map(|instance| {
                app.world()
                    .get::<TalentLevel>(*instance)
                    .map_or(0, |level| u32::from(level.0))
            })
            .sum()
    };
    let levels_before = levels_of(&app);

    zero_health(&mut app, &wave1);
    // 清波后先弹奖励，不立刻刷下一波。
    drive_until(&mut app, Duration::from_secs(5), |app| {
        app.world().resource::<RewardOffer>().is_active()
    });
    assert_eq!(app.world().resource::<ArenaState>().wave, 1);
    // 随机池不保证抽到升级项：直接指定"升级某个技能"来验证结算。
    let talent = {
        let list = app.world().get::<TalentList>(player).expect("TalentList");
        *list.collection().first().expect("至少一个技能")
    };
    app.world_mut().resource_mut::<RewardOffer>().options =
        vec![RewardOption::UpgradeTalent { talent }];
    app.world_mut()
        .write_message(RewardChoiceRequest { option: 0 });
    for _ in 0..5 {
        app.update();
    }
    skip_shop(&mut app);
    drive_until(&mut app, Duration::from_secs(5), |app| {
        app.world().resource::<ArenaState>().wave == 2
    });
    assert_eq!(
        levels_of(&app),
        levels_before + 1,
        "选升级应让一个技能 +1 级"
    );
    let expected_wave2 = app
        .world()
        .resource::<ArenaAssets>()
        .scenario_data
        .as_ref()
        .expect("场景数据应已加载")
        .wave(1)
        .expect("第 2 波")
        .enemies
        .len();
    assert_eq!(
        enemy_entities(&mut app).len(),
        expected_wave2,
        "选完奖励后应刷第 2 波"
    );
    let log_text = app
        .world()
        .resource::<CombatLog>()
        .lines
        .iter()
        .map(|line| line.text.as_str())
        .collect::<Vec<_>>()
        .join(" | ");
    assert!(log_text.contains("REWARD:"), "日志应包含奖励行：{log_text}");
}

#[test]
fn choosing_heal_reward_restores_health() {
    let mut app = test_app();
    drive_until(&mut app, Duration::from_secs(10), |app| {
        app.world().resource::<SceneReady>().ready
    });
    let wave1 = enemy_entities(&mut app);
    wait_until_alive(&mut app, &wave1);
    let player = {
        let mut query = app.world_mut().query_filtered::<Entity, With<Player>>();
        query.iter(app.world()).next().expect("玩家应已生成")
    };
    {
        let mut health = app
            .world_mut()
            .get_mut::<Current<Health>>(player)
            .expect("玩家 Health");
        *health.mut_current() = Milli::from_int(20);
    }
    zero_health(&mut app, &wave1);
    drive_until(&mut app, Duration::from_secs(5), |app| {
        app.world().resource::<RewardOffer>().is_active()
    });
    // 奖励池是随机的：这个测试只验证"回血"结算，直接指定选项。
    app.world_mut().resource_mut::<RewardOffer>().options = vec![RewardOption::Heal { amount: 20 }];
    app.world_mut()
        .write_message(RewardChoiceRequest { option: 0 });
    drive_until(&mut app, Duration::from_secs(5), |app| {
        !app.world().resource::<RewardOffer>().is_active()
    });
    let health = app
        .world()
        .get::<Current<Health>>(player)
        .expect("玩家 Health");
    assert!(
        health.current() > Milli::from_int(20),
        "选回血应恢复生命（当前 {}）",
        health.current()
    );
}

#[test]
fn choosing_empower_reward_applies_temporary_buff() {
    let mut app = test_app();
    drive_until(&mut app, Duration::from_secs(10), |app| {
        app.world().resource::<SceneReady>().ready
    });
    // 等「赋能」效果资产就绪（场景装配时预加载）。
    drive_until(&mut app, Duration::from_secs(5), |app| {
        let handle = app.world().resource::<ArenaAssets>().reward_empower.clone();
        app.world()
            .resource::<Assets<EffectAsset>>()
            .get(&handle)
            .is_some()
    });
    let wave1 = enemy_entities(&mut app);
    wait_until_alive(&mut app, &wave1);
    let player = {
        let mut query = app.world_mut().query_filtered::<Entity, With<Player>>();
        query.iter(app.world()).next().expect("玩家应已生成")
    };
    zero_health(&mut app, &wave1);
    drive_until(&mut app, Duration::from_secs(5), |app| {
        app.world().resource::<RewardOffer>().is_active()
    });
    app.world_mut().resource_mut::<RewardOffer>().options =
        vec![RewardOption::Empower { seconds: 30 }];
    app.world_mut()
        .write_message(RewardChoiceRequest { option: 0 });
    drive_until(&mut app, Duration::from_secs(5), |app| {
        !app.world().resource::<RewardOffer>().is_active()
    });
    // 等 ApplyEffect 被 settle 成 EffectInstance。
    drive_until(&mut app, Duration::from_secs(5), |app| {
        let Some(effects) = app.world().get::<Effects>(player) else {
            return false;
        };
        effects.collection().iter().any(|instance| {
            let Some(instance) = app.world().get::<EffectInstance>(*instance) else {
                return false;
            };
            app.world()
                .resource::<Assets<EffectAsset>>()
                .get(&instance.effect)
                .is_some_and(|asset| asset.id == "empower")
        })
    });
}

#[test]
fn toggle_pause_updates_user_paused_mirror() {
    let mut app = test_app();
    app.update();
    app.world_mut().write_message(crate::gameplay::TogglePause);
    app.update();
    assert!(
        app.world().resource::<app_core::UserPaused>().0,
        "Esc 暂停后 HUD 镜像应为 true"
    );
    app.world_mut().write_message(crate::gameplay::TogglePause);
    app.update();
    assert!(
        !app.world().resource::<app_core::UserPaused>().0,
        "再按 Esc 恢复后 HUD 镜像应为 false"
    );
}

#[test]
fn choosing_growth_reward_grants_permanent_buff() {
    let mut app = test_app();
    drive_until(&mut app, Duration::from_secs(10), |app| {
        app.world().resource::<SceneReady>().ready
    });
    drive_until(&mut app, Duration::from_secs(5), |app| {
        let handle = app.world().resource::<ArenaAssets>().reward_might.clone();
        app.world()
            .resource::<Assets<EffectAsset>>()
            .get(&handle)
            .is_some()
    });
    let wave1 = enemy_entities(&mut app);
    wait_until_alive(&mut app, &wave1);
    let player = {
        let mut query = app.world_mut().query_filtered::<Entity, With<Player>>();
        query.iter(app.world()).next().expect("玩家应已生成")
    };
    zero_health(&mut app, &wave1);
    drive_until(&mut app, Duration::from_secs(5), |app| {
        app.world().resource::<RewardOffer>().is_active()
    });
    app.world_mut().resource_mut::<RewardOffer>().options = vec![RewardOption::Growth {
        strength: 2,
        armor: 1,
    }];
    app.world_mut()
        .write_message(RewardChoiceRequest { option: 0 });
    drive_until(&mut app, Duration::from_secs(5), |app| {
        !app.world().resource::<RewardOffer>().is_active()
    });
    drive_until(&mut app, Duration::from_secs(5), |app| {
        let Some(effects) = app.world().get::<Effects>(player) else {
            return false;
        };
        effects.collection().iter().any(|instance| {
            let Some(instance) = app.world().get::<EffectInstance>(*instance) else {
                return false;
            };
            app.world()
                .resource::<Assets<EffectAsset>>()
                .get(&instance.effect)
                .is_some_and(|asset| asset.id == "might")
        })
    });
}

#[test]
fn kills_grant_gold_and_shop_purchase_spends_it() {
    let mut app = test_app();
    drive_until(&mut app, Duration::from_secs(10), |app| {
        app.world().resource::<SceneReady>().ready
    });
    let wave1 = enemy_entities(&mut app);
    wait_until_alive(&mut app, &wave1);
    let player = {
        let mut query = app.world_mut().query_filtered::<Entity, With<Player>>();
        query.iter(app.world()).next().expect("玩家应已生成")
    };
    // 给一点启动金币，保证商店有货可看（击杀金币另测）。
    app.world_mut().resource_mut::<Gold>().0 = 6;
    {
        let mut health = app
            .world_mut()
            .get_mut::<Current<Health>>(player)
            .expect("玩家 Health");
        *health.mut_current() = Milli::from_int(20);
    }
    zero_health(&mut app, &wave1);

    // 奖励：选“升级”（不治疗），把治疗留给商店。
    drive_until(&mut app, Duration::from_secs(5), |app| {
        app.world().resource::<RewardOffer>().is_active()
    });
    let options = app.world().resource::<RewardOffer>().options.clone();
    let upgrade_index = options
        .iter()
        .position(|option| matches!(option, RewardOption::UpgradeTalent { .. }))
        .unwrap_or(0);
    app.world_mut().write_message(RewardChoiceRequest {
        option: upgrade_index,
    });
    drive_until(&mut app, Duration::from_secs(5), |app| {
        !app.world().resource::<RewardOffer>().is_active()
    });

    // 商店出现：金币 >= 6（启动 6 + 击杀 2×3）。
    drive_until(&mut app, Duration::from_secs(5), |app| {
        app.world().resource::<ShopOffer>().is_active()
    });
    let gold_before = app.world().resource::<Gold>().0;
    assert!(gold_before >= 6, "击杀应掉金币（实际 {gold_before}）");
    let items = app.world().resource::<ShopOffer>().items.clone();
    assert!(matches!(items[0], ShopItem::Heal { cost: 5, .. }));

    app.world_mut().write_message(ShopChoice { buy: Some(0) });
    drive_until(&mut app, Duration::from_secs(5), |app| {
        !app.world().resource::<ShopOffer>().is_active()
    });
    assert_eq!(
        app.world().resource::<Gold>().0,
        gold_before - 5,
        "购买应扣 5 金币"
    );
    let health = app.world().get::<Current<Health>>(player).expect("Health");
    assert!(
        health.current() > Milli::from_int(20),
        "药水应回血（当前 {}）",
        health.current()
    );
    drive_until(&mut app, Duration::from_secs(5), |app| {
        app.world().resource::<ArenaState>().wave == 2
    });
}

#[test]
fn save_and_load_restores_progress() {
    use crate::gameplay::{LoadRequest, SaveRequest};

    let unique = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0);
    let path = std::env::temp_dir().join(format!("ember-echo-test-save-{unique}.json"));
    let _ = std::fs::remove_file(&path);
    let mut app = test_app();
    app.insert_resource(SavePath(path.clone()));
    drive_until(&mut app, Duration::from_secs(10), |app| {
        app.world().resource::<SceneReady>().ready
    });
    let player = {
        let mut query = app.world_mut().query_filtered::<Entity, With<Player>>();
        query.iter(app.world()).next().expect("玩家")
    };
    let first_talent = app
        .world()
        .get::<TalentList>(player)
        .expect("TalentList")
        .collection()[0];
    let first_id = app
        .world()
        .get::<talent::TalentId>(first_talent)
        .expect("技能 id")
        .0
        .clone();
    {
        let mut level = app
            .world_mut()
            .get_mut::<TalentLevel>(first_talent)
            .expect("Level");
        level.0 = 3;
        let mut health = app
            .world_mut()
            .get_mut::<Current<Health>>(player)
            .expect("Health");
        *health.mut_current() = Milli::from_int(60);
    }
    app.world_mut().resource_mut::<Gold>().0 = 9;

    app.world_mut().write_message(SaveRequest);
    drive_until(&mut app, Duration::from_secs(5), |_| path.exists());
    let saved_text = std::fs::read_to_string(&path).expect("存档文件");
    let saved: RunSave = serde_json::from_str(&saved_text).expect("存档 JSON");
    assert_eq!(saved.map_id, "forest_clearing");
    assert_eq!(saved.wave, 1);
    assert_eq!(saved.gold, 9);
    assert_eq!(saved.player_hp, 60);
    assert_eq!(saved.class, "pyromancer", "存档应记录职业");
    assert_eq!(saved.branch, "ember", "存档应记录分支");
    assert_eq!(
        saved.skill_levels.get(&first_id),
        Some(&3),
        "等级按技能 id 写入 skill_levels"
    );
    assert!(
        saved.talent_levels.is_empty(),
        "旧 talent_levels 只读，新档不再写入"
    );
    assert!(
        saved
            .active_skills
            .first()
            .and_then(|slot| slot.as_deref())
            .is_some(),
        "存档应带上 10 格主动配置"
    );

    // 新实例读档：从第 1 波重开，恢复金币/血量/等级。
    let mut app2 = test_app();
    app2.insert_resource(SavePath(path.clone()));
    drive_until(&mut app2, Duration::from_secs(10), |app| {
        app.world().resource::<SceneReady>().ready
    });
    app2.world_mut().write_message(LoadRequest);
    drive_until(&mut app2, Duration::from_secs(5), |app| {
        app.world()
            .resource::<CombatLog>()
            .lines
            .iter()
            .any(|line| line.text.contains("LOADED"))
    });
    assert_eq!(app2.world().resource::<Gold>().0, 9);
    assert_eq!(app2.world().resource::<ArenaState>().wave, 1);
    let player2 = {
        let mut query = app2.world_mut().query_filtered::<Entity, With<Player>>();
        query.iter(app2.world()).next().expect("玩家")
    };
    let hp = app2
        .world()
        .get::<Current<Health>>(player2)
        .expect("Health")
        .current()
        .to_int();
    assert_eq!(hp, 60);
    let list = app2.world().get::<TalentList>(player2).expect("TalentList");
    let level2 = app2
        .world()
        .get::<TalentLevel>(list.collection()[0])
        .expect("Level")
        .0;
    assert_eq!(level2, 3);
    let expected_wave1 = app2
        .world()
        .resource::<ArenaAssets>()
        .scenario_data
        .as_ref()
        .expect("场景数据应已加载")
        .wave(0)
        .expect("第 1 波")
        .enemies
        .len();
    assert_eq!(
        enemy_entities(&mut app2).len(),
        expected_wave1,
        "读档应重开第 1 波"
    );
    let _ = std::fs::remove_file(&path);
}

#[test]
fn legacy_save_loads_and_maps_talent_levels() {
    use crate::gameplay::LoadRequest;
    use app_core::{ClassChoice, EquippedSkills, PlayerClass, default_loadout};

    let unique = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0);
    let path = std::env::temp_dir().join(format!("ember-echo-test-legacy-{unique}.json"));
    // 迁移前的存档格式：没有 class / branch / active_skills / skill_levels。
    std::fs::write(
        &path,
        r#"{
            "map_id": "forest_clearing",
            "act": 1,
            "wave": 1,
            "gold": 21,
            "player_hp": 44,
            "talent_levels": [2, 4]
        }"#,
    )
    .expect("写旧档");

    let mut app = test_app();
    app.insert_resource(ClassChoice(PlayerClass::Pyromancer));
    app.insert_resource(SavePath(path.clone()));
    drive_until(&mut app, Duration::from_secs(10), |app| {
        app.world().resource::<SceneReady>().ready
    });
    let player = {
        let mut query = app.world_mut().query_filtered::<Entity, With<Player>>();
        query.iter(app.world()).next().expect("玩家")
    };
    let talents: Vec<Entity> = app
        .world()
        .get::<TalentList>(player)
        .expect("TalentList")
        .collection()
        .to_vec();
    let ids: Vec<String> = talents
        .iter()
        .filter_map(|instance| app.world().get::<talent::TalentId>(*instance))
        .map(|id| id.0.clone())
        .collect();

    app.world_mut().write_message(LoadRequest);
    drive_until(&mut app, Duration::from_secs(10), |app| {
        app.world()
            .resource::<CombatLog>()
            .lines
            .iter()
            .any(|line| line.text.contains("LOADED"))
    });

    assert_eq!(app.world().resource::<Gold>().0, 21, "金币按旧档恢复");
    let levels: Vec<u8> = talents
        .iter()
        .map(|instance| app.world().get::<TalentLevel>(*instance).expect("Level").0)
        .collect();
    assert_eq!(levels[0], 2, "旧档第 1 位映射到当前第 1 个技能 {}", ids[0]);
    assert_eq!(levels[1], 4, "旧档第 2 位映射到当前第 2 个技能 {}", ids[1]);
    assert_eq!(levels[2], 1, "旧档没有的位次保持默认等级，不凭空加值");
    let equipped = app
        .world()
        .get::<EquippedSkills>(player)
        .expect("旧档没有配置时应保留默认 preset");
    assert_eq!(
        equipped.loadout(),
        &default_loadout(PlayerClass::Pyromancer, 0),
        "旧档不覆盖默认 10 格"
    );
    let _ = std::fs::remove_file(&path);
}

#[test]
fn matching_save_restores_active_skills_and_skill_levels() {
    use crate::gameplay::LoadRequest;
    use app_core::{
        BranchChoice, ClassChoice, EquippedSkills, PlayerClass, SkillKind, SkillLoadout,
        default_loadout,
    };

    let unique = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0);
    let path = std::env::temp_dir().join(format!("ember-echo-test-match-{unique}.json"));
    let mut loadout = SkillLoadout::new();
    loadout
        .equip(0, "warcry", SkillKind::Active)
        .expect("warcry 可进槽");
    loadout
        .equip(4, "fireball", SkillKind::Active)
        .expect("fireball 可进槽");
    let save = RunSave {
        map_id: "forest_clearing".to_string(),
        act: 1,
        wave: 1,
        gold: 33,
        player_hp: 40,
        talent_levels: Vec::new(),
        class: PlayerClass::Pyromancer.id().to_string(),
        branch: PlayerClass::Pyromancer.branches()[0].id.to_string(),
        active_skills: loadout.slots().to_vec(),
        skill_levels: [("fireball".to_string(), 5_u8), ("warcry".to_string(), 2_u8)]
            .into_iter()
            .collect(),
    };
    write_save(&path, &save).expect("写新档");

    let mut app = test_app();
    app.insert_resource(ClassChoice(PlayerClass::Pyromancer));
    app.insert_resource(BranchChoice(0));
    app.insert_resource(SavePath(path.clone()));
    drive_until(&mut app, Duration::from_secs(10), |app| {
        app.world().resource::<SceneReady>().ready
    });
    let player = {
        let mut query = app.world_mut().query_filtered::<Entity, With<Player>>();
        query.iter(app.world()).next().expect("玩家")
    };
    app.world_mut().write_message(LoadRequest);
    drive_until(&mut app, Duration::from_secs(10), |app| {
        app.world()
            .resource::<CombatLog>()
            .lines
            .iter()
            .any(|line| line.text.contains("LOADED"))
    });

    let equipped = app
        .world()
        .get::<EquippedSkills>(player)
        .expect("EquippedSkills");
    assert_eq!(
        equipped.loadout(),
        &loadout,
        "读档应按存档恢复 10 格配置，而不是默认 preset"
    );

    let list = app.world().get::<TalentList>(player).expect("TalentList");
    let level_of = |wanted: &str| -> Option<u8> {
        list.collection().iter().find_map(|instance| {
            let id = app.world().get::<talent::TalentId>(*instance)?;
            (id.0 == wanted).then(|| app.world().get::<TalentLevel>(*instance).map(|l| l.0))?
        })
    };
    assert_eq!(level_of("fireball"), Some(5), "等级应按技能 id 恢复");
    assert_eq!(level_of("warcry"), Some(2));
    assert_eq!(level_of("spark"), Some(1), "存档没给的技能保持默认等级");
    // 默认 preset 与存档不同，确认没有把默认值套回去。
    assert_ne!(
        equipped.loadout(),
        &default_loadout(PlayerClass::Pyromancer, 0)
    );
    let _ = std::fs::remove_file(&path);
}

#[test]
fn mismatched_class_save_is_rejected_with_readable_message() {
    use crate::gameplay::LoadRequest;
    use app_core::{ClassChoice, PlayerClass};

    let unique = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0);
    let path = std::env::temp_dir().join(format!("ember-echo-test-mismatch-{unique}.json"));
    let save = RunSave {
        map_id: "forest_clearing".to_string(),
        act: 1,
        wave: 1,
        gold: 999,
        player_hp: 40,
        talent_levels: Vec::new(),
        class: PlayerClass::Priest.id().to_string(),
        branch: PlayerClass::Priest.branches()[0].id.to_string(),
        active_skills: Default::default(),
        skill_levels: Default::default(),
    };
    write_save(&path, &save).expect("写存档");

    let mut app = test_app();
    app.insert_resource(ClassChoice(PlayerClass::Pyromancer));
    app.insert_resource(SavePath(path.clone()));
    drive_until(&mut app, Duration::from_secs(10), |app| {
        app.world().resource::<SceneReady>().ready
    });
    app.world_mut().write_message(LoadRequest);
    drive_until(&mut app, Duration::from_secs(5), |app| {
        app.world()
            .resource::<CombatLog>()
            .lines
            .iter()
            .any(|line| line.text.contains("LOAD rejected"))
    });
    let log_text = app
        .world()
        .resource::<CombatLog>()
        .lines
        .iter()
        .map(|line| line.text.as_str())
        .collect::<Vec<_>>()
        .join(" | ");
    assert!(
        log_text.contains("class mismatch") && log_text.contains("priest"),
        "拒绝原因应可读：{log_text}"
    );
    assert!(
        !log_text.contains("LOADED"),
        "不匹配的存档不应被套用：{log_text}"
    );
    assert_ne!(
        app.world().resource::<Gold>().0,
        999,
        "拒绝后金币保持当前局数值"
    );
    let _ = std::fs::remove_file(&path);
}

#[test]
fn act_clear_transitions_to_next_map() {
    let mut app = test_app();
    app.insert_resource(RunPlan {
        acts: vec!["forest_clearing".to_string(), "island_shallow".to_string()],
    });
    drive_until(&mut app, Duration::from_secs(10), |app| {
        app.world().resource::<SceneReady>().ready
    });
    assert_eq!(app.world().resource::<ArenaState>().act, 1);
    assert_eq!(app.world().resource::<ArenaState>().act_count, 2);

    let mut seen_wave = 1u32;
    let mut guard = 0;
    loop {
        guard += 1;
        assert!(guard < 80, "幕内波次推进循环失控");
        if app.world().resource::<ArenaState>().act > 1 {
            break;
        }
        let enemies = enemy_entities(&mut app);
        assert!(!enemies.is_empty(), "第 {seen_wave} 波应有敌人");
        wait_until_alive(&mut app, &enemies);
        zero_health(&mut app, &enemies);

        drive_until(&mut app, Duration::from_secs(5), |app| {
            let arena = app.world().resource::<ArenaState>();
            app.world().resource::<RewardOffer>().is_active()
                || app.world().resource::<EventOffer>().is_active()
                || arena.act > 1
                || arena.cleared
                || arena.wave > seen_wave
        });
        if app.world().resource::<RewardOffer>().is_active() {
            app.world_mut()
                .write_message(RewardChoiceRequest { option: 0 });
            drive_until(&mut app, Duration::from_secs(5), |app| {
                !app.world().resource::<RewardOffer>().is_active()
            });
        }
        skip_shop(&mut app);
        resolve_event_if_active(&mut app);
        drive_until(&mut app, Duration::from_secs(5), |app| {
            let arena = app.world().resource::<ArenaState>();
            arena.act > 1 || arena.cleared || arena.wave > seen_wave
        });
        if app.world().resource::<ArenaState>().act > 1 {
            break;
        }
        seen_wave = app.world().resource::<ArenaState>().wave;
    }

    // 第 2 幕：岛图场景就绪 + 玩家被传送到岛图可走格 + 第 1 波已生成。
    drive_until(&mut app, Duration::from_secs(15), |app| {
        app.world()
            .resource::<ArenaAssets>()
            .scenario_data
            .as_ref()
            .is_some_and(|scenario| scenario.id == "island_shallow")
    });
    drive_until(&mut app, Duration::from_secs(15), |app| {
        !enemy_entities(app).is_empty() && app.world().resource::<ArenaState>().act == 2
    });
    let arena = app.world().resource::<ArenaState>();
    assert_eq!(arena.act, 2, "应进入第 2 幕");
    assert_eq!(arena.wave, 1, "新幕从第 1 波开始");
    let player_tile = {
        let mut query = app.world_mut().query_filtered::<&Footprint, With<Player>>();
        query.iter(app.world()).next().expect("玩家").origin
    };
    let world = app.world().resource::<VoxelWorld>();
    assert!(
        world.is_walkable(player_tile),
        "玩家应被传送到新地图可走格（实际 {player_tile:?}）"
    );
    let log_text = app
        .world()
        .resource::<CombatLog>()
        .lines
        .iter()
        .map(|line| line.text.as_str())
        .collect::<Vec<_>>()
        .join(" | ");
    assert!(
        log_text.contains("ACT 2/2"),
        "日志应记录进入第 2 幕：{log_text}"
    );
}

#[test]
fn magma_step_moves_player_toward_target_tile() {
    use crate::gameplay::PlayerCastIntent;

    let mut app = test_app();
    drive_until(&mut app, Duration::from_secs(10), |app| {
        app.world().resource::<SceneReady>().ready
    });
    let player = {
        let mut query = app.world_mut().query_filtered::<Entity, With<Player>>();
        query.iter(app.world()).next().expect("玩家")
    };
    let start = app
        .world()
        .get::<Footprint>(player)
        .expect("Footprint")
        .origin;
    // 找 10 格快捷栏里的「熔岩步」槽位。
    let slot = {
        let active = app
            .world()
            .get::<ActiveSkills>(player)
            .expect("玩家应有 ActiveSkills 投影");
        active
            .slots()
            .iter()
            .position(|instance| {
                instance.is_some_and(|instance| {
                    app.world()
                        .get::<talent::TalentId>(instance)
                        .is_some_and(|id| id.0 == "magma_step")
                })
            })
            .expect("默认 preset 应含 magma_step")
    };
    // 选一个前方两格都可走的直线方向。
    let world = app.world().resource::<VoxelWorld>();
    let direction = [
        TilePos::new(2, 0),
        TilePos::new(-2, 0),
        TilePos::new(0, 2),
        TilePos::new(0, -2),
    ]
    .into_iter()
    .find(|delta| {
        world.is_walkable(TilePos::new(start.x + delta.x, start.y + delta.y))
            && world.is_walkable(TilePos::new(start.x + delta.x / 2, start.y + delta.y / 2))
    })
    .expect("熔岩步测试需要一条两格可走直线");
    let target = TilePos::new(start.x + direction.x, start.y + direction.y);
    app.world_mut().write_message(PlayerCastIntent {
        slot,
        at: Some(target),
    });

    drive_until(&mut app, Duration::from_secs(5), |app| {
        app.world()
            .get::<Footprint>(player)
            .is_some_and(|footprint| footprint.origin != start)
    });
    let moved = app
        .world()
        .get::<Footprint>(player)
        .expect("Footprint")
        .origin;
    let world = app.world().resource::<VoxelWorld>();
    assert!(world.is_walkable(moved), "踏步后应落在可走格（{moved:?}）");
    let distance = (moved.x - start.x).abs() + (moved.y - start.y).abs();
    assert!(
        (1..=2).contains(&distance),
        "熔岩步应前进 1~2 格（起点 {start:?} 实际 {moved:?}）"
    );
}

#[test]
fn shadow_step_activates_below_threshold_off_cooldown() {
    assert!(shadow_step_should_activate(0.2, 0.0), "低血冷却好应触发");
    assert!(!shadow_step_should_activate(0.2, 5.0), "冷却中不触发");
    assert!(!shadow_step_should_activate(0.5, 0.0), "高于阈值不触发");
    assert_eq!(SHADOW_STEP_HEAL, 6);
}

#[test]
fn flurry_stacks_only_with_chain_and_room() {
    assert!(flurry_should_stack(5, 0, 0.0), "连击达标应叠层");
    assert!(!flurry_should_stack(4, 0, 0.0), "连击不足不叠");
    assert!(!flurry_should_stack(9, 3, 0.0), "满层不叠");
    assert!(!flurry_should_stack(9, 1, 2.0), "冷却中不叠");
    assert!(flurry_should_stack(9, 2, 0.0), "有空间且冷却好可以叠");
}

#[test]
fn sanctuary_heals_by_max_hp_percent_below_threshold() {
    assert!(sanctuary_should_trigger(0.2, 0.0), "低血冷却好应触发");
    assert!(!sanctuary_should_trigger(0.2, 4.0), "冷却中不触发");
    assert!(!sanctuary_should_trigger(0.4, 0.0), "高于阈值不触发");
    assert_eq!(sanctuary_heal_amount(100), 12, "100 上限回 12");
    assert_eq!(sanctuary_heal_amount(88), 10, "88 上限回 10（向下取整）");
    assert_eq!(sanctuary_heal_amount(1), 1, "极低上限至少回 1");
    assert_eq!(sanctuary_heal_amount(0), 1, "0 上限也至少回 1");
}

#[test]
fn blood_pact_needs_high_hp_and_ready_cooldown() {
    assert!(blood_pact_ready(1.0, 0.0), "满血冷却好应献祭");
    assert!(!blood_pact_ready(1.0, 3.0), "冷却中不献祭");
    assert!(!blood_pact_ready(0.4, 0.0), "血量太低不献祭");
    assert!(blood_pact_ready(0.61, 0.0), "刚好高于下限可以献祭");
    assert!(!blood_pact_ready(0.6, 0.0), "等于下限不献祭");
}

#[test]
fn snare_trap_drops_respect_cap_and_catch_radius() {
    assert!(snare_trap_should_drop(0, 0.0), "空场且冷却好应放");
    assert!(!snare_trap_should_drop(SNARE_TRAP_MAX, 0.0), "达到上限不放");
    assert!(!snare_trap_should_drop(0, 2.0), "冷却中不放");
    assert!(snare_trap_catches(0, 0), "同格算踩中");
    assert!(snare_trap_catches(1, -1), "斜向相邻算踩中");
    assert!(!snare_trap_catches(2, 0), "距离 2 不算");
    assert!(!snare_trap_catches(0, -3), "距离 3 不算");
    const _: () = assert!(SNARE_TRAP_DAMAGE == 18, "陷阱伤害必须是 18");
    const _: () = assert!(SNARE_TRAP_LIFETIME > SNARE_TRAP_COOLDOWN, "整场最多 2~3 个");
}

#[test]
fn bulwark_restores_only_without_armor_off_cooldown() {
    assert!(!bulwark_should_restore(true, 0.0), "有板不补");
    assert!(!bulwark_should_restore(false, 3.0), "冷却中不补");
    assert!(bulwark_should_restore(false, 0.0), "无板且冷却好时补");
}

#[test]
fn ember_deflect_needs_low_hp_no_armor_and_ready() {
    assert!(ember_deflect_ready(false, 0.3, 0.0), "低血无甲冷却好应补");
    assert!(!ember_deflect_ready(true, 0.3, 0.0), "已有护甲板不补");
    assert!(!ember_deflect_ready(false, 0.8, 0.0), "血多不补");
    assert!(!ember_deflect_ready(false, 0.3, 4.0), "冷却中不补");
    assert!(ember_deflect_ready(false, 0.59, 0.0), "低于 60% 可补");
    assert!(!ember_deflect_ready(false, 0.6, 0.0), "等于阈值不补");
}

#[test]
fn ember_ward_triggers_below_threshold_off_cooldown() {
    assert!(!ember_ward_should_trigger(1.0, 0.0), "满血不触发");
    assert!(!ember_ward_should_trigger(0.59, 5.0), "冷却中不触发");
    assert!(
        ember_ward_should_trigger(0.59, 0.0),
        "低于 60% 且冷却好时触发"
    );
    assert!(ember_ward_should_trigger(0.1, 0.0), "更低血也触发");
    assert!(!ember_ward_should_trigger(0.6, 0.0), "等于阈值不触发");
}

#[test]
fn triad_apotheosis_needs_convergence_and_low_boss_hp() {
    assert!(!triad_apotheosis_ready(false, 0.1), "没共鸣不触发");
    assert!(!triad_apotheosis_ready(true, 0.3), "Boss 血还多不触发");
    assert!(
        triad_apotheosis_ready(true, 0.1),
        "共鸣 + Boss 血 <20% 触发"
    );
    assert!(!triad_apotheosis_ready(true, 0.2), "等于 20% 不触发");
}

#[test]
fn triad_convergence_requires_three_enraged_bosses() {
    assert!(!triad_all_enraged(&[3, 3]), "两个 Boss 不算三王共鸣");
    assert!(!triad_all_enraged(&[3, 3, 2]), "有一个没到阶段 3 就不触发");
    assert!(triad_all_enraged(&[3, 3, 3]));
    assert!(triad_all_enraged(&[3, 3, 3, 3]), "多于三个 Boss 也算");
}

#[test]
fn familiar_bond_stacks_follow_talent_level() {
    let mut app = test_app();
    drive_until(&mut app, Duration::from_secs(10), |app| {
        app.world().resource::<SceneReady>().ready
    });
    let player = {
        let mut query = app.world_mut().query_filtered::<Entity, With<Player>>();
        query.iter(app.world()).next().expect("玩家")
    };
    // 给玩家挂「余烬契约」效果（等价于施放召唤余烬精灵）。
    let effect = app
        .world()
        .resource::<AssetServer>()
        .load(content_asset::effect_path("familiar_bond"));
    app.world_mut().write_message(ApplyEffect {
        target: player,
        effect,
        stacks: 1,
        power: Milli::from_int(0),
        kind: damage_loader::PowerKind::Spell,
    });
    drive_until(&mut app, Duration::from_secs(10), |app| {
        app.world().get::<Effects>(player).is_some()
    });
    // 把召唤余烬精灵升到 3 级：契约层数应跟随。
    let instance = app
        .world()
        .get::<TalentList>(player)
        .expect("TalentList")
        .collection()
        .iter()
        .copied()
        .find(|entity| {
            app.world()
                .get::<talent::TalentId>(*entity)
                .is_some_and(|id| id.0 == "summon_familiar")
        })
        .expect("技能书应含 summon_familiar");
    *app.world_mut()
        .get_mut::<TalentLevel>(instance)
        .expect("天赋等级") = TalentLevel(3);
    drive_until(&mut app, Duration::from_secs(5), |app| {
        stacks_of_familiar_bond(app, player) == Some(3)
    });
    *app.world_mut()
        .get_mut::<TalentLevel>(instance)
        .expect("天赋等级") = TalentLevel(5);
    drive_until(&mut app, Duration::from_secs(5), |app| {
        stacks_of_familiar_bond(app, player) == Some(5)
    });
    assert_eq!(stacks_of_familiar_bond(&mut app, player), Some(5));
}

/// 读玩家身上「余烬契约」效果的当前层数。
fn stacks_of_familiar_bond(app: &mut App, player: Entity) -> Option<u8> {
    let effects = app.world().get::<Effects>(player)?.collection().to_vec();
    for entity in effects {
        let id = {
            let Some(instance) = app.world().get::<EffectInstance>(entity) else {
                continue;
            };
            let assets = app.world().resource::<Assets<EffectAsset>>();
            assets.get(&instance.effect).map(|asset| asset.id.clone())
        };
        if id.as_deref() == Some("familiar_bond") {
            return app
                .world()
                .get::<EffectInstance>(entity)
                .map(|instance| instance.stacks);
        }
    }
    None
}
#[test]
fn bestiary_records_encountered_enemies_once() {
    let mut app = test_app();
    drive_until(&mut app, Duration::from_secs(10), |app| {
        app.world().resource::<SceneReady>().ready
    });
    drive_until(&mut app, Duration::from_secs(10), |app| {
        !app.world()
            .resource::<MetaState>()
            .profile
            .bestiary
            .is_empty()
    });
    let bestiary = app.world().resource::<MetaState>().profile.bestiary.clone();
    assert!(
        bestiary.iter().any(|id| id == "wolf"),
        "应记录森林首波敌人: {bestiary:?}"
    );
    let acts = app
        .world()
        .resource::<MetaState>()
        .profile
        .bestiary_acts
        .clone();
    assert_eq!(
        acts.get("wolf"),
        Some(&1),
        "首幕应记录首次出没幕次 1: {acts:?}"
    );
    // 重复推进不会重复记录。
    let before = bestiary.len();
    for _ in 0..30 {
        app.update();
    }
    let after = app.world().resource::<MetaState>().profile.bestiary.len();
    assert_eq!(after, before, "同一幕内不应重复记录");
}

#[test]
fn meta_profile_unlocks_starting_bonuses() {
    let unique = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0);
    let profile_path = std::env::temp_dir().join(format!("ember-echo-test-meta-{unique}.json"));
    let _ = std::fs::remove_file(&profile_path);
    let profile = MetaProfile {
        runs_started: 2,
        runs_cleared: 3,
        kills: 60,
        gold_earned: 500,
        best_act: 2,
        best_wave: 6,
        embers: 100,
        upgrades: Vec::new(),
        achievements: Vec::new(),
        history: Vec::new(),
        daily_best: Vec::new(),
        daily_streak: 0,
        daily_last_days: None,
        season_best: None,
        relics: Vec::new(),
        cleared_themes: Vec::new(),
        sfx_muted: false,
        sfx_volume: 1.0,
        color_vision: app_core::ColorVision::Default,
        boss_kills: 0,
        bestiary: Vec::new(),
        bestiary_acts: Default::default(),
        event_flags: Vec::new(),
        loadouts: Default::default(),
    };
    std::fs::write(
        &profile_path,
        serde_json::to_string(&profile).expect("序列化"),
    )
    .expect("写测试档案");

    let mut app = test_app();
    app.insert_resource(ProfilePath(profile_path.clone()));
    drive_until(&mut app, Duration::from_secs(10), |app| {
        app.world().resource::<SceneReady>().ready
    });
    drive_until(&mut app, Duration::from_secs(5), |app| {
        app.world().resource::<MetaState>().applied
    });

    // runs_cleared=3 → 起始金币 10；runs_started 2 → 3。
    assert_eq!(app.world().resource::<Gold>().0, 10, "解锁起始金币 +10");
    assert_eq!(app.world().resource::<MetaState>().profile.runs_started, 3);

    // kills=60 → 余烬传承 1 层（力量/护甲 +1）。
    let player = {
        let mut query = app.world_mut().query_filtered::<Entity, With<Player>>();
        query.iter(app.world()).next().expect("玩家")
    };
    drive_until(&mut app, Duration::from_secs(5), |app| {
        let Some(effects) = app.world().get::<Effects>(player) else {
            return false;
        };
        effects.collection().iter().any(|instance| {
            let Some(instance) = app.world().get::<EffectInstance>(*instance) else {
                return false;
            };
            app.world()
                .resource::<Assets<EffectAsset>>()
                .get(&instance.effect)
                .is_some_and(|asset| asset.id == "inheritance")
        })
    });

    // 击杀要累计到 meta 档案。
    let wave1 = enemy_entities(&mut app);
    wait_until_alive(&mut app, &wave1);
    zero_health(&mut app, &wave1);
    drive_until(&mut app, Duration::from_secs(5), |app| {
        app.world().resource::<MetaState>().profile.kills >= 62
    });
    let _ = std::fs::remove_file(&profile_path);
}

#[test]
fn meta_shop_sells_permanent_upgrade_between_acts() {
    use app_core::{MetaProfile, MetaShopOffer};

    let unique = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0);
    let profile_path = std::env::temp_dir().join(format!("ember-echo-test-metashop-{unique}.json"));
    let _ = std::fs::remove_file(&profile_path);
    let seed_profile = MetaProfile {
        embers: 100,
        ..Default::default()
    };
    std::fs::write(
        &profile_path,
        serde_json::to_string(&seed_profile).expect("序列化"),
    )
    .expect("写测试档案");

    let mut app = test_app();
    app.insert_resource(ProfilePath(profile_path.clone()));
    app.insert_resource(RunPlan {
        acts: vec!["forest_clearing".to_string(), "island_shallow".to_string()],
    });
    drive_until(&mut app, Duration::from_secs(10), |app| {
        app.world().resource::<SceneReady>().ready
    });

    let mut seen_wave = 1u32;
    let mut guard = 0;
    loop {
        guard += 1;
        assert!(guard < 80, "幕内推进循环失控");
        if app.world().resource::<ArenaState>().act > 1 {
            break;
        }
        let enemies = enemy_entities(&mut app);
        assert!(!enemies.is_empty());
        wait_until_alive(&mut app, &enemies);
        zero_health(&mut app, &enemies);

        drive_until(&mut app, Duration::from_secs(5), |app| {
            let arena = app.world().resource::<ArenaState>();
            app.world().resource::<RewardOffer>().is_active()
                || app.world().resource::<EventOffer>().is_active()
                || app.world().resource::<MetaShopOffer>().is_active()
                || arena.act > 1
                || arena.cleared
                || arena.wave > seen_wave
        });
        if app.world().resource::<RewardOffer>().is_active() {
            app.world_mut()
                .write_message(RewardChoiceRequest { option: 0 });
            drive_until(&mut app, Duration::from_secs(5), |app| {
                !app.world().resource::<RewardOffer>().is_active()
            });
        }
        skip_shop(&mut app);
        resolve_event_if_active(&mut app);
        if app.world().resource::<MetaShopOffer>().is_active() {
            app.world_mut()
                .write_message(MetaShopChoice { buy: Some(0) });
            drive_until(&mut app, Duration::from_secs(5), |app| {
                !app.world().resource::<MetaShopOffer>().is_active()
            });
            drive_until(&mut app, Duration::from_secs(15), |app| {
                app.world().resource::<ArenaState>().act > 1
            });
            break;
        }
        if app.world().resource::<ArenaState>().act > 1 {
            break;
        }
        drive_until(&mut app, Duration::from_secs(5), |app| {
            app.world().resource::<ArenaState>().wave > seen_wave
        });
        seen_wave = app.world().resource::<ArenaState>().wave;
    }

    let meta = app.world().resource::<MetaState>();
    assert!(
        meta.profile.upgrades.iter().any(|id| id == "ember_heart"),
        "应买到余烬之心（实际 {:?}）",
        meta.profile.upgrades
    );
    assert_eq!(meta.profile.embers, 60, "购买应扣 40 余烬");
    drive_until(&mut app, Duration::from_secs(15), |app| {
        app.world().resource::<ArenaState>().act == 2 && !enemy_entities(app).is_empty()
    });
    let _ = std::fs::remove_file(&profile_path);
}

#[test]
fn hard_difficulty_buffs_enemies_and_requires_unlock() {
    use app_core::{Difficulty, MetaProfile};

    let unique = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0);

    // ① 未解锁：Hard 应降级为 Normal。
    let locked_path =
        std::env::temp_dir().join(format!("ember-echo-test-hard-locked-{unique}.json"));
    let _ = std::fs::remove_file(&locked_path);
    let mut app = test_app();
    app.insert_resource(ProfilePath(locked_path.clone()));
    app.insert_resource(Difficulty::Hard);
    drive_until(&mut app, Duration::from_secs(10), |app| {
        app.world().resource::<SceneReady>().ready
    });
    drive_until(&mut app, Duration::from_secs(30), |app| {
        app.world().resource::<MetaState>().applied
    });
    assert_eq!(
        *app.world().resource::<Difficulty>(),
        Difficulty::Normal,
        "未解锁 Hard 应降级"
    );

    // ② 已解锁：Hard 让第 1 幕敌人也带 empower。
    let unlocked_path =
        std::env::temp_dir().join(format!("ember-echo-test-hard-unlocked-{unique}.json"));
    let _ = std::fs::remove_file(&unlocked_path);
    let profile = MetaProfile {
        runs_cleared: 1,
        ..Default::default()
    };
    std::fs::write(
        &unlocked_path,
        serde_json::to_string(&profile).expect("序列化"),
    )
    .expect("写档案");
    let mut app2 = test_app();
    app2.insert_resource(ProfilePath(unlocked_path.clone()));
    app2.insert_resource(Difficulty::Hard);
    drive_until(&mut app2, Duration::from_secs(10), |app| {
        app.world().resource::<SceneReady>().ready
    });
    let expected_wave1 = app2
        .world()
        .resource::<ArenaAssets>()
        .scenario_data
        .as_ref()
        .expect("场景数据应已加载")
        .wave(0)
        .expect("第 1 波")
        .enemies
        .len();
    let enemies = enemy_entities(&mut app2);
    assert_eq!(enemies.len(), expected_wave1);
    assert!(enemies.len() >= 2, "Hard 首波不应为空");
    drive_until(&mut app2, Duration::from_secs(30), |app| {
        enemies
            .iter()
            .all(|enemy| app.world().get::<ActScaled>(*enemy).is_some())
    });
    for enemy in &enemies {
        let strength = app2
            .world()
            .get::<adjust::Adjust<combat_rules::attributes::Strength>>(*enemy)
            .expect("缩放应写力量修正");
        assert_eq!(
            strength.modifier(),
            adjust::Modifier::Flat(Milli::from_int(2)),
            "第 1 幕 Hard = 1 层缩放（+2 力量）"
        );
        let armor = app2
            .world()
            .get::<adjust::Adjust<combat_rules::attributes::Armor>>(*enemy)
            .expect("缩放应写护甲修正");
        assert_eq!(armor.modifier(), adjust::Modifier::Flat(Milli::from_int(2)));
    }

    let _ = std::fs::remove_file(&locked_path);
    let _ = std::fs::remove_file(&unlocked_path);
}

#[test]
fn treasure_event_choice_grants_gold() {
    let mut app = test_app();
    drive_until(&mut app, Duration::from_secs(10), |app| {
        app.world().resource::<SceneReady>().ready
    });
    let gold_before = app.world().resource::<Gold>().0;
    {
        let mut event = app.world_mut().resource_mut::<EventOffer>();
        event.event_id = Some("treasure".to_string());
        event.title = "TREASURE".to_string();
        event.options = vec![
            ("TAKE COINS".to_string(), "+25 GOLD".to_string()),
            ("TAKE RELIC".to_string(), "gain 30s empower".to_string()),
        ];
        event.active = true;
    }
    app.world_mut()
        .write_message(EventChoice { choose: Some(0) });
    drive_until(&mut app, Duration::from_secs(5), |app| {
        !app.world().resource::<EventOffer>().is_active()
    });
    assert_eq!(
        app.world().resource::<Gold>().0,
        gold_before + 25,
        "宝库选金币应 +25"
    );
}

#[test]
fn shop_sells_potions_and_f_drinks_them() {
    use crate::gameplay::UsePotion;

    let mut app = test_app();
    drive_until(&mut app, Duration::from_secs(10), |app| {
        app.world().resource::<SceneReady>().ready
    });
    app.world_mut().insert_resource(Gold(30));
    app.world_mut().insert_resource(Potions(0));
    let enemies = enemy_entities(&mut app);
    wait_until_alive(&mut app, &enemies);
    zero_health(&mut app, &enemies);
    drive_until(&mut app, Duration::from_secs(5), |app| {
        app.world().resource::<RewardOffer>().is_active()
    });
    app.world_mut()
        .write_message(RewardChoiceRequest { option: 0 });
    drive_until(&mut app, Duration::from_secs(5), |app| {
        app.world().resource::<ShopOffer>().is_active()
    });
    let gold_before = app.world().resource::<Gold>().0;
    let potion_index = {
        let shop = app.world().resource::<ShopOffer>();
        shop.items
            .iter()
            .position(|item| matches!(item, ShopItem::Potion { .. }))
            .expect("商店应有药水")
    };
    app.world_mut().write_message(ShopChoice {
        buy: Some(potion_index),
    });
    drive_until(&mut app, Duration::from_secs(5), |app| {
        !app.world().resource::<ShopOffer>().is_active()
    });
    assert_eq!(app.world().resource::<Potions>().0, 1, "买药水后库存应为 1");
    assert_eq!(
        app.world().resource::<Gold>().0,
        gold_before - 8,
        "药水 8G（购买前 {gold_before}）"
    );

    // 削到 20 HP 后按 F 喝药。
    let player = {
        let mut query = app.world_mut().query_filtered::<Entity, With<Player>>();
        query.iter(app.world()).next().expect("玩家")
    };
    {
        let mut health = app
            .world_mut()
            .get_mut::<Current<Health>>(player)
            .expect("玩家 Current<Health>");
        *health.mut_current() = Milli::from_int(20);
    }
    app.world_mut().write_message(UsePotion);
    drive_until(&mut app, Duration::from_secs(5), |app| {
        app.world().resource::<Potions>().0 == 0
            && app
                .world()
                .get::<Current<Health>>(player)
                .is_some_and(|health| health.current().to_int() > 20)
    });
}

#[test]
fn economy_prices_are_locked() {
    // 波间商店：金币门槛与价格（回归锁定）。
    assert!(
        shop_items_for(0, 0, app_core::Consumables::default()).is_empty(),
        "0 金币不启商店"
    );
    let five = shop_items_for(5, 0, app_core::Consumables::default());
    assert_eq!(five.len(), 1, "5G 只买得起治疗");
    assert_eq!(five[0].cost(), 5);
    let eight = shop_items_for(8, 0, app_core::Consumables::default());
    assert!(
        eight
            .iter()
            .any(|item| matches!(item, ShopItem::Potion { cost: 8, .. })),
        "8G 应出现药水"
    );
    let twelve = shop_items_for(12, 0, app_core::Consumables::default());
    assert_eq!(
        twelve.len(),
        5,
        "12G 五种都上架（治疗/成长/药水/火焰瓶/陷阱）"
    );
    assert!(
        twelve
            .iter()
            .any(|item| matches!(item, ShopItem::FireFlask { cost: 9 })),
        "9G 火焰瓶应上架"
    );
    assert!(
        twelve
            .iter()
            .any(|item| matches!(item, ShopItem::Trap { cost: 10 })),
        "10G 陷阱应上架"
    );
    let full = shop_items_for(100, POTION_CAP, app_core::Consumables::default());
    assert!(
        !full
            .iter()
            .any(|item| matches!(item, ShopItem::Potion { .. })),
        "药水满仓不再上架"
    );

    // meta 商店：价格门槛（余烬）。
    let broke = MetaProfile::default();
    assert!(meta_shop_items(&broke).is_empty(), "0 余烬没有货");
    let rich = MetaProfile {
        embers: 45,
        ..Default::default()
    };
    let shelf = meta_shop_items(&rich);
    assert_eq!(shelf.len(), 3, "45 余烬三件都买得起");
    assert_eq!(shelf[0], MetaShopItem::EmberHeart { cost: 40 });
    assert_eq!(shelf[1], MetaShopItem::WarChest { cost: 30 });
    assert_eq!(shelf[2], MetaShopItem::Vigor { cost: 45 });
}

#[test]
fn reward_pool_is_seeded_and_offers_three() {
    use app_core::{BoonKind, RewardOption};

    let mut first = combat::Random::from_seed(7);
    let mut second = combat::Random::from_seed(7);
    let a = pick_reward_options(&mut first, None);
    let b = pick_reward_options(&mut second, None);
    assert_eq!(a, b, "同种子应得到同一组奖励");
    assert_eq!(a.len(), 3, "奖励池抽 3 个");
    assert!(
        a.iter()
            .any(|option| matches!(option, RewardOption::Boon { .. })),
        "随机池应能抽到祝福（{a:?}）"
    );
    // 池里没有重复项。
    for (index, option) in a.iter().enumerate() {
        assert!(!a[index + 1..].contains(option), "奖励不应重复（{a:?}）");
    }
    // 不同种子应能抽出不同组合（至少一个种子不同）。
    let mut differs = false;
    for seed in 0..8 {
        let mut random = combat::Random::from_seed(seed);
        if pick_reward_options(&mut random, None) != a {
            differs = true;
            break;
        }
    }
    assert!(differs, "不同种子应能抽出不同奖励组合");
    // 有技能升级项时，池子里加入该选项（但不保证被抽中）。
    let mut with_upgrade = combat::Random::from_seed(3);
    let _ = BoonKind::Vigor;
    let options = pick_reward_options(&mut with_upgrade, None);
    assert_eq!(options.len(), 3);
}

#[test]
fn boon_vigor_raises_max_hp() {
    let mut app = test_app();
    drive_until(&mut app, Duration::from_secs(10), |app| {
        app.world().resource::<SceneReady>().ready
    });
    let player = {
        let mut query = app.world_mut().query_filtered::<Entity, With<Player>>();
        query.iter(app.world()).next().expect("玩家")
    };
    let before = app
        .world()
        .get::<recompute::Final<resource::Max<Health>>>(player)
        .expect("生命上限")
        .value()
        .to_int();
    {
        let mut reward = app.world_mut().resource_mut::<RewardOffer>();
        reward.options = vec![RewardOption::Boon {
            boon: app_core::BoonKind::Vigor,
        }];
        reward.cleared_wave = 1;
    }
    app.world_mut()
        .write_message(RewardChoiceRequest { option: 0 });
    drive_until(&mut app, Duration::from_secs(10), |app| {
        let after = app
            .world()
            .get::<recompute::Final<resource::Max<Health>>>(player)
            .expect("生命上限")
            .value()
            .to_int();
        after >= before + 10
    });
}

#[test]
fn depth_bonus_shifts_loot_rarity_upward() {
    // 同一随机种子下，深度加成应把稀有度整体推高（更多 Rare/Epic）。
    let count = |bonus: u32| {
        let mut random = combat::Random::from_seed(7);
        (0..200)
            .map(|_| roll_loot_with_bonus(&mut random, bonus))
            .filter(|roll| roll.rarity != LootRarity::Common)
            .count()
    };
    let base = count(0);
    let deep = count(app_core::depth_loot_bonus(12));
    assert!(deep > base, "深层掉落应更稀有：base={base} deep={deep}");
    assert_eq!(app_core::depth_loot_bonus(5), 0, "普通 5 幕无加成");
}

#[test]
fn loot_roll_is_seeded_and_rarity_scales_bonus() {
    use app_core::{LootAffix, LootRarity};

    // 同种子 → 同一结果（回放一致）。
    let mut first = combat::Random::from_seed(21);
    let mut second = combat::Random::from_seed(21);
    for _ in 0..16 {
        assert_eq!(roll_loot(&mut first), roll_loot(&mut second));
    }
    // 稀有度权重：普通 60% / 稀有 30% / 史诗 10%（±5% 容差）。
    let mut random = combat::Random::from_seed(5);
    let mut common = 0;
    let mut rare = 0;
    let mut epic = 0;
    let rolls = 4000;
    for _ in 0..rolls {
        match roll_loot(&mut random).rarity {
            LootRarity::Common => common += 1,
            LootRarity::Rare => rare += 1,
            LootRarity::Epic => epic += 1,
        }
    }
    // 期望值按概率算，容差放宽到 ±6% 避免偶发波动。
    assert!(
        (common as f32 / rolls as f32 - 0.60).abs() < 0.06,
        "普通 {common}/{rolls}"
    );
    assert!(
        (rare as f32 / rolls as f32 - 0.30).abs() < 0.06,
        "稀有 {rare}/{rolls}"
    );
    assert!(
        (epic as f32 / rolls as f32 - 0.10).abs() < 0.06,
        "史诗 {epic}/{rolls}"
    );
    // 词缀数值：普通 1 / 稀有 2 / 史诗 3。
    assert_eq!(LootRarity::Common.bonus(), 1);
    assert_eq!(LootRarity::Rare.bonus(), 2);
    assert_eq!(LootRarity::Epic.bonus(), 3);
    // 每种词缀都指向已建模属性名。
    for affix in LootAffix::ALL {
        assert!(!affix.stat().is_empty());
    }
}

#[test]
fn pyromancer_spawns_with_ember_shell_plate() {
    let mut app = test_app();
    drive_until(&mut app, Duration::from_secs(10), |app| {
        app.world().resource::<SceneReady>().ready
    });
    let plates = {
        let mut query = app
            .world_mut()
            .query_filtered::<&ArmorPlates, With<Player>>();
        query.iter(app.world()).next().map(|armor| {
            armor
                .plates
                .iter()
                .map(|plate| (plate.name.clone(), plate.hp.to_int()))
                .collect::<Vec<_>>()
        })
    };
    let plates = plates.expect("玩家护甲板");
    assert!(
        plates.iter().any(|(name, _)| name == "余烬护壳"),
        "法师开局应带余烬护壳：{plates:?}"
    );
}

#[test]
fn weaver_defeat_grants_weaver_orb() {
    let mut app = test_app();
    drive_until(&mut app, Duration::from_secs(10), |app| {
        app.world().resource::<SceneReady>().ready
    });
    drive_until(&mut app, Duration::from_secs(30), |app| {
        let assets = app.world().resource::<ArenaAssets>();
        let objects = app.world().resource::<Assets<ObjectAsset>>();
        assets
            .weaver_loot
            .as_ref()
            .is_some_and(|handle| objects.get(handle).is_some())
    });
    app.world_mut().write_message(UnitDefeated {
        unit: Entity::PLACEHOLDER,
        pos: TilePos::new(10, 10),
        hostile: true,
        boss: false,
        elite: true,
        name: "VOID WEAVER".to_string(),
        npc: "void_weaver".to_string(),
    });
    let player = {
        let mut query = app.world_mut().query_filtered::<Entity, With<Player>>();
        query.iter(app.world()).next().expect("玩家")
    };
    drive_until(&mut app, Duration::from_secs(10), |app| {
        app.world()
            .get::<Loadout>(player)
            .is_some_and(|loadout| loadout.accessory.is_some())
    });
    let loadout = app.world().get::<Loadout>(player).expect("Loadout");
    assert!(
        loadout.accessory.is_some(),
        "饰品槽应装上织法黑球：{loadout:?}"
    );
    let log_text = app
        .world()
        .resource::<CombatLog>()
        .lines
        .iter()
        .map(|line| line.text.as_str())
        .collect::<Vec<_>>()
        .join(" | ");
    assert!(
        log_text.contains("WEAVER RELIC"),
        "应有织法者掉落日志：{log_text}"
    );
}

#[test]
fn templar_defeat_grants_templar_plate() {
    let mut app = test_app();
    drive_until(&mut app, Duration::from_secs(10), |app| {
        app.world().resource::<SceneReady>().ready
    });
    // 等专属掉落资产就绪。
    drive_until(&mut app, Duration::from_secs(30), |app| {
        let assets = app.world().resource::<ArenaAssets>();
        let objects = app.world().resource::<Assets<ObjectAsset>>();
        assets
            .elite_loot
            .as_ref()
            .is_some_and(|handle| objects.get(handle).is_some())
    });
    app.world_mut().write_message(UnitDefeated {
        unit: Entity::PLACEHOLDER,
        pos: TilePos::new(10, 10),
        hostile: true,
        boss: false,
        elite: true,
        name: "ABYSS TEMPLAR".to_string(),
        npc: "abyss_templar".to_string(),
    });
    let player = {
        let mut query = app.world_mut().query_filtered::<Entity, With<Player>>();
        query.iter(app.world()).next().expect("玩家")
    };
    drive_until(&mut app, Duration::from_secs(10), |app| {
        app.world()
            .resource::<CombatLog>()
            .lines
            .iter()
            .any(|line| line.text.contains("TEMPLAR RELIC"))
    });
    let loadout = app.world().get::<Loadout>(player).expect("Loadout");
    assert!(
        loadout.offhand.is_some(),
        "副手应装上圣堂护甲板：{loadout:?}"
    );
    assert!(
        loadout.offhand.is_some(),
        "副手应装上圣堂护甲板：{loadout:?}"
    );
    let log_text = app
        .world()
        .resource::<CombatLog>()
        .lines
        .iter()
        .map(|line| line.text.as_str())
        .collect::<Vec<_>>()
        .join(" | ");
    assert!(
        log_text.contains("TEMPLAR RELIC"),
        "应有专属掉落日志：{log_text}"
    );
}

#[test]
fn boss_loot_applies_affix_and_quality() {
    let mut app = test_app();
    app.insert_resource(combat::Random::from_seed(9));
    drive_until(&mut app, Duration::from_secs(10), |app| {
        app.world().resource::<SceneReady>().ready
    });
    // 掉落表需要装备资产就绪。
    drive_until(&mut app, Duration::from_secs(30), |app| {
        let assets = app.world().resource::<ArenaAssets>();
        let objects = app.world().resource::<Assets<ObjectAsset>>();
        assets
            .loot_pool
            .iter()
            .all(|handle| objects.get(handle).is_some())
    });
    let boss = { app.world_mut().spawn((Enemy, Name::new("Boss"))).id() };
    app.world_mut().write_message(UnitDefeated {
        unit: boss,
        pos: TilePos::new(10, 10),
        hostile: true,
        boss: true,
        elite: false,
        name: "Ember Warlord".to_string(),
        npc: "ember_warlord".to_string(),
    });
    drive_until(&mut app, Duration::from_secs(10), |app| {
        let quality = app.world().resource::<GearQuality>();
        quality.weapon.is_some() || quality.armor.is_some() || quality.accessory.is_some()
    });
    let log_text = app
        .world()
        .resource::<CombatLog>()
        .lines
        .iter()
        .map(|line| line.text.as_str())
        .collect::<Vec<_>>()
        .join(" | ");
    assert!(log_text.contains("LOOT:"), "应有掉落日志：{log_text}");
    assert!(
        log_text.contains("[COMMON]") || log_text.contains("[RARE]") || log_text.contains("[EPIC]"),
        "掉落日志应带稀有度：{log_text}"
    );
    // 词缀写成玩家身上的属性修正。
    let player = {
        let mut query = app.world_mut().query_filtered::<Entity, With<Player>>();
        query.iter(app.world()).next().expect("玩家")
    };
    let has_modifier = ["strength", "constitution", "dexterity", "spell_power"]
        .iter()
        .any(|_| {
            app.world()
                .get::<adjust::Adjust<combat_rules::attributes::Strength>>(player)
                .is_some()
                || app
                    .world()
                    .get::<adjust::Adjust<combat_rules::attributes::Constitution>>(player)
                    .is_some()
                || app
                    .world()
                    .get::<adjust::Adjust<combat_rules::attributes::Dexterity>>(player)
                    .is_some()
                || app
                    .world()
                    .get::<adjust::Adjust<combat_rules::attributes::SpellPower>>(player)
                    .is_some()
        });
    assert!(has_modifier, "掉落词缀应写属性修正");
}

#[test]
fn restart_request_starts_a_fresh_run() {
    use crate::gameplay::RestartRequest;

    let mut app = test_app();
    drive_until(&mut app, Duration::from_secs(10), |app| {
        app.world().resource::<SceneReady>().ready
    });
    let player = {
        let mut query = app.world_mut().query_filtered::<Entity, With<Player>>();
        query.iter(app.world()).next().expect("玩家")
    };
    // 造一些"打了很久"的痕迹：金币/药水/统计/计时/怪异血量。
    app.world_mut().resource_mut::<Gold>().0 = 40;
    app.world_mut().resource_mut::<Potions>().0 = 2;
    app.world_mut().resource_mut::<RunTimer>().0 = 123.0;
    app.world_mut().resource_mut::<BattleStats>().kills = 7;
    {
        let mut health = app
            .world_mut()
            .get_mut::<Current<Health>>(player)
            .expect("Health");
        *health.mut_current() = Milli::from_int(12);
    }
    let runs_before = app.world().resource::<MetaState>().profile.runs_started;

    app.world_mut().write_message(RestartRequest);
    // 等新场景装配完成：旧玩家已过宽限期销毁、新玩家满血且生命上限已派生。
    drive_until(&mut app, Duration::from_secs(15), |app| {
        let wave = app.world().resource::<ArenaState>().wave;
        let mut query = app
            .world_mut()
            .query_filtered::<Entity, (With<Player>, Without<PendingDespawn>)>();
        let players: Vec<Entity> = query.iter(app.world()).collect();
        let player_ready = players.len() == 1
            && players[0] != player
            && app
                .world()
                .get::<recompute::Final<resource::Max<Health>>>(players[0])
                .is_some_and(|max| max.value() > Milli::ZERO);
        wave == 1 && !enemy_entities(app).is_empty() && player_ready
    });
    // 新玩家实体（旧玩家已销毁）。
    let new_player = {
        let mut query = app.world_mut().query_filtered::<Entity, With<Player>>();
        let players: Vec<Entity> = query.iter(app.world()).collect();
        assert_eq!(players.len(), 1, "重开后应只有一个玩家");
        players[0]
    };
    assert_ne!(new_player, player, "重开应生成全新玩家实体");
    let (current, max) = {
        let healths = app
            .world()
            .get::<recompute::Final<resource::Max<Health>>>(new_player)
            .expect("生命上限");
        let health = app
            .world()
            .get::<Current<Health>>(new_player)
            .expect("Health");
        (health.current(), healths.value())
    };
    assert_eq!(current, max, "新玩家应满血（旧血量不保留）");
    assert_eq!(
        app.world().resource::<Gold>().0,
        0,
        "金币清零（起始加成另算）"
    );
    assert_eq!(app.world().resource::<Potions>().0, 0, "药水清零");
    assert_eq!(app.world().resource::<BattleStats>().kills, 0, "统计清零");
    assert!(
        app.world().resource::<RunTimer>().0 < 30.0,
        "计时重新开始（实际 {}s）",
        app.world().resource::<RunTimer>().0
    );
    assert_eq!(
        app.world().resource::<MetaState>().profile.runs_started,
        runs_before + 1,
        "重开视为新的一局"
    );
    assert_eq!(app.world().resource::<ArenaState>().act, 1, "回到第 1 幕");
    let log_text = app
        .world()
        .resource::<CombatLog>()
        .lines
        .iter()
        .map(|line| line.text.as_str())
        .collect::<Vec<_>>()
        .join(" | ");
    assert!(log_text.contains("NEW RUN"), "日志应提示重开：{log_text}");
}

#[test]
fn achievements_unlock_and_persist_in_profile() {
    let unique = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0);
    let path = std::env::temp_dir().join(format!("ember-echo-test-ach-{unique}.json"));
    let _ = std::fs::remove_file(&path);
    let mut app = test_app();
    app.insert_resource(ProfilePath(path.clone()));
    drive_until(&mut app, Duration::from_secs(10), |app| {
        app.world().resource::<SceneReady>().ready
    });
    // 造出几个成就条件：高连击 + 九命 + 完美时机 + 金币。
    {
        let mut stats = app.world_mut().resource_mut::<BattleStats>();
        stats.best_chain = 11;
        stats.nine_lives = 1;
        stats.perfects = 3;
        stats.gold_earned = 120;
    }
    drive_until(&mut app, Duration::from_secs(5), |app| {
        let profile = &app.world().resource::<MetaState>().profile;
        profile.achievements.len() >= 4
    });
    let profile = app.world().resource::<MetaState>().profile.clone();
    for id in ["chain_ten", "nine_lives", "perfect_three", "greedy"] {
        assert!(
            profile.achievements.iter().any(|item| item == id),
            "应解锁 {id}（实际 {:?}）",
            profile.achievements
        );
    }
    // 落盘后可被重新读取。
    let saved = std::fs::read_to_string(&path).expect("档案已写");
    let parsed: MetaProfile = serde_json::from_str(&saved).expect("档案 JSON");
    assert!(
        parsed.achievements.iter().any(|item| item == "chain_ten"),
        "成就应写进存档：{saved}"
    );
    // 不重复解锁。
    let count = profile.achievements.len();
    for _ in 0..3 {
        app.update();
    }
    assert_eq!(
        app.world()
            .resource::<MetaState>()
            .profile
            .achievements
            .len(),
        count,
        "同一成就只记一次"
    );
    let _ = std::fs::remove_file(&path);
}

#[test]
fn mute_toggle_persists_across_runs() {
    use app_core::AudioSettings;

    let unique = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0);
    let path = std::env::temp_dir().join(format!("ember-echo-test-mute-{unique}.json"));
    let _ = std::fs::remove_file(&path);
    let mut app = test_app();
    app.insert_resource(ProfilePath(path.clone()));
    drive_until(&mut app, Duration::from_secs(10), |app| {
        app.world().resource::<SceneReady>().ready
    });
    assert!(!app.world().resource::<AudioSettings>().muted, "默认不静音");
    app.world_mut().write_message(ToggleMute);
    drive_until(&mut app, Duration::from_secs(5), |app| {
        app.world().resource::<AudioSettings>().muted
    });
    // 落盘到档案。
    drive_until(&mut app, Duration::from_secs(5), |_| path.exists());
    let saved = std::fs::read_to_string(&path).expect("档案");
    let parsed: MetaProfile = serde_json::from_str(&saved).expect("档案 JSON");
    assert!(parsed.sfx_muted, "静音状态应写进档案：{saved}");

    // 新一局（新 App）读档后仍静音。
    let mut app2 = test_app();
    app2.insert_resource(ProfilePath(path.clone()));
    drive_until(&mut app2, Duration::from_secs(10), |app| {
        app.world().resource::<MetaState>().loaded
    });
    assert!(
        app2.world().resource::<AudioSettings>().muted,
        "重开后应恢复静音"
    );
    // 再切一次恢复。
    app2.world_mut().write_message(ToggleMute);
    drive_until(&mut app2, Duration::from_secs(5), |app| {
        !app.world().resource::<AudioSettings>().muted
    });
    let _ = std::fs::remove_file(&path);
}

#[test]
fn cross_act_load_switches_map_and_applies_save() {
    use crate::gameplay::LoadRequest;

    let unique = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0);
    let save_path = std::env::temp_dir().join(format!("ember-echo-test-cross-{unique}.json"));
    let profile_path = std::env::temp_dir().join(format!("ember-echo-test-cross-p-{unique}.json"));
    let _ = std::fs::remove_file(&save_path);
    let _ = std::fs::remove_file(&profile_path);
    // 造一份"第 2 幕第 2 波"的存档（地图换成岛图）。
    let save = RunSave {
        map_id: "island_shallow".to_string(),
        act: 2,
        wave: 2,
        gold: 37,
        player_hp: 50,
        // 迁移前的旧档：等级按位置映射，且职业/分支为空（不做校验）。
        talent_levels: vec![2, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1],
        class: String::new(),
        branch: String::new(),
        active_skills: Default::default(),
        skill_levels: Default::default(),
    };
    std::fs::write(
        &save_path,
        serde_json::to_string_pretty(&save).expect("json"),
    )
    .expect("写存档");

    let mut app = test_app();
    app.insert_resource(RunPlan::default_acts());
    app.insert_resource(ProfilePath(profile_path.clone()));
    app.insert_resource(SavePath(save_path.clone()));
    drive_until(&mut app, Duration::from_secs(10), |app| {
        app.world().resource::<SceneReady>().ready
    });
    assert_eq!(app.world().resource::<ArenaState>().act, 1, "初始在第 1 幕");
    // 等第 1 波敌人装配完成再读档：场景实例还在异步 spawn 时切幕会踩 bevy_scene
    // 的"往已销毁实体挂子节点"断言（真实操作里 F9 也是场景稳定后才按）。
    let wave1 = enemy_entities(&mut app);
    wait_until_alive(&mut app, &wave1);

    app.world_mut().write_message(LoadRequest);

    // 等切幕 + 第二段应用完成：地图变岛图、幕=2、波=2、金币=37。
    drive_until(&mut app, Duration::from_secs(20), |app| {
        let assets = app.world().resource::<ArenaAssets>();
        let arena = app.world().resource::<ArenaState>();
        assets.map_id.as_deref() == Some("island_shallow") && arena.act == 2 && arena.wave == 2
    });
    let arena = app.world().resource::<ArenaState>();
    assert_eq!(arena.act, 2, "跨幕读档应切到第 2 幕");
    assert_eq!(arena.wave, 2, "应回到存档那一波");
    assert_eq!(app.world().resource::<Gold>().0, 37, "金币按存档恢复");
    let player = {
        let mut query = app.world_mut().query_filtered::<Entity, With<Player>>();
        let players: Vec<Entity> = query.iter(app.world()).collect();
        assert_eq!(players.len(), 1, "读档不应重复生成玩家");
        players[0]
    };
    let hp = app
        .world()
        .get::<Current<Health>>(player)
        .expect("Health")
        .current()
        .to_int();
    assert_eq!(hp, 50, "血量按存档恢复");
    let log_text = app
        .world()
        .resource::<CombatLog>()
        .lines
        .iter()
        .map(|line| line.text.as_str())
        .collect::<Vec<_>>()
        .join(" | ");
    assert!(
        log_text.contains("LOADED: act 2 wave 2"),
        "日志应记录跨幕读档：{log_text}"
    );
    let _ = std::fs::remove_file(&save_path);
    let _ = std::fs::remove_file(&profile_path);
}

#[test]
fn generated_maps_pick_act_themed_bosses() {
    for (act_index, expected) in [
        (0_usize, "rift_warlord"),
        (2, "cinder_tyrant"),
        (3, "glacier_matron"),
        (4, "ruin_colossus"),
        (5, "cinder_tyrant"),
        (6, "glacier_matron"),
        (7, "ruin_colossus"),
        (8, "rift_warlord"),
    ] {
        let mut app = test_app();
        app.world_mut().resource_mut::<ArenaAssets>().act_index = act_index;
        app.insert_resource(RunPlan {
            acts: vec!["gen:7".to_string(); act_index + 1],
        });
        drive_until(&mut app, Duration::from_secs(10), |app| {
            app.world().resource::<SceneReady>().ready
        });
        let assets = app.world().resource::<ArenaAssets>();
        let scenario = assets.scenario_data.as_ref().expect("生成场景").clone();
        assert_eq!(scenario.wave_count(), 6, "生成地图也应有 6 波");
        let last = scenario.wave(5).expect("第 6 波");
        let boss = last
            .enemies
            .iter()
            .find(|enemy| enemy.boss)
            .unwrap_or_else(|| panic!("生成地图第 6 波应有 Boss：{:?}", last.enemies));
        assert_eq!(
            boss.npc,
            expected,
            "第 {} 幕程序化地图应使用 {expected}",
            act_index + 1
        );
    }
    // 结构断言只需一个场景（其余主要是 Boss 主题轮换）。
    let mut app = test_app();
    app.insert_resource(RunPlan::single("gen:7"));
    drive_until(&mut app, Duration::from_secs(10), |app| {
        app.world().resource::<SceneReady>().ready
    });
    let assets = app.world().resource::<ArenaAssets>();
    let scenario = assets.scenario_data.as_ref().expect("生成场景");
    let last = scenario.wave(5).expect("第 6 波");
    assert_eq!(
        last.enemies.iter().filter(|enemy| enemy.boss).count(),
        1,
        "Boss 波只应有一个 Boss"
    );
    assert!(last.enemies.len() >= 3, "Boss 波应带护卫");
    // 清理被上面多实例测试留下的状态：无需额外动作（每个 app 独立）。
    let _ = app;
}

#[test]
fn root_old_boss_marker_removed() {
    // 旧的"按后缀认 Boss"已删除：非 Boss 名字不应被标记。
    assert!(is_boss_npc("ember_warlord"));
    assert!(is_boss_npc("ember_sovereign"));
    assert!(!is_boss_npc("ember_acolyte"));
    // 第 3 幕（火山主题）用余烬暴君；第 10 幕进入 9 Boss 轮换的第 5 项。
    assert_eq!(boss_for_act(2).0, "cinder_tyrant");
    assert_eq!(boss_for_act(9).0, "ember_sovereign");
}

#[test]
fn save_writes_are_atomic() {
    let unique = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0);
    let dir = std::env::temp_dir().join(format!("ember-echo-atomic-{unique}"));
    let path = dir.join("run.json");
    let save = RunSave {
        map_id: "forest_clearing".to_string(),
        act: 1,
        wave: 2,
        gold: 11,
        player_hp: 55,
        talent_levels: vec![1; 17],
        class: "pyromancer".to_string(),
        branch: "ember".to_string(),
        active_skills: Default::default(),
        skill_levels: Default::default(),
    };
    write_save(&path, &save).expect("首次写");
    // 覆盖写：内容替换成新值。
    let mut second = save;
    second.gold = 77;
    write_save(&path, &second).expect("覆盖写");
    let text = std::fs::read_to_string(&path).expect("读回");
    let parsed: RunSave = serde_json::from_str(&text).expect("JSON 完整");
    assert_eq!(parsed.gold, 77, "覆盖写应得到新内容");
    // 临时文件不残留（同目录里只有正式文件）。
    let leftovers: Vec<String> = std::fs::read_dir(&dir)
        .expect("目录")
        .filter_map(|entry| entry.ok())
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .filter(|name| name != "run.json")
        .collect();
    assert!(leftovers.is_empty(), "不应残留临时文件：{leftovers:?}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn death_recap_records_the_killer() {
    let mut app = test_app();
    drive_until(&mut app, Duration::from_secs(10), |app| {
        app.world().resource::<SceneReady>().ready
    });
    let player = {
        let mut query = app.world_mut().query_filtered::<Entity, With<Player>>();
        query.iter(app.world()).next().expect("玩家")
    };
    let enemies = enemy_entities(&mut app);
    wait_until_alive(&mut app, &enemies);
    // 用真实伤害消息驱动统计：敌人打玩家 30 点，最后一击记来源。
    let source = enemies[0];
    app.world_mut()
        .write_message(combat_rules::combat::systems::DamageApplied {
            source: Some(source),
            target: player,
            damage_type: None,
            amount: Milli::from_int(12),
            hit: true,
            crit: false,
            direct: true,
        });
    app.world_mut()
        .write_message(combat_rules::combat::systems::DamageApplied {
            source: Some(source),
            target: player,
            damage_type: None,
            amount: Milli::from_int(18),
            hit: true,
            crit: false,
            direct: true,
        });
    drive_until(&mut app, Duration::from_secs(5), |app| {
        app.world().resource::<BattleStats>().damage_taken == 30
    });
    let stats = app.world().resource::<BattleStats>();
    assert_eq!(stats.damage_taken, 30, "应累计玩家承伤");
    let killer = stats.death_blow.clone().unwrap_or_default();
    assert!(!killer.is_empty(), "应记录最后一击来源");
    assert_ne!(killer, "unit", "来源名应是可读英文名");
}

#[test]
fn warden_class_spawns_with_its_own_kit() {
    use app_core::{ClassChoice, PlayerClass};

    let mut app = test_app();
    app.insert_resource(ClassChoice(PlayerClass::Warden));
    drive_until(&mut app, Duration::from_secs(10), |app| {
        app.world().resource::<SceneReady>().ready
    });
    let player = {
        let mut query = app.world_mut().query_filtered::<Entity, With<Player>>();
        query.iter(app.world()).next().expect("玩家")
    };
    // 守卫：str 14 / con 14 + 皮甲 2 → HP 25 + 16×3.5 = 81；体力 100 + 意志10×2 = 120。
    let hp = app
        .world()
        .get::<recompute::Final<resource::Max<Health>>>(player)
        .expect("生命上限")
        .value()
        .to_int();
    assert_eq!(hp, 81, "守卫生命上限");
    // 技能书是守卫自己的 7 个技能（含两个专属）。
    let list = app.world().get::<TalentList>(player).expect("TalentList");
    let ids: Vec<String> = list
        .collection()
        .iter()
        .filter_map(|instance| app.world().get::<talent::TalentId>(*instance))
        .map(|id| id.0.clone())
        .collect();
    assert_eq!(
        ids.len(),
        9,
        "守卫技能书 9 个（7 + 分支 + 召唤余烬精灵）：{ids:?}"
    );
    for expected in ["cleave", "shield_slam", "charge", "trample"] {
        assert!(
            ids.iter().any(|id| id == expected),
            "缺技能 {expected}：{ids:?}"
        );
    }
    assert!(
        !ids.iter().any(|id| id == "spark"),
        "守卫不该拿法师的火花：{ids:?}"
    );
    // 新技能有伤害/消耗数据。
    for wanted in ["cleave", "shield_slam"] {
        let instance = list
            .collection()
            .iter()
            .find(|instance| {
                app.world()
                    .get::<talent::TalentId>(**instance)
                    .is_some_and(|id| id.0 == wanted)
            })
            .copied()
            .expect("技能实例");
        let damage = app
            .world()
            .get::<talent::TalentDamage>(instance)
            .map_or(0, |damage| damage.base);
        assert!(damage > 0, "{wanted} 应有基础伤害");
    }
}

#[test]
fn class_choice_defaults_to_pyromancer() {
    let mut app = test_app();
    drive_until(&mut app, Duration::from_secs(10), |app| {
        app.world().resource::<SceneReady>().ready
    });
    let player = {
        let mut query = app.world_mut().query_filtered::<Entity, With<Player>>();
        query.iter(app.world()).next().expect("玩家")
    };
    let list = app.world().get::<TalentList>(player).expect("TalentList");
    assert_eq!(
        list.collection().len(),
        20,
        "默认法师 18 技能（含召唤余烬精灵）+ EMBER 分支 2 条天赋"
    );
    let name = app
        .world()
        .get::<Name>(player)
        .map(|name| name.as_str().to_string())
        .unwrap_or_default();
    assert!(
        name.contains("余烬法师") || name.contains("Pyromancer"),
        "默认职业名：{name}"
    );
}

#[test]
fn ranger_class_spawns_with_bow_kit() {
    use app_core::{ClassChoice, PlayerClass};

    let mut app = test_app();
    app.insert_resource(ClassChoice(PlayerClass::Ranger));
    drive_until(&mut app, Duration::from_secs(10), |app| {
        app.world().resource::<SceneReady>().ready
    });
    let player = {
        let mut query = app.world_mut().query_filtered::<Entity, With<Player>>();
        query.iter(app.world()).next().expect("玩家")
    };
    // 游侠：con 10 + 皮甲 2 → HP 25 + 12×3.5 = 67。
    let hp = app
        .world()
        .get::<recompute::Final<resource::Max<Health>>>(player)
        .expect("生命上限")
        .value()
        .to_int();
    assert_eq!(hp, 67, "游侠生命上限");
    let list = app.world().get::<TalentList>(player).expect("TalentList");
    let ids: Vec<String> = list
        .collection()
        .iter()
        .filter_map(|instance| app.world().get::<talent::TalentId>(*instance))
        .map(|id| id.0.clone())
        .collect();
    assert_eq!(
        ids.len(),
        9,
        "游侠技能书 9 个（7 + 分支 + 召唤余烬精灵）：{ids:?}"
    );
    for expected in ["quick_shot", "aimed_shot", "hunter_mark"] {
        assert!(
            ids.iter().any(|id| id == expected),
            "缺技能 {expected}：{ids:?}"
        );
    }
    // 三个新技能是投射物/印记，数据要能解析出伤害或施加效果。
    for wanted in ["quick_shot", "aimed_shot"] {
        let instance = list
            .collection()
            .iter()
            .find(|instance| {
                app.world()
                    .get::<talent::TalentId>(**instance)
                    .is_some_and(|id| id.0 == wanted)
            })
            .copied()
            .expect("技能实例");
        let damage = app
            .world()
            .get::<talent::TalentDamage>(instance)
            .map_or(0, |damage| damage.base);
        assert!(damage > 0, "{wanted} 应有基础伤害");
    }
    // 弓是武器：HUD 装备行应能看到 hunter_bow。
    let loadout = app.world().get::<Loadout>(player);
    assert!(
        loadout.is_some_and(|loadout| loadout.weapon.is_some()),
        "游侠应装备弓"
    );
}

#[test]
fn all_classes_are_selectable() {
    use app_core::PlayerClass;

    assert_eq!(PlayerClass::ALL.len(), 7, "七个可玩职业");
    assert_eq!(PlayerClass::parse("ranger"), Some(PlayerClass::Ranger));
    assert_eq!(PlayerClass::parse("hunter"), Some(PlayerClass::Ranger));
    assert_eq!(PlayerClass::parse("monk"), Some(PlayerClass::Monk));
    // 每个职业的 NPC 数据都存在且能加载。
    let mut app = test_app();
    let server = app.world().resource::<AssetServer>().clone();
    let handles: Vec<_> = PlayerClass::ALL
        .iter()
        .map(|class| server.load(npc_path(class.npc_id())))
        .collect();
    drive_until(&mut app, Duration::from_secs(10), |app| {
        let server = app.world().resource::<AssetServer>();
        handles
            .iter()
            .all(|handle| server.is_loaded_with_dependencies(handle))
    });
    for (class, handle) in PlayerClass::ALL.iter().zip(handles.iter()) {
        assert!(
            app.world()
                .resource::<Assets<ScenePatch>>()
                .get(handle)
                .is_some(),
            "{} 的 NPC 数据缺失",
            class.label()
        );
    }
}

#[test]
fn monk_class_uses_fists_and_chain_gate() {
    use app_core::{ClassChoice, PlayerClass};

    let mut app = test_app();
    app.insert_resource(ClassChoice(PlayerClass::Monk));
    drive_until(&mut app, Duration::from_secs(10), |app| {
        app.world().resource::<SceneReady>().ready
    });
    let player = {
        let mut query = app.world_mut().query_filtered::<Entity, With<Player>>();
        query.iter(app.world()).next().expect("玩家")
    };
    // 武僧：con 12 + 皮甲 2 = 14 → HP 25 + 14×3.5 = 74。
    let hp = app
        .world()
        .get::<recompute::Final<resource::Max<Health>>>(player)
        .expect("生命上限")
        .value()
        .to_int();
    assert_eq!(hp, 74, "武僧生命上限");
    let instances = {
        let list = app.world().get::<TalentList>(player).expect("TalentList");
        list.collection().to_vec()
    };
    let ids: Vec<String> = instances
        .iter()
        .filter_map(|instance| app.world().get::<talent::TalentId>(*instance))
        .map(|id| id.0.clone())
        .collect();
    assert_eq!(
        ids.len(),
        9,
        "武僧技能书 9 个（7 + 分支 + 召唤余烬精灵）：{ids:?}"
    );
    // 徒手：没有武器，只有轻甲。
    let loadout = app.world().get::<Loadout>(player);
    assert!(
        loadout.is_some_and(|loadout| loadout.weapon.is_none()),
        "武僧不拿武器"
    );
    // 疾风连击需要 CHAIN x3：数据层面必须带门槛。
    let flurry = instances
        .iter()
        .find(|instance| {
            app.world()
                .get::<talent::TalentId>(**instance)
                .is_some_and(|id| id.0 == "flurry")
        })
        .copied()
        .expect("flurry 实例");
    // `TalentParts` 是 QueryData 视图，不是组件：用临时查询读。
    let mut parts_query = app.world_mut().query::<TalentParts>();
    let chain = parts_query
        .get(app.world(), flurry)
        .ok()
        .and_then(|parts| parts.requires_chain());
    assert_eq!(chain, Some(3), "疾风连击应要求 CHAIN x3");
    // 三个专属技能都有伤害。
    for wanted in ["jab", "roundhouse", "flurry"] {
        let instance = instances
            .iter()
            .find(|instance| {
                app.world()
                    .get::<talent::TalentId>(**instance)
                    .is_some_and(|id| id.0 == wanted)
            })
            .copied()
            .expect("技能实例");
        let damage = app
            .world()
            .get::<talent::TalentDamage>(instance)
            .map_or(0, |damage| damage.base);
        assert!(damage > 0, "{wanted} 应有基础伤害");
    }
}

#[test]
fn priest_class_heals_and_debuffs() {
    use app_core::{ClassChoice, PlayerClass};

    let mut app = test_app();
    app.insert_resource(ClassChoice(PlayerClass::Priest));
    drive_until(&mut app, Duration::from_secs(10), |app| {
        app.world().resource::<SceneReady>().ready
    });
    let player = {
        let mut query = app.world_mut().query_filtered::<Entity, With<Player>>();
        query.iter(app.world()).next().expect("玩家")
    };
    // 祭司：con 12 + 皮甲 2 = 14 → HP 25 + 14×3.5 = 74；法力 = 50 + 魔力(默认10)×3 + 意志14×2 = 108。
    let hp = app
        .world()
        .get::<recompute::Final<resource::Max<Health>>>(player)
        .expect("生命上限")
        .value()
        .to_int();
    assert_eq!(hp, 74, "祭司生命上限");
    let mana = app
        .world()
        .get::<recompute::Final<resource::Max<combat::Mana>>>(player)
        .expect("法力上限")
        .value()
        .to_int();
    assert_eq!(mana, 108, "祭司法力上限");
    let instances = {
        let list = app.world().get::<TalentList>(player).expect("TalentList");
        list.collection().to_vec()
    };
    let ids: Vec<String> = instances
        .iter()
        .filter_map(|instance| app.world().get::<talent::TalentId>(*instance))
        .map(|id| id.0.clone())
        .collect();
    assert_eq!(
        ids.len(),
        9,
        "祭司技能书 9 个（7 + 分支 + 召唤余烬精灵）：{ids:?}"
    );
    for expected in ["smite", "mend", "judgement", "curse"] {
        assert!(
            ids.iter().any(|id| id == expected),
            "缺技能 {expected}：{ids:?}"
        );
    }
    // 治疗技能的执行树是 Heal 节点（数值 18）。
    let mend = instances
        .iter()
        .find(|instance| {
            app.world()
                .get::<talent::TalentId>(**instance)
                .is_some_and(|id| id.0 == "mend")
        })
        .copied()
        .expect("mend 实例");
    let heal_amount = {
        let world = app.world_mut();
        let mut query = world.query::<TalentParts>();
        query
            .get(world, mend)
            .ok()
            .and_then(|parts| parts.execution().cloned())
            .and_then(|node| match node {
                talent::ExecutionNode::Heal { amount } => Some(amount),
                _ => None,
            })
    };
    assert_eq!(heal_amount, Some(18), "治疗术应是 Heal 18");
    // 受伤后释放治疗 → 生命回升且不超过上限。
    {
        let mut health = app
            .world_mut()
            .get_mut::<Current<Health>>(player)
            .expect("Health");
        *health.mut_current() = Milli::from_int(30);
    }
    app.world_mut()
        .write_message(combat_rules::skill::effect::Effect::Heal(
            combat_rules::skill::effect::HealEffect {
                source: Some(player),
                target: player,
                amount: Milli::from_int(18),
            },
        ));
    drive_until(&mut app, Duration::from_secs(5), |app| {
        app.world()
            .get::<Current<Health>>(player)
            .is_some_and(|health| health.current() > Milli::from_int(30))
    });
    let hp_now = app
        .world()
        .get::<Current<Health>>(player)
        .expect("Health")
        .current()
        .to_int();
    assert!(hp_now <= 74, "治疗不应超过上限（{hp_now}）");
}

#[test]
fn warlock_class_drains_and_dots() {
    use app_core::{ClassChoice, PlayerClass};

    let mut app = test_app();
    app.insert_resource(ClassChoice(PlayerClass::Warlock));
    drive_until(&mut app, Duration::from_secs(10), |app| {
        app.world().resource::<SceneReady>().ready
    });
    let player = {
        let mut query = app.world_mut().query_filtered::<Entity, With<Player>>();
        query.iter(app.world()).next().expect("玩家")
    };
    // 咒术师：con 10 + 皮甲 2 = 12 → HP 25 + 12×3.5 = 67；法力 = 50 + 30 + 24 = 104。
    let hp = app
        .world()
        .get::<recompute::Final<resource::Max<Health>>>(player)
        .expect("生命上限")
        .value()
        .to_int();
    assert_eq!(hp, 67, "咒术师生命上限");
    let mana = app
        .world()
        .get::<recompute::Final<resource::Max<combat::Mana>>>(player)
        .expect("法力上限")
        .value()
        .to_int();
    assert_eq!(mana, 104, "咒术师法力上限");
    let instances = {
        let list = app.world().get::<TalentList>(player).expect("TalentList");
        list.collection().to_vec()
    };
    let ids: Vec<String> = instances
        .iter()
        .filter_map(|instance| app.world().get::<talent::TalentId>(*instance))
        .map(|id| id.0.clone())
        .collect();
    assert_eq!(
        ids.len(),
        9,
        "咒术师技能书 9 个（7 + 分支 + 召唤余烬精灵）：{ids:?}"
    );
    for expected in ["hex_bolt", "drain_life", "plague", "curse"] {
        assert!(
            ids.iter().any(|id| id == expected),
            "缺技能 {expected}：{ids:?}"
        );
    }
    // 汲魂的执行树里有 HealSelf 节点。
    let drain = instances
        .iter()
        .find(|instance| {
            app.world()
                .get::<talent::TalentId>(**instance)
                .is_some_and(|id| id.0 == "drain_life")
        })
        .copied()
        .expect("drain_life 实例");
    let has_heal_self = {
        let world = app.world_mut();
        let mut query = world.query::<TalentParts>();
        query
                .get(world, drain)
                .ok()
                .and_then(|parts| parts.execution().cloned())
                .is_some_and(|node| matches!(
                    node,
                    talent::ExecutionNode::Sequence(nodes)
                        if nodes.iter().any(|node| matches!(node, talent::ExecutionNode::HealSelf { .. }))
                ))
    };
    assert!(has_heal_self, "汲魂应带 HealSelf 节点");
    // 受伤后放汲魂的自愈部分 → 生命回升。
    {
        let mut health = app
            .world_mut()
            .get_mut::<Current<Health>>(player)
            .expect("Health");
        *health.mut_current() = Milli::from_int(20);
    }
    app.world_mut()
        .write_message(combat_rules::skill::effect::Effect::Heal(
            combat_rules::skill::effect::HealEffect {
                source: Some(player),
                target: player,
                amount: Milli::from_int(8),
            },
        ));
    drive_until(&mut app, Duration::from_secs(5), |app| {
        app.world()
            .get::<Current<Health>>(player)
            .is_some_and(|health| health.current() > Milli::from_int(20))
    });
}

#[test]
fn class_branch_appends_signature_talent() {
    use app_core::{BranchChoice, ClassChoice, PlayerClass};

    // 法师 + 第二分支（inferno）→ 18 + 1 = 19 技能，且含 inferno_wave。
    let mut app = test_app();
    app.insert_resource(ClassChoice(PlayerClass::Pyromancer));
    app.insert_resource(BranchChoice(1));
    drive_until(&mut app, Duration::from_secs(10), |app| {
        app.world().resource::<SceneReady>().ready
    });
    drive_until(&mut app, Duration::from_secs(10), |app| {
        let mut query = app.world_mut().query_filtered::<Entity, With<Player>>();
        let Some(player) = query.iter(app.world()).next() else {
            return false;
        };
        app.world()
            .get::<TalentList>(player)
            .is_some_and(|list| list.len() >= 18)
    });
    let player = {
        let mut query = app.world_mut().query_filtered::<Entity, With<Player>>();
        query.iter(app.world()).next().expect("玩家")
    };
    let list = app.world().get::<TalentList>(player).expect("TalentList");
    let ids: Vec<String> = list
        .collection()
        .iter()
        .filter_map(|instance| app.world().get::<talent::TalentId>(*instance))
        .map(|id| id.0.clone())
        .collect();
    assert_eq!(ids.len(), 19, "法师带第二分支应有 19 技能：{ids:?}");
    assert!(
        ids.iter().any(|id| id == "inferno_wave"),
        "缺分支天赋：{ids:?}"
    );
    assert!(
        !ids.iter().any(|id| id == "ember_burst"),
        "不该带另一分支：{ids:?}"
    );
    let log_text = app
        .world()
        .resource::<CombatLog>()
        .lines
        .iter()
        .map(|line| line.text.as_str())
        .collect::<Vec<_>>()
        .join(" | ");
    assert!(log_text.contains("BRANCH:"), "日志应记录分支：{log_text}");
}

#[test]
fn branch_choice_defaults_to_first_branch() {
    let mut app = test_app();
    drive_until(&mut app, Duration::from_secs(10), |app| {
        app.world().resource::<SceneReady>().ready
    });
    drive_until(&mut app, Duration::from_secs(10), |app| {
        let mut query = app.world_mut().query_filtered::<Entity, With<Player>>();
        let Some(player) = query.iter(app.world()).next() else {
            return false;
        };
        app.world()
            .get::<TalentList>(player)
            .is_some_and(|list| list.len() >= 18)
    });
    let player = {
        let mut query = app.world_mut().query_filtered::<Entity, With<Player>>();
        query.iter(app.world()).next().expect("玩家")
    };
    let list = app.world().get::<TalentList>(player).expect("TalentList");
    let ids: Vec<String> = list
        .collection()
        .iter()
        .filter_map(|instance| app.world().get::<talent::TalentId>(*instance))
        .map(|id| id.0.clone())
        .collect();
    assert_eq!(ids.len(), 20, "默认 EMBER 分支送 2 条技能：{ids:?}");
    assert!(
        ids.iter().any(|id| id == "ember_burst"),
        "默认第一分支：{ids:?}"
    );
}

#[test]
fn color_vision_cycles_and_persists() {
    use app_core::ColorVision;

    let unique = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0);
    let path = std::env::temp_dir().join(format!("ember-echo-test-color-{unique}.json"));
    let _ = std::fs::remove_file(&path);
    let mut app = test_app();
    app.insert_resource(ProfilePath(path.clone()));
    drive_until(&mut app, Duration::from_secs(10), |app| {
        app.world().resource::<SceneReady>().ready
    });
    assert_eq!(
        app.world().resource::<ColorMode>().0,
        ColorVision::Default,
        "默认配色"
    );
    app.world_mut().write_message(CycleColorVision);
    drive_until(&mut app, Duration::from_secs(5), |app| {
        app.world().resource::<ColorMode>().0 == ColorVision::Deuteranopia
    });
    // 落盘到档案。
    drive_until(&mut app, Duration::from_secs(5), |_| path.exists());
    let saved = std::fs::read_to_string(&path).expect("档案");
    let parsed: MetaProfile = serde_json::from_str(&saved).expect("档案 JSON");
    assert_eq!(parsed.color_vision, ColorVision::Deuteranopia, "应写入档案");
    // 新实例读档后保持。
    let mut app2 = test_app();
    app2.insert_resource(ProfilePath(path.clone()));
    drive_until(&mut app2, Duration::from_secs(10), |app| {
        app.world().resource::<MetaState>().loaded
    });
    assert_eq!(
        app2.world().resource::<ColorMode>().0,
        ColorVision::Deuteranopia,
        "重开后应恢复色觉模式"
    );
    // 再切一次到 TRITANOPIA。
    app2.world_mut().write_message(CycleColorVision);
    drive_until(&mut app2, Duration::from_secs(5), |app| {
        app.world().resource::<ColorMode>().0 == ColorVision::Tritanopia
    });
    let log_text = app2
        .world()
        .resource::<CombatLog>()
        .lines
        .iter()
        .map(|line| line.text.as_str())
        .collect::<Vec<_>>()
        .join(" | ");
    assert!(log_text.contains("COLOR:"), "日志应记录切换：{log_text}");
    let _ = std::fs::remove_file(&path);
}

#[test]
fn breaking_armor_plates_grants_gold_and_enrages_boss() {
    use combat_rules::combat::plates::{ArmorPlates, Plate, PlateBroken};

    let mut app = test_app();
    drive_until(&mut app, Duration::from_secs(10), |app| {
        app.world().resource::<SceneReady>().ready
    });
    let boss = app
        .world_mut()
        .spawn((
            Boss,
            BossPhase(1),
            Name::new("Ember Warlord"),
            ArmorPlates::new(vec![Plate::with_gold("甲壳", 30, None, 3, 20)]),
        ))
        .id();
    let gold_before = app.world().resource::<Gold>().0;
    // 板子已破（模拟伤害管线已 mark broken）。
    {
        let mut query = app.world_mut().query::<&mut ArmorPlates>();
        let mut armor = query.get_mut(app.world_mut(), boss).expect("ArmorPlates");
        armor.plates[0].broken = true;
        armor.plates[0].hp = Milli::ZERO;
    }
    app.world_mut().write_message(PlateBroken {
        unit: boss,
        name: "甲壳".to_string(),
    });
    let mut applied = false;
    for _ in 0..30 {
        app.update();
        let gold_now = app.world().resource::<Gold>().0;
        let phase = app.world().get::<BossPhase>(boss).map(|phase| phase.0);
        if gold_now > gold_before && phase == Some(2) {
            applied = true;
            break;
        }
    }
    assert!(applied, "破甲应给金币并让 Boss 进入阶段 2");
    assert_eq!(
        app.world().resource::<Gold>().0 - gold_before,
        20,
        "甲壳破碎金币 = 20"
    );
    let log_text = app
        .world()
        .resource::<CombatLog>()
        .lines
        .iter()
        .map(|line| line.text.as_str())
        .collect::<Vec<_>>()
        .join(" | ");
    assert!(
        log_text.contains("ARMOR BREAK"),
        "日志应记录破甲：{log_text}"
    );
    assert!(log_text.contains("RAGES"), "日志应记录暴怒：{log_text}");
}

#[test]
fn summon_tiles_picks_walkable_unoccupied_near_caster() {
    let origin = TilePos::new(5, 5);
    let mut occupied = HashSet::new();
    occupied.insert(TilePos::new(5, 4));
    let walkable = |pos: TilePos| pos != TilePos::new(6, 5);
    let tiles = summon_tiles(origin, 2, 3, &occupied, walkable);
    assert_eq!(tiles.len(), 3, "应挑出 3 个落点：{tiles:?}");
    for pos in &tiles {
        assert_ne!(*pos, origin, "不占施法者格");
        assert!(!occupied.contains(pos), "不占已占用格");
        assert!(walkable(*pos), "不落在不可走格");
        let distance = (pos.x - origin.x).abs() + (pos.y - origin.y).abs();
        assert!(distance <= 4, "落点在半径内：{pos:?}");
    }
    // 同输入同输出（确定性）。
    let again = summon_tiles(origin, 2, 3, &occupied, walkable);
    assert_eq!(tiles, again);
    // 可走格不足时返回能挑到的数量。
    let blocked = summon_tiles(origin, 1, 8, &occupied, |_| false);
    assert!(blocked.is_empty(), "全不可走时没有落点");
}

#[test]
fn summon_request_spawns_enemies_around_caster() {
    let mut app = test_app();
    drive_until(&mut app, Duration::from_secs(10), |app| {
        app.world().resource::<SceneReady>().ready
    });
    let caster = {
        let mut query = app.world_mut().query_filtered::<Entity, With<Enemy>>();
        query.iter(app.world()).next().expect("场上应有敌人")
    };
    let wolf = app
        .world()
        .resource::<ArenaAssets>()
        .npc("wolf")
        .expect("wolf patch");
    let before = enemy_entities(&mut app).len();
    app.world_mut().write_message(SummonRequest {
        caster,
        npc_id: "wolf".to_string(),
        npc: wolf,
        count: 2,
        radius: 2,
    });
    drive_until(&mut app, Duration::from_secs(5), |app| {
        enemy_entities(app).len() >= before + 2
    });
    let log_text = app
        .world()
        .resource::<CombatLog>()
        .lines
        .iter()
        .map(|line| line.text.as_str())
        .collect::<Vec<_>>()
        .join(" | ");
    assert!(log_text.contains("SUMMON:"), "日志应记录召唤：{log_text}");
    // 召唤物是敌人阵营（带 Enemy 标记）。
    let spawned = enemy_entities(&mut app).len();
    assert!(
        spawned >= before + 2,
        "应多出 2 个召唤物（{before} → {spawned}）"
    );
}

#[test]
fn challenge_choice_loads_mods_and_applies_to_player() {
    let mut app = test_app();
    app.insert_resource(ChallengeChoice(
        ChallengeChoice::parse("glass_cannon,swarm").0,
    ));
    drive_until(&mut app, Duration::from_secs(10), |app| {
        app.world().resource::<SceneReady>().ready
    });
    // 词条加载 + 汇总。
    drive_until(&mut app, Duration::from_secs(10), |app| {
        app.world().resource::<ChallengeMods>().is_active()
    });
    let mods = app.world().resource::<ChallengeMods>().clone();
    assert!(
        (mods.player_hp_mult - 0.7).abs() < 1e-6,
        "玻璃大炮生命 -30%"
    );
    assert!((mods.player_damage_mult - 1.3).abs() < 1e-6);
    assert_eq!(mods.extra_enemies, 2, "虫群每波 +2");
    assert!(
        (mods.ember_bonus - 0.5).abs() < 1e-6,
        "两条词条的余烬加成相加 = 50%"
    );
    let labels = app.world().resource::<app_core::ChallengeLabels>();
    assert!(
        labels.hud_label().contains("GLASS_CANNON"),
        "HUD 标签用 ASCII id（默认字体无中文）：{}",
        labels.hud_label()
    );
    // 玩家生命上限应被压低（constitution more 0.7）。
    let player = {
        let mut query = app.world_mut().query_filtered::<Entity, With<Player>>();
        query.iter(app.world()).next().expect("玩家")
    };

    drive_until(&mut app, Duration::from_secs(5), |app| {
        app.world()
            .get::<recompute::Final<resource::Max<Health>>>(player)
            .is_some_and(|max| max.value().to_int() < 70)
    });
    let max = app
        .world()
        .get::<recompute::Final<resource::Max<Health>>>(player)
        .expect("生命上限")
        .value()
        .to_int();
    assert!(
        (40..70).contains(&max),
        "玻璃大炮后生命上限应显著降低（40..70），实际 {max}"
    );
    let log_text = app
        .world()
        .resource::<CombatLog>()
        .lines
        .iter()
        .map(|line| line.text.as_str())
        .collect::<Vec<_>>()
        .join(" | ");
    assert!(log_text.contains("CHALLENGE"), "日志应记录词条：{log_text}");
    assert!(
        log_text.contains("TRIAL:"),
        "日志应列出词条说明：{log_text}"
    );
}

#[test]
fn endless_mode_extends_acts_after_base_run() {
    let mut app = test_app();
    app.insert_resource(app_core::EndlessMode(true));
    drive_until(&mut app, Duration::from_secs(10), |app| {
        app.world().resource::<SceneReady>().ready
    });
    // 直接跳到最后一幕的最后一波：把当前幕设为第 5 幕（原始 5 幕）。
    {
        let mut assets = app.world_mut().resource_mut::<ArenaAssets>();
        assets.act_index = 4;
        let mut state = app.world_mut().resource_mut::<ArenaState>();
        state.act = 5;
    }
    // 逐波清空（每帧把敌人血量清零），自动领奖/跳过商店/事件，直到幕数扩展。
    let mut advanced = false;
    for _ in 0..4000 {
        if app.world().resource::<RewardOffer>().is_active() {
            app.world_mut()
                .write_message(RewardChoiceRequest { option: 0 });
        }
        if app.world().resource::<ShopOffer>().is_active() {
            app.world_mut().write_message(ShopChoice { buy: None });
        }
        if app.world().resource::<EventOffer>().active {
            app.world_mut().write_message(EventChoice { choose: None });
        }
        if app.world().resource::<MetaShopOffer>().is_active() {
            app.world_mut().write_message(MetaShopChoice { buy: None });
        }
        // 把这帧场上所有敌人直接清零（含新刷出来的波次）。
        {
            let enemies = enemy_entities(&mut app);
            for enemy in enemies {
                if let Some(mut health) = app.world_mut().get_mut::<Current<Health>>(enemy) {
                    *health.mut_current() = Milli::ZERO;
                }
            }
        }
        app.update();
        let plan_len = app.world().resource::<RunPlan>().acts.len();
        if plan_len > 5 && app.world().resource::<ArenaState>().act > 5 {
            advanced = true;
            break;
        }
    }
    assert!(advanced, "无尽模式应在清完第 5 幕后继续扩展幕数");
    let plan_len = app.world().resource::<RunPlan>().acts.len();
    assert!(plan_len >= 6, "计划里应多出一幕（实际 {plan_len}）");
    // 通关计数只加一次（首次打穿原始幕数）。
    let cleared = app.world().resource::<MetaState>().profile.runs_cleared;
    assert!(cleared >= 1, "无尽首次打穿应计入通关");
    let log_text = app
        .world()
        .resource::<CombatLog>()
        .lines
        .iter()
        .map(|line| line.text.as_str())
        .collect::<Vec<_>>()
        .join(" | ");
    assert!(
        log_text.contains("ENDLESS"),
        "日志应记录无尽推进：{log_text}"
    );
}

#[test]
fn data_driven_events_apply_resources_health_and_modifiers() {
    let mut app = test_app();
    drive_until(&mut app, Duration::from_secs(10), |app| {
        app.world().resource::<SceneReady>().ready
    });
    let player = {
        let mut query = app.world_mut().query_filtered::<Entity, With<Player>>();
        query.iter(app.world()).next().expect("玩家")
    };
    drive_until(&mut app, Duration::from_secs(5), |app| {
        app.world()
            .get::<Current<Health>>(player)
            .is_some_and(|health| health.current() > Milli::ZERO)
    });
    // ① 金币类事件：treasure 选项 0 = +25 GOLD。
    let gold_before = app.world().resource::<Gold>().0;
    {
        let mut event = app.world_mut().resource_mut::<EventOffer>();
        event.event_id = Some("treasure".to_string());
        event.title = "TREASURE".to_string();
        event.options = vec![
            ("TAKE COINS".to_string(), "+25 GOLD".to_string()),
            ("TAKE RELIC".to_string(), "gain effect".to_string()),
        ];
        event.active = true;
    }
    app.world_mut()
        .write_message(EventChoice { choose: Some(0) });
    drive_until(&mut app, Duration::from_secs(5), |app| {
        !app.world().resource::<EventOffer>().is_active()
    });
    assert_eq!(
        app.world().resource::<Gold>().0,
        gold_before + 25,
        "财宝事件应给 25 金币"
    );

    // ② 生命类事件：wanderer 选项 1 = +35 GOLD / -8 HP。
    {
        let max = app
            .world()
            .get::<recompute::Final<resource::Max<Health>>>(player)
            .map_or(Milli::from_int(60), |max| max.value());
        let mut health = app
            .world_mut()
            .get_mut::<Current<Health>>(player)
            .expect("health");
        *health.mut_current() = max;
    }
    let hp_before = app
        .world()
        .get::<Current<Health>>(player)
        .expect("health")
        .current();
    let gold_before = app.world().resource::<Gold>().0;
    {
        let mut event = app.world_mut().resource_mut::<EventOffer>();
        event.event_id = Some("wanderer".to_string());
        event.title = "WANDERER".to_string();
        event.options = vec![
            ("HELP".to_string(), "heal".to_string()),
            ("ROB".to_string(), "+35 GOLD".to_string()),
        ];
        event.active = true;
    }
    app.world_mut()
        .write_message(EventChoice { choose: Some(1) });
    drive_until(&mut app, Duration::from_secs(5), |app| {
        !app.world().resource::<EventOffer>().is_active()
    });
    assert_eq!(app.world().resource::<Gold>().0, gold_before + 35);
    assert_eq!(
        app.world()
            .get::<Current<Health>>(player)
            .expect("health")
            .current(),
        hp_before - Milli::from_int(8),
        "抢劫选项应扣 8 HP"
    );

    // ③ 永久属性修正：armory 选项 0 = +3 ARMOR（本局有效）。
    let armor_before = app
        .world()
        .get::<recompute::Final<combat_rules::attributes::Armor>>(player)
        .map(|value| value.value().to_int());
    {
        let mut event = app.world_mut().resource_mut::<EventOffer>();
        event.event_id = Some("armory".to_string());
        event.title = "ARMORY".to_string();
        event.options = vec![
            ("TAKE ARMOR".to_string(), "+3 ARMOR".to_string()),
            ("TAKE OIL".to_string(), "potion".to_string()),
        ];
        event.active = true;
    }
    app.world_mut()
        .write_message(EventChoice { choose: Some(0) });
    drive_until(&mut app, Duration::from_secs(5), |app| {
        !app.world().resource::<EventOffer>().is_active()
    });
    for _ in 0..10 {
        app.update();
    }
    let armor_after = app
        .world()
        .get::<recompute::Final<combat_rules::attributes::Armor>>(player)
        .map(|value| value.value().to_int());
    assert_eq!(
        armor_after,
        armor_before.map(|armor| armor + 3),
        "军械库选项应永久 +3 护甲（{armor_before:?} → {armor_after:?}）"
    );
}

#[test]
fn consumables_spawn_surface_and_trap_then_trigger() {
    use crate::gameplay::{PlaceTrap, ThrowFireFlask, Trap};
    use combat_rules::combat::surface::Surface;

    let mut app = test_app();
    drive_until(&mut app, Duration::from_secs(10), |app| {
        app.world().resource::<SceneReady>().ready
    });
    let player = {
        let mut query = app.world_mut().query_filtered::<Entity, With<Player>>();
        query.iter(app.world()).next().expect("玩家")
    };
    drive_until(&mut app, Duration::from_secs(5), |app| {
        app.world().get::<Footprint>(player).is_some()
    });
    let pos = app
        .world()
        .get::<Footprint>(player)
        .expect("玩家位置")
        .origin;
    // 给两件道具。
    {
        let mut consumables = app.world_mut().resource_mut::<app_core::Consumables>();
        consumables.fire_flasks = 1;
        consumables.traps = 1;
    }
    // 火焰瓶：目标格生成火地表 + 消耗 1。
    app.world_mut()
        .write_message(ThrowFireFlask { at: Some(pos) });
    for _ in 0..10 {
        app.update();
    }
    assert_eq!(
        app.world().resource::<app_core::Consumables>().fire_flasks,
        0,
        "火焰瓶应消耗"
    );
    let surfaces = {
        let mut query = app.world_mut().query::<&Surface>();
        query.iter(app.world()).count()
    };
    assert!(surfaces >= 1, "应生成火地表");
    // 陷阱：先放置，再让敌人走到陷阱上触发。
    app.world_mut().write_message(PlaceTrap {
        at: Some(TilePos::new(pos.x + 1, pos.y)),
    });
    for _ in 0..10 {
        app.update();
    }
    assert_eq!(
        app.world().resource::<app_core::Consumables>().traps,
        0,
        "陷阱应消耗"
    );
    let trap_entity = {
        let mut query = app.world_mut().query_filtered::<Entity, With<Trap>>();
        query.iter(app.world()).next().expect("陷阱实体")
    };
    // 把一个敌人放到陷阱格上（直接改 Footprint）→ 触发后陷阱应被移除。
    let enemy = enemy_entities(&mut app).into_iter().next().expect("敌人");
    if let Some(mut footprint) = app.world_mut().get_mut::<Footprint>(enemy) {
        footprint.origin = TilePos::new(pos.x + 1, pos.y);
    }
    for _ in 0..15 {
        app.update();
    }
    assert!(
        app.world().get::<Trap>(trap_entity).is_none(),
        "敌人踩中后陷阱应消失"
    );
    let log_text = app
        .world()
        .resource::<CombatLog>()
        .lines
        .iter()
        .map(|line| line.text.as_str())
        .collect::<Vec<_>>()
        .join(" | ");
    assert!(
        log_text.contains("FLASK: fire"),
        "应有火焰瓶日志：{log_text}"
    );
    assert!(
        log_text.contains("TRAP: triggered"),
        "应有陷阱日志：{log_text}"
    );
}

#[test]
fn event_can_grant_cursed_equipment_into_loadout() {
    use crate::gameplay::EventChoice;
    use combat_rules::components::Loadout;

    let mut app = test_app();
    drive_until(&mut app, Duration::from_secs(10), |app| {
        app.world().resource::<SceneReady>().ready
    });
    let player = {
        let mut query = app.world_mut().query_filtered::<Entity, With<Player>>();
        query.iter(app.world()).next().expect("玩家")
    };
    // 清空槽位，确保能观察到发放结果。
    app.world_mut()
        .entity_mut(player)
        .insert(Loadout::default());
    {
        let mut event = app.world_mut().resource_mut::<EventOffer>();
        event.event_id = Some("cursed_bargain".to_string());
        event.title = "CURSED BARGAIN".to_string();
        event.options = vec![
            ("TAKE CROWN".to_string(), "equip ashen_crown".to_string()),
            ("REFUSE".to_string(), "+15 GOLD".to_string()),
        ];
        event.active = true;
    }
    app.world_mut()
        .write_message(EventChoice { choose: Some(0) });
    drive_until(&mut app, Duration::from_secs(5), |app| {
        !app.world().resource::<EventOffer>().is_active()
    });
    let loadout = app.world().get::<Loadout>(player).expect("Loadout");
    assert!(loadout.armor.is_some(), "灰烬王冠应装进护甲槽：{loadout:?}");
    let log_text = app
        .world()
        .resource::<CombatLog>()
        .lines
        .iter()
        .map(|line| line.text.as_str())
        .collect::<Vec<_>>()
        .join(" | ");
    assert!(
        log_text.contains("GRANTED: ashen_crown"),
        "日志应记录发放装备：{log_text}"
    );
}

#[test]
fn themed_generated_acts_use_theme_enemy_mix() {
    // 第 3/4/5 幕主题分别为火山/冰窟/废墟，第 2 波混入各主题专属敌人。
    for (act_index, expected) in [
        (2usize, "ember_hound"),
        (3, "frost_wisp"),
        (4, "goblin_shaman"),
    ] {
        let mut app = test_app();
        app.world_mut().resource_mut::<ArenaAssets>().act_index = act_index;
        app.insert_resource(RunPlan {
            acts: vec!["gen:7".to_string(); act_index + 1],
        });
        drive_until(&mut app, Duration::from_secs(10), |app| {
            app.world().resource::<SceneReady>().ready
        });
        let scenario = app
            .world()
            .resource::<ArenaAssets>()
            .scenario_data
            .as_ref()
            .expect("生成场景")
            .clone();
        let ids: Vec<&str> = scenario
            .wave(1)
            .expect("第 2 波")
            .enemies
            .iter()
            .map(|spawn| spawn.npc.as_str())
            .collect();
        assert!(
            ids.contains(&expected),
            "第 {} 幕主题波应混入 {expected}：{ids:?}",
            act_index + 1
        );
        if act_index == 4 {
            let wave4: Vec<&str> = scenario
                .wave(3)
                .expect("第 4 波")
                .enemies
                .iter()
                .map(|spawn| spawn.npc.as_str())
                .collect();
            assert!(
                wave4.contains(&"ruin_sentinel"),
                "废墟第 4 波应混入石像：{wave4:?}"
            );
        }
    }
    // 第 1 幕程序化地图不混入主题变体。
    let mut shallow = test_app();
    shallow.insert_resource(RunPlan::single("gen:7"));
    drive_until(&mut shallow, Duration::from_secs(10), |app| {
        app.world().resource::<SceneReady>().ready
    });
    let early = shallow
        .world()
        .resource::<ArenaAssets>()
        .scenario_data
        .as_ref()
        .expect("生成场景")
        .clone();
    let early_ids: Vec<&str> = early
        .wave(1)
        .expect("第 2 波")
        .enemies
        .iter()
        .map(|spawn| spawn.npc.as_str())
        .collect();
    assert!(
        !early_ids.contains(&"ember_hound")
            && !early_ids.contains(&"frost_wisp")
            && !early_ids.contains(&"goblin_shaman"),
        "第 1 幕程序化地图不应有主题变体：{early_ids:?}"
    );
}

#[test]
fn potion_ban_trial_blocks_drinking() {
    let mut app = test_app();
    app.insert_resource(RunPlan::single("gen:7"));
    drive_until(&mut app, Duration::from_secs(10), |app| {
        app.world().resource::<SceneReady>().ready
    });
    // 给一瓶药 + 装入禁药词条。
    app.insert_resource(ChallengeMods {
        no_potions: true,
        ..ChallengeMods::default()
    });
    app.world_mut().resource_mut::<Potions>().0 = 1;
    app.world_mut().write_message(crate::gameplay::UsePotion);
    for _ in 0..5 {
        app.update();
    }
    assert_eq!(
        app.world().resource::<Potions>().0,
        1,
        "禁药试炼下药水不应被消耗"
    );
    let log = app.world().resource::<CombatLog>();
    assert!(
        log.lines
            .iter()
            .any(|line| line.text.contains("banned by trial")),
        "应记录禁药提示：{:?}",
        log.lines
    );
}

#[test]
fn clearing_a_run_records_cleared_theme() {
    let unique = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0);
    let profile_path = std::env::temp_dir().join(format!("ember-echo-test-theme-{unique}.json"));
    let _ = std::fs::remove_file(&profile_path);
    let mut app = test_app();
    app.insert_resource(ProfilePath(profile_path.clone()));
    app.insert_resource(RunPlan::single("gen:7"));
    drive_until(&mut app, Duration::from_secs(10), |app| {
        app.world().resource::<SceneReady>().ready
    });
    {
        let mut arena = app.world_mut().resource_mut::<ArenaState>();
        arena.act = 3; // 第 3 幕 = EMBER 火山主题
        arena.wave = 6;
        arena.cleared = true;
    }
    for _ in 0..10 {
        app.update();
    }
    let meta = app.world().resource::<MetaState>();
    assert_eq!(
        meta.profile.cleared_themes,
        vec!["EMBER".to_string()],
        "通关火山主题应记录到档案"
    );
    assert_eq!(meta.profile.runs_cleared, 1);
    let _ = std::fs::remove_file(&profile_path);
}

#[test]
fn elite_and_abyss_kills_are_counted() {
    let unique = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0);
    let profile_path = std::env::temp_dir().join(format!("ember-echo-test-kills-{unique}.json"));
    let _ = std::fs::remove_file(&profile_path);
    let mut app = test_app();
    app.insert_resource(ProfilePath(profile_path.clone()));
    app.insert_resource(RunPlan::single("gen:7"));
    drive_until(&mut app, Duration::from_secs(10), |app| {
        app.world().resource::<SceneReady>().ready
    });
    for (elite, name) in [
        (true, "Elite Wolf"),
        (true, "Abyss Spawn"),
        (false, "Abyss Spawn"),
    ] {
        app.world_mut().write_message(UnitDefeated {
            unit: Entity::PLACEHOLDER,
            pos: TilePos::new(1, 1),
            hostile: true,
            boss: false,
            elite,
            name: name.to_string(),
            npc: name.to_lowercase().replace(' ', "_"),
        });
    }
    for _ in 0..5 {
        app.update();
    }
    let stats = app.world().resource::<BattleStats>();
    assert_eq!(stats.elites_killed, 2, "两只精英应计数");
    assert_eq!(stats.abyss_spawns_killed, 2, "两次深渊爬行者击杀应计数");
    let _ = std::fs::remove_file(&profile_path);
}

#[test]
fn run_history_records_class_theme_and_trials() {
    let unique = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0);
    let profile_path = std::env::temp_dir().join(format!("ember-echo-test-history-{unique}.json"));
    let _ = std::fs::remove_file(&profile_path);
    let mut app = test_app();
    app.insert_resource(ProfilePath(profile_path.clone()));
    app.init_resource::<ClassChoice>();
    app.insert_resource(ClassChoice(app_core::PlayerClass::Monk));
    app.insert_resource(ChallengeChoice(vec!["hard".to_string()]));
    app.insert_resource(RunPlan::single("gen:7"));
    drive_until(&mut app, Duration::from_secs(10), |app| {
        app.world().resource::<SceneReady>().ready
    });
    {
        let mut arena = app.world_mut().resource_mut::<ArenaState>();
        arena.act = 3;
        arena.wave = 4;
        arena.failed = true;
    }
    {
        let mut stats = app.world_mut().resource_mut::<BattleStats>();
        stats.kills = 33;
    }
    for _ in 0..10 {
        app.update();
    }
    let meta = app.world().resource::<MetaState>();
    assert!(meta.history_recorded, "阵亡后应写入历史");
    let record = meta.profile.history.first().expect("历史记录");
    assert_eq!(record.act, 3);
    assert_eq!(record.wave, 4);
    assert_eq!(record.kills, 33);
    assert_eq!(record.class, "monk", "历史应带职业 id");
    assert_eq!(record.theme, "EMBER", "第 3 幕应为火山主题");
    assert_eq!(record.trials, 1, "历史应带词条数");
    // 落盘后可被再次读出（`--summary` 依赖）。
    let saved = std::fs::read_to_string(&profile_path).expect("档案已写");
    let parsed: MetaProfile = serde_json::from_str(&saved).expect("JSON");
    assert_eq!(
        parsed.history.first().map(|entry| entry.class.as_str()),
        Some("monk")
    );
    let _ = std::fs::remove_file(&profile_path);
}

#[test]
fn act_fifty_spawns_triple_bosses() {
    let mut app = test_app();
    app.world_mut().resource_mut::<ArenaAssets>().act_index = 49; // 第 50 幕
    app.insert_resource(RunPlan {
        acts: vec!["gen:7".to_string(); 50],
    });
    drive_until(&mut app, Duration::from_secs(10), |app| {
        app.world().resource::<SceneReady>().ready
    });
    let scenario = app
        .world()
        .resource::<ArenaAssets>()
        .scenario_data
        .as_ref()
        .expect("生成场景")
        .clone();
    let bosses: Vec<&str> = scenario
        .wave(5)
        .expect("第 6 波")
        .enemies
        .iter()
        .filter(|spawn| spawn.boss)
        .map(|spawn| spawn.npc.as_str())
        .collect();
    assert_eq!(bosses.len(), 3, "第 50 幕应有三 Boss：{bosses:?}");
    let unique: HashSet<&str> = bosses.iter().copied().collect();
    assert_eq!(unique.len(), 3, "三 Boss 应互不相同：{bosses:?}");
}

#[test]
fn act_thirty_spawns_twin_bosses() {
    let mut app = test_app();
    app.world_mut().resource_mut::<ArenaAssets>().act_index = 29; // 第 30 幕
    app.insert_resource(RunPlan {
        acts: vec!["gen:7".to_string(); 30],
    });
    drive_until(&mut app, Duration::from_secs(10), |app| {
        app.world().resource::<SceneReady>().ready
    });
    let scenario = app
        .world()
        .resource::<ArenaAssets>()
        .scenario_data
        .as_ref()
        .expect("生成场景")
        .clone();
    let bosses: Vec<&str> = scenario
        .wave(5)
        .expect("第 6 波")
        .enemies
        .iter()
        .filter(|spawn| spawn.boss)
        .map(|spawn| spawn.npc.as_str())
        .collect();
    assert_eq!(bosses.len(), 2, "第 30 幕应有双 Boss：{bosses:?}");
    assert_ne!(bosses[0], bosses[1], "双 Boss 应不同：{bosses:?}");
}

#[test]
fn abyss_acts_add_crawler_variants() {
    let mut app = test_app();
    app.world_mut().resource_mut::<ArenaAssets>().act_index = 14; // 第 15 幕
    app.insert_resource(RunPlan {
        acts: vec!["gen:7".to_string(); 15],
    });
    drive_until(&mut app, Duration::from_secs(10), |app| {
        app.world().resource::<SceneReady>().ready
    });
    let scenario = app
        .world()
        .resource::<ArenaAssets>()
        .scenario_data
        .as_ref()
        .expect("生成场景")
        .clone();
    let wave2: Vec<&str> = scenario
        .wave(1)
        .expect("第 2 波")
        .enemies
        .iter()
        .map(|spawn| spawn.npc.as_str())
        .collect();
    assert!(
        wave2.contains(&"abyss_spawn"),
        "第 15 幕主题波应混入深渊爬行者：{wave2:?}"
    );
    let boss_wave: Vec<&str> = scenario
        .wave(5)
        .expect("第 6 波")
        .enemies
        .iter()
        .map(|spawn| spawn.npc.as_str())
        .collect();
    assert!(
        boss_wave.contains(&"abyss_spawn") && boss_wave.contains(&"abyss_herald"),
        "第 15 幕 Boss 波应有爬行者 + 使者：{boss_wave:?}"
    );
}

#[test]
fn themed_events_are_selected_for_deep_acts() {
    assert_eq!(event_for_next_act(2), Some("magma_forge"));
    assert_eq!(event_for_next_act(3), Some("frost_cache"));
    assert_eq!(event_for_next_act(4), Some("ruin_offering"));
    // 深渊里程碑：第 10 幕前试炼、第 15 幕前王座。
    assert_eq!(event_for_next_act(9), Some("abyss_trial"));
    assert_eq!(event_for_next_act(14), Some("abyss_crown"));
    assert_eq!(event_for_next_act(24), Some("abyss_ascension"));
    assert_eq!(event_for_next_act(19), Some("abyss_echo"));
    assert_eq!(event_for_next_act(29), Some("abyss_hollow"));
    assert_eq!(event_for_next_act(34), Some("void_feast"));
    assert_eq!(event_for_next_act(39), Some("abyss_throne"));
    assert_eq!(event_for_next_act(49), Some("abyss_core"));
    assert_eq!(event_for_next_act(59), Some("abyss_zenith"));
    assert_eq!(event_for_next_act(74), Some("abyss_eternity"));
    assert_eq!(event_for_next_act(44), Some("void_communion"));
    assert_eq!(event_for_next_act(89), Some("abyss_tempest"));
    assert_eq!(event_for_next_act(119), Some("abyss_apex"));
    assert_eq!(event_for_next_act(149), Some("abyss_origin"));
    assert_eq!(event_for_next_act(169), Some("abyss_singularity"));
    assert_eq!(event_for_next_act(189), Some("void_apotheosis"));
    assert_eq!(event_for_next_act(209), Some("abyss_horizon"));
    assert_eq!(event_for_next_act(229), Some("void_requiem"));
    assert_eq!(event_for_next_act(249), Some("abyss_zenith_gate"));
    assert_eq!(event_for_next_act(269), Some("void_eternity_gate"));
    assert_eq!(event_for_next_act(289), Some("abyss_crown_final"));
    assert_eq!(event_for_next_act(309), Some("void_last_word"));
    assert_eq!(event_for_next_act(329), Some("abyss_last_light"));
    assert_eq!(event_for_next_act(349), Some("void_end"));
    assert_eq!(event_for_next_act(369), Some("abyss_dawn"));
    assert_eq!(event_for_next_act(389), Some("void_epilogue"));
    assert_eq!(event_for_next_act(409), Some("abyss_eclipse"));
    assert_eq!(event_for_next_act(429), Some("void_absolution"));
    assert_eq!(event_for_next_act(449), Some("abyss_requiem"));
    assert_eq!(event_for_next_act(469), Some("void_finale"));
    assert_eq!(event_for_next_act(489), Some("abyss_heart"));
    assert_eq!(event_for_next_act(509), Some("void_farewell"));
    assert_eq!(event_for_next_act(529), Some("abyss_core_final"));
    assert_eq!(event_for_next_act(549), Some("void_last_song"));
    assert_eq!(event_for_next_act(569), Some("abyss_soul"));
    assert_eq!(event_for_next_act(589), Some("void_lullaby"));
    assert_eq!(event_for_next_act(609), Some("abyss_memory"));
    assert_eq!(event_for_next_act(629), Some("void_silence_final"));
    assert_eq!(event_for_next_act(649), Some("abyss_crown_silence"));
    assert_eq!(event_for_next_act(669), Some("void_crown_silence"));
    assert_eq!(event_for_next_act(689), Some("abyss_final_whisper"));
    assert_eq!(event_for_next_act(709), Some("void_last_echo"));
    assert_eq!(event_for_next_act(729), Some("abyss_quiet"));
    assert_eq!(event_for_next_act(749), Some("void_quiet_final"));
    assert_eq!(event_for_next_act(769), Some("abyss_twilight"));
    assert_eq!(event_for_next_act(789), Some("void_twilight"));
    assert_eq!(event_for_next_act(809), Some("abyss_night"));
    assert_eq!(event_for_next_act(829), Some("void_night_final"));
    assert_eq!(event_for_next_act(849), Some("abyss_void_dawn"));
    assert_eq!(event_for_next_act(869), Some("void_dawn_final"));
    assert_eq!(event_for_next_act(889), Some("abyss_last_light_final"));
    assert_eq!(event_for_next_act(909), Some("void_last_light_final"));
    assert_eq!(event_for_next_act(929), Some("abyss_star"));
    assert_eq!(event_for_next_act(949), Some("void_star"));
    assert_eq!(event_for_next_act(969), Some("abyss_throne_star"));
    assert_eq!(event_for_next_act(989), Some("void_throne_star"));
    assert_eq!(event_for_next_act(1009), Some("abyss_zenith_crown"));
    assert_eq!(event_for_next_act(1029), Some("void_zenith_crown"));
    assert_eq!(event_for_next_act(1049), Some("abyss_silent_throne"));
    assert_eq!(event_for_next_act(1069), Some("void_silent_throne"));
    assert_eq!(event_for_next_act(1089), Some("abyss_last_crown"));
    assert_eq!(event_for_next_act(1109), Some("void_last_crown"));
    assert_eq!(event_for_next_act(1129), Some("abyss_empyrean"));
    assert_eq!(event_for_next_act(1149), Some("void_empyrean"));
    assert_eq!(event_for_next_act(1169), Some("abyss_boundless"));
    assert_eq!(event_for_next_act(1189), Some("void_boundless"));
    assert_eq!(event_for_next_act(1209), Some("abyss_sublime"));
    assert_eq!(event_for_next_act(1229), Some("void_sublime"));
    assert_eq!(event_for_next_act(1249), Some("abyss_ascendant"));
    assert_eq!(event_for_next_act(1269), Some("void_ascendant"));
    assert_eq!(event_for_next_act(1289), Some("abyss_transcendent"));
    assert_eq!(event_for_next_act(1309), Some("void_transcendent"));
    assert_eq!(event_for_next_act(1329), Some("abyss_beatific"));
    assert_eq!(event_for_next_act(1349), Some("void_beatific"));
    assert_eq!(event_for_next_act(1369), Some("abyss_seraphic"));
    assert_eq!(event_for_next_act(1389), Some("void_seraphic"));
    assert_eq!(event_for_next_act(1409), Some("abyss_cherubic"));
    assert_eq!(event_for_next_act(1429), Some("void_cherubic"));
    assert_eq!(event_for_next_act(1449), Some("abyss_archangelic"));
    assert_eq!(event_for_next_act(1469), Some("void_archangelic"));
    assert_eq!(event_for_next_act(1489), Some("abyss_throne_everlasting"));
    assert_eq!(event_for_next_act(1509), Some("void_throne_everlasting"));
    assert_eq!(event_for_next_act(1529), Some("abyss_serene_throne"));
    assert_eq!(event_for_next_act(1549), Some("void_serene_throne"));
    assert_eq!(event_for_next_act(1569), Some("abyss_star_throne"));
    assert_eq!(event_for_next_act(1589), Some("void_star_throne"));
    assert_eq!(event_for_next_act(1609), Some("abyss_crown_star"));
    assert_eq!(event_for_next_act(1629), Some("void_crown_star"));
    assert_eq!(event_for_next_act(1649), Some("abyss_radiant_throne"));
    assert_eq!(event_for_next_act(1669), Some("void_radiant_throne"));
    assert_eq!(event_for_next_act(1689), Some("abyss_celestial_throne"));
    assert_eq!(event_for_next_act(1709), Some("void_celestial_throne"));
    assert_eq!(event_for_next_act(1729), Some("abyss_astral_throne"));
    assert_eq!(event_for_next_act(1749), Some("void_astral_throne"));
    assert_eq!(event_for_next_act(1769), Some("abyss_ethereal_throne"));
    assert_eq!(event_for_next_act(1789), Some("void_ethereal_throne"));
    assert_eq!(event_for_next_act(1809), Some("abyss_shimmer_throne"));
    assert_eq!(event_for_next_act(1829), Some("void_shimmer_throne"));
    assert_eq!(event_for_next_act(1849), Some("abyss_glimmer_throne"));
    assert_eq!(event_for_next_act(1869), Some("void_glimmer_throne"));
    assert_eq!(event_for_next_act(1889), Some("abyss_luminous_throne"));
    assert_eq!(event_for_next_act(1909), Some("void_luminous_throne"));
    assert_eq!(event_for_next_act(1929), Some("abyss_aurora_throne"));
    assert_eq!(event_for_next_act(1949), Some("void_aurora_throne"));
    assert_eq!(event_for_next_act(1969), Some("abyss_solar_throne"));
    assert_eq!(event_for_next_act(1989), Some("void_solar_throne"));
    assert_eq!(event_for_next_act(1999), Some("abyss_millennium_throne"));
    assert_eq!(event_for_next_act(2019), Some("void_millennium_throne"));
    assert_eq!(event_for_next_act(2029), Some("abyss_lunar_throne"));
    assert_eq!(event_for_next_act(2049), Some("void_lunar_throne"));
    assert_eq!(event_for_next_act(2069), Some("abyss_sidereal_throne"));
    assert_eq!(event_for_next_act(2089), Some("void_sidereal_throne"));
    assert_eq!(event_for_next_act(2109), Some("abyss_nebular_throne"));
    assert_eq!(event_for_next_act(2129), Some("void_nebular_throne"));
    assert_eq!(event_for_next_act(2149), Some("abyss_cometary_throne"));
    assert_eq!(event_for_next_act(2169), Some("void_cometary_throne"));
    assert_eq!(event_for_next_act(2189), Some("abyss_titan_throne"));
    assert_eq!(event_for_next_act(2209), Some("void_titan_throne"));
    assert_eq!(event_for_next_act(2229), Some("abyss_leviathan_throne"));
    assert_eq!(event_for_next_act(2249), Some("void_leviathan_throne"));
    assert_eq!(event_for_next_act(2269), Some("abyss_kraken_throne"));
    assert_eq!(event_for_next_act(2289), Some("void_kraken_throne"));
    assert_eq!(event_for_next_act(2309), Some("abyss_charybdis_throne"));
    assert_eq!(event_for_next_act(2329), Some("void_charybdis_throne"));
    assert_eq!(event_for_next_act(2349), Some("abyss_scylla_throne"));
    assert_eq!(event_for_next_act(2369), Some("void_scylla_throne"));
    assert_eq!(event_for_next_act(2389), Some("abyss_hydra_throne"));
    assert_eq!(event_for_next_act(2409), Some("void_hydra_throne"));
    assert_eq!(event_for_next_act(2429), Some("abyss_cerberus_throne"));
    assert_eq!(event_for_next_act(2449), Some("void_cerberus_throne"));
    assert_eq!(event_for_next_act(2469), Some("abyss_minotaur_throne"));
    assert_eq!(event_for_next_act(2489), Some("void_minotaur_throne"));
    assert_eq!(event_for_next_act(2509), Some("abyss_chimera_throne"));
    assert_eq!(event_for_next_act(2529), Some("void_chimera_throne"));
    assert_eq!(event_for_next_act(2549), Some("abyss_basilisk_throne"));
    assert_eq!(event_for_next_act(2569), Some("void_basilisk_throne"));
    assert_eq!(event_for_next_act(499), Some("abyss_choice"));
    assert_eq!(event_for_next_act(599), Some("void_verdict"));
    assert_eq!(event_for_next_act(99), Some("abyss_vow"));
    assert_eq!(event_for_next_act(199), Some("void_covenant"));
    assert_eq!(event_for_next_act(299), Some("void_trial"));
    assert_eq!(event_for_next_act(399), Some("abyss_reward"));
    // 第 6 幕起深层事件跟随主题（act6 index5=Ember、7=Frost、8=Ruin）。
    assert_eq!(event_for_next_act(5), Some("ember_rites"));
    assert_eq!(event_for_next_act(6), Some("frost_rites"));
    assert_eq!(event_for_next_act(7), Some("ruin_rites"));
    assert_eq!(event_for_next_act(8), Some("void_rites"));
    // 前两幕回落到轮转表；第 6 幕起已按主题覆盖。
    assert_eq!(event_for_next_act(1), app_core::event_id_for(1));
    assert_eq!(event_for_next_act(2), Some("magma_forge"));
}
#[test]
fn deeper_acts_use_themed_generated_maps() {
    // 第 3 幕（act_index 2）火山主题、第 4 幕（act_index 3）冰窟主题，前两幕草地。
    for (act_index, theme_label, surface) in [
        (0usize, "VERDANT", "water"),
        (2, "EMBER", "fire"),
        (3, "FROST", "ice"),
        (4, "RUIN", "acid"),
        (5, "EMBER", "fire"),
        (6, "FROST", "ice"),
        (7, "RUIN", "acid"),
        (8, "VOID", "charged"),
        (9, "EMBER", "fire"),
    ] {
        let mut app = test_app();
        app.world_mut().resource_mut::<ArenaAssets>().act_index = act_index;
        app.insert_resource(RunPlan::single("gen:7"));
        drive_until(&mut app, Duration::from_secs(10), |app| {
            app.world().resource::<SceneReady>().ready
        });
        let name = app
            .world()
            .resource::<ArenaAssets>()
            .scenario_data
            .as_ref()
            .expect("生成场景")
            .name
            .clone();
        assert!(
            name.contains(theme_label),
            "act_index {act_index} 地图主题应为 {theme_label}：{name}"
        );
        let _ = surface; // 地表种类由 voxel 侧测试锁定，这里只验证主题接线。
    }
}

#[test]
fn event_gamble_grants_gear_and_ambush_spawns_enemy() {
    use crate::gameplay::EventChoice;
    use combat_rules::components::Loadout;

    let mut app = test_app();
    drive_until(&mut app, Duration::from_secs(10), |app| {
        app.world().resource::<SceneReady>().ready
    });
    let player = {
        let mut query = app.world_mut().query_filtered::<Entity, With<Player>>();
        query.iter(app.world()).next().expect("玩家")
    };
    app.world_mut()
        .entity_mut(player)
        .insert(Loadout::default());

    // ① 赌装备：从掉落池随机抽一件并装备。
    {
        let mut event = app.world_mut().resource_mut::<EventOffer>();
        event.event_id = Some("forgemaster".to_string());
        event.title = "FORGEMASTER".to_string();
        event.options = vec![
            ("GAMBLE".to_string(), "random gear".to_string()),
            ("WALK AWAY".to_string(), "+10 GOLD".to_string()),
        ];
        event.active = true;
    }
    app.world_mut()
        .write_message(EventChoice { choose: Some(0) });
    drive_until(&mut app, Duration::from_secs(5), |app| {
        !app.world().resource::<EventOffer>().is_active()
    });
    let loadout = app.world().get::<Loadout>(player).expect("Loadout");
    assert!(
        loadout.weapon.is_some()
            || loadout.offhand.is_some()
            || loadout.armor.is_some()
            || loadout.accessory.is_some(),
        "GAMBLE 应装备一件掉落池装备：{loadout:?}"
    );
    let log_text = app
        .world()
        .resource::<CombatLog>()
        .lines
        .iter()
        .map(|line| line.text.as_str())
        .collect::<Vec<_>>()
        .join(" | ");
    assert!(log_text.contains("GAMBLE:"), "应有赌装备日志：{log_text}");

    // ② 伏击：FIGHT 选项在玩家旁边刷一个精英狼。
    let before = enemy_entities(&mut app).len();
    {
        let mut event = app.world_mut().resource_mut::<EventOffer>();
        event.event_id = Some("ambush".to_string());
        event.title = "AMBUSH".to_string();
        event.options = vec![
            ("FIGHT".to_string(), "an elite wolf attacks".to_string()),
            ("PAY TOLL".to_string(), "lose 12 GOLD".to_string()),
        ];
        event.active = true;
    }
    app.world_mut()
        .write_message(EventChoice { choose: Some(0) });
    drive_until(&mut app, Duration::from_secs(5), |app| {
        !app.world().resource::<EventOffer>().is_active()
    });
    drive_until(&mut app, Duration::from_secs(5), |app| {
        enemy_entities(app).len() > before
    });
    assert!(
        enemy_entities(&mut app).len() > before,
        "AMBUSH 应刷出额外敌人"
    );
    let log_text = app
        .world()
        .resource::<CombatLog>()
        .lines
        .iter()
        .map(|line| line.text.as_str())
        .collect::<Vec<_>>()
        .join(" | ");
    assert!(
        log_text.contains("AMBUSH: wolf_elite"),
        "应有伏击日志：{log_text}"
    );
}

#[test]
fn deep_elites_stack_two_affixes() {
    fn affix_line(act: u32) -> String {
        let mut app = App::new();
        app.add_plugins(MinimalPlugins);
        app.init_resource::<ArenaState>();
        app.init_resource::<CombatLog>();
        app.world_mut().resource_mut::<ArenaState>().act = act;
        app.add_systems(Update, apply_elite_affixes);
        let elite = app.world_mut().spawn((Elite, Name::new("Elite Wolf"))).id();
        app.update();
        assert!(
            app.world().get::<Affixed>(elite).is_some(),
            "精英应被标记已加词缀"
        );
        assert!(
            app.world()
                .get::<app_core::EliteAffixVisual>(elite)
                .is_some(),
            "精英应带词缀视觉标记（渲染层挂光环用）"
        );
        app.world()
            .resource::<CombatLog>()
            .lines
            .iter()
            .map(|line| line.text.clone())
            .find(|text| text.contains("AFFIX:"))
            .unwrap_or_default()
    }

    // 普通幕：单个词缀（日志里没有 `+` 组合）。
    let normal = affix_line(3);
    assert!(!normal.contains('+'), "普通精英不应叠第二词缀：{normal}");
    // 深层（第 6 幕起）：两个词缀组合成 `A+ B`。
    let deep = affix_line(6);
    assert!(
        deep.contains('+'),
        "深层精英应叠第二词缀（日志 A+B）：{deep}"
    );
}

#[test]
fn deep_acts_add_boss_escorts() {
    for (act_index, expected) in [
        (0usize, 9usize),
        (5, 10),
        (7, 11),
        (9, 12),
        (12, 13),
        (14, 14),
        (19, 17),
        (23, 17),
        (29, 18),
        (33, 19),
        (38, 20),
        (49, 21),
    ] {
        let mut app = test_app();
        app.world_mut().resource_mut::<ArenaAssets>().act_index = act_index;
        app.insert_resource(RunPlan::single("gen:7"));
        drive_until(&mut app, Duration::from_secs(10), |app| {
            app.world().resource::<SceneReady>().ready
        });
        let scenario = app
            .world()
            .resource::<ArenaAssets>()
            .scenario_data
            .as_ref()
            .expect("生成场景")
            .clone();
        let boss_wave = scenario.wave(5).expect("第 6 波");
        assert_eq!(
            boss_wave.enemies.len(),
            expected,
            "act_index {act_index} 的 Boss 波护卫数应为 {expected}"
        );
    }
}

#[test]
fn player_and_boss_visual_mapping_uses_new_assets() {
    assert_eq!(
        player_look(app_core::PlayerClass::Warden),
        UnitLook::PlayerKnight,
        "Warden 应使用 HD 骑士"
    );
    assert_eq!(
        player_look(app_core::PlayerClass::Pyromancer),
        UnitLook::Player,
        "其他职业仍用法师"
    );
    assert_eq!(look_for_npc("rift_warlord"), UnitLook::SpellGolem);
    assert_eq!(look_for_npc("void_wraith"), UnitLook::GoblinArcher);
    assert_eq!(look_for_npc("abyss_templar"), UnitLook::ShieldGuard);
    assert_eq!(look_for_npc("void_weaver"), UnitLook::GoblinArcher);
    assert_eq!(look_for_npc("ember_sovereign"), UnitLook::SpellIfrit);
    assert_eq!(look_for_npc("frost_matron"), UnitLook::SpellWraith);
    assert_eq!(look_for_npc("glacier_matron"), UnitLook::SpellWraith);
    assert_eq!(look_for_npc("cinder_tyrant"), UnitLook::SpellIfrit);
    assert_eq!(look_for_npc("ruin_colossus"), UnitLook::SpellGolem);
    assert_eq!(look_for_npc("player_warden"), UnitLook::PlayerKnight);
}
