//! HUD：HP/MP 条、技能栏、前摇条、战斗日志、反应提示、飘字、胜负横幅、操作说明。
//!
//! 只用 `bevy_ui` + `Text2d`（`docs/design/M1-可玩切片-v1.md` §2/§6）：
//!
//! | 元素 | 位置 | 数据源 |
//! |---|---|---|
//! | HP/MP 条 + 数值 | 左上 | `Player` + `Health` + `Mana`（两个池） |
//! | 技能栏（5 格：数字键/真图标/冷却） | 底部中央 | `TalentList` + 实例参数 + `data/visuals/icons/*.png` |
//! | 行动槽 | 左上状态面板 | 玩家 `ActionGauge` 的 `current` / `remaining_seconds`（蓄满才能决策/出手） |
//! | 前摇条 | 屏幕中上 | 玩家 `CastState` 的 `elapsed / windup` |
//! | 战斗日志（最近 6 条） | 右侧 | `CombatLog` 资源 |
//! | 反应提示（SPACE: …） | 屏幕中央偏下 | 玩家 `ReactWindow` |
//! | 伤害飘字 | 世界空间 `Text2d` | `DamageApplied` 消息（crit 黄色大字、miss 灰色） |
//! | 波次 / CLEAR / DEFEATED | 顶部 / 中央 | `ArenaState` |
//! | 操作说明 | 左下 | 常量 |
//!
//! ## 约束
//!
//! - HUD 只**读**玩法状态，不写任何玩法组件/资源；`FloatingDamage` 只影响显示。
//! - 资源缺失（例如玩法插件还没接线）时系统静默跳过，不 panic。
//! - **素材回退（M1.1）**：技能图标用 PixelForge `icons/*.png`（`ImageNode`，约 40 高）；
//!   图标缺失/未加载时隐藏图标并回退显示技能名（中文名再回退 ASCII id）。
//! - **中文显示风险**：Bevy 0.20 默认字体是 `FiraMono-subset.ttf`（ASCII 子集），
//!   中文技能名/日志在窗口里可能显示为空白/方块（不会 panic）。因此 HUD 自己生成的
//!   文案全部用英文；技能名优先显示 ASCII 原文，否则回退到技能 id（`safe_label`）。
//!   `CombatLog` 里的中文由玩法写入，这里原样显示（M1 接受方块风险）。

use bevy::picking::Pickable;
use bevy::picking::hover::Hovered;
use bevy::prelude::*;
use bevy::text::FontSize;
use bevy::time::Fixed;

use combat::Health;
use combat::Mana;
use combat::Stamina;
use combat::time::{DecisionSlot, ExpiresAt};
use combat_rules::action::ActionOf;
use combat_rules::combat::cast::{CastPhase, CastState};
use combat_rules::combat::react::ReactWindow;
use combat_rules::combat::systems::DamageApplied;
use combat_rules::combat::talent_instance::TalentLevel;
use combat_rules::combat::talent_instance::{CooldownRemaining, TalentList};
use combat_rules::components::Loadout;
use combat_rules::components::{ActionGauge, Faction};
use combat_rules::effects::{Effects, Frozen};
use content_data::loaders::damage_loader::DamageTypeAsset;
use content_data::loaders::effect_loader::EffectAsset;
use content_data::loaders::object_loader::ObjectAsset;
use resource::PoolView;
use spatial::{Footprint, chebyshev};
use talent::TalentParts;

use app_core::tile_to_world;
use app_core::{
    ArenaState, Boss, BossPhase, CombatLog, EventOffer, Gold, LogKind, MetaShopItem, MetaShopOffer,
    MetaState, Player, Potions, RewardOffer, RewardOption, ShopItem, ShopOffer, UserPaused,
};
use app_visuals::VisualAssets;

/// HUD 插件（窗口版 App 才挂；headless 不加载 UI）。
pub struct HudPlugin;

impl Plugin for HudPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<HudAnim>()
            .init_resource::<ProfilePanel>()
            .init_resource::<BestiaryPanel>()
            .add_message::<app_core::ToggleProfile>()
            .add_message::<app_core::ToggleBestiary>()
            .add_message::<app_core::AchievementUnlocked>()
            .add_message::<app_core::UnitDefeated>()
            .add_message::<app_core::PerfectTiming>()
            .add_message::<combat_rules::combat::lethal_save::LethalSaved>()
            .add_systems(Update, (toggle_profile_panel, update_profile_panel).chain())
            .add_systems(
                Update,
                (toggle_bestiary_panel, update_bestiary_panel).chain(),
            )
            .add_systems(Startup, setup_hud)
            .add_systems(Update, update_achievement_toast)
            .add_systems(
                Update,
                (
                    update_vitals,
                    update_skill_bar,
                    update_skill_tooltip,
                    update_cast_bar,
                    update_action_gauge,
                    update_status_effects,
                    update_target_line,
                    update_reaction_prompt,
                    update_combat_log,
                    update_wave_text,
                    update_defeat_toast,
                    update_danger_overlay,
                    update_enemy_casting,
                    update_chain,
                    update_perfect_toast,
                    update_lethal_toast,
                    update_your_turn,
                    update_result_banner,
                    spawn_damage_texts,
                    update_floating_texts,
                ),
            )
            .add_systems(Update, update_result_story)
            .add_systems(Update, update_skill_reaction_highlight)
            .add_systems(Update, update_onboarding)
            .add_systems(Update, update_reward_panel)
            .add_systems(Update, update_pause_overlay)
            .add_systems(Update, update_boss_bar)
            .add_systems(
                Update,
                (
                    update_shop_panel,
                    update_gold_text,
                    update_meta_text,
                    update_potion_text,
                    update_gear_text,
                    update_audio_hint,
                    update_color_hint,
                    update_trials_hint,
                    update_curse_hint,
                    update_daily_hint,
                    update_season_hint,
                    update_class_title,
                    update_meta_shop_panel,
                    update_event_panel,
                ),
            );
    }
}

// ---------------------------------------------------------------------------
// 样式常量
// ---------------------------------------------------------------------------

const GOLD: Color = Color::srgb(0.95, 0.78, 0.32);
const WHITE: Color = Color::srgb(0.94, 0.94, 0.90);
const DIM: Color = Color::srgb(0.55, 0.55, 0.52);
const GREEN: Color = Color::srgb(0.55, 0.85, 0.45);
const ORANGE: Color = Color::srgb(0.95, 0.60, 0.20);
const HP_COLOR: Color = Color::srgb(0.78, 0.20, 0.16);
const MP_COLOR: Color = Color::srgb(0.22, 0.42, 0.85);
const HUD_PANEL: Color = Color::srgba(0.02, 0.03, 0.02, 0.70);
const BAR_BG: Color = Color::srgba(0.10, 0.02, 0.02, 0.90);
const PANEL_BORDER: Color = Color::srgba(0.55, 0.45, 0.20, 0.65);
const SLOT_BORDER: Color = Color::srgba(0.62, 0.50, 0.22, 0.85);

/// 战斗日志 HUD 显示的行数。
const LOG_LINES: usize = 6;
/// 技能栏格子数（1..9 / 0 / Q / E / R / T / Y / U / I）。
const SKILL_SLOTS: usize = 18;

// ---------------------------------------------------------------------------
// 标记组件（HUD 内部）
// ---------------------------------------------------------------------------

#[derive(Component)]
struct HudHpFill;

#[derive(Component)]
struct HudMpFill;

#[derive(Component)]
struct HudGaugeFill;

#[derive(Component)]
struct HudGaugeLabel;

/// HP 掉血残影条（比真实血条滞后落下，让掉血量可见）。
#[derive(Component)]
struct HudHpGhost;

/// 状态效果行（玩家身上的 buff/debuff 名称 + 剩余时间）。
#[derive(Component)]
struct HudStatusText;

/// 当前锁定目标（Tab）。
#[derive(Component)]
struct HudTargetText;

/// 击倒提示（屏幕中央偏上，短促弹出后淡出）。
#[derive(Component)]
struct HudDefeatRoot;

/// 低血量危险边框（全屏覆盖，红边脉动）。
#[derive(Component)]
struct HudDangerOverlay;

/// 敌方蓄力汇总提示（屏幕顶部中央）。
#[derive(Component)]
struct HudEnemyCastingText;

/// 完美时机提示（`PERFECT`，短促弹出）。
#[derive(Component)]
struct HudPerfectRoot;

/// "轮到你"提示（槽空暂停时出现，靠近技能栏）。
#[derive(Component)]
struct HudYourTurnRoot;

#[derive(Component)]
struct HudYourTurnText;

#[derive(Component)]
struct HudPerfectText;

/// 九命触发提示（`NINE LIVES`，金色爆闪）。
#[derive(Component)]
struct HudLethalRoot;

/// 图鉴面板根（B 开关，默认隐藏）。
#[derive(Component)]
struct HudBestiaryRoot;

/// 图鉴面板文本。
#[derive(Component)]
struct HudBestiaryText;
/// 开局操作引导（中央，几秒后淡出）。
#[derive(Component)]
struct HudOnboardingRoot;

/// 引导文本（淡出用）。
#[derive(Component)]
struct HudOnboardingText;

/// 玩家手动暂停覆盖层（Esc，默认隐藏）。
#[derive(Component)]
struct HudPauseRoot;

/// 波间商店面板（默认隐藏）。
#[derive(Component)]
struct HudShopRoot;

#[derive(Component)]
struct HudShopTitle;

/// 商店选项行（0/1）。
#[derive(Component, Debug, Clone, Copy)]
struct HudShopLine(usize);

/// 金币显示（右上）。
#[derive(Component)]
struct HudGoldText;

/// 跨局 meta 进度（右上，金币下方）。
#[derive(Component)]
struct HudMetaText;

/// 药水库存（右上，meta 下方）。
#[derive(Component)]
struct HudPotionText;

/// 已装备物品（右上，药水下方）。
#[derive(Component)]
struct HudGearText;

/// 左上角职业标题（`WARDEN  Lv.1`）。
#[derive(Component)]
struct HudClassTitle;

/// 音频状态（左侧，装备下一行）。
#[derive(Component)]
struct HudAudioText;

/// 色觉模式状态（左侧，音频下一行）。
#[derive(Component)]
struct HudColorText;

/// 挑战词条状态（左侧，色觉下一行）。
#[derive(Component)]
struct HudTrialsText;

/// 诅咒等级状态（左侧，挑战词条下一行）。
#[derive(Component)]
struct HudCurseText;

/// 每日挑战标签（诅咒等级下方；仅 `--daily` 时显示）。
#[derive(Component)]
struct HudDailyText;

/// 赛季挑战标签（每日标签下方；仅 `--season` 时显示）。
#[derive(Component)]
struct HudSeasonText;

/// 幕间随机事件（默认隐藏）。
#[derive(Component)]
struct HudEventRoot;

#[derive(Component)]
struct HudEventTitle;

#[derive(Component, Debug, Clone, Copy)]
struct HudEventLine(usize);

/// 幕间 meta 商店（默认隐藏）。
#[derive(Component)]
struct HudMetaShopRoot;

#[derive(Component)]
struct HudMetaShopTitle;

#[derive(Component, Debug, Clone, Copy)]
struct HudMetaShopLine(usize);

/// Boss 血条（顶部中央；无 Boss 时隐藏）。
#[derive(Component)]
struct HudBossRoot;

#[derive(Component)]
struct HudBossName;

#[derive(Component)]
struct HudBossFill;

/// 清波奖励面板（默认隐藏）。
#[derive(Component)]
struct HudRewardRoot;

/// 奖励面板里的一行选项（0/1 对应选项下标）。
#[derive(Component, Debug, Clone, Copy)]
struct HudRewardLine(usize);

/// 技能格命中区（鼠标悬停显示说明）。
#[derive(Component, Debug, Clone, Copy)]
struct HudSkillSlot(usize);

/// 技能说明面板（底部技能栏上方）。
#[derive(Component)]
struct HudTooltipRoot;

#[derive(Component)]
struct HudTooltipText;

#[derive(Component)]
struct HudLethalText;

/// 结算统计行（CLEAR/DEFEATED 下方）。
#[derive(Component)]
struct HudResultStats;
/// 结算页的史书文本（`--story` 时显示；默认隐藏）。
#[derive(Component)]
struct HudStoryText;

/// `--story` 开关：由 `app` 在窗口版解析参数后插入；缺省不显示史书。
#[derive(Resource, Debug, Clone, Copy, Default)]
pub struct StoryShowcase(pub bool);

/// 结算评级（S/A/B/C）。
#[derive(Component)]
struct HudRankText;

/// 结算明细行：0 = 击杀/金币/连击，1 = 战利品/用时，2 = 评级进度提示。
#[derive(Component, Debug, Clone, Copy)]
struct HudResultDetail(usize);

/// 连击计数（右侧，`CHAIN xN`）。
#[derive(Component)]
struct HudChainRoot;

#[derive(Component)]
struct HudChainText;

#[derive(Component)]
struct HudDefeatText;

/// HUD 动画状态（掉血残影）。
#[derive(Resource, Debug, Default)]
pub struct HudAnim {
    /// 残影血条当前比例（0..=1）。
    pub ghost_hp: f32,
    /// 残影开始下落前的停留时间（秒）。
    pub hold: f32,
    /// 行动槽"刚蓄满"的脉冲强度（1 → 0，用于闪烁提示"轮到你"）。
    pub ready_pulse: f32,
    /// 上一帧行动槽是否已满（用于检测上升沿）。
    pub was_ready: bool,
    /// 击倒提示剩余时间（秒）。
    pub defeat_toast: f32,
    /// 成就解锁 toast 剩余时间（秒）。
    pub achievement_toast: f32,
    /// 成就解锁提示排队（同帧多条依次播放）。
    pub achievement_queue: Vec<String>,
    /// 当前正在展示的成就名。
    pub achievement_label: String,
    /// 上一帧的波次（用于检测换波）。
    pub last_wave: u32,
    /// 换波脉冲强度（1 → 0）。
    pub wave_pulse: f32,
    /// 上一帧的连击数（用于检测"连击增加"的弹出脉冲）。
    pub last_chain: u32,
    /// 连击弹出的缩放脉冲（1 → 0）。
    pub chain_pulse: f32,
    /// 完美时机提示剩余时间（秒）。
    pub perfect_timer: f32,
    /// 九命触发提示剩余时间（秒）。
    pub lethal_timer: f32,
    /// 开局操作引导剩余时间（秒）。
    pub onboarding_timer: f32,
}

#[derive(Component)]
struct HudVitalsText;

/// 技能栏格子的一部分（数字键 / 技能名 / 冷却）。
#[derive(Component)]
struct HudSkillPart {
    slot: usize,
    part: SkillPart,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SkillPart {
    Key,
    Name,
    Cooldown,
}

/// 技能栏格子里的真图标（`ImageNode`；素材缺失时隐藏并回退到 [`SkillPart::Name`] 文字）。
#[derive(Component)]
struct HudSkillIcon(usize);

#[derive(Component)]
struct HudCastRoot;

#[derive(Component)]
struct HudCastFill;

#[derive(Component)]
struct HudCastLabel;

#[derive(Component)]
struct HudReactRoot;

#[derive(Component)]
struct HudReactText;

#[derive(Component)]
struct HudLogLine(usize);

#[derive(Component)]
struct HudWaveText;

#[derive(Component)]
struct HudResultRoot;

#[derive(Component)]
struct HudResultText;

/// 跨局档案/成就面板状态（`P` 开关；纯 HUD 本地状态）。
/// 跨局档案/成就面板状态（`P` 开关；纯 HUD 本地状态）。
#[derive(Resource, Debug, Default)]
pub struct ProfilePanel {
    pub open: bool,
}

/// 图鉴面板状态（`B` 开关；纯 HUD 本地状态）。
#[derive(Resource, Debug, Default)]
pub struct BestiaryPanel {
    pub open: bool,
}

/// 档案面板根节点（默认隐藏）。
#[derive(Component)]
struct HudProfileRoot;

/// 档案面板文本。
#[derive(Component)]
struct HudProfileText;

/// 成就解锁 toast 根节点 / 文本。
#[derive(Component)]
struct HudAchievementRoot;
#[derive(Component)]
struct HudAchievementText;

/// 世界空间飘字：TTL 内上飘 + 淡出（纯表现）。
#[derive(Component)]
struct FloatingDamage {
    age: f32,
    ttl: f32,
    rise: f32,
    base_color: Color,
}

// ---------------------------------------------------------------------------
// 构建 UI（Startup）
// ---------------------------------------------------------------------------

/// 一行 UI 文本。
fn label(size: f32, color: Color, content: impl Into<String>) -> impl Bundle {
    (
        Text::new(content),
        TextFont::from_font_size(size),
        TextColor(color),
    )
}

fn setup_hud(mut commands: Commands, mut anim: ResMut<HudAnim>) {
    anim.onboarding_timer = ONBOARDING_SECS;
    commands
        .spawn((
            Node {
                width: Val::Percent(100.0),
                height: Val::Percent(100.0),
                ..default()
            },
            Name::new("hud_root"),
        ))
        .with_children(|root| {
            spawn_status_panel(root);
            spawn_skill_bar(root);
            spawn_skill_tooltip(root);
            spawn_onboarding(root);
            spawn_reward_panel(root);
            spawn_pause_overlay(root);
            spawn_shop_panel(root);
            spawn_gold_counter(root);
            spawn_meta_counter(root);
            spawn_potion_counter(root);
            spawn_gear_counter(root);
            spawn_audio_hint(root);
            spawn_color_hint(root);
            spawn_trials_hint(root);
            spawn_curse_hint(root);
            spawn_daily_hint(root);
            spawn_season_hint(root);
            spawn_meta_shop_panel(root);
            spawn_event_panel(root);
            spawn_cast_bar(root);
            spawn_reaction_prompt(root);
            spawn_combat_log(root);
            spawn_wave_banner(root);
            spawn_boss_bar(root);
            spawn_result_banner(root);
            spawn_profile_panel(root);
            spawn_bestiary_panel(root);
            spawn_defeat_toast(root);
            spawn_danger_overlay(root);
            spawn_enemy_casting(root);
            spawn_chain(root);
            spawn_perfect_toast(root);
            spawn_lethal_toast(root);
            spawn_achievement_toast(root);
            spawn_your_turn(root);
        });
}

/// 左上：玩家 HP/MP 条 + 数值。
fn spawn_status_panel(root: &mut ChildSpawnerCommands<'_>) {
    root.spawn((
        Node {
            position_type: PositionType::Absolute,
            left: Val::Px(16.0),
            top: Val::Px(16.0),
            width: Val::Px(300.0),
            flex_direction: FlexDirection::Column,
            row_gap: Val::Px(4.0),
            padding: UiRect::all(Val::Px(8.0)),
            border: UiRect::all(Val::Px(1.0)),
            ..default()
        },
        BackgroundColor(HUD_PANEL),
        BorderColor::all(PANEL_BORDER),
        Name::new("hud_status_panel"),
    ))
    .with_children(|panel| {
        panel.spawn((label(14.0, GOLD, ""), HudClassTitle));
        // HP 条
        panel
            .spawn((
                Node {
                    width: Val::Percent(100.0),
                    height: Val::Px(16.0),
                    ..default()
                },
                BackgroundColor(BAR_BG),
            ))
            .with_children(|bar| {
                // 残影层：掉血后滞后落下的暗红色，让"刚刚掉了多少"看得见。
                bar.spawn((
                    Node {
                        position_type: PositionType::Absolute,
                        width: Val::Percent(100.0),
                        height: Val::Percent(100.0),
                        ..default()
                    },
                    BackgroundColor(Color::srgb(0.92, 0.55, 0.28)),
                    HudHpGhost,
                ));
                bar.spawn((
                    Node {
                        width: Val::Percent(100.0),
                        height: Val::Percent(100.0),
                        ..default()
                    },
                    BackgroundColor(HP_COLOR),
                    HudHpFill,
                ));
            });
        // MP 条
        panel
            .spawn((
                Node {
                    width: Val::Percent(100.0),
                    height: Val::Px(12.0),
                    ..default()
                },
                BackgroundColor(Color::srgba(0.02, 0.04, 0.12, 0.9)),
            ))
            .with_children(|bar| {
                bar.spawn((
                    Node {
                        width: Val::Percent(100.0),
                        height: Val::Percent(100.0),
                        ..default()
                    },
                    BackgroundColor(MP_COLOR),
                    HudMpFill,
                ));
            });
        // 行动槽（蓄满才能决策/出手；节奏可见）
        panel
            .spawn((
                Node {
                    width: Val::Percent(100.0),
                    height: Val::Px(8.0),
                    ..default()
                },
                BackgroundColor(Color::srgba(0.10, 0.08, 0.02, 0.9)),
            ))
            .with_children(|bar| {
                bar.spawn((
                    Node {
                        width: Val::Percent(0.0),
                        height: Val::Percent(100.0),
                        ..default()
                    },
                    BackgroundColor(GOLD),
                    HudGaugeFill,
                ));
            });
        panel.spawn((label(12.0, DIM, "ACT 0%"), HudGaugeLabel));
        panel.spawn((
            label(12.0, Color::srgb(0.88, 0.78, 0.52), ""),
            HudStatusText,
        ));
        panel.spawn((label(13.0, WHITE, "HP 60/60    MP 44/44"), HudVitalsText));
    });
}

/// 底部中央：17 个技能格（1..9/0/Q/E/R/T/Y/U/I / 真图标 / 冷却；图标缺失时回退技能名文字）。
fn spawn_skill_bar(root: &mut ChildSpawnerCommands<'_>) {
    root.spawn(Node {
        position_type: PositionType::Absolute,
        bottom: Val::Px(14.0),
        width: Val::Percent(100.0),
        justify_content: JustifyContent::Center,
        column_gap: Val::Px(8.0),
        ..default()
    })
    .with_children(|bar| {
        for slot in 0..SKILL_SLOTS {
            bar.spawn((
                Node {
                    width: Val::Px(66.0),
                    height: Val::Px(86.0),
                    flex_direction: FlexDirection::Column,
                    align_items: AlignItems::Center,
                    justify_content: JustifyContent::Center,
                    row_gap: Val::Px(1.0),
                    border: UiRect::all(Val::Px(2.0)),
                    ..default()
                },
                BackgroundColor(HUD_PANEL),
                BorderColor::all(SLOT_BORDER),
                Hovered::default(),
                Pickable::default(),
                HudSkillSlot(slot),
            ))
            .with_children(|cell| {
                cell.spawn((
                    label(12.0, GOLD, format!("[{}]", skill_key_label(slot))),
                    HudSkillPart {
                        slot,
                        part: SkillPart::Key,
                    },
                ));
                // 真图标：PixelForge `icons/*.png`（约 40 高，等比宽）；默认隐藏，
                // 由 `update_skill_bar` 在素材加载后显示。
                cell.spawn((
                    ImageNode::default(),
                    Node {
                        width: Val::Px(40.0),
                        height: Val::Px(40.0),
                        display: Display::None,
                        ..default()
                    },
                    HudSkillIcon(slot),
                ));
                // 图标缺失时的文字兜底（技能名/ID）。
                cell.spawn((
                    label(11.0, WHITE, "-"),
                    HudSkillPart {
                        slot,
                        part: SkillPart::Name,
                    },
                ));
                cell.spawn((
                    label(11.0, GREEN, ""),
                    HudSkillPart {
                        slot,
                        part: SkillPart::Cooldown,
                    },
                ));
            });
        }
    });
}

/// 屏幕中上：玩家前摇/施法进度条（空闲时隐藏）。
fn spawn_cast_bar(root: &mut ChildSpawnerCommands<'_>) {
    root.spawn((
        Node {
            position_type: PositionType::Absolute,
            top: Val::Percent(28.0),
            width: Val::Percent(100.0),
            justify_content: JustifyContent::Center,
            display: Display::None,
            ..default()
        },
        HudCastRoot,
    ))
    .with_children(|wrap| {
        wrap.spawn(Node {
            width: Val::Px(420.0),
            flex_direction: FlexDirection::Column,
            align_items: AlignItems::Center,
            row_gap: Val::Px(2.0),
            ..default()
        })
        .with_children(|column| {
            column.spawn((label(14.0, GOLD, "CASTING"), HudCastLabel));
            column
                .spawn((
                    Node {
                        width: Val::Percent(100.0),
                        height: Val::Px(12.0),
                        ..default()
                    },
                    BackgroundColor(BAR_BG),
                ))
                .with_children(|bar| {
                    bar.spawn((
                        Node {
                            width: Val::Percent(0.0),
                            height: Val::Percent(100.0),
                            ..default()
                        },
                        BackgroundColor(ORANGE),
                        HudCastFill,
                    ));
                });
        });
    });
}

/// 屏幕中央偏下：反应窗口提示（无窗口时隐藏）。
fn spawn_reaction_prompt(root: &mut ChildSpawnerCommands<'_>) {
    root.spawn((
        Node {
            position_type: PositionType::Absolute,
            top: Val::Percent(44.0),
            width: Val::Percent(100.0),
            justify_content: JustifyContent::Center,
            display: Display::None,
            ..default()
        },
        HudReactRoot,
    ))
    .with_children(|wrap| {
        wrap.spawn((
            Node {
                padding: UiRect::all(Val::Px(8.0)),
                border: UiRect::all(Val::Px(2.0)),
                ..default()
            },
            BackgroundColor(Color::srgba(0.28, 0.10, 0.02, 0.92)),
            BorderColor::all(GOLD),
        ))
        .with_children(|box_node| {
            box_node.spawn((
                label(20.0, Color::srgb(1.0, 0.92, 0.55), "SPACE: INTERRUPT"),
                HudReactText,
            ));
        });
    });
}

/// 右上：战斗日志（最近 6 条，新的在下面）。
fn spawn_combat_log(root: &mut ChildSpawnerCommands<'_>) {
    root.spawn((
        Node {
            position_type: PositionType::Absolute,
            right: Val::Px(16.0),
            top: Val::Px(16.0),
            width: Val::Px(340.0),
            flex_direction: FlexDirection::Column,
            row_gap: Val::Px(1.0),
            padding: UiRect::all(Val::Px(8.0)),
            border: UiRect::all(Val::Px(1.0)),
            ..default()
        },
        BackgroundColor(HUD_PANEL),
        BorderColor::all(PANEL_BORDER),
        Name::new("hud_combat_log"),
    ))
    .with_children(|panel| {
        panel.spawn(label(13.0, GOLD, "COMBAT LOG"));
        for index in 0..LOG_LINES {
            panel.spawn((
                label(12.0, Color::srgba(0.86, 0.86, 0.82, 0.9), ""),
                HudLogLine(index),
            ));
        }
    });
}

/// 开局操作引导总时长（秒）。
pub const ONBOARDING_SECS: f32 = 14.0;

/// 引导透明度（纯函数）：前段全亮，最后 1.5s 淡出。
pub fn onboarding_alpha(timer: f32) -> f32 {
    (timer / 1.5).clamp(0.0, 1.0)
}

/// 屏幕中央偏下：开局操作引导（几秒后淡出；玩家施放第一个技能后提前收起）。
fn spawn_onboarding(root: &mut ChildSpawnerCommands<'_>) {
    root.spawn((
        Node {
            position_type: PositionType::Absolute,
            top: Val::Percent(38.0),
            width: Val::Percent(100.0),
            flex_direction: FlexDirection::Column,
            align_items: AlignItems::Center,
            row_gap: Val::Px(3.0),
            ..default()
        },
        HudOnboardingRoot,
    ))
    .with_children(|wrap| {
        wrap.spawn((
            label(
                18.0,
                Color::srgba(1.0, 0.90, 0.55, 0.95),
                "WASD MOVE   1-9/0 Q E R T Y U I SKILLS   TAB LOCK",
            ),
            HudOnboardingText,
        ));
        wrap.spawn((
            label(
                14.0,
                Color::srgba(0.90, 0.90, 0.86, 0.85),
                "SPACE REACT   F POTION   G FLASK   V TRAP   P PROFILE   ESC PAUSE",
            ),
            HudOnboardingText,
        ));
        wrap.spawn((
            label(
                13.0,
                Color::srgba(0.62, 0.86, 1.0, 0.80),
                "survive two waves in the clearing",
            ),
            HudOnboardingText,
        ));
    });
}

/// 引导计时：默认 14s；玩家第一次施法后 2s 内收起（不打断战斗）。
#[expect(
    clippy::too_many_arguments,
    reason = "引导显隐要同时看计时、首施法与四类面板/结算状态"
)]
fn update_onboarding(
    real: Res<Time<Real>>,
    mut anim: ResMut<HudAnim>,
    mut cast: MessageReader<combat_rules::combat::cast::CastStarted>,
    reward: Option<Res<RewardOffer>>,
    shop: Option<Res<ShopOffer>>,
    meta_shop: Option<Res<MetaShopOffer>>,
    event: Option<Res<EventOffer>>,
    arena: Option<Res<ArenaState>>,
    paused: Option<Res<UserPaused>>,
    mut roots: Query<&mut Node, With<HudOnboardingRoot>>,
    mut texts: Query<&mut TextColor, With<HudOnboardingText>>,
) {
    if cast.read().next().is_some() {
        anim.onboarding_timer = anim.onboarding_timer.min(2.0);
    }
    anim.onboarding_timer = (anim.onboarding_timer - real.delta_secs()).max(0.0);
    let timer = anim.onboarding_timer;
    let alpha = onboarding_alpha(timer);
    // 有面板/结算时隐藏引导，避免文字压住弹窗。
    let modal = reward.as_deref().is_some_and(RewardOffer::is_active)
        || shop.as_deref().is_some_and(ShopOffer::is_active)
        || meta_shop.as_deref().is_some_and(MetaShopOffer::is_active)
        || event.as_deref().is_some_and(EventOffer::is_active);
    let finished = arena
        .as_deref()
        .is_some_and(|arena| arena.cleared || arena.failed);
    let paused = paused.as_deref().is_some_and(|paused| paused.0);
    for mut root in &mut roots {
        let display = if timer > 0.0 && !modal && !finished && !paused {
            Display::Flex
        } else {
            Display::None
        };
        if root.display != display {
            root.display = display;
        }
    }
    for mut color in &mut texts {
        color.0 = color.0.with_alpha(alpha * 0.95);
    }
}
/// 屏幕中央：玩家手动暂停覆盖层（`PAUSED`，Esc 恢复）。
fn spawn_pause_overlay(root: &mut ChildSpawnerCommands<'_>) {
    root.spawn((
        Node {
            position_type: PositionType::Absolute,
            top: Val::Percent(36.0),
            width: Val::Percent(100.0),
            flex_direction: FlexDirection::Column,
            align_items: AlignItems::Center,
            row_gap: Val::Px(6.0),
            display: Display::None,
            ..default()
        },
        HudPauseRoot,
    ))
    .with_children(|wrap| {
        wrap.spawn((
            Node {
                flex_direction: FlexDirection::Column,
                align_items: AlignItems::Center,
                row_gap: Val::Px(4.0),
                padding: UiRect::axes(Val::Px(26.0), Val::Px(10.0)),
                border: UiRect::all(Val::Px(2.0)),
                ..default()
            },
            BackgroundColor(HUD_PANEL),
            BorderColor::all(GOLD),
        ))
        .with_children(|panel| {
            panel.spawn(label(46.0, GOLD, "PAUSED"));
            panel.spawn(label(15.0, WHITE, "ESC  RESUME"));
            panel.spawn(label(
                13.0,
                Color::srgba(0.82, 0.82, 0.78, 0.85),
                "WASD MOVE  1-9/0/Q/E/R/T/Y/U/I SKILLS  TAB LOCK  SPACE REACT",
            ));
            panel.spawn(label(
                13.0,
                Color::srgba(0.82, 0.82, 0.78, 0.85),
                "F POTION   R NEW RUN   F5 SAVE   F9 LOAD   ESC RESUME",
            ));
        });
    });
}

