//! 窗口版截图自检：启动后等待若干帧截取主窗口落盘，再自动退出。
//!
//! 仅用于本地/无人值守的渲染冒烟：`cargo run -p app -- --screenshot target/shots/game.png`。
//! 由 `main` 在窗口版分支按 CLI 参数挂载；headless 不加载本插件。

use std::path::PathBuf;

use bevy::prelude::*;
use bevy::render::view::screenshot::{Screenshot, save_to_disk};

use app_core::EventOffer;
use app_core::{
    ArenaState, MetaShopItem, MetaShopOffer, RewardOffer, RewardOption, ShopItem, ShopOffer,
};

#[derive(Resource, Debug, Clone)]
struct ScreenshotRig {
    path: PathBuf,
    warmup_frames: u32,
    capture_delay: u32,
    exit_frames: u32,
    captured: bool,
    injected: bool,
    demo: Option<String>,
}

/// 截图自检插件：`warmup_frames` 帧后截图，`exit_frames` 帧后退出。
///
/// `demo` 可在截图前注入一个 UI 状态（`pause`/`reward`/`shop`/`metashop`/
/// `result`/`defeat`），用于无人值守地核对各面板布局。
pub struct ScreenshotPlugin {
    path: PathBuf,
    warmup_frames: u32,
    demo: Option<String>,
}

impl ScreenshotPlugin {
    /// 默认等 300 帧（约 5 秒）再截图，确保资源与场景都已就绪。
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self {
            path: path.into(),
            warmup_frames: 300,
            demo: None,
        }
    }

    /// 截图前注入的 UI 演示状态。
    pub fn with_demo(mut self, demo: Option<String>) -> Self {
        self.demo = demo;
        self
    }
}

impl Plugin for ScreenshotPlugin {
    fn build(&self, app: &mut App) {
        if let Some(parent) = self.path.parent()
            && let Err(error) = std::fs::create_dir_all(parent)
        {
            bevy::log::warn!("截图目录创建失败: {error}");
        }
        app.insert_resource(ScreenshotRig {
            path: self.path.clone(),
            warmup_frames: self.warmup_frames,
            // 「盾牌」演示要先等 Loadout 引用的装备资产加载完、装备系统挂上护甲板。
            capture_delay: if self.demo.as_deref() == Some("shield") {
                180
            } else {
                30
            },
            exit_frames: 120,
            captured: false,
            injected: false,
            demo: self.demo.clone(),
        })
        .add_systems(Update, drive_screenshot);
    }
}

fn drive_screenshot(
    mut rig: ResMut<ScreenshotRig>,
    mut commands: Commands,
    mut arena: Option<ResMut<ArenaState>>,
    mut pause: Option<ResMut<app_sim::flow::PauseReasons>>,
    players: Query<Entity, With<app_core::Player>>,
    asset_server: Option<Res<AssetServer>>,
    assets: Option<Res<app_sim::scene::ArenaAssets>>,
    world: Option<Res<voxel::query::VoxelWorld>>,
    mut exit: MessageWriter<AppExit>,
) {
    if !rig.injected {
        if rig.warmup_frames > 0 {
            rig.warmup_frames -= 1;
            return;
        }
        let players: Vec<Entity> = players.iter().collect();
        inject_demo(
            &mut commands,
            arena.as_deref_mut(),
            pause.as_deref_mut(),
            &players,
            asset_server.as_deref(),
            assets.as_deref(),
            world.as_deref(),
            rig.demo.as_deref(),
        );
        rig.injected = true;
        return;
    }
    if rig.capture_delay > 0 {
        rig.capture_delay -= 1;
        return;
    }
    if !rig.captured {
        let path = rig.path.clone();
        commands
            .spawn(Screenshot::primary_window())
            .observe(save_to_disk(path));
        rig.captured = true;
        return;
    }
    if rig.exit_frames > 0 {
        rig.exit_frames -= 1;
        return;
    }
    exit.write(AppExit::Success);
}

