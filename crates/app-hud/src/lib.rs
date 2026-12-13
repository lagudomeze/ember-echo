//! HUD：HP/MP 条、技能栏、前摇条、战斗日志、反应提示、飘字、胜负横幅、操作说明。
//!
//! 只用 `bevy_ui` + `Text2d`（`docs/design/M1-可玩切片-v1.md` §2/§6）：
//!
//! | 元素 | 位置 | 数据源 |
//! |---|---|---|
//! | HP/MP 条 + 数值 | 左上 | `Player` + `Health` + `Mana`（两个池） |
//! | 快捷栏（固定 10 格：数字键/真图标/冷却；空槽暗格） | 底部中央 | `ActiveSkills` 投影 + 实例参数 + `data/visuals/icons/*.png` |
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
//!
//! ## 模块划分
//!
//! - `widgets`：样式常量与文本工具；
//! - `status` / `skill_bar` / `skill_tooltip`：状态面板、技能栏、技能说明；
//! - `cast_bar` / `reaction` / `combat_log`：前摇条、反应提示、战斗日志；
//! - `onboarding` / `pause`：引导与暂停覆盖层；
//! - `counters`：金币/药水/装备/meta/职业/挑战等计数；
//! - `panels`：商店、幕间事件与 meta 商店；
//! - `reward` / `boss_bar`：清波奖励与 Boss 血条；
//! - `toasts` / `combat_hints`：击倒/完美/九命/成就提示与波次/连击/危险边；
//! - `targeting` / `profile`：目标行、档案与图鉴；
//! - `result` / `damage`：结算横幅与伤害飘字；
//! - `setup`：UI 树装配。

use bevy::prelude::*;

mod boss_bar;
mod cast_bar;
mod combat_hints;
mod combat_log;
mod counters;
mod damage;
mod onboarding;
mod panels;
mod pause;
mod profile;
mod reaction;
mod result;
mod reward;
mod setup;
mod skill_bar;
mod skill_book;
mod skill_tooltip;
mod status;
mod targeting;
mod toasts;
mod widgets;

use crate::boss_bar::update_boss_bar;
use crate::cast_bar::update_cast_bar;
use crate::combat_hints::{
    update_cast_list, update_chain, update_danger_overlay, update_enemy_casting, update_wave_text,
    update_your_turn,
};
use crate::combat_log::update_combat_log;
use crate::counters::{
    update_audio_hint, update_class_title, update_color_hint, update_curse_hint, update_daily_hint,
    update_gear_text, update_meta_text, update_potion_text, update_season_hint, update_trials_hint,
};
use crate::damage::{spawn_damage_texts, update_floating_texts};
use crate::onboarding::update_onboarding;
use crate::panels::{
    update_event_panel, update_gold_text, update_meta_shop_panel, update_shop_panel,
};
use crate::pause::update_pause_overlay;
use crate::profile::{
    toggle_bestiary_panel, toggle_profile_panel, update_bestiary_panel, update_profile_panel,
};
use crate::reaction::update_reaction_prompt;
use crate::result::{update_result_banner, update_result_story};
use crate::reward::update_reward_panel;
use crate::setup::setup_hud;
use crate::skill_bar::update_skill_bar;
use crate::skill_book::{SkillBookPool, skill_book_click, update_skill_book};
use crate::skill_tooltip::update_skill_tooltip;
use crate::status::{update_action_gauge, update_status_effects, update_vitals};
use crate::targeting::update_target_line;
use crate::toasts::{
    update_achievement_toast, update_defeat_toast, update_lethal_toast, update_perfect_toast,
};

pub use boss_bar::boss_phase_color;
pub use combat_hints::{
    CAST_LIST_ROWS, DANGER_HEARTBEAT_HZ, DANGER_THRESHOLD, EnemyCast, WAVE_PULSE_DECAY,
    chain_color, chain_scale, chain_text, danger_alpha, enemy_cast_line, enemy_cast_list_text,
    enemy_casting_color, enemy_casting_text, format_cast_secs, wave_text_color, your_turn_alpha,
    your_turn_visible,
};
pub use combat_log::{format_log_line, log_color, log_prefix};
pub use counters::{class_title_text, gear_line, gear_name, meta_line, shield_line};
pub use damage::{
    DAMAGE_POP_SECS, damage_number_color, damage_number_color_for, damage_number_text,
    damage_pop_scale, damage_type_letter,
};
pub use onboarding::{ONBOARDING_SECS, onboarding_alpha};
pub use panels::{
    ShopItemState, event_tone_color, meta_shop_line, shop_item_cost, shop_item_line,
    shop_item_state,
};
pub use profile::profile_panel_lines;
pub use reaction::{react_hint_color, react_hint_text};
pub use result::{
    BattleRank, battle_rank, battle_score, format_run_time, rank_progress_text, rank_text,
    result_activity_text, result_badge_text, result_death_text, result_loot_text,
    result_record_text, result_stats_text, result_stats_text2, result_world_text,
};
pub use reward::{
    reward_boon_line, reward_empower_line, reward_growth_line, reward_heal_line,
    reward_upgrade_line,
};
pub use skill_bar::{
    SkillSlotInput, SkillState, skill_key_label, skill_slot_state, skill_state_color,
    skill_state_dims, skill_state_label,
};
pub use skill_tooltip::skill_tooltip_text;
pub use status::{
    GHOST_FALL_PER_SEC, GHOST_HOLD_SECS, READY_PULSE_DECAY, advance_ghost, format_status_line,
    gauge_fill_color, ready_pulse_after,
};
pub use targeting::target_line_text;
pub use toasts::{
    DEFEAT_TOAST_SECS, LETHAL_TOAST_SECS, PERFECT_TOAST_SECS, achievement_toast_text,
    defeat_toast_alpha, defeat_toast_size, lethal_toast_alpha, lethal_toast_size,
    next_achievement_toast, perfect_toast_alpha, perfect_toast_size,
};
/// 结算页史书开关：窗口版默认插入 `StoryShowcase(true)`（#9 已决：史书默认开启）；缺省或 `false` 时不显示。
#[derive(Resource, Debug, Clone, Copy, Default)]
pub struct StoryShowcase(pub bool);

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

/// 跨局档案/成就面板状态（`P` 开关；纯 HUD 本地状态）。
/// 跨局档案/成就面板状态（`P` 开关；纯 HUD 本地状态）。
#[derive(Resource, Debug, Default)]
pub struct ProfilePanel {
    pub open: bool,
}

/// 图鉴面板状态（`N` 开关；纯 HUD 本地状态）。
#[derive(Resource, Debug, Default)]
pub struct BestiaryPanel {
    pub open: bool,
}

/// HUD 插件（窗口版 App 才挂；headless 不加载 UI）。
pub struct HudPlugin;

impl Plugin for HudPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<HudAnim>()
            // 世界空间飘字要按投影摆位（默认 Iso；`--projection ortho` 覆盖同一资源）。
            .init_resource::<app_core::Projection>()
            .init_resource::<ProfilePanel>()
            .init_resource::<BestiaryPanel>()
            .init_resource::<SkillBookPool>()
            .add_message::<app_core::SkillBookAction>()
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
            .add_systems(Update, update_cast_list)
            .add_systems(Update, update_onboarding)
            // 先刷新技能池快照，再翻译点击（同一帧点到的就是画面上的条目）。
            .add_systems(Update, (update_skill_book, skill_book_click).chain())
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