/// 玩家手动暂停 → 显示 `PAUSED` 覆盖层（顿帧/决策暂停不显示，避免闪烁）。
fn update_pause_overlay(
    paused: Option<Res<UserPaused>>,
    mut roots: Query<&mut Node, With<HudPauseRoot>>,
) {
    let visible = paused.as_deref().is_some_and(|paused| paused.0);
    for mut root in &mut roots {
        let display = if visible {
            Display::Flex
        } else {
            Display::None
        };
        if root.display != display {
            root.display = display;
        }
    }
}
/// 左侧（meta 下方）：药水库存。
fn spawn_potion_counter(root: &mut ChildSpawnerCommands<'_>) {
    root.spawn(Node {
        position_type: PositionType::Absolute,
        left: Val::Px(16.0),
        top: Val::Px(204.0),
        ..default()
    })
    .with_children(|wrap| {
        wrap.spawn((
            label(12.0, Color::srgba(0.95, 0.62, 0.55, 0.9), ""),
            HudPotionText,
        ));
    });
}

/// 药水库存刷新。
fn update_potion_text(
    potions: Option<Res<Potions>>,
    consumables: Option<Res<app_core::Consumables>>,
    mut texts: Query<&mut Text, With<HudPotionText>>,
) {
    let value = format!(
        "POTIONS {}   {}",
        potions.as_deref().map_or(0, |potions| potions.0),
        consumables
            .as_deref()
            .copied()
            .unwrap_or_default()
            .hud_label()
    );
    for mut text in &mut texts {
        set_text(&mut text, &value);
    }
}
/// 跨局 meta 文案（纯函数）：`RUNS 3  CLEARS 1  BEST A2-W6`。
/// 装备名 + 诅咒标记：`blood_oath_ring!`（`!` = 带诅咒）。
pub fn gear_name(id: &str, cursed: bool) -> String {
    if cursed {
        format!("{id}!")
    } else {
        id.to_string()
    }
}

/// 装备行文案（纯函数）：`GEAR sword / buckler[R] / leather_armor / -`。
///
/// 顺序：武器 → 副手 → 护甲 → 饰品；有掉落品质时在物品名后加单字母标签（`C/R/E`），
/// 一眼看出这件是不是 Boss 掉的好货。
pub fn gear_line(
    weapon: Option<(&str, Option<app_core::LootRarity>)>,
    offhand: Option<(&str, Option<app_core::LootRarity>)>,
    armor: Option<(&str, Option<app_core::LootRarity>)>,
    accessory: Option<(&str, Option<app_core::LootRarity>)>,
) -> String {
    fn show(slot: Option<(&str, Option<app_core::LootRarity>)>) -> String {
        match slot {
            Some((name, Some(rarity))) => format!("{name}[{}]", rarity.short()),
            Some((name, None)) => name.to_string(),
            None => "-".to_string(),
        }
    }
    format!(
        "GEAR {} / {} / {} / {}",
        show(weapon),
        show(offhand),
        show(armor),
        show(accessory)
    )
}

/// 盾牌耐久文案（纯函数）：`SHIELD 木盾 12/12`；没有护甲板时为 `SHIELD -`。
pub fn shield_line(plates: Option<&combat_rules::combat::plates::ArmorPlates>) -> String {
    let Some(plates) = plates else {
        return "SHIELD -".to_string();
    };
    let Some(plate) = plates.first_unbroken() else {
        return "SHIELD BROKEN".to_string();
    };
    format!(
        "SHIELD {} {}/{}",
        app_core::display::display_name(&plate.name),
        plate.hp.to_int(),
        plate.max_hp.to_int()
    )
}

/// 左侧（药水下方）：已装备物品。
fn spawn_gear_counter(root: &mut ChildSpawnerCommands<'_>) {
    root.spawn(Node {
        position_type: PositionType::Absolute,
        left: Val::Px(16.0),
        top: Val::Px(222.0),
        ..default()
    })
    .with_children(|wrap| {
        wrap.spawn((
            label(12.0, Color::srgba(0.72, 0.78, 0.9, 0.9), ""),
            HudGearText,
        ));
    });
}

/// 装备行刷新：从 `Loadout` 句柄查 `ObjectAsset.id`。
fn update_gear_text(
    players: Query<&Loadout, With<Player>>,
    plates: Query<&combat_rules::combat::plates::ArmorPlates, With<Player>>,
    quality: Option<Res<app_core::GearQuality>>,
    objects: Option<Res<Assets<ObjectAsset>>>,
    mut texts: Query<&mut Text, With<HudGearText>>,
) {
    let labels = players.iter().next().map(|loadout| {
        let resolve = |handle: &Option<Handle<ObjectAsset>>| {
            handle
                .as_ref()
                .and_then(|handle| objects.as_deref()?.get(handle))
                .map(|object| gear_name(&object.id, object.has_curse()))
        };
        (
            resolve(&loadout.weapon),
            resolve(&loadout.offhand),
            resolve(&loadout.armor),
            resolve(&loadout.accessory),
        )
    });
    let quality = quality.as_deref().copied().unwrap_or_default();
    let value = labels.map_or_else(
        || gear_line(None, None, None, None),
        |(weapon, offhand, armor, accessory)| {
            gear_line(
                weapon.as_deref().map(|name| (name, quality.weapon)),
                offhand.as_deref().map(|name| (name, quality.offhand)),
                armor.as_deref().map(|name| (name, quality.armor)),
                accessory.as_deref().map(|name| (name, quality.accessory)),
            )
        },
    );
    let shield = shield_line(plates.iter().next());
    let value = format!("{value}  |  {shield}");
    for mut text in &mut texts {
        set_text(&mut text, &value);
    }
}
pub fn meta_line(profile: &app_core::MetaProfile) -> String {
    format!(
        "RUNS {}  CLEARS {}  EMBERS {}  {}  BEST A{}-W{}",
        profile.runs_started,
        profile.runs_cleared,
        profile.embers,
        app_core::achievement_progress(profile),
        profile.best_act,
        profile.best_wave
    )
}

/// 左侧（金币下方）：跨局 meta 进度。
fn spawn_meta_counter(root: &mut ChildSpawnerCommands<'_>) {
    root.spawn(Node {
        position_type: PositionType::Absolute,
        left: Val::Px(16.0),
        top: Val::Px(186.0),
        ..default()
    })
    .with_children(|wrap| {
        wrap.spawn((
            label(12.0, Color::srgba(0.72, 0.70, 0.62, 0.85), ""),
            HudMetaText,
        ));
    });
}

/// meta 进度刷新。
fn update_meta_text(meta: Option<Res<MetaState>>, mut texts: Query<&mut Text, With<HudMetaText>>) {
    let value = meta
        .as_deref()
        .map(|meta| meta_line(&meta.profile))
        .unwrap_or_default();
    for mut text in &mut texts {
        set_text(&mut text, &value);
    }
}
/// meta 商店条目文案（纯函数）：`1  EMBER HEART  +1 inheritance   (40 E)`。
pub fn meta_shop_line(index: usize, item: MetaShopItem) -> String {
    match item {
        MetaShopItem::EmberHeart { cost } => {
            format!("{}  EMBER HEART  +1 inheritance   ({cost} E)", index + 1)
        }
        MetaShopItem::WarChest { cost } => {
            format!("{}  WAR CHEST  +5 start gold   ({cost} E)", index + 1)
        }
        MetaShopItem::Vigor { cost } => {
            format!("{}  VIGOR SIGIL  +10 act heal   ({cost} E)", index + 1)
        }
    }
}

/// 左侧（装备下方）：音频状态。
fn spawn_audio_hint(root: &mut ChildSpawnerCommands<'_>) {
    root.spawn(Node {
        position_type: PositionType::Absolute,
        left: Val::Px(16.0),
        top: Val::Px(240.0),
        ..default()
    })
    .with_children(|wrap| {
        wrap.spawn((
            label(11.0, Color::srgba(0.70, 0.70, 0.66, 0.75), ""),
            HudAudioText,
        ));
    });
}

/// 职业标题文案：基础 `标签  Lv.1`；精通满级（5 级）追加 `  ★MASTER` 称号。
pub fn class_title_text(label: &str, mastery: u8) -> String {
    if mastery >= app_core::CLASS_MASTERY_MAX {
        format!("{label}  Lv.1  ★MASTER")
    } else {
        format!("{label}  Lv.1")
    }
}

/// 职业标题刷新：`WARDEN  Lv.1`；精通满级时追加 `★MASTER` 称号。
fn update_class_title(
    choice: Option<Res<app_core::ClassChoice>>,
    branch: Option<Res<app_core::BranchChoice>>,
    meta: Option<Res<MetaState>>,
    mut texts: Query<&mut Text, With<HudClassTitle>>,
) {
    let class = choice.map_or(app_core::PlayerClass::Pyromancer, |choice| choice.0);
    let branch = branch.map_or(app_core::BranchChoice(0), |choice| *choice);
    let mastery = meta.map_or(0, |meta| app_core::class_mastery(&meta.profile, class));
    let value = class_title_text(&app_core::class_branch_label(class, branch), mastery);
    for mut text in &mut texts {
        set_text(&mut text, &value);
    }
}

/// 左侧（音频下方）：色觉模式。
fn spawn_color_hint(root: &mut ChildSpawnerCommands<'_>) {
    root.spawn(Node {
        position_type: PositionType::Absolute,
        left: Val::Px(16.0),
        top: Val::Px(254.0),
        ..default()
    })
    .with_children(|wrap| {
        wrap.spawn((
            label(11.0, Color::srgba(0.70, 0.70, 0.66, 0.75), ""),
            HudColorText,
        ));
    });
}

/// 左侧（色觉下方）：本局挑战词条。
fn spawn_trials_hint(root: &mut ChildSpawnerCommands<'_>) {
    root.spawn(Node {
        position_type: PositionType::Absolute,
        left: Val::Px(16.0),
        top: Val::Px(266.0),
        ..default()
    })
    .with_children(|wrap| {
        wrap.spawn((
            label(11.0, Color::srgba(0.95, 0.78, 0.42, 0.85), ""),
            HudTrialsText,
        ));
    });
}

/// 左侧（挑战词条下方）：诅咒等级。
fn spawn_curse_hint(root: &mut ChildSpawnerCommands<'_>) {
    root.spawn(Node {
        position_type: PositionType::Absolute,
        left: Val::Px(16.0),
        top: Val::Px(278.0),
        ..default()
    })
    .with_children(|wrap| {
        wrap.spawn((
            label(11.0, Color::srgba(0.86, 0.56, 0.98, 0.85), ""),
            HudCurseText,
        ));
    });
}

/// 左侧（诅咒等级下方）：每日挑战标签（无 `DailyRun` 资源时隐藏）。
fn spawn_daily_hint(root: &mut ChildSpawnerCommands<'_>) {
    root.spawn(Node {
        position_type: PositionType::Absolute,
        left: Val::Px(16.0),
        top: Val::Px(290.0),
        ..default()
    })
    .with_children(|wrap| {
        wrap.spawn((
            label(11.0, Color::srgba(0.62, 0.88, 1.0, 0.85), ""),
            HudDailyText,
        ));
    });
}

/// 左侧（每日标签下方）：赛季挑战标签（无 `SeasonRun` 资源时隐藏）。
fn spawn_season_hint(root: &mut ChildSpawnerCommands<'_>) {
    root.spawn(Node {
        position_type: PositionType::Absolute,
        left: Val::Px(16.0),
        top: Val::Px(302.0),
        ..default()
    })
    .with_children(|wrap| {
        wrap.spawn((
            label(11.0, Color::srgba(0.98, 0.78, 0.42, 0.85), ""),
            HudSeasonText,
        ));
    });
}

/// 赛季挑战刷新：`SEASON 2026-12  FRENZY + SWARM`。
fn update_season_hint(
    season: Option<Res<app_core::SeasonRun>>,
    meta: Option<Res<MetaState>>,
    mut texts: Query<&mut Text, With<HudSeasonText>>,
) {
    let value = season.map_or_else(String::new, |season| {
        let trials = season
            .challenges
            .iter()
            .map(|challenge| challenge.replace('_', " ").to_ascii_uppercase())
            .collect::<Vec<_>>()
            .join(" + ");
        let mut text = format!("{}  {trials}", season.label);
        if let Some(best) = meta
            .as_deref()
            .and_then(|meta| meta.profile.season_best.as_ref())
            .filter(|best| best.label == season.label)
        {
            text.push_str(&format!("  BEST {}", best.score));
        }
        text
    });
    for mut text in &mut texts {
        set_text(&mut text, &value);
    }
}

/// 每日挑战刷新：`DAILY 2026-12-07  GLASS CANNON`。
fn update_daily_hint(
    daily: Option<Res<app_core::DailyRun>>,
    meta: Option<Res<MetaState>>,
    mut texts: Query<&mut Text, With<HudDailyText>>,
) {
    let value = daily.map_or_else(String::new, |daily| {
        let mut text = format!(
            "{}  {}",
            daily.label,
            daily.challenge.replace('_', " ").to_ascii_uppercase()
        );
        if let Some(best) = meta
            .as_deref()
            .and_then(|meta| app_core::daily_best_line(&meta.profile))
        {
            let score = best.rsplit(' ').next().unwrap_or_default();
            let _ = score;
            if let Some(score) = best.split_whitespace().rev().nth(1) {
                text.push_str(&format!("  BEST {score}"));
            }
        }
        let streak = meta.as_deref().map_or(0, |meta| meta.profile.daily_streak);
        if streak > 0 {
            text.push_str(&format!("  {}", app_core::daily_streak_label(streak)));
        }
        text
    });
    for mut text in &mut texts {
        set_text(&mut text, &value);
    }
}

/// 诅咒等级刷新：`CURSE TIER 2/3`（按本局已装备诅咒装数量换算）。
fn update_curse_hint(
    stats: Option<Res<app_core::BattleStats>>,
    mut texts: Query<&mut Text, With<HudCurseText>>,
) {
    let equipped = stats.map_or(0, |stats| stats.curses_equipped);
    let value = app_core::curse_tier_label(app_core::curse_tier(equipped));
    for mut text in &mut texts {
        set_text(&mut text, &value);
    }
}

/// 挑战词条刷新：`TRIALS 2: 玻璃大炮, 虫群`。
fn update_trials_hint(
    labels: Option<Res<app_core::ChallengeLabels>>,
    mut texts: Query<&mut Text, With<HudTrialsText>>,
) {
    let value = labels
        .as_deref()
        .map_or_else(|| "TRIALS -".to_string(), |labels| labels.hud_label());
    for mut text in &mut texts {
        set_text(&mut text, &value);
    }
}

/// 色觉模式刷新：`COLOR DEFAULT` / `COLOR DEUTERANOPIA`（C 切换）。
fn update_color_hint(
    mode: Option<Res<app_core::ColorMode>>,
    mut texts: Query<&mut Text, With<HudColorText>>,
) {
    let vision = mode.map_or(app_core::ColorVision::Default, |mode| mode.0);
    let value = format!("COLOR {}", vision.label());
    for mut text in &mut texts {
        set_text(&mut text, &value);
    }
}

/// 音频状态刷新：`SFX ON` / `SFX MUTED`（M 切换）。
fn update_audio_hint(
    audio: Option<Res<app_core::AudioSettings>>,
    mut texts: Query<&mut Text, With<HudAudioText>>,
) {
    let value = audio.as_deref().copied().unwrap_or_default().label();
    for mut text in &mut texts {
        set_text(&mut text, &value);
    }
}

/// 屏幕中央：幕间随机事件面板（默认隐藏）。
fn spawn_event_panel(root: &mut ChildSpawnerCommands<'_>) {
    root.spawn((
        Node {
            position_type: PositionType::Absolute,
            top: Val::Percent(32.0),
            width: Val::Percent(100.0),
            justify_content: JustifyContent::Center,
            display: Display::None,
            ..default()
        },
        HudEventRoot,
    ))
    .with_children(|wrap| {
        wrap.spawn((
            Node {
                flex_direction: FlexDirection::Column,
                align_items: AlignItems::Center,
                row_gap: Val::Px(3.0),
                padding: UiRect::axes(Val::Px(18.0), Val::Px(8.0)),
                border: UiRect::all(Val::Px(2.0)),
                ..default()
            },
            BackgroundColor(HUD_PANEL),
            BorderColor::all(Color::srgb(0.55, 0.85, 0.95)),
        ))
        .with_children(|panel| {
            panel.spawn((label(18.0, GOLD, ""), HudEventTitle));
            panel.spawn((label(15.0, WHITE, ""), HudEventLine(0)));
            panel.spawn((label(15.0, WHITE, ""), HudEventLine(1)));
            panel.spawn((label(15.0, WHITE, ""), HudEventLine(2)));
            panel.spawn((label(15.0, WHITE, ""), HudEventLine(3)));
            panel.spawn((label(15.0, WHITE, ""), HudEventLine(4)));
            panel.spawn(label(
                12.0,
                Color::srgba(0.82, 0.82, 0.78, 0.82),
                "1-5 CHOOSE    SPACE SKIP",
            ));
        });
    });
}

