//! 窗口版截图自检：启动后等待若干帧截取主窗口落盘，再自动退出。
//!
//! 仅用于本地/无人值守的渲染冒烟：`cargo run -p app -- --screenshot target/shots/game.png`。
//! 由 `main` 在窗口版分支按 CLI 参数挂载；headless 不加载本插件。

use std::path::PathBuf;
use std::time::Duration;

use bevy::prelude::*;
use bevy::render::view::screenshot::{Screenshot, save_to_disk};
use bevy::time::Fixed;

use app_core::EventOffer;
use app_core::{
    ArenaState, CombatLog, LogKind, MetaShopItem, MetaShopOffer, MetaState, RewardOffer,
    RewardOption, Selection, ShopItem, ShopOffer,
};
use app_sim::input::CursorTile;
use combat_rules::action::ActionOf;
use combat_rules::combat::cast::{CastPhase, CastState};
use combat_rules::combat::talent_instance::TalentList;
use combat_rules::components::Faction;
use spatial::{Footprint, TilePos, chebyshev};
use talent::TalentParts;

#[derive(Resource, Debug, Clone)]
struct ScreenshotRig {
    path: PathBuf,
    warmup_frames: u32,
    capture_delay: u32,
    exit_frames: u32,
    captured: bool,
    injected: bool,
    demo: Option<String>,
    /// `aim_ground` / `aim_invalid` 要固定的光标格：指针系统每帧都会用真实鼠标覆盖
    /// [`CursorTile`]，所以注入后还要在输入之后每帧回写一次，否则截图时已被清空。
    forced_cursor: Option<TilePos>,
}

/// 截图自检插件：`warmup_frames` 帧后截图，`exit_frames` 帧后退出。
///
/// `demo` 可在截图前注入一个 UI 状态（`pause`/`reward`/`shop`/`metashop`/
/// `result`/`defeat`/`event`/`profile`/`trials`/`shield`/`bestiary`/`familiar`/
/// `horde`/`enemy_casts`/`aim_ground`/`aim_unit`/`aim_invalid`/`occlusion`），
/// 用于无人值守地核对各面板与指针反馈布局。未知值保持正常战斗画面。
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
            } else if self.demo.as_deref() == Some("occlusion") {
                // 等玩家沿寻路走到墙后一格，角色才会真正被墙压住。
                90
            } else {
                30
            },
            exit_frames: 120,
            captured: false,
            injected: false,
            demo: self.demo.clone(),
            forced_cursor: None,
        })
        .add_systems(Update, drive_screenshot)
        // 必须排在「路径预览重算」之前：本系统在输入之后回写演示光标，
        // 预览才能读到它；排在后面的话预览每帧都会被真实鼠标（窗口外=无光标）清空。
        .add_systems(
            Update,
            force_demo_cursor
                .after(app_sim::gameplay::AppSet::Input)
                .before(app_sim::path_preview::update_path_preview),
        );
    }
}

/// 输入之后把演示光标写回去：`pointer_aim_system` 每帧覆盖 [`CursorTile`]，
/// 不在这里回写的话 `aim_ground` / `aim_invalid` 截到的就是"没有光标"。
fn force_demo_cursor(rig: Res<ScreenshotRig>, cursor: Option<ResMut<CursorTile>>) {
    if let (Some(goal), Some(mut cursor)) = (rig.forced_cursor, cursor) {
        cursor.0 = Some(goal);
    }
}

