//! 成就评估输入、进度文案与解锁消息。

use bevy::prelude::*;

use crate::MetaProfile;

use super::defs::Achievement;

/// 成就评估输入（一局结束/过程中都可用）。
#[expect(
    clippy::struct_excessive_bools,
    reason = "成就判定输入是一局结束时的快照：每个布尔各自独立、不构成互斥状态机"
)]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AchievementInput {
    pub best_act: u32,
    pub best_chain: u32,
    pub nine_lives: u32,
    pub perfects: u32,
    pub gold_earned: u32,
    pub boss_killed: bool,
    pub gear_slots: u32,
    pub cleared: bool,
    pub hard: bool,
    /// 是否无尽模式（用于 `endless_deep`）。
    pub endless: bool,
    /// 本局启用词条数（用于 `challenge_clear`）。
    pub challenges: u32,
    /// 档案累计 Boss 击杀数（含本局；用于 `boss_hunter`）。
    pub boss_kills: u32,
    /// 本局玩家护甲板被击碎次数（用于 `shield_breaker`）。
    pub shields_broken: u32,
    /// 本局结算过的幕间事件数（用于 `event_master`）。
    pub events_resolved: u32,
    /// 本局使用过的主动道具次数（用于 `tinkerer`）。
    pub consumables_used: u32,
    /// 本局装备过的诅咒装备件数（用于 `cursed_collector`）。
    pub curses_equipped: u32,
    /// 本局最高诅咒等级 0–3（用于 `curse_tier_three`）。
    pub curse_tier: u8,
    /// 是否每日挑战局（用于 `daily_clear`）。
    pub daily: bool,
    /// 是否赛季挑战局（用于 `season_clear`）。
    pub season: bool,
    /// 已收集专属遗物数量。
    pub relics: u32,
    /// 本局最高单次伤害（`MAX HIT` 成就用）。
    pub max_hit: u32,
    /// 每日挑战连续天数（用于 `daily_streak_seven`）。
    pub daily_streak: u32,
    /// 通关时的生命百分比 0-100（未通关为 0；用于 `untouched`）。
    pub clear_hp_percent: u32,
    /// 是否在火山主题地图通关。
    pub ember_cleared: bool,
    /// 是否在冰窟主题地图通关。
    pub frost_cleared: bool,
    /// 是否在废墟主题地图通关。
    pub ruin_cleared: bool,
    /// 是否带「精英狩猎」词条通关。
    pub elite_hunt_cleared: bool,
    /// 是否带 ≥2 条挑战词条通关。
    pub multi_trial_cleared: bool,
    /// 是否以 Abyss 难度通关。
    pub abyss_clear: bool,
    /// 是否带 ≥3 条挑战词条通关。
    pub triple_trial_cleared: bool,
    /// 单局击杀精英数。
    pub elites_killed: u32,
    /// 单局击杀深渊爬行者数。
    pub abyss_spawns_killed: u32,
    /// 单局击杀 Boss 数。
    pub bosses_killed: u32,
    /// 本局是否 Abyss 难度。
    pub abyss_difficulty: bool,
    /// 本局暴击次数（用于 `crit_machine`）。
    pub crits: u32,
    /// 是否已完成誓约连锁（`covenant` 旗标）。
    pub chain_covenant: bool,
    /// 是否已完成试炼连锁（`reward` 旗标）。
    pub chain_reward: bool,
    /// 是否已完成裁决连锁（`verdict` 旗标）。
    pub chain_verdict: bool,
    /// 是否三条链全部完成（covenant + reward + verdict）。
    pub chain_trinity: bool,
    /// 任一职业精通等级（用于 `class_mastery` 成就）。
    pub mastery_max: u8,
}

/// 成就进度文案（纯函数）：`ACH 3/8`。
pub fn achievement_progress(profile: &MetaProfile) -> String {
    format!(
        "ACH {}/{}",
        profile.achievements.len().min(Achievement::ALL.len()),
        Achievement::ALL.len()
    )
}

/// 成就解锁（HUD 弹 toast + 音效插件消费）。
#[derive(Message, Debug, Clone)]
pub struct AchievementUnlocked {
    pub label: String,
}