/// 事件面板刷新。
fn update_event_panel(
    event: Option<Res<EventOffer>>,
    mut roots: Query<&mut Node, (With<HudEventRoot>, Without<HudEventLine>)>,
    mut titles: Query<&mut Text, (With<HudEventTitle>, Without<HudEventLine>)>,
    mut lines: Query<
        (
            &HudEventLine,
            &mut Text,
            Option<&mut TextColor>,
            Option<&mut Node>,
        ),
        (Without<HudEventTitle>, Without<HudEventRoot>),
    >,
) {
    let active = event.as_deref().is_some_and(|event| event.is_active());
    for mut root in &mut roots {
        let display = if active { Display::Flex } else { Display::None };
        if root.display != display {
            root.display = display;
        }
    }
    if !active {
        return;
    }
    let Some(offer) = event.as_deref() else {
        return;
    };
    let title = format!("EVENT - {}", offer.title);
    for mut text in &mut titles {
        set_text(&mut text, &title);
    }
    for (line, mut text, color, node) in &mut lines {
        let value = offer.option_line(line.0);
        set_text(&mut text, &value);
        if let Some(mut color) = color {
            if offer.option_locked(line.0) {
                color.0 = Color::srgba(0.58, 0.58, 0.58, 0.85);
            } else {
                let tone = offer.tones.get(line.0).copied().unwrap_or_default();
                color.0 = event_tone_color(tone);
            }
        }
        if let Some(mut node) = node {
            node.display = if value.is_empty() {
                Display::None
            } else {
                Display::Flex
            };
        }
    }
}

/// 事件选项色调 → 颜色（纯函数，单测用）：有益绿 / 代价红 / 混合金 / 中性白。
pub fn event_tone_color(tone: app_core::EventTone) -> Color {
    match tone {
        app_core::EventTone::Good => Color::srgb(0.55, 0.95, 0.55),
        app_core::EventTone::Bad => Color::srgb(0.98, 0.52, 0.48),
        app_core::EventTone::Mixed => GOLD,
        app_core::EventTone::Neutral => Color::WHITE,
    }
}
/// 屏幕中央：幕间 meta 商店面板（默认隐藏）。
fn spawn_meta_shop_panel(root: &mut ChildSpawnerCommands<'_>) {
    root.spawn((
        Node {
            position_type: PositionType::Absolute,
            top: Val::Percent(32.0),
            width: Val::Percent(100.0),
            justify_content: JustifyContent::Center,
            display: Display::None,
            ..default()
        },
        HudMetaShopRoot,
    ))
    .with_children(|wrap| {
        wrap.spawn((
            Node {
                flex_direction: FlexDirection::Column,
                align_items: AlignItems::Center,
                row_gap: Val::Px(3.0),
                padding: UiRect::axes(Val::Px(18.0), Val::Px(8.0)),
                border: UiRect::all(Val::Px(2.0)),
                ..default()
            },
            BackgroundColor(HUD_PANEL),
            BorderColor::all(Color::srgb(0.85, 0.55, 0.95)),
        ))
        .with_children(|panel| {
            panel.spawn((label(17.0, GOLD, ""), HudMetaShopTitle));
            panel.spawn((label(15.0, WHITE, ""), HudMetaShopLine(0)));
            panel.spawn((label(15.0, WHITE, ""), HudMetaShopLine(1)));
            panel.spawn((label(15.0, WHITE, ""), HudMetaShopLine(2)));
            panel.spawn(label(
                12.0,
                Color::srgba(0.82, 0.82, 0.78, 0.82),
                "1-3 BUY    SPACE CONTINUE",
            ));
        });
    });
}

/// meta 商店面板刷新。
fn update_meta_shop_panel(
    shop: Option<Res<MetaShopOffer>>,
    meta: Option<Res<MetaState>>,
    mut roots: Query<&mut Node, With<HudMetaShopRoot>>,
    mut titles: Query<&mut Text, (With<HudMetaShopTitle>, Without<HudMetaShopLine>)>,
    mut lines: Query<(&HudMetaShopLine, &mut Text), Without<HudMetaShopTitle>>,
) {
    let active = shop.as_deref().is_some_and(|shop| shop.is_active());
    for mut root in &mut roots {
        let display = if active { Display::Flex } else { Display::None };
        if root.display != display {
            root.display = display;
        }
    }
    if !active {
        return;
    }
    let Some(shop) = shop.as_deref() else {
        return;
    };
    let embers = meta.as_deref().map_or(0, |meta| meta.profile.embers);
    let title = format!("META SHOP - EMBERS {embers}");
    for mut text in &mut titles {
        set_text(&mut text, &title);
    }
    for (line, mut text) in &mut lines {
        let value = shop
            .items
            .get(line.0)
            .map_or_else(String::new, |item| meta_shop_line(line.0, *item));
        set_text(&mut text, &value);
    }
}
/// 商店条目文案（纯函数）：`1  HEAL +20 HP   (5 G)`。
/// 商店条目的可购买状态（HUD 置灰提示用）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShopItemState {
    /// 买得起且未满。
    Affordable,
    /// 金币不足。
    TooExpensive,
    /// 道具已满（药水/火焰瓶/陷阱上限）。
    Full,
}

impl ShopItemState {
    /// 状态 → 行文本颜色（纯函数）：可买白、买不起红、已满灰。
    pub fn color(self) -> Color {
        match self {
            ShopItemState::Affordable => WHITE,
            ShopItemState::TooExpensive => Color::srgb(0.92, 0.55, 0.50),
            ShopItemState::Full => Color::srgba(0.62, 0.62, 0.62, 0.85),
        }
    }
}

/// 判定商店条目状态（纯函数）。
///
/// `gold` = 当前金币；`potions/flasks/traps` = 已有数量（用于上限判断）。
pub fn shop_item_state(
    item: ShopItem,
    gold: u32,
    potions: u32,
    flasks: u32,
    traps: u32,
) -> ShopItemState {
    let cost = shop_item_cost(item);
    let full = match item {
        ShopItem::Potion { .. } => potions >= app_core::POTION_CAP,
        ShopItem::FireFlask { .. } => flasks >= app_core::CONSUMABLE_CAP,
        ShopItem::Trap { .. } => traps >= app_core::CONSUMABLE_CAP,
        ShopItem::Heal { .. } | ShopItem::Might { .. } => false,
    };
    if full {
        ShopItemState::Full
    } else if gold < cost {
        ShopItemState::TooExpensive
    } else {
        ShopItemState::Affordable
    }
}

/// 商店条目价格（纯函数）。
pub fn shop_item_cost(item: ShopItem) -> u32 {
    match item {
        ShopItem::Heal { cost, .. }
        | ShopItem::Might { cost, .. }
        | ShopItem::FireFlask { cost }
        | ShopItem::Trap { cost }
        | ShopItem::Potion { cost, .. } => cost,
    }
}
pub fn shop_item_line(index: usize, item: ShopItem) -> String {
    match item {
        ShopItem::Heal { amount, cost } => {
            format!("{}  HEAL +{amount} HP   ({cost} G)", index + 1)
        }
        ShopItem::Might {
            strength,
            armor,
            cost,
        } => format!(
            "{}  MIGHT +{strength} STR/+{armor} ARMOR   ({cost} G)",
            index + 1
        ),
        ShopItem::FireFlask { cost } => {
            format!("{}  FIRE FLASK x1   ({cost} G)", index + 1)
        }
        ShopItem::Trap { cost } => {
            format!("{}  TRAP x1   ({cost} G)", index + 1)
        }
        ShopItem::Potion { count, cost } => {
            format!("{}  POTION x{count}   ({cost} G)", index + 1)
        }
    }
}

/// 屏幕中央：波间商店面板（默认隐藏）。
fn spawn_shop_panel(root: &mut ChildSpawnerCommands<'_>) {
    root.spawn((
        Node {
            position_type: PositionType::Absolute,
            top: Val::Percent(34.0),
            width: Val::Percent(100.0),
            justify_content: JustifyContent::Center,
            display: Display::None,
            ..default()
        },
        HudShopRoot,
    ))
    .with_children(|wrap| {
        wrap.spawn((
            Node {
                flex_direction: FlexDirection::Column,
                align_items: AlignItems::Center,
                row_gap: Val::Px(3.0),
                padding: UiRect::axes(Val::Px(18.0), Val::Px(8.0)),
                border: UiRect::all(Val::Px(2.0)),
                ..default()
            },
            BackgroundColor(HUD_PANEL),
            BorderColor::all(Color::srgb(0.95, 0.78, 0.32)),
        ))
        .with_children(|panel| {
            panel.spawn((label(17.0, GOLD, ""), HudShopTitle));
            panel.spawn((label(15.0, WHITE, ""), HudShopLine(0)));
            panel.spawn((label(15.0, WHITE, ""), HudShopLine(1)));
            panel.spawn((label(15.0, WHITE, ""), HudShopLine(2)));
            panel.spawn((label(15.0, WHITE, ""), HudShopLine(3)));
            panel.spawn((label(15.0, WHITE, ""), HudShopLine(4)));
            panel.spawn(label(
                12.0,
                Color::srgba(0.82, 0.82, 0.78, 0.82),
                "1-5 BUY    SPACE CONTINUE",
            ));
        });
    });
}

/// 右上角：金币计数。
fn spawn_gold_counter(root: &mut ChildSpawnerCommands<'_>) {
    root.spawn(Node {
        position_type: PositionType::Absolute,
        left: Val::Px(16.0),
        top: Val::Px(168.0),
        ..default()
    })
    .with_children(|wrap| {
        wrap.spawn((label(14.0, GOLD, "GOLD 0"), HudGoldText));
    });
}

/// 商店面板刷新：标题金币数 + 两行货品。
fn update_shop_panel(
    shop: Option<Res<ShopOffer>>,
    gold: Option<Res<Gold>>,
    potions: Option<Res<Potions>>,
    consumables: Option<Res<app_core::Consumables>>,
    mut roots: Query<&mut Node, (With<HudShopRoot>, Without<HudShopLine>)>,
    mut titles: Query<&mut Text, (With<HudShopTitle>, Without<HudShopLine>)>,
    mut lines: Query<
        (
            &HudShopLine,
            &mut Text,
            Option<&mut Node>,
            Option<&mut TextColor>,
        ),
        (Without<HudShopTitle>, Without<HudShopRoot>),
    >,
) {
    let active = shop.as_deref().is_some_and(ShopOffer::is_active);
    for mut root in &mut roots {
        let display = if active { Display::Flex } else { Display::None };
        if root.display != display {
            root.display = display;
        }
    }
    if !active {
        return;
    }
    let Some(shop) = shop.as_deref() else {
        return;
    };
    let gold_text = format!("SHOP - GOLD {}", gold.as_deref().map_or(0, |gold| gold.0));
    for mut title in &mut titles {
        set_text(&mut title, &gold_text);
    }
    let gold_now = gold.as_deref().map_or(0, |gold| gold.0);
    let potions_now = potions.as_deref().map_or(0, |potions| potions.0);
    let (flasks_now, traps_now) = consumables
        .as_deref()
        .map_or((0, 0), |bag| (bag.fire_flasks, bag.traps));
    for (line, mut text, node, color) in &mut lines {
        let Some(item) = shop.items.get(line.0).copied() else {
            set_text(&mut text, "");
            if let Some(mut node) = node {
                node.display = Display::None;
            }
            continue;
        };
        let state = shop_item_state(item, gold_now, potions_now, flasks_now, traps_now);
        let mut value = shop_item_line(line.0, item);
        match state {
            ShopItemState::Affordable => {}
            ShopItemState::TooExpensive => value.push_str("   [NEED GOLD]"),
            ShopItemState::Full => value.push_str("   [FULL]"),
        }
        set_text(&mut text, &value);
        if let Some(mut color) = color {
            color.0 = state.color();
        }
        if let Some(mut node) = node {
            node.display = Display::Flex;
        }
    }
}

/// 金币计数刷新（右上角常驻）。
fn update_gold_text(gold: Option<Res<Gold>>, mut texts: Query<&mut Text, With<HudGoldText>>) {
    let value = format!("GOLD {}", gold.as_deref().map_or(0, |gold| gold.0));
    for mut text in &mut texts {
        set_text(&mut text, &value);
    }
}
/// 奖励选项文案：回血（纯函数）。
pub fn reward_heal_line(amount: i32) -> String {
    format!("1  HEAL +{amount} HP")
}

/// 奖励选项文案：升级（纯函数）。
pub fn reward_upgrade_line(index: usize, name: &str, next_level: u8) -> String {
    format!("{}  UPGRADE  {name} Lv{next_level}", index + 1)
}

/// 奖励选项文案：赋能（纯函数）。
pub fn reward_empower_line(index: usize, seconds: u32) -> String {
    format!("{}  EMPOWER  +2 STR/ARMOR {seconds}s", index + 1)
}

/// 奖励选项文案：永久成长（纯函数）。
pub fn reward_growth_line(index: usize, strength: i32, armor: i32) -> String {
    format!("{}  GROWTH  +{strength} STR / +{armor} ARMOR", index + 1)
}

/// 祝福奖励行文案（纯函数）：`3  BOON: VIGOR  +15% MAX HP`。
pub fn reward_boon_line(index: usize, boon: app_core::BoonKind) -> String {
    format!("{}  BOON: {}", index + 1, boon.label())
}

/// 屏幕中央偏下：清波奖励二选一面板（默认隐藏）。
fn spawn_reward_panel(root: &mut ChildSpawnerCommands<'_>) {
    root.spawn((
        Node {
            position_type: PositionType::Absolute,
            top: Val::Percent(34.0),
            width: Val::Percent(100.0),
            justify_content: JustifyContent::Center,
            display: Display::None,
            ..default()
        },
        HudRewardRoot,
    ))
    .with_children(|wrap| {
        wrap.spawn((
            Node {
                flex_direction: FlexDirection::Column,
                align_items: AlignItems::Center,
                row_gap: Val::Px(3.0),
                padding: UiRect::axes(Val::Px(18.0), Val::Px(8.0)),
                border: UiRect::all(Val::Px(2.0)),
                ..default()
            },
            BackgroundColor(HUD_PANEL),
            BorderColor::all(GOLD),
        ))
        .with_children(|panel| {
            panel.spawn(label(17.0, GOLD, "WAVE CLEAR - CHOOSE REWARD"));
            panel.spawn((label(15.0, WHITE, ""), HudRewardLine(0)));
            panel.spawn((label(15.0, WHITE, ""), HudRewardLine(1)));
            panel.spawn((label(15.0, WHITE, ""), HudRewardLine(2)));
            panel.spawn((label(15.0, WHITE, ""), HudRewardLine(3)));
        });
    });
}

/// 奖励面板刷新：显示/隐藏 + 两项文案（升级项要解析技能名与下一级）。
fn update_reward_panel(
    reward: Option<Res<RewardOffer>>,
    talents: Query<TalentParts>,
    levels: Query<&TalentLevel>,
    mut roots: Query<&mut Node, With<HudRewardRoot>>,
    mut lines: Query<(&HudRewardLine, &mut Text, &mut TextColor)>,
) {
    let active = reward.as_deref().is_some_and(RewardOffer::is_active);
    for mut root in &mut roots {
        let display = if active { Display::Flex } else { Display::None };
        if root.display != display {
            root.display = display;
        }
    }
    let mut texts: [String; 4] = [String::new(), String::new(), String::new(), String::new()];
    for (index, option) in reward
        .as_deref()
        .map(|reward| reward.options.as_slice())
        .unwrap_or_default()
        .iter()
        .take(4)
        .enumerate()
    {
        match option {
            RewardOption::Heal { amount } => texts[index] = reward_heal_line(*amount),
            RewardOption::Empower { seconds } => {
                texts[index] = reward_empower_line(index, *seconds);
            }
            RewardOption::Growth { strength, armor } => {
                texts[index] = reward_growth_line(index, *strength, *armor);
            }
            RewardOption::Boon { boon } => {
                texts[index] = reward_boon_line(index, *boon);
            }
            RewardOption::UpgradeTalent { talent } => {
                let name = talents.get(*talent).map_or_else(
                    |_| "skill".to_string(),
                    |parts| safe_label(parts.name(), parts.id()),
                );
                let level = levels.get(*talent).map_or(1, |level| level.0);
                texts[index] = reward_upgrade_line(index, &name, level.saturating_add(1));
            }
        }
    }
    for (line, mut text, mut color) in &mut lines {
        let content = texts.get(line.0).cloned().unwrap_or_default();
        if content.is_empty() {
            set_text(&mut text, "-");
        } else {
            set_text(&mut text, &content);
        }
        let tint = match line.0 {
            0 => GREEN,
            1 => GOLD,
            2 => Color::srgba(0.62, 0.86, 1.0, 0.95),
            _ => Color::srgba(0.95, 0.55, 0.95, 0.95),
        };
        if color.0 != tint {
            color.0 = tint;
        }
    }
}
/// 顶部中央（波次下方）：Boss 名字 + 血条，默认隐藏。
fn spawn_boss_bar(root: &mut ChildSpawnerCommands<'_>) {
    root.spawn((
        Node {
            position_type: PositionType::Absolute,
            top: Val::Px(38.0),
            width: Val::Percent(100.0),
            flex_direction: FlexDirection::Column,
            align_items: AlignItems::Center,
            row_gap: Val::Px(2.0),
            display: Display::None,
            ..default()
        },
        HudBossRoot,
    ))
    .with_children(|wrap| {
        wrap.spawn((label(16.0, Color::srgb(1.0, 0.55, 0.35), ""), HudBossName));
        wrap.spawn((
            Node {
                width: Val::Px(340.0),
                height: Val::Px(14.0),
                border: UiRect::all(Val::Px(1.0)),
                ..default()
            },
            BackgroundColor(Color::srgba(0.06, 0.02, 0.02, 0.9)),
            BorderColor::all(Color::srgba(0.85, 0.42, 0.25, 0.9)),
        ))
        .with_children(|bar| {
            bar.spawn((
                Node {
                    width: Val::Percent(100.0),
                    height: Val::Percent(100.0),
                    ..default()
                },
                BackgroundColor(Color::srgb(0.82, 0.18, 0.14)),
                HudBossFill,
            ));
        });
    });
}

/// Boss 阶段配色（纯函数）：1 红 / 2 橙 / 3 紫白。
pub fn boss_phase_color(phase: u8) -> Color {
    match phase {
        2 => Color::srgb(0.95, 0.55, 0.15),
        3 => Color::srgb(0.85, 0.35, 0.95),
        _ => Color::srgb(0.82, 0.18, 0.14),
    }
}

/// Boss 血条刷新：第一个存活 Boss → 显示名字与血量百分比。
fn update_boss_bar(
    bosses: Query<(&Name, PoolView<Health>, Option<&BossPhase>), With<Boss>>,
    mut roots: Query<
        &mut Node,
        (
            With<HudBossRoot>,
            Without<HudBossName>,
            Without<HudBossFill>,
        ),
    >,
    mut names: Query<&mut Text, (With<HudBossName>, Without<HudBossFill>)>,
    mut fills: Query<(&mut Node, &mut BackgroundColor), (With<HudBossFill>, Without<HudBossName>)>,
) {
    let found: Option<(String, f32, u8)> = bosses.iter().next().map(|(name, health, phase)| {
        let max = health.max().to_f32();
        let percent = if max > 0.0 {
            (health.current().to_f32() / max * 100.0).clamp(0.0, 100.0)
        } else {
            0.0
        };
        (
            app_core::display::display_name(name.as_str()),
            percent,
            phase.map_or(1, |phase| phase.0),
        )
    });
    let visible = found.is_some();
    for mut root in &mut roots {
        let display = if visible {
            Display::Flex
        } else {
            Display::None
        };
        if root.display != display {
            root.display = display;
        }
    }
    let Some((name, percent, phase)) = found else {
        return;
    };
    for mut text in &mut names {
        set_text(&mut text, &name);
    }
    let width = Val::Percent(percent);
    let fill = boss_phase_color(phase);
    for (mut node, mut color) in &mut fills {
        if node.width != width {
            node.width = width;
        }
        if color.0 != fill {
            color.0 = fill;
        }
    }
}
/// 顶部中央：波次指示。
fn spawn_wave_banner(root: &mut ChildSpawnerCommands<'_>) {
    root.spawn(Node {
        position_type: PositionType::Absolute,
        top: Val::Px(14.0),
        width: Val::Percent(100.0),
        justify_content: JustifyContent::Center,
        ..default()
    })
    .with_children(|wrap| {
        wrap.spawn((label(16.0, GOLD, "WAVE 1"), HudWaveText));
    });
}

/// 屏幕中央偏上：击倒提示（默认隐藏，敌人阵亡时弹出）。
fn spawn_defeat_toast(root: &mut ChildSpawnerCommands<'_>) {
    root.spawn((
        Node {
            position_type: PositionType::Absolute,
            top: Val::Percent(22.0),
            width: Val::Percent(100.0),
            justify_content: JustifyContent::Center,
            display: Display::None,
            ..default()
        },
        HudDefeatRoot,
    ))
    .with_children(|wrap| {
        wrap.spawn((
            label(32.0, Color::srgba(1.0, 0.86, 0.40, 0.0), ""),
            HudDefeatText,
        ));
    });
}
/// 连击数字文案（纯函数）。
pub fn chain_text(count: u32) -> String {
    format!("x{count}")
}

/// 连击颜色（纯函数）：2–4 金 → 5–9 橙 → 10+ 红（越打越燃）。
pub fn chain_color(count: u32) -> Color {
    match count {
        0..=4 => Color::srgb(1.0, 0.84, 0.34),
        5..=9 => Color::srgb(1.0, 0.62, 0.24),
        _ => Color::srgb(1.0, 0.38, 0.28),
    }
}

/// 连击弹出缩放（纯函数）：脉冲越大字号越大（刚接上时"跳"一下）。
pub fn chain_scale(pulse: f32) -> f32 {
    1.0 + 0.35 * pulse.clamp(0.0, 1.0)
}

/// 连击计数：≥2 才显示；每次增加弹一下（右侧 `CHAIN xN`）。
fn update_chain(
    real: Res<Time<Real>>,
    combo: Option<Res<app_core::ComboState>>,
    mut anim: ResMut<HudAnim>,
    mut roots: Query<&mut Node, With<HudChainRoot>>,
    mut texts: Query<(&mut Text, &mut TextColor, &mut TextFont), With<HudChainText>>,
) {
    let Some(combo) = combo else {
        return;
    };
    // 连击增加 → 弹出脉冲。
    if combo.count > anim.last_chain {
        anim.chain_pulse = 1.0;
    }
    anim.last_chain = combo.count;
    anim.chain_pulse = (anim.chain_pulse - 3.0 * real.delta_secs()).max(0.0);

    let visible = combo.active();
    for mut root in &mut roots {
        let display = if visible {
            Display::Flex
        } else {
            Display::None
        };
        if root.display != display {
            root.display = display;
        }
    }
    if !visible {
        return;
    }
    let value = chain_text(combo.count);
    let color = chain_color(combo.count);
    let base = 34.0_f32;
    let size = base * chain_scale(anim.chain_pulse);
    for (mut text, mut text_color, mut font) in &mut texts {
        set_text(&mut text, &value);
        if text_color.0 != color {
            text_color.0 = color;
        }
        font.font_size = FontSize::Px(size);
    }
}
/// 敌方蓄力提示文案（纯函数）：0 → 空；1 → `1 ENEMY CASTING`；多 → `N ENEMIES CASTING`。
pub fn enemy_casting_text(count: usize) -> String {
    match count {
        0 => String::new(),
        1 => "1 ENEMY CASTING".to_string(),
        n => format!("{n} ENEMIES CASTING"),
    }
}

/// 敌方蓄力提示颜色（纯函数）：普通橙；有敌人快出手时红并闪烁。
pub fn enemy_casting_color(urgent: bool, clock: f32) -> Color {
    if !urgent {
        return ORANGE;
    }
    if (clock * 16.0).sin() > 0.0 {
        Color::srgb(1.0, 0.28, 0.22)
    } else {
        Color::srgb(1.0, 0.62, 0.30)
    }
}

