//! 窗口版截图自检：启动后等待若干帧截取主窗口落盘，再自动退出。
//!
//! 仅用于本地/无人值守的渲染冒烟：`cargo run -p app -- --screenshot target/shots/game.png`。
//! 由 `main` 在窗口版分支按 CLI 参数挂载；headless 不加载本插件。

use std::path::PathBuf;

use bevy::prelude::*;
use bevy::render::view::screenshot::{Screenshot, save_to_disk};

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
            capture_delay: 30,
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
    mut exit: MessageWriter<AppExit>,
) {
    if !rig.injected {
        if rig.warmup_frames > 0 {
            rig.warmup_frames -= 1;
            return;
        }
        inject_demo(
            &mut commands,
            arena.as_deref_mut(),
            pause.as_deref_mut(),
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
            });
            commands.insert_resource(app_core::RunTimer(412.0));
            if let Some(arena) = arena {
                arena.failed = true;
            }
        }
        _ => {}
    }
}