/// 按 `--demo` 注入一个 UI 状态；未知值忽略（保持正常游戏画面）。
fn inject_demo(
    commands: &mut Commands,
    arena: Option<&mut ArenaState>,
    pause: Option<&mut app_sim::flow::PauseReasons>,
    players: &[Entity],
    asset_server: Option<&AssetServer>,
    assets: Option<&app_sim::scene::ArenaAssets>,
    world: Option<&voxel::query::VoxelWorld>,
    demo: Option<&str>,
) {
    match demo {
        Some("pause") => {
            if let Some(pause) = pause {
                pause.user = true;
            }
        }
        Some("reward") => {
            commands.insert_resource(RewardOffer {
                options: vec![
                    RewardOption::Heal { amount: 20 },
                    RewardOption::Boon {
                        boon: app_core::BoonKind::Vigor,
                    },
                    RewardOption::Growth {
                        strength: 2,
                        armor: 1,
                    },
                ],
                cleared_wave: 1,
            });
        }
        Some("shop") => {
            commands.insert_resource(ShopOffer {
                items: vec![
                    ShopItem::Heal {
                        amount: 20,
                        cost: 5,
                    },
                    ShopItem::Might {
                        strength: 2,
                        armor: 1,
                        cost: 12,
                    },
                    ShopItem::Potion { count: 1, cost: 8 },
                ],
                cleared_wave: 1,
            });
        }
        Some("metashop") => {
            commands.insert_resource(MetaShopOffer {
                items: vec![
                    MetaShopItem::EmberHeart { cost: 40 },
                    MetaShopItem::WarChest { cost: 30 },
                    MetaShopItem::Vigor { cost: 45 },
                ],
                next_act: 1,
                active: true,
            });
        }
        Some("result") => {
            commands.insert_resource(app_core::BattleStats {
                damage_to_enemies: 412,
                crits: 7,
                casts: 54,
                best_chain: 9,
                nine_lives: 1,
                perfects: 3,
                kills: 14,
                gold_earned: 86,
                damage_taken: 148,
                death_blow: None,
                shields_broken: 1,
                events_resolved: 2,
                consumables_used: 3,
                curses_equipped: 1,
                clear_hp_percent: 74,
                elites_killed: 2,
                abyss_spawns_killed: 3,
                boss_kills_run: 2,
                max_hit: 96,
            });
            commands.insert_resource(app_core::RunTimer(754.0));
            commands.insert_resource(app_core::GearQuality {
                weapon: Some(app_core::LootRarity::Epic),
                offhand: Some(app_core::LootRarity::Common),
                armor: Some(app_core::LootRarity::Rare),
                accessory: Some(app_core::LootRarity::Common),
            });
            if let Some(arena) = arena {
                arena.cleared = true;
                // 结算徽章行演示：普通局第 5 幕 + 废墟主题 + 1 条词条。
                arena.act = 5;
                arena.wave = 6;
                arena.theme = "RUIN".to_string();
            }
            commands.insert_resource(app_core::Difficulty::Hard);
            commands.insert_resource(app_core::ChallengeChoice(
                app_core::ChallengeChoice::parse("elite_hunt").0,
            ));
        }
        Some("trials") => {
            // 挑战词条 HUD：两条词条 + 对应加成（HUD 标签用 ASCII id）。
            commands.insert_resource(app_core::ChallengeChoice(
                app_core::ChallengeChoice::parse("glass_cannon,swarm").0,
            ));
            commands.insert_resource(app_core::ChallengeLabels(vec![
                "GLASS_CANNON".to_string(),
                "SWARM".to_string(),
            ]));
        }
        Some("shield") => {
            // 玩家盾牌：真实 `Loadout`（装备系统会自动挂正面护甲板，GEAR/SHIELD 行都来自同一份数据）。
            if let Some(server) = asset_server {
                let loadout = combat_rules::components::Loadout {
                    weapon: Some(server.load(content_asset::object_path("iron_sword"))),
                    offhand: Some(server.load(content_asset::object_path("wooden_buckler"))),
                    armor: Some(server.load(content_asset::object_path("leather_armor"))),
                    accessory: None,
                };
                for player in players {
                    commands.entity(*player).insert(loadout.clone());
                }
            }
            // 直接挂一块正面护甲板：演示不依赖异步装备资产加载完成（真实路径见 equipment_flow 测试）。
            use combat_rules::combat::plates::{ArmorPlates, Plate, PlateSide};
            let plate = Plate::with_gold("木盾", 9, None, 1, 6).with_side(PlateSide::Front);
            for player in players {
                commands
                    .entity(*player)
                    .insert(ArmorPlates::new(vec![plate.clone()]));
            }
            commands.insert_resource(app_core::GearQuality {
                weapon: Some(app_core::LootRarity::Rare),
                offhand: Some(app_core::LootRarity::Common),
                armor: Some(app_core::LootRarity::Rare),
                accessory: None,
            });
        }
        Some("event") => {
            // 幕间事件面板：用真实事件资产文案（ASCII）。
            commands.insert_resource(EventOffer {
                event_id: Some("blood_altar".to_string()),
                title: "BLOOD ALTAR".to_string(),
                body: "The altar wants blood. It pays well.".to_string(),
                options: vec![
                    (
                        "BLOOD OFFER".to_string(),
                        "lose 10 HP  +2 POTIONS  +20 GOLD".to_string(),
                    ),
                    ("REFUSE".to_string(), "heal 10 HP".to_string()),
                    (
                        "TAKE GAUNTLET".to_string(),
                        "equip blood_gauntlet (cursed)".to_string(),
                    ),
                ],
                tones: vec![
                    app_core::EventTone::Mixed,
                    app_core::EventTone::Good,
                    app_core::EventTone::Bad,
                ],
                icons: vec!["[HP-]", "[HP+]", "[EQ]"],
                previews: vec![
                    "HP -10  GOLD +20  POT +2".to_string(),
                    "HP +10".to_string(),
                    "EQUIP".to_string(),
                ],
                locked: vec![String::new(), String::new(), "NEED 120G".to_string()],
                active: true,
            });
        }
        Some("profile") => {
            // 跨局档案/成就面板（`P` 键同款）：直接置为打开。
            commands.insert_resource(app_hud::ProfilePanel { open: true });
        }
        Some("bestiary") => {
            // 敌人/Boss 图鉴面板（`B` 键同款）：直接置为打开。
            commands.insert_resource(app_hud::BestiaryPanel { open: true });
        }
        Some("familiar") => {
            // 随从演示：直接给玩家挂「余烬契约」效果，渲染层会出现环绕光点。
            if let (Some(player), Some(asset_server)) = (players.first().copied(), asset_server) {
                let effect = asset_server.load(content_asset::effect_path("familiar_bond"));
                commands.queue(move |world: &mut World| {
                    world.write_message(combat_rules::combat::systems::ApplyEffect {
                        target: player,
                        effect,
                        stacks: 1,
                        power: value::Milli::from_int(0),
                        kind: content_data::loaders::damage_loader::PowerKind::Spell,
                    });
                });
            }
        }
        Some("horde") => {
            // 画面压力：在玩家周围刷 40 只狼，用于渲染层截图核对（同 `--perf` 生成逻辑）。
            if let (Some(assets), Some(world)) = (assets, world) {
                let positions: Vec<spatial::TilePos> = players
                    .iter()
                    .filter_map(|player| {
                        // 位置从 Footprint 取；这里没有 query，用玩家实体反查不可行，退化为地图中心。
                        let _ = player;
                        None::<spatial::TilePos>
                    })
                    .collect();
                let center = positions
                    .first()
                    .copied()
                    .unwrap_or(spatial::TilePos::new(12, 9));
                app_sim::scene::spawn_stress_enemies(commands, assets, world, &[center], 40);
            }
        }
        Some("defeat") => {
            commands.insert_resource(app_core::BattleStats {
                damage_to_enemies: 236,
                crits: 3,
                casts: 31,
                best_chain: 4,
                nine_lives: 0,
                perfects: 1,
                kills: 6,
                gold_earned: 34,
                damage_taken: 151,
                death_blow: Some("Ember Sovereign".to_string()),
                shields_broken: 2,
                events_resolved: 1,
                consumables_used: 2,
                curses_equipped: 0,
                clear_hp_percent: 0,
                elites_killed: 1,
                abyss_spawns_killed: 0,
                boss_kills_run: 1,
                max_hit: 96,
            });
            commands.insert_resource(app_core::RunTimer(412.0));
            if let Some(arena) = arena {
                arena.failed = true;
            }
        }
        _ => {}
    }
}