/// 汇总"有几个敌人在蓄力、有没有快出手的"（顶部提示，减少四处找前摇圈）。
fn update_enemy_casting(
    time: Res<Time<Fixed>>,
    real: Res<Time<Real>>,
    casts: Query<(&ActionOf, &CastState)>,
    factions: Query<&Faction>,
    mut texts: Query<(&mut Text, &mut TextColor), With<HudEnemyCastingText>>,
) {
    let now = time.elapsed();
    let mut count = 0usize;
    let mut urgent = false;
    for (action_of, cast) in &casts {
        if cast.phase != CastPhase::Windup {
            continue;
        }
        if !factions
            .get(action_of.0)
            .is_ok_and(|faction| *faction == Faction::Hostile)
        {
            continue;
        }
        count += 1;
        let remaining = cast
            .started_at
            .saturating_add(cast.windup)
            .saturating_sub(now)
            .as_secs_f32();
        if remaining <= 0.35 {
            urgent = true;
        }
    }
    let value = enemy_casting_text(count);
    let color = enemy_casting_color(urgent, real.elapsed_secs());
    for (mut text, mut text_color) in &mut texts {
        set_text(&mut text, &value);
        if text_color.0 != color {
            text_color.0 = color;
        }
    }
}
/// 全屏危险边框：低血量时红色边缘脉动（vignette 的廉价近似，纯 UI 覆盖）。
fn spawn_danger_overlay(root: &mut ChildSpawnerCommands<'_>) {
    root.spawn((
        Node {
            position_type: PositionType::Absolute,
            width: Val::Percent(100.0),
            height: Val::Percent(100.0),
            border: UiRect::all(Val::Px(28.0)),
            ..default()
        },
        BorderColor::all(Color::NONE),
        HudDangerOverlay,
        Name::new("hud_danger_overlay"),
    ));
}
/// 顶部中央（波次下方）：敌方蓄力汇总提示（无敌人蓄力时隐藏）。
fn spawn_enemy_casting(root: &mut ChildSpawnerCommands<'_>) {
    root.spawn(Node {
        position_type: PositionType::Absolute,
        top: Val::Px(40.0),
        width: Val::Percent(100.0),
        justify_content: JustifyContent::Center,
        ..default()
    })
    .with_children(|wrap| {
        wrap.spawn((label(14.0, ORANGE, ""), HudEnemyCastingText));
    });
}
/// 技能栏上方：`YOUR TURN`（槽空暂停 + 行动槽蓄满 = 轮到你决策）。
fn spawn_your_turn(root: &mut ChildSpawnerCommands<'_>) {
    root.spawn((
        Node {
            position_type: PositionType::Absolute,
            bottom: Val::Px(122.0),
            width: Val::Percent(100.0),
            justify_content: JustifyContent::Center,
            display: Display::None,
            ..default()
        },
        HudYourTurnRoot,
    ))
    .with_children(|wrap| {
        wrap.spawn((label(22.0, GOLD, "YOUR TURN"), HudYourTurnText));
    });
}
/// 屏幕中央偏上：完美时机提示（`PERFECT`，蓄满后立刻出手时弹出）。
fn spawn_perfect_toast(root: &mut ChildSpawnerCommands<'_>) {
    root.spawn((
        Node {
            position_type: PositionType::Absolute,
            top: Val::Percent(30.0),
            width: Val::Percent(100.0),
            justify_content: JustifyContent::Center,
            display: Display::None,
            ..default()
        },
        HudPerfectRoot,
    ))
    .with_children(|wrap| {
        wrap.spawn((label(40.0, GOLD, "PERFECT"), HudPerfectText));
    });
}
/// 成就解锁 toast（屏幕上方，淡出）。
fn spawn_achievement_toast(root: &mut ChildSpawnerCommands<'_>) {
    root.spawn((
        Node {
            position_type: PositionType::Absolute,
            top: Val::Percent(16.0),
            width: Val::Percent(100.0),
            justify_content: JustifyContent::Center,
            display: Display::None,
            ..default()
        },
        HudAchievementRoot,
    ))
    .with_children(|wrap| {
        wrap.spawn((label(24.0, GOLD, ""), HudAchievementText));
    });
}

/// 成就解锁提示文案（纯函数）：`ACHIEVEMENT - CHAIN x10`。
pub fn achievement_toast_text(label: &str) -> String {
    format!("ACHIEVEMENT - {label}")
}

/// 从队列取出下一条成就名（纯函数，FIFO）。
pub fn next_achievement_toast(queue: &mut Vec<String>) -> Option<String> {
    if queue.is_empty() {
        None
    } else {
        Some(queue.remove(0))
    }
}

/// 成就解锁：收消息 → 设定 toast 计时；无消息时按时间淡出。
fn update_achievement_toast(
    real: Res<Time<Real>>,
    mut anim: ResMut<HudAnim>,
    mut unlocked: MessageReader<app_core::AchievementUnlocked>,
    mut roots: Query<&mut Node, With<HudAchievementRoot>>,
    mut texts: Query<(&mut Text, &mut TextColor), With<HudAchievementText>>,
) {
    // 入队（同帧多条成就都会播到，不再只显示最后一条）。
    for event in unlocked.read() {
        anim.achievement_queue.push(event.label.clone());
    }
    if anim.achievement_toast <= 0.0
        && let Some(label) = next_achievement_toast(&mut anim.achievement_queue)
    {
        anim.achievement_label = label;
        anim.achievement_toast = 2.6;
        for (mut text, mut color) in &mut texts {
            set_text(&mut text, &achievement_toast_text(&anim.achievement_label));
            color.0 = GOLD;
        }
    }
    anim.achievement_toast = (anim.achievement_toast - real.delta_secs()).max(0.0);
    let visible = anim.achievement_toast > 0.0;
    for mut root in &mut roots {
        let display = if visible {
            Display::Flex
        } else {
            Display::None
        };
        if root.display != display {
            root.display = display;
        }
    }
    if visible {
        let alpha = (anim.achievement_toast / 0.8).min(1.0);
        for (_, mut color) in &mut texts {
            color.0 = Color::srgba(0.98, 0.84, 0.38, alpha);
        }
    }
}
/// 屏幕中央偏上：九命触发（`NINE LIVES 3 HP`，金色爆闪后淡出）。
fn spawn_lethal_toast(root: &mut ChildSpawnerCommands<'_>) {
    root.spawn((
        Node {
            position_type: PositionType::Absolute,
            top: Val::Percent(22.0),
            width: Val::Percent(100.0),
            justify_content: JustifyContent::Center,
            display: Display::None,
            ..default()
        },
        HudLethalRoot,
    ))
    .with_children(|wrap| {
        wrap.spawn((label(44.0, GOLD, "NINE LIVES"), HudLethalText));
    });
}
/// 技能说明面板：底部技能栏上方，悬停技能格时显示。
fn spawn_skill_tooltip(root: &mut ChildSpawnerCommands<'_>) {
    root.spawn((
        Node {
            position_type: PositionType::Absolute,
            bottom: Val::Px(116.0),
            width: Val::Percent(100.0),
            justify_content: JustifyContent::Center,
            display: Display::None,
            ..default()
        },
        HudTooltipRoot,
    ))
    .with_children(|wrap| {
        wrap.spawn((
            Node {
                padding: UiRect::axes(Val::Px(14.0), Val::Px(6.0)),
                border: UiRect::all(Val::Px(1.0)),
                ..default()
            },
            BackgroundColor(HUD_PANEL),
            BorderColor::all(SLOT_BORDER),
        ))
        .with_children(|panel| {
            panel.spawn((label(13.0, WHITE, ""), HudTooltipText));
        });
    });
}

/// 技能槽 → 按键标签（1..9 / 0 / Q / E / R / T / Y / U / I / O）。
pub fn skill_key_label(slot: usize) -> String {
    match slot {
        0..=8 => (slot + 1).to_string(),
        9 => "0".to_string(),
        10 => "Q".to_string(),
        11 => "E".to_string(),
        12 => "R".to_string(),
        13 => "T".to_string(),
        14 => "Y".to_string(),
        15 => "U".to_string(),
        16 => "I".to_string(),
        17 => "O".to_string(),
        _ => "-".to_string(),
    }
}

/// 技能说明文案（纯函数）：`[4] 火焰喷发   14 Mana   CD 5.0s (2.3s)   RANGE 8`。
pub fn skill_tooltip_text(
    name: &str,
    key: usize,
    level: u8,
    cost: i32,
    resource: &str,
    cooldown: f32,
    remaining: f32,
    range: i32,
) -> String {
    let mut text = if level > 1 {
        format!("[{}] {name} Lv{level}", skill_key_label(key))
    } else {
        format!("[{}] {name}", skill_key_label(key))
    };
    if cost > 0 {
        text.push_str(&format!("   {cost} {resource}"));
    }
    if cooldown > 0.0 {
        if remaining > 0.05 {
            text.push_str(&format!("   CD {cooldown:.1}s ({remaining:.1}s)"));
        } else {
            text.push_str(&format!("   CD {cooldown:.1}s"));
        }
    }
    if range > 0 {
        text.push_str(&format!("   RANGE {range}"));
    }
    text
}

/// 技能说明：悬停技能格 → 显示技能名/消耗/冷却/射程；移开隐藏。
///
/// 只读玩法数据（天赋实例/冷却），不写任何状态；面板本身在 `spawn_skill_tooltip` 里建好。
fn update_skill_tooltip(
    slots: Query<(&Hovered, &HudSkillSlot)>,
    player: Query<&TalentList, With<Player>>,
    talents: Query<TalentParts>,
    levels: Query<&TalentLevel>,
    cooldowns: Query<&CooldownRemaining>,
    mut roots: Query<&mut Node, With<HudTooltipRoot>>,
    mut texts: Query<&mut Text, With<HudTooltipText>>,
) {
    let hovered = slots
        .iter()
        .find(|(hovered, _)| hovered.get())
        .map(|(_, slot)| slot.0);

    let mut line: Option<String> = None;
    if let (Some(slot), Ok(list)) = (hovered, player.single())
        && let Some(&instance) = list.collection().get(slot)
        && let Ok(parts) = talents.get(instance)
    {
        let level = levels.get(instance).map_or(1, |level| level.0);
        let cost = parts.cost();
        let resource = format!("{:?}", cost.kind);
        line = Some(skill_tooltip_text(
            &safe_label(parts.name(), parts.id()),
            slot,
            level,
            cost.amount(level),
            &resource,
            parts.cooldown_with_level(level),
            cooldowns.get(instance).map_or(0.0, |cooldown| cooldown.0),
            parts.targeting_spec().range as i32,
        ));
    }
    let visible = line.is_some();
    for mut root in &mut roots {
        let display = if visible {
            Display::Flex
        } else {
            Display::None
        };
        if root.display != display {
            root.display = display;
        }
    }
    if let Some(line) = line {
        for mut text in &mut texts {
            set_text(&mut text, &line);
        }
    }
}
/// 反应窗口时，反制技能格的脉冲边框颜色（纯函数）：金色呼吸。
pub fn reaction_slot_glow(pulse: f32) -> Color {
    let p = pulse.clamp(0.0, 1.0);
    Color::srgba(1.0, 0.84, 0.36, 0.5 + 0.5 * p)
}

/// 反应窗口打开时，把"反制技能格"的边框点亮（脉冲），告诉玩家按哪个键。
///
/// 反制技能 = 实例上带 `ReactSpec` 的天赋；只读天赋/窗口数据，不写玩法状态。
fn update_skill_reaction_highlight(
    player: Query<(&TalentList, Option<&ReactWindow>), With<Player>>,
    talents: Query<TalentParts>,
    levels: Query<&TalentLevel>,
    real: Res<Time<Real>>,
    mut slots: Query<(&HudSkillSlot, &mut BorderColor)>,
) {
    let (reaction_slot, window_open) = match player.single() {
        Ok((list, window)) => {
            let slot = list.collection().iter().position(|&instance| {
                let level = levels.get(instance).map_or(1, |level| level.0);
                talents
                    .get(instance)
                    .ok()
                    .and_then(|parts| parts.react_at(level).map(|_| ()))
                    .is_some()
            });
            (slot, window.is_some())
        }
        Err(_) => (None, false),
    };
    let pulse = 0.5 + 0.5 * (real.elapsed_secs() * 6.0).sin();
    let glow = reaction_slot_glow(pulse);
    for (slot, mut border) in &mut slots {
        let want = if window_open && Some(slot.0) == reaction_slot {
            glow
        } else {
            SLOT_BORDER
        };
        if border.top != want {
            border.top = want;
            border.right = want;
            border.bottom = want;
            border.left = want;
        }
    }
}
/// 右侧中段：连击计数（`CHAIN x3`，无连击时隐藏）。
fn spawn_chain(root: &mut ChildSpawnerCommands<'_>) {
    root.spawn((
        Node {
            position_type: PositionType::Absolute,
            right: Val::Px(24.0),
            top: Val::Percent(38.0),
            flex_direction: FlexDirection::Column,
            align_items: AlignItems::Center,
            row_gap: Val::Px(0.0),
            display: Display::None,
            ..default()
        },
        HudChainRoot,
    ))
    .with_children(|wrap| {
        wrap.spawn(label(12.0, Color::srgba(1.0, 0.85, 0.35, 0.8), "CHAIN"));
        wrap.spawn((label(34.0, GOLD, ""), HudChainText));
    });
}
/// 档案面板文案（纯函数）：跨局统计 + 18 条成就的解锁状态。
pub fn profile_panel_lines(profile: &app_core::MetaProfile) -> Vec<String> {
    let mut lines = vec![
        "PROFILE".to_string(),
        format!(
            "RUNS {}   CLEARS {}   KILLS {}",
            profile.runs_started, profile.runs_cleared, profile.kills
        ),
        format!(
            "BEST A{}-W{}   EMBERS {}   BOSSES {}",
            profile.best_act.max(1),
            profile.best_wave.max(1),
            profile.embers,
            profile.boss_kills
        ),
        format!(
            "ACHIEVEMENTS {}/{}",
            profile
                .achievements
                .len()
                .min(app_core::Achievement::ALL.len()),
            app_core::Achievement::ALL.len()
        ),
        format!(
            "THEMES {}",
            if profile.cleared_themes.is_empty() {
                "-".to_string()
            } else {
                profile.cleared_themes.join(" ")
            }
        ),
        String::new(),
    ];
    // 成就两列排版：38 条压缩成 19 行，避免面板超高（字体只有 11px，列宽足够）。
    let cells: Vec<String> = app_core::Achievement::ALL
        .iter()
        .map(|achievement| {
            let unlocked = profile.achievements.iter().any(|id| id == achievement.id());
            let mark = if unlocked { "[x]" } else { "[ ]" };
            format!("{mark} {}", achievement.label())
        })
        .collect();
    // 六列排版：成就条数到 296 后五列（60 行）再次顶出 720p；六列（20 字符槽）把行数压到 50 行，
    // 面板宽 620px 可容纳 6×20≈120 字符，字体维持 7.0px。
    for row in cells.chunks(6) {
        let line = row
            .iter()
            .enumerate()
            .map(|(index, cell)| {
                if index + 1 == row.len() {
                    cell.clone()
                } else {
                    format!("{cell:<20}")
                }
            })
            .collect::<String>();
        lines.push(line);
    }
    // 图鉴 + 精通单独一行；每日 + 赛季单独一行（两行都短，避免自动换行破坏行数预算）。
    lines.push(format!(
        "{}  {}",
        app_core::bestiary_progress(profile),
        app_core::mastery_line(profile)
    ));
    let mut daily = app_core::daily_panel_suffix(profile).unwrap_or_default();
    if let Some(season) = profile.season_best.as_ref() {
        if !daily.is_empty() {
            daily.push_str("  ");
        }
        daily.push_str(&format!(
            "{} BEST {}",
            season.label.split_whitespace().nth(1).unwrap_or("-"),
            season.score
        ));
    }
    if !daily.is_empty() {
        lines.push(daily);
    }
    lines.push(app_core::relic_line(profile));
    lines.push("HISTORY".to_string());
    if profile.history.is_empty() {
        lines.push("NO RUNS YET".to_string());
    } else {
        for (index, record) in profile.history.iter().enumerate() {
            let clear = if record.cleared { "CLEAR" } else { "ENDED" };
            let class = if record.class.is_empty() {
                "?"
            } else {
                record.class.as_str()
            };
            let theme = if record.theme.is_empty() {
                "-"
            } else {
                record.theme.as_str()
            };
            let trials = if record.trials > 0 {
                format!(" T{}", record.trials)
            } else {
                String::new()
            };
            lines.push(format!(
                "{}. A{}-W{}  K{}  {class} {theme}{trials}  {}  {}",
                index + 1,
                record.act,
                record.wave,
                record.kills,
                clear,
                record.score
            ));
        }
    }
    lines
}

fn spawn_profile_panel(root: &mut ChildSpawnerCommands<'_>) {
    root.spawn((
        Node {
            position_type: PositionType::Absolute,
            left: Val::Px(250.0),
            top: Val::Px(18.0),
            width: Val::Px(620.0),
            row_gap: Val::Px(0.0),
            padding: UiRect::all(Val::Px(1.0)),
            border: UiRect::all(Val::Px(2.0)),
            ..default()
        },
        BorderColor::all(Color::srgba(0.95, 0.80, 0.35, 0.85)),
        BackgroundColor(Color::srgba(0.04, 0.05, 0.07, 0.94)),
        Visibility::Hidden,
        HudProfileRoot,
        Name::new("hud_profile_panel"),
    ))
    .with_children(|panel| {
        panel.spawn((
            label(7.0, Color::srgba(0.92, 0.96, 0.88, 0.98), ""),
            HudProfileText,
        ));
    });
}

fn spawn_bestiary_panel(root: &mut ChildSpawnerCommands<'_>) {
    root.spawn((
        Node {
            position_type: PositionType::Absolute,
            left: Val::Px(330.0),
            top: Val::Px(40.0),
            width: Val::Px(620.0),
            flex_direction: FlexDirection::Column,
            padding: UiRect::all(Val::Px(2.0)),
            row_gap: Val::Px(0.0),
            border: UiRect::all(Val::Px(2.0)),
            ..default()
        },
        BorderColor::all(Color::srgba(0.60, 0.85, 0.95, 0.85)),
        BackgroundColor(Color::srgba(0.04, 0.05, 0.07, 0.94)),
        Visibility::Hidden,
        HudBestiaryRoot,
        Name::new("hud_bestiary_panel"),
    ))
    .with_children(|panel| {
        panel.spawn((
            label(12.0, Color::srgba(0.88, 0.94, 0.96, 0.98), ""),
            HudBestiaryText,
        ));
    });
}

fn toggle_bestiary_panel(
    mut toggles: MessageReader<app_core::ToggleBestiary>,
    mut panel: ResMut<BestiaryPanel>,
) {
    for _ in toggles.read() {
        panel.open = !panel.open;
    }
}

fn update_bestiary_panel(
    panel: Res<BestiaryPanel>,
    meta: Option<Res<MetaState>>,
    mut roots: Query<&mut Visibility, With<HudBestiaryRoot>>,
    mut texts: Query<&mut Text, With<HudBestiaryText>>,
) {
    let visible = panel.open;
    for mut visibility in &mut roots {
        let want = if visible {
            Visibility::Visible
        } else {
            Visibility::Hidden
        };
        if *visibility != want {
            *visibility = want;
        }
    }
    if !visible {
        return;
    }
    let Some(meta) = meta else {
        return;
    };
    // 单列排版：图鉴条目 + 词缀速查每行一条，避免词缀块被两列切碎。
    let entries = app_core::bestiary_panel_lines(&meta.profile);
    let body = entries.join("\n");
    for mut text in &mut texts {
        set_text(&mut text, &body);
    }
}

fn toggle_profile_panel(
    mut toggles: MessageReader<app_core::ToggleProfile>,
    mut panel: ResMut<ProfilePanel>,
) {
    for _ in toggles.read() {
        panel.open = !panel.open;
    }
}

fn update_profile_panel(
    panel: Res<ProfilePanel>,
    meta: Option<Res<MetaState>>,
    mut roots: Query<&mut Visibility, With<HudProfileRoot>>,
    mut profile_texts: Query<&mut Text, With<HudProfileText>>,
) {
    let visible = panel.open;
    for mut visibility in &mut roots {
        let want = if visible {
            Visibility::Visible
        } else {
            Visibility::Hidden
        };
        if *visibility != want {
            *visibility = want;
        }
    }
    if !visible {
        return;
    }
    let Some(meta) = meta else {
        return;
    };
    let body = profile_panel_lines(&meta.profile).join("\n");
    for mut text in &mut profile_texts {
        set_text(&mut text, &body);
    }
}

/// 屏幕中央：CLEAR / DEFEATED（默认隐藏）。
fn spawn_result_banner(root: &mut ChildSpawnerCommands<'_>) {
    root.spawn((
        Node {
            position_type: PositionType::Absolute,
            top: Val::Percent(22.0),
            width: Val::Percent(100.0),
            justify_content: JustifyContent::Center,
            display: Display::None,
            ..default()
        },
        HudResultRoot,
    ))
    .with_children(|wrap| {
        // A 档美术：结算时压暗战场（全屏半透明黑罩），让中央面板成为唯一焦点。
        wrap.spawn((
            Node {
                position_type: PositionType::Absolute,
                left: Val::Percent(-50.0),
                top: Val::Percent(-50.0),
                width: Val::Percent(200.0),
                height: Val::Percent(200.0),
                ..default()
            },
            BackgroundColor(Color::srgba(0.0, 0.0, 0.0, 0.45)),
            Name::new("result_backdrop"),
        ));
        wrap.spawn((
            Node {
                flex_direction: FlexDirection::Column,
                align_items: AlignItems::Center,
                row_gap: Val::Px(3.0),
                padding: UiRect::axes(Val::Px(30.0), Val::Px(10.0)),
                border: UiRect::all(Val::Px(2.0)),
                ..default()
            },
            BackgroundColor(HUD_PANEL),
            BorderColor::all(GOLD),
        ))
        .with_children(|column| {
            column.spawn((label(64.0, GOLD, "CLEAR!"), HudResultText));
            column.spawn((label(30.0, GOLD, ""), HudRankText));
            column.spawn((label(18.0, WHITE, ""), HudResultStats));
            column.spawn((label(18.0, WHITE, ""), HudResultDetail(0)));
            column.spawn((
                label(15.0, Color::srgba(0.78, 0.92, 0.80, 0.95), ""),
                HudResultDetail(4),
            ));
            column.spawn((
                label(14.0, Color::srgba(0.72, 0.86, 1.0, 0.95), ""),
                HudResultDetail(5),
            ));
            column.spawn((
                label(14.0, Color::srgba(0.92, 0.84, 0.62, 0.95), ""),
                HudResultDetail(6),
            ));
            column.spawn((
                label(13.0, Color::srgba(0.85, 0.80, 0.98, 0.95), ""),
                HudResultDetail(7),
            ));
            column.spawn((
                label(14.0, Color::srgba(0.80, 0.88, 0.95, 0.95), ""),
                HudResultDetail(1),
            ));
            column.spawn((
                label(12.0, Color::srgba(0.82, 0.82, 0.78, 0.80), ""),
                HudResultDetail(2),
            ));
            column.spawn((
                label(12.0, Color::srgba(0.95, 0.60, 0.55, 0.85), ""),
                HudResultDetail(3),
            ));
            column.spawn((
                label(12.0, Color::srgba(0.86, 0.90, 0.78, 0.92), ""),
                HudStoryText,
            ));
            column.spawn(label(
                13.0,
                Color::srgba(0.95, 0.78, 0.32, 0.85),
                "R  NEW RUN",
            ));
        });
    });
}

// ---------------------------------------------------------------------------
// 更新系统
// ---------------------------------------------------------------------------

/// 写回一行 UI 文本（值没变就不触发变更检测，省布局重排）。
fn set_text(text: &mut Text, value: &str) {
    if text.0 != value {
        text.0.clear();
        text.0.push_str(value);
    }
}

/// HP / MP 填充条（用可选标记区分是哪一条，避免两套查询）。
///
/// 残影条（`HudHpGhost`）用 `Without` 互斥，避免同系统两个 `&mut Node` 查询冲突。
type VitalFills<'w, 's> = Query<
    'w,
    's,
    (
        &'static mut Node,
        Option<&'static HudHpFill>,
        Option<&'static HudMpFill>,
    ),
    (Or<(With<HudHpFill>, With<HudMpFill>)>, Without<HudHpGhost>),