fn drive_screenshot(
    mut rig: ResMut<ScreenshotRig>,
    mut commands: Commands,
    mut move_tos: MessageWriter<app_sim::gameplay::MoveToRequest>,
    mut arena: Option<ResMut<ArenaState>>,
    mut pause: Option<ResMut<app_sim::flow::PauseReasons>>,
    players: Query<(Entity, &Footprint), With<app_core::Player>>,
    hostiles: Query<(Entity, &Faction, &Footprint, Option<&TalentList>)>,
    parts: Query<TalentParts>,
    actions: Query<(Entity, &ActionOf)>,
    mut cursor: Option<ResMut<CursorTile>>,
    mut selection: Option<ResMut<Selection>>,
    fixed: Res<Time<Fixed>>,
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
        let players: Vec<(Entity, Footprint)> = players
            .iter()
            .map(|(entity, footprint)| (entity, *footprint))
            .collect();
        rig.forced_cursor = inject_demo(
            &mut commands,
            &mut move_tos,
            arena.as_deref_mut(),
            pause.as_deref_mut(),
            &players,
            &hostiles,
            &parts,
            &actions,
            cursor.as_deref_mut(),
            selection.as_deref_mut(),
            &fixed,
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
///
/// 返回要在输入之后持续回写的光标格（`aim_ground` / `aim_invalid` 用）。
#[expect(
    clippy::too_many_arguments,
    reason = "截图工具要一次注入多种资源/查询，拆 SystemParam 反而更难读"
)]
fn inject_demo(
    commands: &mut Commands,
    move_tos: &mut MessageWriter<app_sim::gameplay::MoveToRequest>,
    arena: Option<&mut ArenaState>,
    pause: Option<&mut app_sim::flow::PauseReasons>,
    players: &[(Entity, Footprint)],
    hostiles: &Query<(Entity, &Faction, &Footprint, Option<&TalentList>)>,
    parts: &Query<TalentParts>,
    actions: &Query<(Entity, &ActionOf)>,
    cursor: Option<&mut CursorTile>,
    selection: Option<&mut Selection>,
    fixed: &Time<Fixed>,
    asset_server: Option<&AssetServer>,
    assets: Option<&app_sim::scene::ArenaAssets>,
    world: Option<&voxel::query::VoxelWorld>,
    demo: Option<&str>,
) -> Option<TilePos> {
    // 开局引导按 `Time<Real>` 淡出（14s），截图时刻的墙钟不同会让中央提示时有时无，
    // combat 基线因此漂移约 1.5%。截图模式统一收起，基线只反映稳态画面。
    commands.queue(|world: &mut World| {
        if let Some(mut anim) = world.get_resource_mut::<app_hud::HudAnim>() {
            anim.onboarding_timer = 0.0;
        }
    });
    let mut forced_cursor = None;
    match demo {
        // 技能书面板（#54 第 3 步）：打开并选中 1 号格，截出左右两栏与分区的完整形态。
        Some("skillbook") => {
            commands.insert_resource(app_core::SkillBookState {
                open: true,
                selected: Some(0),
                message: "PICK A SLOT, THEN A SKILL".to_string(),
            });
        }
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
            // 结算画面是活场景：暖场期间解锁的成就、战斗日志、敌方施法条都随墙钟
            // 推进，同一场景两次重拍的像素差异会超过 1% 容差。这里把这三类噪声
            // 钉死：全部成就标记为已解锁（不再产生新解锁日志/toast）、日志换成
            // 与注入数值一致的固定三行、撤掉在途 action，并冻结逻辑时间。
            commands.queue(|world: &mut World| {
                let Some(mut meta) = world.get_resource_mut::<MetaState>() else {
                    return;
                };
                for achievement in app_core::Achievement::ALL {
                    let id = achievement.id();
                    if !meta.profile.achievements.iter().any(|known| known == id) {
                        meta.profile.achievements.push(id.to_string());
                    }
                }
            });
            let mut result_log = CombatLog::default();
            result_log.push(LogKind::System, "RUN CLEAR: ACT 5 WAVE 6");
            result_log.push(LogKind::System, "SCORE 114 / RANK S");
            result_log.push(LogKind::System, "DAMAGE 412  KILLS 14  CASTS 54");
            commands.insert_resource(result_log);
            commands.insert_resource(app_hud::HudAnim::default());
            for (action, _) in actions.iter() {
                commands.entity(action).despawn();
            }
            if let Some(pause) = pause {
                pause.screenshot = true;
            }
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
                for (player, _) in players {
                    commands.entity(*player).insert(loadout.clone());
                }
            }
            // 直接挂一块正面护甲板：演示不依赖异步装备资产加载完成（真实路径见 equipment_flow 测试）。
            use combat_rules::combat::plates::{ArmorPlates, Plate, PlateSide};
            let plate = Plate::with_gold("木盾", 9, None, 1, 6).with_side(PlateSide::Front);
            for (player, _) in players {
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
                        "equip BLOOD GAUNTLET (cursed)".to_string(),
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
            if let (Some(player), Some(asset_server)) =
                (players.first().map(|(entity, _)| *entity), asset_server)
            {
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
                let positions: Vec<TilePos> = players
                    .iter()
                    .map(|(_, footprint)| footprint.origin)
                    .collect();
                let center = positions.first().copied().unwrap_or(TilePos::new(12, 9));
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
        Some("enemy_casts") => {
            // 敌方前摇：给最近的 3 个敌人各挂一条合成 `CastState`（#56 的顶栏 3 行 +
            // 头顶倒计时 + 脚下预警圈都读它）。talent 用敌人自己的实例，技能名走真实资产。
            let player = players.first().map(|(entity, _)| *entity);
            for row in hostile_targets(hostiles, players).iter().take(3) {
                let Some(talent) = row.talent else {
                    continue;
                };
                // 敌人可能正在自己的前摇里：先撤掉旧 action 再挂合成的，
                // 保证这一帧的顶栏/预警圈只显示我们要演示的 3 条。
                if let Some((action, _)) = actions
                    .iter()
                    .find(|(_, action_of)| action_of.0 == row.entity)
                {
                    commands.entity(action).despawn();
                }
                let Ok(parts) = parts.get(talent) else {
                    continue;
                };
                // 前摇 2.6s：截图在注入后约 0.5s，仍在 Windup 内，倒计时/进度圈都可读。
                let windup = Duration::from_millis(2_600);
                let now = fixed.elapsed();
                let state = CastState {
                    phase: CastPhase::Windup,
                    talent: Some(talent),
                    target: player,
                    target_pos: None,
                    started_at: now,
                    hit_at: now.saturating_add(windup),
                    ends_at: now.saturating_add(windup),
                    windup,
                    interrupt_class: parts.interrupt_class(),
                    interruptible: true,
                    variant: None,
                };
                commands.spawn((ActionOf(row.entity), state));
            }
        }
        Some("occlusion") => {
            // P3 遮挡确认：森林空地 (14,6) 是 2 格高的岩石墙，等玩家走到它正北一格，
            // 墙的屏幕矩形压住角色身体 → `fade_occluding_walls` 应把整墙淡到 0.66。
            // 走的是真实寻路：施法/移动意图会填满决策槽、解除暂停，表现层才能插值到位。
            if let Some((entity, _)) = players.first() {
                move_tos.write(app_sim::gameplay::MoveToRequest {
                    actor: *entity,
                    target: TilePos::new(14, 5),
                });
            }
        }
        Some("aim_ground") => {
            // 指针目标反馈（#39）：光标落在可达格 → 白色点路径预览。
            if let (Some(cursor), Some(world), Some((_, footprint))) =
                (cursor, world, players.first())
                && let Some(goal) = nearby_walkable(world, footprint.origin)
            {
                cursor.0 = Some(goal);
                forced_cursor = Some(goal);
            }
        }
        Some("aim_unit") => {
            // 指针目标反馈（#39）：锁定最近的敌人 → 锁定环 + 射程圈。
            if let Some(selection) = selection
                && let Some(row) = hostile_targets(hostiles, players).first()
            {
                selection.selected = Some(row.entity);
            }
        }
        Some("aim_invalid") => {
            // 指针目标反馈（#39）：光标落在不可走格 → 光标格红叉。
            if let (Some(cursor), Some(world), Some((_, footprint))) =
                (cursor, world, players.first())
                && let Some(blocked) = nearby_blocked(world, footprint.origin)
            {
                cursor.0 = Some(blocked);
                forced_cursor = Some(blocked);
            }
        }
        _ => {}
    }
    forced_cursor
}

/// 一个参与截图演示的敌对单位。
struct HostileRow {
    entity: Entity,
    /// 第一个天赋实例（技能名/前摇参数从这里取）。
    talent: Option<Entity>,
}

/// 按"离玩家近 → 实体 id 小"排序的敌对单位。
///
/// 排序显式做，避免 Query 迭代顺序影响截图结果。
fn hostile_targets(
    hostiles: &Query<(Entity, &Faction, &Footprint, Option<&TalentList>)>,
    players: &[(Entity, Footprint)],
) -> Vec<HostileRow> {
    let center = players.first().map(|(_, footprint)| footprint.origin);
    let mut rows: Vec<(u32, u64, HostileRow)> = Vec::new();
    for (entity, faction, footprint, talents) in hostiles {
        if *faction != Faction::Hostile {
            continue;
        }
        let distance = center.map_or(0, |origin| chebyshev(origin, footprint.origin));
        let talent = talents.and_then(|list| list.collection().first().copied());
        rows.push((distance, entity.to_bits(), HostileRow { entity, talent }));
    }
    rows.sort_by_key(|(distance, bits, _)| (*distance, *bits));
    rows.into_iter().map(|(_, _, row)| row).collect()
}

/// 离玩家最近的若干空地（用于路径预览）：按固定顺序试几个方向。
fn nearby_walkable(world: &voxel::query::VoxelWorld, origin: TilePos) -> Option<TilePos> {
    const OFFSETS: [(i32, i32); 8] = [
        (3, 0),
        (0, 3),
        (-3, 0),
        (0, -3),
        (2, 2),
        (-2, 2),
        (2, -2),
        (-2, -2),
    ];
    OFFSETS
        .iter()
        .map(|(dx, dy)| TilePos::new(origin.x + dx, origin.y + dy))
        .find(|pos| world.is_walkable(*pos))
}

/// 离玩家最近的不可走格（用于红叉）：逐圈扩半径，优先留在屏幕内。
///
/// 优先挑**不是实体**的挡路格（水面）：红叉画在地面层，落在树/岩石那类实体格上
/// 会被高 sprite 挡住，截图上什么都看不到。没有液体格时才退回最近的实体格。
fn nearby_blocked(world: &voxel::query::VoxelWorld, origin: TilePos) -> Option<TilePos> {
    let mut solid_fallback = None;
    for radius in 2..=8 {
        for dy in -radius..=radius {
            for dx in -radius..=radius {
                let pos = TilePos::new(origin.x + dx, origin.y + dy);
                if world.is_walkable(pos) {
                    continue;
                }
                let solid = world.cell(pos).is_some_and(|cell| cell.solid);
                if !solid {
                    return Some(pos);
                }
                solid_fallback.get_or_insert(pos);
            }
        }
    }
    solid_fallback
}