>;

/// 左上 HP/MP 条与数值。
/// HP 残影开始回落前的停留时间（秒）：先"顿"一下，掉血量才看得清。
pub const GHOST_HOLD_SECS: f32 = 0.35;
/// HP 残影回落速度（比例/秒）。
pub const GHOST_FALL_PER_SEC: f32 = 0.85;

/// 残影血条推进（纯函数）：涨血瞬移、掉血先停留再匀速回落，永不越过真实值。
pub fn advance_ghost(current: f32, ghost: f32, dt: f32, hold: &mut f32) -> f32 {
    let current = current.clamp(0.0, 1.0);
    if current >= ghost {
        *hold = GHOST_HOLD_SECS;
        return current;
    }
    if *hold > 0.0 {
        *hold = (*hold - dt).max(0.0);
        return ghost;
    }
    (ghost - GHOST_FALL_PER_SEC * dt).max(current)
}

fn update_vitals(
    player: Query<(PoolView<Health>, PoolView<Mana>), With<Player>>,
    choice: Option<Res<app_core::ClassChoice>>,
    meta: Option<Res<MetaState>>,
    real: Res<Time<Real>>,
    mut anim: ResMut<HudAnim>,
    mut fills: VitalFills,
    mut ghosts: Query<&mut Node, (With<HudHpGhost>, Without<HudHpFill>)>,
    mut texts: Query<&mut Text, With<HudVitalsText>>,
) {
    let Ok((health, mana)) = player.single() else {
        return;
    };
    let hp_pct = percent(health.current().to_int(), health.max().to_int());
    let mp_pct = percent(mana.current().to_int(), mana.max().to_int());

    // 残影血条：比真实血条慢一拍，掉血有"拖影"。
    let mut hold = anim.hold;
    let ghost = advance_ghost(hp_pct / 100.0, anim.ghost_hp, real.delta_secs(), &mut hold);
    anim.ghost_hp = ghost;
    anim.hold = hold;
    for mut ghost_node in &mut ghosts {
        ghost_node.width = Val::Percent(ghost * 100.0);
    }

    for (mut node, hp, mp) in &mut fills {
        if hp.is_some() {
            node.width = Val::Percent(hp_pct);
        }
        if mp.is_some() {
            node.width = Val::Percent(mp_pct);
        }
    }
    let class = choice.map_or(app_core::PlayerClass::Pyromancer, |choice| choice.0);
    let mastery = meta.map_or(0, |meta| app_core::class_mastery(&meta.profile, class));
    let value = format!(
        "HP {}/{}    MP {}/{}    M{}/{}",
        health.current().to_int().max(0),
        health.max().to_int().max(0),
        mana.current().to_int().max(0),
        mana.max().to_int().max(0),
        mastery,
        app_core::CLASS_MASTERY_MAX
    );
    for mut text in &mut texts {
        set_text(&mut text, &value);
    }
}

/// 状态效果行文本：`BURNING x2 2.1s  ·  WET 1.4s`（最多 4 条，多余折成 +N）。
pub fn format_status_line(entries: &[(String, u8, f32)]) -> String {
    const MAX_SHOWN: usize = 4;
    if entries.is_empty() {
        return String::new();
    }
    let mut parts: Vec<String> = entries
        .iter()
        .take(MAX_SHOWN)
        .map(|(name, stacks, secs)| {
            let left = if !secs.is_finite() || *secs > 600.0 {
                "PERMANENT".to_string()
            } else {
                format!("{secs:.1}s")
            };
            if *stacks > 1 {
                format!("{name} x{stacks} {left}")
            } else {
                format!("{name} {left}")
            }
        })
        .collect();
    if entries.len() > MAX_SHOWN {
        parts.push(format!("+{}", entries.len() - MAX_SHOWN));
    }
    parts.join("  |  ")
}

/// 玩家身上的状态效果：名称（ASCII id）+ 层数 + 剩余秒数；被控制时整行变红。
fn update_status_effects(
    players: Query<(Entity, Option<&Effects>), With<Player>>,
    frozen: Query<(), With<Frozen>>,
    instances: Query<(&combat_rules::effects::EffectInstance, Option<&ExpiresAt>)>,
    effects: Res<Assets<EffectAsset>>,
    time: Res<Time<Fixed>>,
    mut texts: Query<(&mut Text, &mut TextColor), With<HudStatusText>>,
) {
    let Ok((player, list)) = players.single() else {
        return;
    };
    let now = time.elapsed();
    let mut entries: Vec<(String, u8, f32)> = Vec::new();
    if let Some(list) = list {
        for &entity in list.collection() {
            let Ok((instance, expires)) = instances.get(entity) else {
                continue;
            };
            let name = effects
                .get(&instance.effect)
                .map_or_else(|| "?".to_string(), |asset| asset.id.to_uppercase());
            let secs = expires.map_or(f32::INFINITY, |expires| {
                expires.remaining(now).as_secs_f32()
            });
            entries.push((name, instance.stacks, secs));
        }
    }
    let control = frozen.contains(player);
    let mut line = format_status_line(&entries);
    if control && !line.is_empty() {
        line = format!("CONTROLLED  {line}");
    }
    let color = if control {
        Color::srgb(1.0, 0.45, 0.40)
    } else {
        Color::srgb(0.88, 0.78, 0.52)
    };
    for (mut text, mut text_color) in &mut texts {
        set_text(&mut text, &line);
        if text_color.0 != color {
            text_color.0 = color;
        }
    }
}

fn percent(current: i32, max: i32) -> f32 {
    if max <= 0 {
        return 0.0;
    }
    (current.max(0) as f32 / max as f32).clamp(0.0, 1.0) * 100.0
}

/// 技能栏里的一个槽位节点：父节点带 `HudSkillPart`，图标子节点带 `HudSkillIcon`。
type SkillSlotNodes<'w, 's> = Query<
    'w,
    's,
    (
        &'static mut Node,
        Option<&'static mut Text>,
        Option<&'static mut TextColor>,
        Option<&'static mut ImageNode>,
        Option<&'static HudSkillPart>,
        Option<&'static HudSkillIcon>,
    ),
    Or<(With<HudSkillPart>, With<HudSkillIcon>)>,
>;

/// 技能格的可施放状态（HUD 展示用；判定在 `talent::TalentParts::affordable`）。
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum SkillState {
    /// 可以施放。
    Ready,
    /// 行动槽还没蓄满（百分比），此时按了也没用。
    Waiting(u8),
    /// 冷却中（剩余秒数）。
    Cooldown(f32),
    /// 资源不足。
    Unaffordable,
    /// 连击数不够（需要 `required` 连击才能施放）。
    Chained(u32),
    /// 没有这个技能（未学会/实例未就绪）。
    Locked,
}

/// 技能格判定的输入（多条件用结构体表达，避免一串 `bool` 参数）。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SkillSlotInput {
    /// 实例参数是否就绪（未学会/未 apply 完成时技能格不可用）。
    pub has_parts: bool,
    /// 行动槽是否蓄满。
    pub gauge_ready: bool,
    /// 行动槽当前百分比（0..=100，蓄满时忽略）。
    pub gauge_percent: u8,
    /// 冷却剩余秒数。
    pub cooldown: f32,
    /// 资源是否够。
    pub affordable: bool,
    /// 需要多少连击才能施放（`None` = 无门槛）。
    pub required_chain: Option<u32>,
    /// 当前连击数。
    pub chain_count: u32,
}

/// 推出技能格状态（纯函数）：未学会 > 行动槽未满 > 冷却 > 资源 > 就绪。
///
/// 行动槽优先于冷却：槽没满时按什么键都不会出手，先把"等行动力"这个信息给玩家。
pub fn skill_slot_state(input: SkillSlotInput) -> SkillState {
    if !input.has_parts {
        return SkillState::Locked;
    }
    if !input.gauge_ready {
        return SkillState::Waiting(input.gauge_percent.min(100));
    }
    if input.cooldown > 0.05 {
        return SkillState::Cooldown(input.cooldown);
    }
    if let Some(required) = input.required_chain
        && input.chain_count < required
    {
        return SkillState::Chained(required);
    }
    if !input.affordable {
        return SkillState::Unaffordable;
    }
    SkillState::Ready
}

/// 技能格状态文案（纯函数）。
pub fn skill_state_label(state: SkillState) -> String {
    match state {
        // A 档美术：底栏不再重复 15 次 READY，就绪状态留空（图标本身已足够）。
        SkillState::Ready => String::new(),
        SkillState::Waiting(percent) => format!("WAIT {percent}%"),
        SkillState::Cooldown(remaining) => format!("CD {remaining:.1}s"),
        SkillState::Unaffordable => "NO RES".to_string(),
        SkillState::Chained(required) => format!("CHAIN x{required}"),
        SkillState::Locked => String::new(),
    }
}

/// 技能格状态颜色（纯函数）：就绪绿、等行动力灰、冷却橙、缺资源蓝灰、未学会暗。
pub fn skill_state_color(state: SkillState) -> Color {
    match state {
        SkillState::Ready => GREEN,
        SkillState::Waiting(_) => Color::srgb(0.62, 0.62, 0.58),
        SkillState::Cooldown(_) => ORANGE,
        SkillState::Unaffordable => Color::srgb(0.55, 0.68, 0.92),
        SkillState::Chained(_) => Color::srgb(0.72, 0.55, 1.0),
        SkillState::Locked => DIM,
    }
}

/// 技能格是否"当前不可用"（图标/技能名变暗）。
pub fn skill_state_dims(state: SkillState) -> bool {
    !matches!(state, SkillState::Ready)
}
/// 一个技能格解析后的展示数据（`update_skill_bar` 内部解析，判定函数复用）。
struct SkillSlotData {
    name: String,
    cooldown_remaining: f32,
    affordable: bool,
    required_chain: Option<u32>,
    icon: Option<Handle<Image>>,
}

/// 由槽位数据 + 行动槽状态推出技能格状态（把 `SkillSlotInput` 的构造收在一处）。
fn slot_state_of(
    data: &SkillSlotData,
    gauge_ready: bool,
    gauge_percent: u8,
    chain_count: u32,
) -> SkillState {
    skill_slot_state(SkillSlotInput {
        has_parts: true,
        gauge_ready,
        gauge_percent,
        cooldown: data.cooldown_remaining,
        affordable: data.affordable,
        required_chain: data.required_chain,
        chain_count,
    })
}

/// 底部技能栏：真图标（PixelForge `icons/*.png`）+ 冷却；图标不可用时回退技能名文字。
fn update_skill_bar(
    player: Query<(Entity, &TalentList, PoolView<Mana>), With<Player>>,
    staminas: Query<PoolView<Stamina>, With<Player>>,
    gauges: Query<&ActionGauge>,
    talents: Query<TalentParts>,
    levels: Query<&TalentLevel>,
    cooldowns: Query<&CooldownRemaining>,
    combo: Option<Res<app_core::ComboState>>,
    visuals: Res<VisualAssets>,
    images: Res<Assets<Image>>,
    mut nodes: SkillSlotNodes,
) {
    // 当前连击数（带连击门槛的技能要显示 CHAIN 状态）。
    let chain_count = combo.as_deref().map_or(0, |combo| combo.count);
    // 行动槽状态（技能格要显示"等行动力"）：没槽的单位视为已蓄满。
    let (gauge_ready, gauge_percent) = player
        .single()
        .ok()
        .and_then(|(entity, _, _)| gauges.get(entity).ok())
        .map_or((true, 100), |gauge| {
            (
                gauge.ready(),
                (gauge.current.to_f32().clamp(0.0, 1.0) * 100.0).round() as u8,
            )
        });
    // 先把玩家的天赋实例解析成槽位数据，避免在查询循环里反复借列表/assets。
    let mut slots: [Option<SkillSlotData>; SKILL_SLOTS] = std::array::from_fn(|_| None);
    if let Ok((entity, list, mana)) = player.single() {
        for (slot, data) in slots.iter_mut().enumerate() {
            let Some(&instance) = list.collection().get(slot) else {
                continue;
            };
            let parts = talents.get(instance).ok();
            // 图标只在真素材已加载时用；否则回退文字（不 panic、不显示空白）。
            let icon = parts
                .as_ref()
                .and_then(|parts| visuals.icon_for_talent(parts.id()))
                .filter(|handle| images.get(handle.id()).is_some())
                .cloned();
            let level = levels.get(instance).map_or(1, |level| level.0);
            let name = parts.as_ref().map_or_else(
                || "...".to_string(),
                |parts| safe_label(parts.name(), parts.id()),
            );
            // 资源判定要把法力与体力都传进去：守卫技能全吃体力，
            // 只传法力会让所有近战技能永远显示 `NO RES`。
            // 没有体力池的实体（测试里的最小玩家）按"体力充足"处理。
            let stamina_current = staminas
                .get(entity)
                .map_or_else(|_| value::Milli::from_int(9_999), |pool| pool.current());
            let affordable = parts
                .as_ref()
                .is_none_or(|parts| parts.affordable(mana.current(), stamina_current, level));
            *data = Some(SkillSlotData {
                name,
                cooldown_remaining: cooldowns.get(instance).map_or(0.0, |cooldown| cooldown.0),
                affordable,
                required_chain: parts.as_ref().and_then(|parts| parts.requires_chain()),
                icon,
            });
        }
    }

    for (mut node, text, color, image_node, part, icon_marker) in &mut nodes {
        // --- 图标实体 ---
        if let Some(icon_marker) = icon_marker {
            let icon = slots
                .get(icon_marker.0)
                .and_then(|slot| slot.as_ref())
                .and_then(|data| data.icon.clone());
            match icon {
                Some(handle) => {
                    let slot_state = slots
                        .get(icon_marker.0)
                        .and_then(|slot| slot.as_ref())
                        .map_or(SkillState::Locked, |data| {
                            slot_state_of(data, gauge_ready, gauge_percent, chain_count)
                        });
                    if let Some(mut image_node) = image_node {
                        image_node.image = handle.clone();
                        image_node.image_mode = NodeImageMode::Stretch;
                        // 冷却/缺资源时图标变暗，"能放"的技能一眼可辨。
                        image_node.color = if skill_state_dims(slot_state) {
                            Color::srgba(0.55, 0.55, 0.55, 0.85)
                        } else {
                            Color::WHITE
                        };
                    }
                    // 等比缩放到 40 高（不同图标宽高比不同）。
                    let size = images
                        .get(handle.id())
                        .map_or(Vec2::new(60.0, 66.0), |image| image.size().as_vec2());
                    let scale = 40.0 / size.y.max(1.0);
                    node.width = Val::Px((size.x * scale).clamp(18.0, 88.0));
                    node.height = Val::Px(40.0);
                    if node.display != Display::Flex {
                        node.display = Display::Flex;
                    }
                }
                None => {
                    if node.display != Display::None {
                        node.display = Display::None;
                    }
                }
            }
            continue;
        }

        let Some(part) = part else {
            continue;
        };
        let data = slots.get(part.slot).and_then(|slot| slot.as_ref());
        let state = data.map_or(SkillState::Locked, |data| {
            slot_state_of(data, gauge_ready, gauge_percent, chain_count)
        });
        match part.part {
            SkillPart::Key => {
                // 数字键在构建时已写好，这里只按是否学会调颜色。
                if let Some(mut color) = color {
                    color.0 = if data.is_some() { GOLD } else { DIM };
                }
            }
            SkillPart::Name => {
                let value =
                    data.map_or_else(|| "--".to_string(), |data| skill_short_label(&data.name));
                if let Some(mut text) = text {
                    set_text(&mut text, &value);
                }
                if let Some(mut color) = color {
                    color.0 = if data.is_some() {
                        if matches!(state, SkillState::Ready) {
                            WHITE
                        } else {
                            Color::srgba(0.72, 0.72, 0.70, 0.9)
                        }
                    } else {
                        DIM
                    };
                }
                // 有真图标时隐藏文字，否则显示（回退路径）。
                let show = data.and_then(|data| data.icon.as_ref()).is_none();
                let display = if show { Display::Flex } else { Display::None };
                if node.display != display {
                    node.display = display;
                }
            }
            SkillPart::Cooldown => {
                let value = skill_state_label(state);
                if let Some(mut text) = text {
                    set_text(&mut text, &value);
                }
                if let Some(mut color) = color {
                    color.0 = skill_state_color(state);
                }
            }
        }
    }
}

/// 屏幕中上施法/前摇进度条。
fn update_cast_bar(
    players: Query<Entity, With<Player>>,
    casts: Query<(&ActionOf, &CastState)>,
    time: Res<Time<Fixed>>,
    talents: Query<TalentParts>,
    mut roots: Query<&mut Node, With<HudCastRoot>>,
    mut fills: Query<&mut Node, (With<HudCastFill>, Without<HudCastRoot>)>,
    mut labels: Query<&mut Text, With<HudCastLabel>>,
) {
    let now = time.elapsed();
    // 执行状态在 action 实体上（M2 S1）：按 `ActionOf` 找玩家当前的 action。
    let cast = players
        .single()
        .ok()
        .and_then(|player| casts.iter().find(|(action_of, _)| action_of.0 == player))
        .map(|(_, cast)| cast)
        .filter(|cast| cast.is_busy());
    for mut root in &mut roots {
        let display = if cast.is_some() {
            Display::Flex
        } else {
            Display::None
        };
        if root.display != display {
            root.display = display;
        }
    }
    match cast {
        Some(cast) => {
            let progress = if !cast.windup.is_zero() {
                cast.windup_progress(now)
            } else if cast.phase == CastPhase::Idle {
                0.0
            } else {
                1.0
            };
            let name = cast
                .talent
                .and_then(|talent| talents.get(talent).ok())
                .map(|parts| safe_label(parts.name(), parts.id()))
                .unwrap_or_else(|| "-".to_string());
            let width = if cast.phase == CastPhase::Windup {
                progress * 100.0
            } else {
                100.0
            };
            for mut fill in &mut fills {
                fill.width = Val::Percent(width);
            }
            let value = format!(
                "{} {}  {}%",
                phase_label(cast.phase),
                name,
                (progress * 100.0).round() as i32
            );
            for mut label in &mut labels {
                set_text(&mut label, &value);
            }
        }
        None => {
            for mut fill in &mut fills {
                fill.width = Val::Percent(0.0);
            }
        }
    }
}

/// "刚蓄满"脉冲的衰减速度（每秒）。
pub const READY_PULSE_DECAY: f32 = 3.2;

/// 行动槽蓄满的上升沿检测：`was_ready → ready` 时触发脉冲（纯函数）。
///
/// 返回 `(新的 was_ready, 新的脉冲强度)`；脉冲用于"轮到你"的闪烁提示。
pub fn ready_pulse_after(was_ready: bool, ready: bool, pulse: f32, dt: f32) -> (bool, f32) {
    if ready && !was_ready {
        return (ready, 1.0);
    }
    (ready, (pulse - READY_PULSE_DECAY * dt).max(0.0))
}

/// 行动力填充条颜色（纯函数）：蓄满绿色；刚蓄满的脉冲期间闪烁亮白。
pub fn gauge_fill_color(ready: bool, pulse: f32) -> Color {
    if pulse > 0.0 && (pulse * 16.0).sin() > 0.0 {
        return WHITE;
    }
    if ready { GREEN } else { GOLD }
}

/// 状态面板里的行动槽：玩家蓄力进度（蓄满才能决策/出手）。
fn update_action_gauge(
    players: Query<Entity, With<Player>>,
    real: Res<Time<Real>>,
    mut anim: ResMut<HudAnim>,
    gauges: Query<&ActionGauge>,
    mut fills: Query<(&mut Node, &mut BackgroundColor), With<HudGaugeFill>>,
    mut labels: Query<&mut Text, With<HudGaugeLabel>>,
) {
    let gauge = players
        .single()
        .ok()
        .and_then(|player| gauges.get(player).ok());
    let ratio = gauge.map_or(0.0, |gauge| gauge.current.to_f32().clamp(0.0, 1.0));
    let ready = gauge.is_some_and(|gauge| gauge.ready());
    let (was_ready, pulse) =
        ready_pulse_after(anim.was_ready, ready, anim.ready_pulse, real.delta_secs());
    anim.was_ready = was_ready;
    anim.ready_pulse = pulse;

    let fill_color = gauge_fill_color(ready, pulse);
    for (mut fill, mut color) in &mut fills {
        fill.width = Val::Percent(ratio * 100.0);
        if color.0 != fill_color {
            color.0 = fill_color;
        }
    }
    // 蓄满时间随速度变化（`fill_seconds = FILL_SECONDS / speed`）：显示还剩多少秒。
    let text = match gauge {
        Some(_) if ready && pulse > 0.0 => "ACT READY!".to_string(),
        Some(_) if ready => "ACT READY".to_string(),
        Some(gauge) => format!(
            "ACT {:.0}%  {:.1}s",
            ratio * 100.0,
            gauge.remaining_seconds()
        ),
        None => "ACT 0%".to_string(),
    };
    for mut label in &mut labels {
        set_text(&mut label, &text);
    }
}

/// 目标行的射程+护甲提示文案（纯函数）：
/// `TARGET  WOLF  IN RANGE` / `TARGET  SHIELD GUARD  IN RANGE  ARMOR Tower Shield 20/20`。
pub fn target_line_text(
    name: Option<&str>,
    in_range: bool,
    armor: Option<(&str, i32, i32)>,
) -> String {
    let Some(name) = name else {
        return "TARGET  -".to_string();
    };
    let name = name.to_ascii_uppercase();
    let range = if in_range { "IN RANGE" } else { "OUT OF RANGE" };
    match armor {
        Some((part, current, max)) => {
            format!("TARGET  {name}  {range}  ARMOR {part} {current}/{max}")
        }
        None => format!("TARGET  {name}  {range}"),
    }
}

/// 状态面板里的"当前锁定目标"：Tab 选中谁、够不够得到（失效则显示 -）。
fn update_target_line(
    selection: Res<app_core::Selection>,
    names: Query<&Name>,
    armor: Query<&combat_rules::combat::plates::ArmorPlates>,
    footprints: Query<&Footprint>,
    players: Query<(Entity, &Footprint), With<Player>>,
    lists: Query<&TalentList>,
    talents: Query<TalentParts>,
    mut texts: Query<(&mut Text, &mut TextColor), With<HudTargetText>>,
) {
    let mut name: Option<String> = None;
    let mut in_range = false;
    if let Some(selected) = selection.selected {
        name = names
            .get(selected)
            .ok()
            .map(|name| safe_label(name.as_str(), "enemy"));
        if let (Ok((player, player_footprint)), Ok(target_footprint)) =
            (players.single(), footprints.get(selected))
            && let Ok(list) = lists.get(player)
        {
            // 玩家所有技能里的最大射程：够得到任何一个技能就算"在射程内"。
            let max_range = list
                .collection()
                .iter()
                .filter_map(|instance| talents.get(*instance).ok())
                .map(|parts| parts.targeting_spec().range)
                .max()
                .unwrap_or(0);
            let distance = chebyshev(player_footprint.origin, target_footprint.origin);
            in_range = distance <= max_range;
        }
    }
    let armor_line = selection
        .selected
        .and_then(|selected| armor.get(selected).ok())
        .and_then(|plates| {
            plates.first_unbroken().map(|plate| {
                use combat_rules::combat::plates::PlateSide;
                let mark = match plate.side {
                    PlateSide::Front => "[F] ",
                    PlateSide::Back => "[B] ",
                    PlateSide::All => "",
                };
                (
                    format!("{mark}{}", app_core::display::display_name(&plate.name)),
                    plate.hp.to_int(),
                    plate.max_hp.to_int(),
                )
            })
        });
    let value = target_line_text(
        name.as_deref(),
        in_range,
        armor_line
            .as_ref()
            .map(|(part, current, max)| (part.as_str(), *current, *max)),
    );
    let color = if name.is_none() {
        Color::srgba(0.78, 0.86, 0.95, 0.55)
    } else if in_range {
        Color::srgba(0.62, 0.95, 0.55, 0.95)
    } else {
        Color::srgba(1.0, 0.55, 0.42, 0.95)
    };
    for (mut text, mut text_color) in &mut texts {
        set_text(&mut text, &value);
        if text_color.0 != color {
            text_color.0 = color;
        }
    }
}

fn phase_label(phase: CastPhase) -> &'static str {
    match phase {
        CastPhase::Idle => "READY",
        CastPhase::Windup => "CASTING",
        CastPhase::Active => "HIT",
        CastPhase::Recovery => "RECOVER",
        CastPhase::Cooldown => "COOLDOWN",
    }
}

/// 中央反应窗口提示。
/// 反应提示文案（纯函数）：`SPACE: INTERRUPT [block]  0.8s`。
///
/// 剩余时间不足 0.4s 时加 `!` 提醒"快来不及了"。
pub fn react_hint_text(kind: &str, talent: &str, remaining: f32) -> String {
    let secs = remaining.max(0.0);
    if secs < 0.4 {
        format!("SPACE: {kind} [{talent}]  {secs:.1}s !")
    } else {
        format!("SPACE: {kind} [{talent}]  {secs:.1}s")
    }
}

/// 反应提示的闪烁颜色（纯函数）：越接近到期越红、越快。
pub fn react_hint_color(remaining: f32, clock: f32) -> Color {
    if remaining >= 0.4 {
        return Color::srgb(1.0, 0.92, 0.55);
    }
    let blink = (clock * 18.0).sin() > 0.0;
    if blink {
        Color::srgb(1.0, 0.42, 0.30)
    } else {
        Color::srgb(1.0, 0.92, 0.55)
    }
}

fn update_reaction_prompt(
    player: Query<&ReactWindow, With<Player>>,
    time: Res<Time<Fixed>>,
    real: Res<Time<Real>>,
    talents: Query<TalentParts>,
    mut roots: Query<&mut Node, With<HudReactRoot>>,
    mut texts: Query<(&mut Text, &mut TextColor), With<HudReactText>>,
) {
    let window = player.single().ok();
    for mut root in &mut roots {
        let display = if window.is_some() {
            Display::Flex
        } else {
            Display::None
        };
        if root.display != display {
            root.display = display;
        }
    }
    if let Some(window) = window {
        // `ReactKind` 是领域私有 enum，这里只 Debug 格式化用于显示，不 match。
        let kind = format!("{:?}", window.allowed).to_ascii_uppercase();
        let talent = talents
            .get(window.talent)
            .ok()
            .map(|parts| safe_label(parts.name(), parts.id()))
            .unwrap_or_else(|| "react".to_string());
        // 倒计时：窗口到期时刻 - 当前模拟时刻（绝对时间，不需要累加）。
        let remaining = window
            .expires_at
            .saturating_sub(time.elapsed())
            .as_secs_f32();
        let value = react_hint_text(&kind, &talent, remaining);
        let color = react_hint_color(remaining, real.elapsed_secs());
        for (mut text, mut text_color) in &mut texts {
            set_text(&mut text, &value);
            if text_color.0 != color {
                text_color.0 = color;
            }
        }
    }
}

/// 右侧战斗日志：新的在下。
/// 日志行前缀（纯函数）：一眼分辨事件类型（ASCII，避免默认字体缺字）。
pub fn log_prefix(kind: LogKind) -> &'static str {
    match kind {
        LogKind::Info => "  ",
        LogKind::Damage => "> ",
        LogKind::Crit => "! ",
        LogKind::Kill => "X ",
        LogKind::Interrupt => "~ ",
        LogKind::Status => "* ",
        LogKind::System => "# ",
    }
}

/// 日志行颜色（纯函数）：伤害红、暴击金、击杀亮金、打断橙、系统灰蓝。
pub fn log_color(kind: LogKind) -> Color {
    match kind {
        LogKind::Info => Color::srgba(0.80, 0.80, 0.78, 0.85),
        LogKind::Damage => Color::srgb(1.0, 0.50, 0.40),
        LogKind::Crit => Color::srgb(1.0, 0.86, 0.30),
        LogKind::Kill => Color::srgb(1.0, 0.94, 0.62),
        LogKind::Interrupt => Color::srgb(1.0, 0.68, 0.30),
        LogKind::Status => Color::srgb(0.78, 0.66, 1.0),
        LogKind::System => Color::srgba(0.62, 0.72, 0.95, 0.75),
    }
}

/// 日志行最终文本（纯函数）：前缀 + 正文。
pub fn format_log_line(kind: LogKind, text: &str) -> String {
    format!("{}{}", log_prefix(kind), text)
}

fn update_combat_log(
    log: Option<Res<CombatLog>>,
    mut lines: Query<(&HudLogLine, &mut Text, &mut TextColor)>,
) {
    let Some(log) = log else {
        return;
    };
    let total = log.lines.len();
    let first = total.saturating_sub(LOG_LINES);
    for (marker, mut text, mut color) in &mut lines {
        let (value, kind) = log.lines.get(first + marker.0).map_or_else(
            || (String::new(), LogKind::Info),
            |line| (format_log_line(line.kind, &line.text), line.kind),
        );
        set_text(&mut text, &value);
        let want = log_color(kind);
        if color.0 != want {
            color.0 = want;
        }
    }
}

/// 顶部波次。
/// 击倒提示总时长（秒）。
pub const DEFEAT_TOAST_SECS: f32 = 1.1;
/// 换波脉冲的衰减速度（每秒）。
pub const WAVE_PULSE_DECAY: f32 = 1.6;

/// "轮到你"判定（纯函数）：逻辑时间暂停 + 玩家决策槽为空 + 行动槽已满。
pub fn your_turn_visible(paused: bool, slot_empty: bool, gauge_ready: bool) -> bool {
    paused && slot_empty && gauge_ready
}

/// "轮到你"的呼吸透明度（纯函数）：2.2Hz 呼吸，范围 0.45..1.0。
pub fn your_turn_alpha(clock: f32) -> f32 {
    let breath = (clock * 2.2 * std::f32::consts::TAU).sin() * 0.5 + 0.5;
    0.45 + 0.55 * breath
}

/// 槽空暂停时在技能栏上方提示"轮到你"（半即时节奏的决策点）。
fn update_your_turn(
    real: Res<Time<Real>>,
    virtual_time: Res<Time<Virtual>>,
    players: Query<(Entity, Option<&DecisionSlot>, Option<&ActionGauge>), With<Player>>,
    mut roots: Query<&mut Node, With<HudYourTurnRoot>>,
    mut texts: Query<(&mut Text, &mut TextColor), With<HudYourTurnText>>,
) {
    let (visible, alpha) = players.single().map_or((false, 0.0), |(_, slot, gauge)| {
        let slot_empty = slot.is_none_or(|slot| slot.is_empty());
        let gauge_ready = gauge.is_none_or(|gauge| gauge.ready());
        let visible = your_turn_visible(virtual_time.is_paused(), slot_empty, gauge_ready);
        (visible, your_turn_alpha(real.elapsed_secs()))
    });
    for mut root in &mut roots {
        let display = if visible {
            Display::Flex
        } else {
            Display::None
        };
        if root.display != display {
            root.display = display;
        }
    }
    if !visible {
        return;
    }
    for (_, mut color) in &mut texts {
        color.0 = Color::srgba(1.0, 0.88, 0.42, alpha);
    }
}
/// 完美时机提示总时长（秒）。
pub const PERFECT_TOAST_SECS: f32 = 0.75;

/// 完美提示的透明度（纯函数）：前段不透明，后段淡出。
pub fn perfect_toast_alpha(timer: f32) -> f32 {
    let t = (timer / PERFECT_TOAST_SECS).clamp(0.0, 1.0);
    if t > 0.35 { 1.0 } else { t / 0.35 }
}

/// 完美提示的字号（纯函数）：弹出瞬间放大到 58，再回到 40。
pub fn perfect_toast_size(timer: f32) -> f32 {
    let pop = (timer / PERFECT_TOAST_SECS).clamp(0.0, 1.0);
    40.0 + 18.0 * pop
}

/// 结算统计行文案（纯函数）：`DMG 67  CRITS 1  BEST CHAIN x3`。
/// 通关评级（一局收尾的"我打得怎么样"）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum BattleRank {
    C,
    B,
    A,
    S,
}

impl BattleRank {
    /// 评级字母（ASCII，默认字体可显示）。
    pub fn label(self) -> &'static str {
        match self {
            BattleRank::S => "S",
            BattleRank::A => "A",
            BattleRank::B => "B",
            BattleRank::C => "C",
        }
    }

    /// 评级颜色：S 金 / A 绿 / B 蓝 / C 灰。
    pub fn color(self) -> Color {
        match self {
            BattleRank::S => GOLD,
            BattleRank::A => Color::srgb(0.55, 0.95, 0.50),
            BattleRank::B => Color::srgb(0.60, 0.82, 1.0),
            BattleRank::C => Color::srgb(0.80, 0.80, 0.76),
        }
    }
}

/// 由本局数据算评级（纯函数）：伤害 / 暴击 / 最佳连击 / 剩余血量 / 是否通关。
///
/// 阈值按 5 波一局的量级标定：清关 + 打满伤害 + 少量暴击/连击 ≈ S；
/// 只求过关 ≈ B；失败最多 C。
pub fn battle_rank(
    damage: u32,
    crits: u32,
    best_chain: u32,
    hp_percent: f32,
    cleared: bool,
) -> BattleRank {
    let score = battle_score(damage, crits, best_chain, hp_percent, cleared);
    if score >= 105.0 {
        BattleRank::S
    } else if score >= 80.0 {
        BattleRank::A
    } else if score >= 50.0 {
        BattleRank::B
    } else {
        BattleRank::C
    }
}

/// 结算评级文案（纯函数）：`RANK S`。
pub fn rank_text(rank: BattleRank) -> String {
    format!("RANK {}", rank.label())
}
pub fn result_stats_text(
    damage: u32,
    max_hit: u32,
    crits: u32,
    casts: u32,
    best_chain: u32,
    nine_lives: u32,
    perfects: u32,
) -> String {
    let mut text = format!(
        "DMG {damage}   MAX HIT {max_hit}   CRITS {crits}   CASTS {casts}   BEST CHAIN x{best_chain}"
    );
    if nine_lives > 0 {
        text.push_str(&format!("   NINE LIVES x{nine_lives}"));
    }
    if perfects > 0 {
        text.push_str(&format!("   PERFECT x{perfects}"));
    }
    text
}

/// 本局评分（纯函数）：结算评级与进度提示共用一份公式。
pub fn battle_score(
    damage: u32,
    crits: u32,
    best_chain: u32,
    hp_percent: f32,
    cleared: bool,
) -> f32 {
    let mut score = 0.0f32;
    if cleared {
        score += 20.0;
    }
    score += (damage as f32 / 12.0).min(40.0);
    score += (crits as f32 * 3.0).min(15.0);
    score += (best_chain as f32 * 5.0).min(20.0);
    score += hp_percent.clamp(0.0, 1.0) * 25.0;
    score
}

/// 评级进度提示（纯函数）：`SCORE 88 / NEXT A AT 105`（已最高档提示 `S`）。
pub fn rank_progress_text(rank: BattleRank, score: f32) -> String {
    let (next, threshold) = match rank {
        BattleRank::S => return format!("SCORE {score:.0} / MAX RANK S"),
        BattleRank::A => ("S", 105.0),
        BattleRank::B => ("A", 80.0),
        BattleRank::C => ("B", 50.0),
    };
    format!("SCORE {score:.0} / NEXT {next} AT {threshold:.0}")
}

/// 用时格式（纯函数）：`12:34`（超过 1 小时显示 `h:mm:ss`）。
pub fn format_run_time(seconds: f32) -> String {
    let total = seconds.max(0.0) as u32;
    let hours = total / 3600;
    let minutes = (total % 3600) / 60;
    let secs = total % 60;
    if hours > 0 {
        format!("{hours}:{minutes:02}:{secs:02}")
    } else {
        format!("{minutes:02}:{secs:02}")
    }
}

/// 结算第二行（纯函数）：`KILLS 12   GOLD 87   CHAIN x9`。
pub fn result_stats_text2(kills: u32, gold_earned: u32, best_chain: u32) -> String {
    format!("KILLS {kills}   GOLD {gold_earned}   CHAIN x{best_chain}")
}

/// 结算第三行（纯函数）：`LOOT E1 R2 C0   TIME 12:34`。
pub fn result_loot_text(quality: app_core::GearQuality, seconds: f32) -> String {
    let count = |rarity: app_core::LootRarity| {
        [quality.weapon, quality.armor, quality.accessory]
            .into_iter()
            .flatten()
            .filter(|slot| *slot == rarity)
            .count()
    };
    format!(
        "LOOT E{} R{} C{}   TIME {}",
        count(app_core::LootRarity::Epic),
        count(app_core::LootRarity::Rare),
        count(app_core::LootRarity::Common),
        format_run_time(seconds)
    )
}

/// 结算徽章行（纯函数）：`BADGES  ABYSS  RUIN  TRIALS 2`（无词条省略）。
pub fn result_badge_text(difficulty: &str, theme: &str, depth: u32, trials: u32) -> String {
    let difficulty = difficulty.to_uppercase();
    let theme = if theme.is_empty() { "-" } else { theme };
    let mut badges = format!("BADGES  {difficulty}  {theme}");
    if depth > 0 {
        badges.push_str(&format!("  DEPTH {depth}"));
    }
    if trials > 0 {
        badges.push_str(&format!("  TRIALS {trials}"));
    }
    badges
}

/// 结算历史最佳对比行（纯函数）：`BEST A3-W6 -> A4-W2   NEW BEST!` / `BEST A3-W6   THIS A2-W5`。
pub fn result_record_text(best_before: (u32, u32), act: u32, wave: u32, cleared: bool) -> String {
    let (prev_act, prev_wave) = best_before;
    let started_without_record = prev_act == 0 && prev_wave == 0;
    let improved = act > prev_act || (act == prev_act && wave > prev_wave);
    if started_without_record {
        return format!("FIRST RUN   THIS A{act}-W{wave}");
    }
    if improved {
        return format!("BEST A{prev_act}-W{prev_wave} -> A{act}-W{wave}   NEW BEST!");
    }
    let _ = cleared;
    format!("BEST A{prev_act}-W{prev_wave}   THIS A{act}-W{wave}")
}

/// 结算世界标注行（纯函数）：`WORLD A4/5`；无尽显示深度（词条在徽章行）。
pub fn result_world_text(act: u32, act_count: u32, depth: u32) -> String {
    if depth > 0 {
        format!("WORLD A{act}   DEPTH {depth}")
    } else {
        format!("WORLD A{act}/{act_count}")
    }
}

/// 结算活跃度行（纯函数）：`ITEMS 3   EVENTS 2   BLOCKS 1`（全 0 时显示 `NO EXTRAS`）。
pub fn result_activity_text(items: u32, events: u32, blocks: u32) -> String {
    if items == 0 && events == 0 && blocks == 0 {
        "NO EXTRAS".to_string()
    } else {
        format!("ITEMS {items}   EVENTS {events}   BLOCKS {blocks}")
    }
}

/// 死亡回顾（纯函数）：`KILLED BY Ember Warlord   DMG TAKEN 148`。
///
/// 通关时没有"最后一击"，只显示承伤总量。
pub fn result_death_text(death_blow: Option<&str>, damage_taken: u32) -> String {
    match death_blow {
        Some(name) if !name.is_empty() && name != "unit" => {
            format!("KILLED BY {name}   DMG TAKEN {damage_taken}")
        }
        _ => format!("DMG TAKEN {damage_taken}"),
    }
}

/// 完美时机提示：蓄满后立刻出手 → `PERFECT` 弹出放大后淡出。
fn update_perfect_toast(
    real: Res<Time<Real>>,
    mut anim: ResMut<HudAnim>,
    mut perfect: MessageReader<app_core::PerfectTiming>,
    mut roots: Query<&mut Node, With<HudPerfectRoot>>,
    mut texts: Query<(&mut Text, &mut TextColor, &mut TextFont), With<HudPerfectText>>,
) {
    for _ in perfect.read() {
        anim.perfect_timer = PERFECT_TOAST_SECS;
    }
    anim.perfect_timer = (anim.perfect_timer - real.delta_secs()).max(0.0);
    let visible = anim.perfect_timer > 0.0;
    for mut root in &mut roots {
        let display = if visible {
            Display::Flex
        } else {
            Display::None
        };
        if root.display != display {
            root.display = display;
        }
    }
    if !visible {
        return;
    }
    let alpha = perfect_toast_alpha(anim.perfect_timer);
    let size = perfect_toast_size(anim.perfect_timer);
    for (_, mut color, mut font) in &mut texts {
        color.0 = Color::srgba(1.0, 0.90, 0.42, alpha);
        font.font_size = FontSize::Px(size);
    }
}

/// 九命触发提示总时长（秒）。
pub const LETHAL_TOAST_SECS: f32 = 1.5;

/// 九命提示透明度（纯函数）：前段不透明，后段淡出。
pub fn lethal_toast_alpha(timer: f32) -> f32 {
    let t = (timer / LETHAL_TOAST_SECS).clamp(0.0, 1.0);
    if t > 0.3 { 1.0 } else { t / 0.3 }
}

/// 九命提示字号（纯函数）：弹出瞬间放大，再回落。
pub fn lethal_toast_size(timer: f32) -> f32 {
    let pop = (timer / LETHAL_TOAST_SECS).clamp(0.0, 1.0);
    44.0 + 26.0 * pop
}

/// 九命触发：`NINE LIVES 3 HP` 金色爆闪，提示"这一下本来该死"。
fn update_lethal_toast(
    real: Res<Time<Real>>,
    mut anim: ResMut<HudAnim>,
    mut saved: MessageReader<combat_rules::combat::lethal_save::LethalSaved>,
    mut roots: Query<&mut Node, With<HudLethalRoot>>,
    mut texts: Query<(&mut Text, &mut TextColor, &mut TextFont), With<HudLethalText>>,
) {
    for event in saved.read() {
        anim.lethal_timer = LETHAL_TOAST_SECS;
        for (mut text, _, _) in &mut texts {
            set_text(
                &mut text,
                &format!("NINE LIVES  {} HP", event.remaining_hp.to_int()),
            );
        }
    }
    anim.lethal_timer = (anim.lethal_timer - real.delta_secs()).max(0.0);
    let visible = anim.lethal_timer > 0.0;
    for mut root in &mut roots {
        let display = if visible {
            Display::Flex
        } else {
            Display::None
        };
        if root.display != display {
            root.display = display;
        }
    }
    if !visible {
        return;
    }
    let alpha = lethal_toast_alpha(anim.lethal_timer);
    let size = lethal_toast_size(anim.lethal_timer);
    for (_, mut color, mut font) in &mut texts {
        // 金色偏白，爆闪感更强。
        color.0 = Color::srgba(1.0, 0.92, 0.55, alpha);
        font.font_size = FontSize::Px(size);
    }
}
/// 击倒提示的透明度（纯函数）：前 70% 保持不透明，最后淡出。
pub fn defeat_toast_alpha(timer: f32) -> f32 {
    let t = (timer / DEFEAT_TOAST_SECS).clamp(0.0, 1.0);
    if t > 0.3 { 1.0 } else { t / 0.3 }
}

/// 击倒提示的字号（纯函数）：弹出瞬间放大，再回落到常驻字号。
pub fn defeat_toast_size(timer: f32) -> f32 {
    let pop = (timer / DEFEAT_TOAST_SECS).clamp(0.0, 1.0);
    30.0 + 12.0 * pop
}

/// 换波时波次文字的颜色（纯函数）：脉冲期间闪金白，之后回到金色。
pub fn wave_text_color(pulse: f32) -> Color {
    let flash = 1.0 + 0.2 * (pulse * 20.0).sin().max(0.0) * pulse;
    Color::srgb(flash.min(1.0), (0.78 + 0.18 * pulse).min(1.0), 0.32)
}

fn update_wave_text(
    arena: Option<Res<ArenaState>>,
    endless: Option<Res<app_core::EndlessMode>>,
    real: Res<Time<Real>>,
    mut anim: ResMut<HudAnim>,
    mut texts: Query<(&mut Text, Option<&mut TextColor>), With<HudWaveText>>,
) {
    let Some(arena) = arena else {
        return;
    };
    let wave = arena.wave.max(1);
    // 换波检测：新波次 → 触发一次脉冲（清波/开场时同样有感）。
    if wave != anim.last_wave {
        if anim.last_wave != 0 {
            anim.wave_pulse = 1.0;
        }
        anim.last_wave = wave;
    }
    anim.wave_pulse = (anim.wave_pulse - WAVE_PULSE_DECAY * real.delta_secs()).max(0.0);
    let color = wave_text_color(anim.wave_pulse);
    let value = if endless.as_deref().is_some_and(|mode| mode.0) {
        format!(
            "ACT {}   DEPTH {}   WAVE {wave} / {}",
            arena.act.max(1),
            app_core::endless_depth(arena.act),
            arena.total_waves.max(1)
        )
    } else {
        format!(
            "ACT {} / {}   WAVE {wave} / {}",
            arena.act.max(1),
            arena.act_count.max(1),
            arena.total_waves.max(1)
        )
    };
    for (mut text, text_color) in &mut texts {
        set_text(&mut text, &value);
        if let Some(mut text_color) = text_color
            && text_color.0 != color
        {
            text_color.0 = color;
        }
    }
}

/// 低血量阈值：HP 比例低于它开始危险反馈。
pub const DANGER_THRESHOLD: f32 = 0.30;
/// 危险边框的"心跳"频率（每秒）。
pub const DANGER_HEARTBEAT_HZ: f32 = 2.6;

/// 危险边框透明度（纯函数）：高于阈值完全不显示；越低越浓，并带心跳脉动。
///
/// 返回 0..≈0.6：`hp_ratio = 0` 时最浓，脉动峰值再乘 1.0，谷值约 0.45。
pub fn danger_alpha(hp_ratio: f32, clock: f32) -> f32 {
    if !hp_ratio.is_finite() || hp_ratio >= DANGER_THRESHOLD {
        return 0.0;
    }
    let severity = 1.0 - (hp_ratio / DANGER_THRESHOLD).clamp(0.0, 1.0);
    let beat = ((clock * DANGER_HEARTBEAT_HZ * std::f32::consts::TAU).sin() * 0.5 + 0.5).powf(1.6);
    (0.20 + 0.42 * severity) * (0.45 + 0.55 * beat)
}

/// 低血量危险边框：按玩家 HP 比例渲染红色边缘（只读生命池）。
fn update_danger_overlay(
    real: Res<Time<Real>>,
    players: Query<PoolView<Health>, With<Player>>,
    mut overlays: Query<&mut BorderColor, With<HudDangerOverlay>>,
) {
    let ratio = players
        .single()
        .ok()
        .map(|health| {
            if health.max().to_int() <= 0 {
                0.0
            } else {
                (health.current().to_int() as f32 / health.max().to_int() as f32).clamp(0.0, 1.0)
            }
        })
        .unwrap_or(1.0);
    let alpha = danger_alpha(ratio, real.elapsed_secs());
    let color = Color::srgba(0.82, 0.08, 0.06, alpha);
    for mut border in &mut overlays {
        if border.top != color {
            *border = BorderColor::all(color);
        }
    }
}

/// 敌人阵亡 → 屏幕中央弹"WOLF DEFEATED"，短促放大后淡出。
fn update_defeat_toast(
    real: Res<Time<Real>>,
    mut anim: ResMut<HudAnim>,
    mut defeated: MessageReader<app_core::UnitDefeated>,
    mut roots: Query<&mut Node, With<HudDefeatRoot>>,
    mut texts: Query<(&mut Text, &mut TextColor, &mut TextFont), With<HudDefeatText>>,
) {
    for event in defeated.read() {
        // 玩家阵亡已有 DEFEATED 横幅，不重复弹。
        if !event.hostile {
            continue;
        }
        anim.defeat_toast = DEFEAT_TOAST_SECS;
        for (mut text, _, _) in &mut texts {
            set_text(
                &mut text,
                &format!("{} DEFEATED", event.name.to_uppercase()),
            );
        }
    }
    anim.defeat_toast = (anim.defeat_toast - real.delta_secs()).max(0.0);
    let visible = anim.defeat_toast > 0.0;
    for mut root in &mut roots {
        let display = if visible {
            Display::Flex
        } else {
            Display::None
        };
        if root.display != display {
            root.display = display;
        }
    }
    if !visible {
        return;
    }
    let alpha = defeat_toast_alpha(anim.defeat_toast);
    let size = defeat_toast_size(anim.defeat_toast);
    for (_, mut color, mut font) in &mut texts {
        color.0 = Color::srgba(1.0, 0.86, 0.40, alpha);
        font.font_size = FontSize::Px(size);
    }
}

/// 结算页史书刷新：仅当 `--story` 开关打开且本局已结束，才把 `StoryLedger::chronicle()` 写进面板。
///
/// 默认关闭的原因：故事层定位与首版范围仍在 #9 决策中；开关保证默认玩家体验不变。
fn update_result_story(
    showcase: Option<Res<StoryShowcase>>,
    ledger: Option<Res<app_core::StoryLedger>>,
    arena: Option<Res<ArenaState>>,
    mut texts: Query<&mut Text, With<HudStoryText>>,
) {
    let show = showcase.is_some_and(|showcase| showcase.0);
    let finished = arena
        .as_deref()
        .is_some_and(|arena| arena.cleared || arena.failed);
    let value = match (show, finished, ledger) {
        (true, true, Some(ledger)) => {
            let lines = ledger.chronicle_ascii();
            if lines.is_empty() {
                String::new()
            } else {
                format!("THIS RUN\n{}", lines.join("\n"))
            }
        }
        _ => String::new(),
    };
    for mut text in &mut texts {
        set_text(&mut text, &value);
    }
}

/// 中央胜负横幅。
#[expect(
    clippy::too_many_arguments,
    reason = "结算面板要同时读战局/统计/计时/品质并把 4 行文本写回，拆开会丢同一帧一致性"
)]
fn update_result_banner(
    arena: Option<Res<ArenaState>>,
    endless: Option<Res<app_core::EndlessMode>>,
    challenges: Option<Res<app_core::ChallengeChoice>>,
    stats: Option<Res<app_core::BattleStats>>,
    timer: Option<Res<app_core::RunTimer>>,
    gear_quality: Option<Res<app_core::GearQuality>>,
    difficulty: Option<Res<app_core::Difficulty>>,
    meta: Option<Res<MetaState>>,
    players: Query<PoolView<Health>, With<Player>>,
    mut roots: Query<&mut Node, With<HudResultRoot>>,
    mut texts: Query<
        (&mut Text, &mut TextColor),
        (
            With<HudResultText>,
            Without<HudRankText>,
            Without<HudResultStats>,
            Without<HudResultDetail>,
        ),
    >,
    mut rank_texts: Query<
        (&mut Text, &mut TextColor),
        (
            With<HudRankText>,
            Without<HudResultText>,
            Without<HudResultStats>,
            Without<HudResultDetail>,
        ),
    >,
    mut stat_texts: Query<
        &mut Text,
        (
            With<HudResultStats>,
            Without<HudResultText>,
            Without<HudRankText>,
            Without<HudResultDetail>,
        ),
    >,
    mut detail_texts: Query<
        (&HudResultDetail, &mut Text),
        (
            Without<HudResultStats>,
            Without<HudResultText>,
            Without<HudRankText>,
        ),
    >,
) {
    let Some(arena) = arena else {
        return;
    };
    let outcome = if arena.failed {
        Some(("DEFEATED", Color::srgb(0.92, 0.26, 0.20)))
    } else if arena.cleared {
        Some(("CLEAR!", GOLD))
    } else {
        None
    };
    for mut root in &mut roots {
        let display = if outcome.is_some() {
            Display::Flex
        } else {
            Display::None
        };
        if root.display != display {
            root.display = display;
        }
    }
    if let Some((value, color)) = outcome {
        for (mut text, mut text_color) in &mut texts {
            set_text(&mut text, value);
            text_color.0 = color;
        }
        // 结算统计：一局打完给玩家一个"我打得怎么样"的收尾。
        let stats_text = stats.as_deref().map_or_else(String::new, |stats| {
            result_stats_text(
                stats.damage_to_enemies,
                stats.max_hit,
                stats.crits,
                stats.casts,
                stats.best_chain,
                stats.nine_lives,
                stats.perfects,
            )
        });
        for mut text in &mut stat_texts {
            set_text(&mut text, &stats_text);
        }
        // 评级：把本局数据折算成 S/A/B/C（失败也显示，给"打得不好"一个收尾）。
        let hp_percent = players.single().ok().map_or(0.0, |health| {
            let max = health.max().to_f32();
            if max > 0.0 {
                health.current().to_f32() / max
            } else {
                0.0
            }
        });
        let (damage, crits, best_chain) = stats.as_deref().map_or((0, 0, 0), |stats| {
            (stats.damage_to_enemies, stats.crits, stats.best_chain)
        });
        let rank = battle_rank(damage, crits, best_chain, hp_percent, arena.cleared);
        for (mut text, mut color) in &mut rank_texts {
            set_text(&mut text, &rank_text(rank));
            color.0 = rank.color();
        }
        // 结算明细：击杀/金币、战利品与用时、评级进度提示。
        let (kills, gold_earned) = stats
            .as_deref()
            .map_or((0, 0), |stats| (stats.kills, stats.gold_earned));
        let seconds = timer.map_or(0.0, |timer| timer.0);
        let quality = gear_quality.as_deref().copied().unwrap_or_default();
        let score = battle_score(damage, crits, best_chain, hp_percent, arena.cleared);
        let death_recap = result_death_text(
            stats
                .as_deref()
                .and_then(|stats| stats.death_blow.as_deref()),
            stats.as_deref().map_or(0, |stats| stats.damage_taken),
        );
        let (items, events, blocks) = stats.as_deref().map_or((0, 0, 0), |stats| {
            (
                stats.consumables_used,
                stats.events_resolved,
                stats.shields_broken,
            )
        });
        let depth = if endless.as_deref().is_some_and(|mode| mode.0) {
            app_core::endless_depth(arena.act)
        } else {
            0
        };
        let trials = challenges
            .as_deref()
            .map_or(0, |choice| choice.0.len() as u32);
        let best_before = meta.as_deref().map_or((0, 0), |meta| meta.best_before);
        let difficulty_id = difficulty.as_deref().map_or("normal", |level| level.id());
        let lines = [
            result_stats_text2(kills, gold_earned, best_chain),
            result_loot_text(quality, seconds),
            result_record_text(best_before, arena.act, arena.wave, arena.cleared),
            result_world_text(arena.act, arena.act_count, depth),
            result_badge_text(difficulty_id, &arena.theme, depth, trials),
            rank_progress_text(rank, score),
            result_activity_text(items, events, blocks),
            death_recap,
        ];
        for (line, mut text) in &mut detail_texts {
            let value = lines.get(line.0).cloned().unwrap_or_default();
            set_text(&mut text, &value);
        }
    }
}

/// `DamageApplied` → 目标头顶 `Text2d` 飘字（crit 黄色大字、miss 灰色）。
fn spawn_damage_texts(
    mut commands: Commands,
    mut messages: MessageReader<DamageApplied>,
    footprints: Query<&Footprint>,
    damage_types: Res<Assets<DamageTypeAsset>>,
    vision: Option<Res<app_core::ColorMode>>,
    mut counter: Local<u32>,
) {
    for applied in messages.read() {
        let Ok(footprint) = footprints.get(applied.target) else {
            continue;
        };
        let world = tile_to_world(footprint.origin);
        *counter = counter.wrapping_add(1);
        // 同一目标连续受击时左右错开，避免数字完全重叠。
        let jitter = ((*counter % 5) as f32 - 2.0) * 5.0;
        // 元素配色：伤害类型资产 id → 颜色（暴击提亮 + 更大字号）。
        let element = applied
            .damage_type
            .as_ref()
            .and_then(|handle| damage_types.get(handle))
            .map(|asset| asset.id.as_str());
        let vision = vision
            .as_deref()
            .map_or(app_core::ColorVision::Default, |mode| mode.0);
        let (value, size, color) = if !applied.hit {
            ("MISS".to_string(), 18.0, Color::srgb(0.78, 0.78, 0.82))
        } else if applied.crit {
            (
                damage_number_text(vision, applied.amount.to_int(), element, true),
                30.0,
                damage_number_color_for(vision, element, true),
            )
        } else if applied.amount.to_int() <= 0 {
            // 护甲板全吸收：显示 BLOCK（不是 -0）。
            ("BLOCK".to_string(), 18.0, Color::srgb(0.72, 0.78, 0.86))
        } else {
            (
                format!(
                    "-{}",
                    damage_number_text(vision, applied.amount.to_int(), element, false)
                ),
                20.0,
                damage_number_color_for(vision, element, false),
            )
        };
        commands.spawn((
            Text2d::new(value),
            TextFont::from_font_size(size),
            TextColor(color),
            Transform::from_xyz(world.x + jitter, world.y + 20.0, 6.0),
            FloatingDamage {
                age: 0.0,
                ttl: 0.9,
                rise: 34.0,
                base_color: color,
            },
            Name::new("damage_text"),
        ));
    }
}

/// 飘字：上飘 + 淡出 + TTL despawn。
/// 伤害数字颜色（纯函数）：按元素分色；暴击整体提亮。
///
/// 元素 id 来自伤害类型资产（`fire`/`frost`/`shock`/...；`physical` 用暖白）。
pub fn damage_number_color(element: Option<&str>, crit: bool) -> Color {
    damage_number_color_for(app_core::ColorVision::Default, element, crit)
}

/// 伤害类型字母（色盲辅助用）：`12 F` 里的那个字母。
pub fn damage_type_letter(element: Option<&str>) -> &'static str {
    match element {
        Some("fire") => "F",
        Some("frost") => "I",
        Some("shock") => "S",
        Some("poison") => "N",
        Some("acid") => "A",
        Some("mental") => "M",
        Some("true") => "T",
        _ => "P",
    }
}

/// 伤害数字文案（纯函数）：色盲模式下追加类型字母，默认模式只显示数字。
pub fn damage_number_text(
    vision: app_core::ColorVision,
    amount: i32,
    element: Option<&str>,
    crit: bool,
) -> String {
    match (crit, vision.assist()) {
        (true, true) => format!("CRIT {amount}! {}", damage_type_letter(element)),
        (true, false) => format!("CRIT {amount}!"),
        (false, true) => format!("{amount} {}", damage_type_letter(element)),
        (false, false) => format!("{amount}"),
    }
}

/// 按色觉模式取伤害数字颜色（红绿色弱 / 蓝黄色弱各有一套可区分色板）。
pub fn damage_number_color_for(
    vision: app_core::ColorVision,
    element: Option<&str>,
    crit: bool,
) -> Color {
    use app_core::ColorVision;
    let base = match vision {
        ColorVision::Default => match element {
            Some("fire") => Color::srgb(1.0, 0.55, 0.22),
            Some("frost") => Color::srgb(0.55, 0.85, 1.0),
            Some("shock") => Color::srgb(0.78, 0.72, 1.0),
            Some("poison") => Color::srgb(0.62, 1.0, 0.45),
            Some("acid") => Color::srgb(0.78, 1.0, 0.30),
            Some("mental") => Color::srgb(1.0, 0.55, 0.85),
            Some("true") => Color::srgb(0.95, 0.95, 1.0),
            _ => Color::srgb(1.0, 0.62, 0.45),
        },
        // 红绿色弱：火光=亮橙（保留唯一暖色），冰/毒/酸/精神全部走蓝→青→白梯度。
        ColorVision::Deuteranopia => match element {
            Some("fire") => Color::srgb(1.0, 0.62, 0.15),
            Some("frost") => Color::srgb(0.65, 0.90, 1.0),
            Some("shock") => Color::srgb(0.85, 0.85, 1.0),
            Some("poison") => Color::srgb(0.55, 0.80, 1.0),
            Some("acid") => Color::srgb(0.70, 0.95, 1.0),
            Some("mental") => Color::srgb(0.92, 0.70, 1.0),
            Some("true") => Color::srgb(0.98, 0.98, 1.0),
            _ => Color::srgb(1.0, 0.80, 0.45),
        },
        // 蓝黄色弱：绿/蓝退成青灰，用红/橙/白梯度区分。
        ColorVision::Tritanopia => match element {
            Some("fire") => Color::srgb(1.0, 0.40, 0.30),
            Some("frost") => Color::srgb(0.95, 0.85, 0.95),
            Some("shock") => Color::srgb(1.0, 0.95, 0.80),
            Some("poison") => Color::srgb(1.0, 0.75, 0.55),
            Some("acid") => Color::srgb(1.0, 0.85, 0.40),
            Some("mental") => Color::srgb(1.0, 0.60, 0.75),
            Some("true") => Color::srgb(0.98, 0.98, 0.98),
            _ => Color::srgb(1.0, 0.70, 0.55),
        },
    };
    if crit {
        let srgb = base.to_srgba();
        Color::srgb(
            (srgb.red * 1.08).min(1.0),
            (srgb.green * 1.08).min(1.0),
            (srgb.blue * 1.08).min(1.0),
        )
    } else {
        base
    }
}

/// 飘字弹出动画时长（秒）：先放大再回到 1.0，砸出来的数字才有"劲"。
pub const DAMAGE_POP_SECS: f32 = 0.12;

/// 飘字弹出缩放（纯函数）：`t=0` 为 1.45 → 快速回落到 1.0。
pub fn damage_pop_scale(age: f32, pop: f32) -> f32 {
    let t = (age / pop.max(f32::EPSILON)).clamp(0.0, 1.0);
    // 缓出：前段变化快，后段贴合 1.0。
    let eased = 1.0 - (1.0 - t) * (1.0 - t);
    1.45 - 0.45 * eased
}

fn update_floating_texts(
    mut commands: Commands,
    time: Res<Time>,
    mut texts: Query<(Entity, &mut FloatingDamage, &mut Transform, &mut TextColor)>,
) {
    let dt = time.delta_secs();
    for (entity, mut floating, mut transform, mut color) in &mut texts {
        floating.age += dt;
        let t = (floating.age / floating.ttl).clamp(0.0, 1.0);
        transform.translation.y += floating.rise * dt;
        // 弹出缩放（只影响显示）。
        let scale = damage_pop_scale(floating.age, DAMAGE_POP_SECS);
        transform.scale = Vec3::splat(scale);
        let base = floating.base_color.to_srgba();
        color.0 = Color::srgba(base.red, base.green, base.blue, 1.0 - t);
        if floating.age >= floating.ttl {
            commands.entity(entity).despawn();
        }
    }
}

// ---------------------------------------------------------------------------
// 文本兜底
// ---------------------------------------------------------------------------

/// 中文风险兜底：名字是纯 ASCII 就用名字，否则用 id（数据里的中文名在默认字体下是方块）。
/// 技能格底部短名：超过 9 字符截断（`shadow_slash` → `shadow_s.`），避免压到相邻格。
fn skill_short_label(name: &str) -> String {
    const MAX: usize = 9;
    if name.chars().count() <= MAX {
        return name.to_string();
    }
    let mut out: String = name.chars().take(MAX - 1).collect();
    out.push('.');
    out
}

fn safe_label(name: &str, id: &str) -> String {
    let trimmed = name.trim();
    if !trimmed.is_empty() && trimmed.is_ascii() {
        trimmed.to_string()
    } else if !id.is_empty() {
        id.to_string()
    } else {
        "?".to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn skill_short_label_truncates_long_ids() {
        assert_eq!(skill_short_label("spark"), "spark");
        assert_eq!(skill_short_label("shadow_slash"), "shadow_s.");
        assert_eq!(skill_short_label("throwing_fan"), "throwing.");
    }

    #[test]
    fn event_tone_colors_are_distinct() {
        use app_core::EventTone;
        let good = event_tone_color(EventTone::Good);
        let bad = event_tone_color(EventTone::Bad);
        let mixed = event_tone_color(EventTone::Mixed);
        assert_ne!(good, bad);
        assert_ne!(bad, mixed);
        assert_ne!(good, mixed);
        assert_eq!(event_tone_color(EventTone::Neutral), Color::WHITE);
    }

    #[test]
    fn class_title_shows_master_star_at_max_mastery() {
        use super::class_title_text;
        assert_eq!(
            class_title_text("WARDEN / BULWARK", 0),
            "WARDEN / BULWARK  Lv.1"
        );
        assert_eq!(
            class_title_text("WARDEN / BULWARK", 3),
            "WARDEN / BULWARK  Lv.1"
        );
        assert_eq!(
            class_title_text("WARDEN / BULWARK", app_core::CLASS_MASTERY_MAX),
            "WARDEN / BULWARK  Lv.1  ★MASTER"
        );
        assert_eq!(
            class_title_text("SHADE / UMBRA", 5),
            "SHADE / UMBRA  Lv.1  ★MASTER"
        );
    }

    #[test]
    fn story_showcase_only_shows_when_enabled_and_finished() {
        fn run(show: bool, finished: bool, with_ledger: bool) -> String {
            let mut app = App::new();
            app.add_plugins(MinimalPlugins);
            app.insert_resource(StoryShowcase(show));
            app.insert_resource(ArenaState {
                cleared: finished,
                ..Default::default()
            });
            if with_ledger {
                let mut ledger = app_core::StoryLedger::default();
                ledger.push(app_core::StoryEvent::new(
                    0,
                    1,
                    app_core::StoryKind::Kill,
                    app_core::StoryRef::new("player", "你"),
                    app_core::StoryRef::new("wolf", "狼"),
                    None,
                    None,
                    false,
                ));
                app.insert_resource(ledger);
            }
            let entity = app.world_mut().spawn(Text::default()).id();
            app.world_mut().entity_mut(entity).insert(HudStoryText);
            app.add_systems(Update, update_result_story);
            app.update();
            app.world()
                .get::<Text>(entity)
                .map_or_else(String::new, |text| text.0.clone())
        }
        assert_eq!(run(false, true, true), "", "默认关闭不显示");
        assert_eq!(run(true, false, true), "", "未结束不显示");
        let shown = run(true, true, true);
        assert!(shown.starts_with("THIS RUN"), "开启且结束应显示：{shown:?}");
        assert!(shown.contains("brought down 1 enemies"), "{shown:?}");
        assert_eq!(run(true, true, false), "", "无账本不显示");
    }

    #[test]
    fn profile_panel_lists_all_achievements_with_state() {
        let profile = app_core::MetaProfile {
            runs_started: 4,
            runs_cleared: 1,
            kills: 23,
            best_act: 3,
            best_wave: 6,
            embers: 55,
            boss_kills: 2,
            achievements: vec!["boss_slayer".to_string(), "chain_ten".to_string()],
            history: Vec::new(),
            daily_best: Vec::new(),
            daily_streak: 0,
            daily_last_days: None,
            season_best: None,
            ..Default::default()
        };
        let lines = profile_panel_lines(&profile);
        assert_eq!(lines[0], "PROFILE");
        assert!(lines[1].contains("RUNS 4") && lines[1].contains("CLEARS 1"));
        assert!(lines[2].contains("BEST A3-W6") && lines[2].contains("EMBERS 55"));
        assert_eq!(lines[3], "ACHIEVEMENTS 2/300");
        assert_eq!(lines.len(), 60);
        assert!(
            lines[56].starts_with("BESTIARY 0/29"),
            "图鉴行：{}",
            lines[56]
        );
        assert!(lines[56].contains("MASTERY P 0"), "精通行：{}", lines[71]);
        assert_eq!(lines[58], "HISTORY");
        assert_eq!(lines[59], "NO RUNS YET");
        let body = lines[5..].join("\n");
        assert!(body.contains("[x] BOSS SLAYER"));
        assert!(body.contains("[x] CHAIN x10"));
        assert!(body.contains("[ ] NINE LIVES"));
        // 历史榜单：有记录时按名次展示。
        let mut with_history = profile;
        with_history.history = vec![app_core::RunRecord {
            act: 7,
            wave: 3,
            kills: 44,
            cleared: false,
            score: 774,
            class: "shade".into(),
            theme: "RUIN".into(),
            trials: 2,
        }];
        let history_lines = profile_panel_lines(&with_history);
        assert_eq!(
            history_lines.last().map(String::as_str),
            Some("1. A7-W3  K44  shade RUIN T2  ENDED  774")
        );
    }

    #[test]
    fn shop_item_state_marks_expensive_and_full() {
        use app_core::ShopItem;
        let heal = ShopItem::Heal {
            amount: 20,
            cost: 15,
        };
        assert_eq!(
            shop_item_state(heal, 20, 0, 0, 0),
            ShopItemState::Affordable
        );
        assert_eq!(
            shop_item_state(heal, 10, 0, 0, 0),
            ShopItemState::TooExpensive
        );
        // 药水/道具到上限显示 FULL（即使金币够）。
        let potion = ShopItem::Potion { count: 1, cost: 5 };
        assert_eq!(
            shop_item_state(potion, 999, app_core::POTION_CAP, 0, 0),
            ShopItemState::Full
        );
        let flask = ShopItem::FireFlask { cost: 9 };
        assert_eq!(
            shop_item_state(flask, 999, 0, app_core::CONSUMABLE_CAP, 0),
            ShopItemState::Full
        );
        let trap = ShopItem::Trap { cost: 10 };
        assert_eq!(
            shop_item_state(trap, 999, 0, 0, app_core::CONSUMABLE_CAP),
            ShopItemState::Full
        );
        // 三种状态颜色互不相同。
        let colors = [
            ShopItemState::Affordable.color(),
            ShopItemState::TooExpensive.color(),
            ShopItemState::Full.color(),
        ];
        assert_ne!(colors[0], colors[1]);
        assert_ne!(colors[1], colors[2]);
    }

    #[test]
    fn achievement_toasts_queue_in_order() {
        let mut queue = vec!["CHAIN x10".to_string(), "BOSS SLAYER".to_string()];
        assert_eq!(
            next_achievement_toast(&mut queue).as_deref(),
            Some("CHAIN x10")
        );
        assert_eq!(
            next_achievement_toast(&mut queue).as_deref(),
            Some("BOSS SLAYER")
        );
        assert_eq!(next_achievement_toast(&mut queue), None, "队列空返回 None");
    }

    #[test]
    fn achievement_toast_text_is_ascii_ready() {
        assert_eq!(
            achievement_toast_text("CHAIN x10"),
            "ACHIEVEMENT - CHAIN x10"
        );
        assert!(achievement_toast_text("BOSS SLAYER").is_ascii());
    }

    #[test]
    fn result_record_line_marks_new_best() {
        assert_eq!(
            result_record_text((3, 6), 4, 2, true),
            "BEST A3-W6 -> A4-W2   NEW BEST!"
        );
        assert_eq!(
            result_record_text((3, 6), 2, 5, false),
            "BEST A3-W6   THIS A2-W5"
        );
        assert_eq!(
            result_record_text((0, 0), 1, 3, false),
            "FIRST RUN   THIS A1-W3"
        );
    }

    #[test]
    fn result_badge_line_marks_difficulty_theme_and_trials() {
        assert_eq!(
            result_badge_text("abyss", "RUIN", 0, 2),
            "BADGES  ABYSS  RUIN  TRIALS 2"
        );
        assert_eq!(
            result_badge_text("normal", "VERDANT", 0, 0),
            "BADGES  NORMAL  VERDANT"
        );
        assert_eq!(
            result_badge_text("hard", "", 7, 0),
            "BADGES  HARD  -  DEPTH 7"
        );
    }

    #[test]
    fn result_world_line_marks_depth() {
        assert_eq!(result_world_text(3, 5, 0), "WORLD A3/5");
        assert_eq!(result_world_text(12, 12, 7), "WORLD A12   DEPTH 7");
    }

    #[test]
    fn result_activity_line_lists_run_extras() {
        assert_eq!(result_activity_text(0, 0, 0), "NO EXTRAS");
        assert_eq!(
            result_activity_text(3, 2, 1),
            "ITEMS 3   EVENTS 2   BLOCKS 1"
        );
    }

    #[test]
    fn safe_label_falls_back_to_id_for_non_ascii() {
        assert_eq!(safe_label("spark", "spark"), "spark");
        assert_eq!(safe_label("火花", "spark"), "spark");
        assert_eq!(safe_label("", "fireball"), "fireball");
        assert_eq!(safe_label("", ""), "?");
    }

    #[test]
    fn percent_clamps() {
        assert_eq!(percent(30, 60), 50.0);
        assert_eq!(percent(-5, 60), 0.0);
        assert_eq!(percent(90, 60), 100.0);
        assert_eq!(percent(1, 0), 0.0);
    }

    #[test]
    fn phase_labels_are_ascii() {
        for phase in [
            CastPhase::Idle,
            CastPhase::Windup,
            CastPhase::Active,
            CastPhase::Recovery,
            CastPhase::Cooldown,
        ] {
            assert!(phase_label(phase).is_ascii());
        }
    }

    #[test]
    fn ghost_holds_then_falls_toward_current() {
        let mut hold = GHOST_HOLD_SECS;
        // 掉血瞬间：残影保持不动（先"顿"一下）。
        let g = advance_ghost(0.5, 1.0, 0.1, &mut hold);
        assert_eq!(g, 1.0, "停留期内残影不动");
        assert!(hold < GHOST_HOLD_SECS, "停留时间应递减");

        // 停留结束后匀速回落，但永远不越过真实值。
        let mut hold = 0.0;
        let g = advance_ghost(0.5, 1.0, 0.2, &mut hold);
        assert!(
            (0.5..1.0).contains(&g),
            "残影应回落且不低于真实值，实际 {g}"
        );
        let mut hold = 0.0;
        for _ in 0..200 {
            let g = advance_ghost(0.5, 1.0, 0.1, &mut hold);
            assert!(g >= 0.5, "残影不能低于真实血量");
        }
    }

    #[test]
    fn ghost_snaps_when_healed() {
        let mut hold = 0.0;
        let g = advance_ghost(0.9, 0.4, 0.1, &mut hold);
        assert_eq!(g, 0.9, "回血时残影直接跟上");
        assert_eq!(hold, GHOST_HOLD_SECS, "并重新开始一次停留计时");
    }

    #[test]
    fn status_line_lists_name_stacks_and_remaining() {
        let line = format_status_line(&[
            ("BURNING".to_string(), 2, 2.14),
            ("WET".to_string(), 1, 1.5),
        ]);
        assert_eq!(line, "BURNING x2 2.1s  |  WET 1.5s");
    }

    #[test]
    fn status_line_truncates_after_four() {
        let entries: Vec<(String, u8, f32)> =
            (0..6).map(|index| (format!("E{index}"), 1, 1.0)).collect();
        let line = format_status_line(&entries);
        assert!(line.ends_with("+2"), "超出 4 条应折成 +N，实际 {line}");
        assert!(format_status_line(&[]).is_empty(), "没有效果时留空");
    }

    #[test]
    fn damage_number_pops_then_settles() {
        let start = damage_pop_scale(0.0, DAMAGE_POP_SECS);
        assert!((start - 1.45).abs() < 1e-3, "起手应放大到 1.45");
        let mid = damage_pop_scale(DAMAGE_POP_SECS * 0.5, DAMAGE_POP_SECS);
        assert!(mid < start && mid > 1.0, "中段应回落，实际 {mid}");
        let end = damage_pop_scale(DAMAGE_POP_SECS * 3.0, DAMAGE_POP_SECS);
        assert!((end - 1.0).abs() < 1e-3, "动画结束回到 1.0");
    }

    #[test]
    fn react_hint_shows_countdown_and_warns_when_late() {
        let normal = react_hint_text("INTERRUPT", "block", 0.84);
        assert_eq!(normal, "SPACE: INTERRUPT [block]  0.8s");
        let late = react_hint_text("INTERRUPT", "block", 0.21);
        assert!(late.ends_with('!'), "快到期要提醒，实际 {late}");
    }

    #[test]
    fn react_hint_color_turns_red_when_late() {
        let calm = react_hint_color(1.0, 0.0);
        assert_eq!(calm, Color::srgb(1.0, 0.92, 0.55));
        // 同一时刻不同闪烁相位会给出两种颜色（一红一亮）。
        let red = react_hint_color(0.2, 0.0);
        let gold = react_hint_color(0.2, 0.09);
        assert_ne!(red, gold, "临近到期应有闪烁");
    }

    #[test]
    fn ready_pulse_fires_on_rising_edge_only() {
        let (was, pulse) = ready_pulse_after(false, true, 0.0, 0.016);
        assert!(was && (pulse - 1.0).abs() < 1e-6, "刚蓄满应触发满脉冲");
        let (was, pulse) = ready_pulse_after(true, true, 1.0, 0.1);
        assert!(was && pulse < 1.0, "保持蓄满时脉冲应衰减");
        let (_, pulse) = ready_pulse_after(true, false, 0.0, 0.016);
        assert_eq!(pulse, 0.0, "掉出蓄满状态不触发");
    }

    fn skill_input(
        has_parts: bool,
        gauge_ready: bool,
        cooldown: f32,
        affordable: bool,
    ) -> SkillSlotInput {
        SkillSlotInput {
            has_parts,
            gauge_ready,
            gauge_percent: if gauge_ready { 100 } else { 62 },
            cooldown,
            affordable,
            required_chain: None,
            chain_count: 0,
        }
    }

    #[test]
    fn skill_state_precedence_and_labels() {
        // 未学会 > 行动槽未满 > 冷却 > 缺资源 > 就绪
        assert_eq!(
            skill_slot_state(skill_input(false, true, 0.0, true)),
            SkillState::Locked
        );
        assert_eq!(
            skill_slot_state(skill_input(true, false, 0.0, true)),
            SkillState::Waiting(62),
            "槽没满时先提示等行动力"
        );
        assert_eq!(
            skill_slot_state(skill_input(true, true, 1.2, true)),
            SkillState::Cooldown(1.2)
        );
        assert_eq!(
            skill_slot_state(skill_input(true, true, 0.0, false)),
            SkillState::Unaffordable
        );
        // 连击门槛：不够 → CHAIN 状态；够了 → 正常就绪。
        let mut chained = skill_input(true, true, 0.0, true);
        chained.required_chain = Some(3);
        chained.chain_count = 1;
        assert_eq!(skill_slot_state(chained), SkillState::Chained(3));
        assert_eq!(skill_state_label(SkillState::Chained(3)), "CHAIN x3");
        chained.chain_count = 3;
        assert_eq!(skill_slot_state(chained), SkillState::Ready);
        assert_eq!(
            skill_slot_state(skill_input(true, true, 0.0, true)),
            SkillState::Ready
        );

        assert_eq!(skill_state_label(SkillState::Ready), "");
        assert_eq!(skill_state_label(SkillState::Waiting(62)), "WAIT 62%");
        assert_eq!(skill_state_label(SkillState::Cooldown(1.24)), "CD 1.2s");
        assert_eq!(skill_state_label(SkillState::Unaffordable), "NO RES");
        assert!(skill_state_label(SkillState::Locked).is_empty());
    }

    #[test]
    fn skill_state_colors_differ_and_dimming() {
        assert_ne!(
            skill_state_color(SkillState::Ready),
            skill_state_color(SkillState::Cooldown(1.0))
        );
        assert_ne!(
            skill_state_color(SkillState::Cooldown(1.0)),
            skill_state_color(SkillState::Unaffordable)
        );
        assert_ne!(
            skill_state_color(SkillState::Ready),
            skill_state_color(SkillState::Waiting(40))
        );
        assert!(!skill_state_dims(SkillState::Ready), "就绪不暗");
        for state in [
            SkillState::Waiting(40),
            SkillState::Cooldown(0.5),
            SkillState::Unaffordable,
            SkillState::Locked,
        ] {
            assert!(skill_state_dims(state), "{state:?} 应显示为不可用");
        }
    }

    #[test]
    fn defeat_toast_pops_then_fades() {
        let start_size = defeat_toast_size(DEFEAT_TOAST_SECS);
        let end_size = defeat_toast_size(0.0);
        assert!(start_size > end_size, "弹出时应更大");
        assert!((defeat_toast_alpha(DEFEAT_TOAST_SECS) - 1.0).abs() < 1e-3);
        assert!(
            defeat_toast_alpha(0.0) < 0.05,
            "结束时接近透明，实际 {}",
            defeat_toast_alpha(0.0)
        );
        // 前段保持不透明（先看清字再淡出）。
        assert!((defeat_toast_alpha(DEFEAT_TOAST_SECS * 0.6) - 1.0).abs() < 1e-3);
    }

    #[test]
    fn wave_text_flashes_bright_on_new_wave() {
        let calm = wave_text_color(0.0);
        let flash = wave_text_color(0.9);
        assert_ne!(calm, flash, "换波瞬间应有闪白");
        assert!(flash.to_srgba().green >= calm.to_srgba().green);
    }

    #[test]
    fn danger_overlay_is_off_above_threshold() {
        assert_eq!(danger_alpha(0.3, 0.0), 0.0, "阈值以上不显示");
        assert_eq!(danger_alpha(0.9, 1.7), 0.0);
        assert_eq!(danger_alpha(f32::NAN, 0.0), 0.0, "坏数据不应显示");
    }

    #[test]
    fn danger_overlay_gets_stronger_as_hp_drops() {
        // 同一相位下，血量越低越浓。
        let high = danger_alpha(0.25, 0.0);
        let low = danger_alpha(0.05, 0.0);
        assert!(low > high, "越低越浓：{low} vs {high}");
        assert!(danger_alpha(0.0, 0.0) <= 0.65, "上限不应糊住画面");
    }

    #[test]
    fn danger_overlay_heartbeat_pulses() {
        let quiet = danger_alpha(0.1, 0.0);
        let peak = danger_alpha(0.1, 0.096);
        assert!(peak > quiet, "心跳峰值应更浓：{peak} vs {quiet}");
    }

    #[test]
    fn target_line_reports_range_status() {
        assert_eq!(
            target_line_text(Some("wolf"), true, None),
            "TARGET  WOLF  IN RANGE"
        );
        assert_eq!(
            target_line_text(Some("goblin"), false, None),
            "TARGET  GOBLIN  OUT OF RANGE"
        );
        assert_eq!(target_line_text(None, false, None), "TARGET  -");
        // 护甲板目标：附带部位名与耐久（正面盾带 [F] 标记）。
        assert_eq!(
            target_line_text(
                Some("shield guard"),
                true,
                Some(("[F] Tower Shield", 12, 20))
            ),
            "TARGET  SHIELD GUARD  IN RANGE  ARMOR [F] Tower Shield 12/20"
        );
    }

    #[test]
    fn enemy_casting_text_counts_and_pluralizes() {
        assert!(enemy_casting_text(0).is_empty());
        assert_eq!(enemy_casting_text(1), "1 ENEMY CASTING");
        assert_eq!(enemy_casting_text(3), "3 ENEMIES CASTING");
    }

    #[test]
    fn enemy_casting_color_warns_when_urgent() {
        let calm = enemy_casting_color(false, 0.0);
        assert_eq!(calm, ORANGE);
        let urgent_a = enemy_casting_color(true, 0.0);
        let urgent_b = enemy_casting_color(true, 0.1);
        assert_ne!(urgent_a, urgent_b, "紧急时应闪烁");
        assert!(urgent_a.to_srgba().red >= 0.99, "紧急色应偏红");
    }

    #[test]
    fn chain_escalates_and_scales() {
        assert_eq!(chain_text(3), "x3");
        assert_ne!(chain_color(3), chain_color(7), "5+ 变色");
        assert_ne!(chain_color(7), chain_color(12), "10+ 再变色");
        assert!((chain_scale(0.0) - 1.0).abs() < 1e-3);
        assert!(chain_scale(1.0) > 1.2, "弹出时应放大");
    }

    #[test]
    fn perfect_toast_pops_and_fades() {
        assert!((perfect_toast_alpha(PERFECT_TOAST_SECS) - 1.0).abs() < 1e-3);
        assert!(perfect_toast_alpha(0.0) < 0.05);
        assert!(perfect_toast_size(PERFECT_TOAST_SECS) > perfect_toast_size(0.0));
    }

    #[test]
    fn result_stats_text_summarizes_a_run() {
        assert_eq!(
            result_stats_text(67, 24, 1, 16, 3, 0, 0),
            "DMG 67   MAX HIT 24   CRITS 1   CASTS 16   BEST CHAIN x3"
        );
    }

    #[test]
    fn your_turn_needs_all_three_conditions() {
        assert!(your_turn_visible(true, true, true));
        assert!(!your_turn_visible(false, true, true), "没暂停不算轮到你");
        assert!(!your_turn_visible(true, false, true), "有行动在跑不算");
        assert!(!your_turn_visible(true, true, false), "槽没满不算");
        // 呼吸：不同相位透明度不同，但始终可见。
        let a = your_turn_alpha(0.0);
        let b = your_turn_alpha(0.12);
        assert!(a > 0.4 && b > 0.4);
        assert_ne!(a, b);
    }

    #[test]
    fn log_lines_are_typed_and_colored() {
        // 前缀能区分事件类型，且不同分类颜色不同。
        assert_eq!(
            format_log_line(LogKind::Crit, "CRIT! Wolf takes 9 damage"),
            "! CRIT! Wolf takes 9 damage"
        );
        assert_eq!(
            format_log_line(LogKind::Kill, "Wolf defeated"),
            "X Wolf defeated"
        );
        assert_ne!(log_color(LogKind::Damage), log_color(LogKind::Kill));
        assert_ne!(log_color(LogKind::Interrupt), log_color(LogKind::System));
        assert_eq!(log_prefix(LogKind::Info).len(), 2, "信息行保持缩进对齐");
    }

    #[test]
    fn tooltip_shows_cost_cooldown_and_range() {
        let line = skill_tooltip_text("Spark", 3, 1, 6, "Mana", 5.0, 2.3, 6);
        assert!(line.contains("[4] Spark"), "{line}");
        assert!(line.contains("6 Mana"), "{line}");
        assert!(line.contains("CD 5.0s (2.3s)"), "{line}");
        assert!(line.contains("RANGE 6"), "{line}");
        // 0 消耗/0 冷却/射程 0（自施法）不显示冗余段。
        assert_eq!(
            skill_tooltip_text("Warcry", 4, 1, 0, "Stamina", 0.0, 0.0, 0),
            "[5] Warcry"
        );
        // 升级后的技能在说明里显示等级。
        let leveled = skill_tooltip_text("Spark", 3, 3, 6, "Mana", 5.0, 0.0, 6);
        assert!(leveled.contains("Spark Lv3"), "{leveled}");
    }

    #[test]
    fn damage_number_colors_follow_element() {
        assert_ne!(
            damage_number_color(Some("fire"), false),
            damage_number_color(Some("frost"), false)
        );
        assert_ne!(
            damage_number_color(Some("shock"), false),
            damage_number_color(Some("poison"), false)
        );
        let crit = damage_number_color(Some("fire"), true);
        assert_ne!(crit, damage_number_color(Some("fire"), false), "暴击应更亮");
        // 未知/无类型有兜底颜色。
        assert_eq!(
            damage_number_color(None, false),
            damage_number_color(Some("unknown"), false)
        );
    }

    #[test]
    fn reaction_slot_glow_pulses_within_alpha_range() {
        let dim = reaction_slot_glow(0.0);
        let bright = reaction_slot_glow(1.0);
        assert!(dim.to_srgba().alpha >= 0.5 && bright.to_srgba().alpha <= 1.0);
        assert!(bright.to_srgba().alpha > dim.to_srgba().alpha);
        assert_eq!(
            reaction_slot_glow(-1.0).to_srgba().alpha,
            dim.to_srgba().alpha
        );
    }

    #[test]
    fn onboarding_fades_at_the_end() {
        assert_eq!(onboarding_alpha(0.0), 0.0);
        assert!((onboarding_alpha(0.75) - 0.5).abs() < 1e-6);
        assert_eq!(onboarding_alpha(ONBOARDING_SECS), 1.0);
        assert_eq!(onboarding_alpha(50.0), 1.0);
    }

    #[test]
    fn key_labels_cover_digits_and_letters() {
        assert_eq!(skill_key_label(0), "1");
        assert_eq!(skill_key_label(8), "9");
        assert_eq!(skill_key_label(9), "0");
        assert_eq!(skill_key_label(10), "Q");
        assert_eq!(skill_key_label(11), "E");
        assert_eq!(skill_key_label(12), "R");
        assert_eq!(skill_key_label(13), "T");
        assert_eq!(skill_key_label(14), "Y");
        assert_eq!(skill_key_label(15), "U");
        assert_eq!(skill_key_label(16), "I");
        assert_eq!(skill_key_label(17), "O");
        assert_eq!(skill_key_label(18), "-");
    }

    #[test]
    fn gear_line_lists_equipped_items() {
        use combat_rules::combat::plates::{ArmorPlates, Plate, PlateSide};

        assert_eq!(shield_line(None), "SHIELD -");
        assert_eq!(
            shield_line(Some(&ArmorPlates::new(vec![
                Plate::with_gold("木盾", 12, None, 1, 6).with_side(PlateSide::Front)
            ]))),
            "SHIELD Wooden Buckler 12/12"
        );
        let mut broken = ArmorPlates::new(vec![Plate::with_gold("木盾", 12, None, 1, 6)]);
        broken.plates[0].hp = value::Milli::ZERO;
        broken.plates[0].broken = true;
        assert_eq!(shield_line(Some(&broken)), "SHIELD BROKEN");
        assert_eq!(gear_name("blood_oath_ring", true), "blood_oath_ring!");
        assert_eq!(gear_name("iron_sword", false), "iron_sword");
        assert_eq!(gear_line(None, None, None, None), "GEAR - / - / - / -");
        assert_eq!(
            gear_line(
                Some(("iron_sword", None)),
                Some(("wooden_buckler", None)),
                Some(("leather_armor", None)),
                Some(("ember_ring", None)),
            ),
            "GEAR iron_sword / wooden_buckler / leather_armor / ember_ring"
        );
        assert_eq!(
            gear_line(
                Some(("iron_sword", Some(app_core::LootRarity::Epic))),
                Some(("tower_shield", Some(app_core::LootRarity::Common))),
                Some(("leather_armor", Some(app_core::LootRarity::Rare))),
                None,
            ),
            "GEAR iron_sword[E] / tower_shield[C] / leather_armor[R] / -"
        );
    }

    #[test]
    fn boss_phase_colors_distinguish_stages() {
        assert_ne!(boss_phase_color(1), boss_phase_color(2));
        assert_ne!(boss_phase_color(2), boss_phase_color(3));
        assert_eq!(boss_phase_color(0), boss_phase_color(1));
    }

    #[test]
    fn meta_line_shows_progress() {
        let profile = app_core::MetaProfile {
            runs_started: 3,
            runs_cleared: 1,
            kills: 12,
            gold_earned: 40,
            best_act: 2,
            best_wave: 6,
            embers: 0,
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
            bestiary: Vec::new(),
            bestiary_acts: Default::default(),
            event_flags: Vec::new(),
            color_vision: app_core::ColorVision::Default,
            boss_kills: 0,
        };
        assert_eq!(
            meta_line(&profile),
            "RUNS 3  CLEARS 1  EMBERS 0  ACH 0/300  BEST A2-W6"
        );
        assert_eq!(
            meta_shop_line(0, MetaShopItem::EmberHeart { cost: 40 }),
            "1  EMBER HEART  +1 inheritance   (40 E)"
        );
        assert_eq!(
            meta_shop_line(1, MetaShopItem::Vigor { cost: 45 }),
            "2  VIGOR SIGIL  +10 act heal   (45 E)"
        );
    }

    #[test]
    fn shop_lines_are_clear() {
        assert_eq!(
            shop_item_line(
                0,
                ShopItem::Heal {
                    amount: 20,
                    cost: 5
                }
            ),
            "1  HEAL +20 HP   (5 G)"
        );
        assert_eq!(
            shop_item_line(
                1,
                ShopItem::Might {
                    strength: 2,
                    armor: 1,
                    cost: 12
                }
            ),
            "2  MIGHT +2 STR/+1 ARMOR   (12 G)"
        );
    }

    #[test]
    fn reward_lines_are_clear() {
        assert_eq!(reward_heal_line(20), "1  HEAL +20 HP");
        assert_eq!(
            reward_upgrade_line(1, "Fireball", 3),
            "2  UPGRADE  Fireball Lv3"
        );
    }

    #[test]
    fn result_stats_text_lists_clutch_plays() {
        let plain = result_stats_text(120, 40, 2, 5, 6, 0, 0);
        assert!(plain.contains("DMG 120"), "{plain}");
        assert!(plain.contains("BEST CHAIN x6"), "{plain}");
        assert!(!plain.contains("NINE LIVES"), "没触发九命不显示");
        let clutch = result_stats_text(300, 88, 4, 9, 12, 1, 3);
        assert!(clutch.contains("NINE LIVES x1"), "{clutch}");
        assert!(clutch.contains("PERFECT x3"), "{clutch}");
    }

    #[test]
    fn battle_rank_scales_with_performance() {
        assert_eq!(
            battle_rank(600, 8, 12, 0.9, true),
            BattleRank::S,
            "清关 + 高输出/暴击/连击/满血应 S"
        );
        assert_eq!(
            battle_rank(200, 1, 2, 0.3, true),
            BattleRank::B,
            "普通过关应 B 附近"
        );
        assert_eq!(battle_rank(0, 0, 0, 0.0, false), BattleRank::C);
        // 失败但打得很猛可以到 B，不会到 S。
        assert!(battle_rank(900, 20, 20, 0.0, false) <= BattleRank::A);
        assert_eq!(rank_text(BattleRank::S), "RANK S");
        assert_eq!(BattleRank::S.label(), "S");
    }

    #[test]
    fn settlement_lines_are_informative() {
        use app_core::{GearQuality, LootRarity};

        // 用时格式。
        assert_eq!(format_run_time(0.0), "00:00");
        assert_eq!(format_run_time(65.4), "01:05");
        assert_eq!(format_run_time(3725.0), "1:02:05");
        // 评级进度提示。
        assert_eq!(
            rank_progress_text(BattleRank::C, 42.0),
            "SCORE 42 / NEXT B AT 50"
        );
        assert_eq!(
            rank_progress_text(BattleRank::S, 120.0),
            "SCORE 120 / MAX RANK S"
        );
        // 二/三行。
        assert_eq!(
            result_stats_text2(12, 87, 9),
            "KILLS 12   GOLD 87   CHAIN x9"
        );
        let quality = GearQuality {
            weapon: Some(LootRarity::Epic),
            offhand: Some(LootRarity::Common),
            armor: Some(LootRarity::Rare),
            accessory: Some(LootRarity::Common),
        };
        assert_eq!(
            result_loot_text(quality, 754.0),
            "LOOT E1 R1 C1   TIME 12:34"
        );
        // 死亡回顾：有来源显示"被谁打死"，没有来源只显示承伤。
        assert_eq!(
            result_death_text(Some("Ember Warlord"), 148),
            "KILLED BY Ember Warlord   DMG TAKEN 148"
        );
        assert_eq!(result_death_text(None, 91), "DMG TAKEN 91");
        assert_eq!(result_death_text(Some("unit"), 12), "DMG TAKEN 12");
        // 评级公式与阈值一致。
        assert_eq!(
            battle_rank(600, 8, 12, 0.9, true),
            BattleRank::S,
            "高分应 S"
        );
        assert_eq!(rank_text(battle_rank(0, 0, 0, 0.0, false)), "RANK C");
        assert!(battle_score(600, 8, 12, 0.9, true) >= 105.0);
    }

    #[test]
    fn colorblind_palette_changes_and_marks_text() {
        use app_core::ColorVision;

        // 不同色觉模式下同一元素应换配色。
        for element in ["fire", "poison", "acid", "frost"] {
            assert_ne!(
                damage_number_color_for(ColorVision::Default, Some(element), false),
                damage_number_color_for(ColorVision::Deuteranopia, Some(element), false),
                "{element} 在红绿色弱下应换色"
            );
            assert_ne!(
                damage_number_color_for(ColorVision::Deuteranopia, Some(element), false),
                damage_number_color_for(ColorVision::Tritanopia, Some(element), false),
                "{element} 在两种色弱下应可区分"
            );
        }
        // 默认模式不加字母；色盲模式追加类型字母。
        assert_eq!(
            damage_number_text(ColorVision::Default, 12, Some("fire"), false),
            "12"
        );
        assert_eq!(
            damage_number_text(ColorVision::Deuteranopia, 12, Some("fire"), false),
            "12 F"
        );
        assert_eq!(
            damage_number_text(ColorVision::Tritanopia, 12, Some("poison"), true),
            "CRIT 12! N"
        );
        assert_eq!(damage_type_letter(Some("frost")), "I");
        assert_eq!(damage_type_letter(None), "P");
    }
}
