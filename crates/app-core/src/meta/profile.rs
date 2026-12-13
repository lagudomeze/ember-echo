//! 跨局档案状态、meta 商店与难度。

use bevy::prelude::*;
use serde::{Deserialize, Serialize};

use crate::{ColorVision, SkillLoadout};

use super::daily::{DailyBest, SeasonBest};
use super::progress::RunRecord;

/// 一局五幕规划：每幕一个地图 id（`data/scenes/{id}.scene...` 或 `gen:seed`）。
///
/// 默认：森林 → 岛图 → 3 张递增种子的程序化地图（第 3/4/5 幕）。
#[derive(Resource, Debug, Clone)]
pub struct RunPlan {
    pub acts: Vec<String>,
}

impl Default for RunPlan {
    fn default() -> Self {
        Self::default_acts()
    }
}

impl RunPlan {
    /// 单幕（`--map` 指定地图 / 测试用）。
    pub fn single(map_id: &str) -> Self {
        Self {
            acts: vec![map_id.to_string()],
        }
    }

    /// 默认五幕。
    pub fn default_acts() -> Self {
        Self {
            acts: vec![
                "forest_clearing".to_string(),
                "island_shallow".to_string(),
                "gen:101".to_string(),
                "gen:202".to_string(),
                "gen:303".to_string(),
            ],
        }
    }
}

/// 旧档案缺 `sfx_volume` 时的默认音量。
fn default_sfx_volume() -> f32 {
    1.0
}

/// 跨局 meta 档案（持久化到 `target/save/profile.json`）。
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct MetaProfile {
    /// 每日挑战最佳成绩（最近 7 天；旧档案为空）。
    #[serde(default)]
    pub daily_best: Vec<DailyBest>,
    /// 每日挑战连续天数（旧档案为空）。
    #[serde(default)]
    pub daily_streak: u32,
    /// 上次完成每日挑战的 UTC 天数（`None` 表示从未）。
    #[serde(default)]
    pub daily_last_days: Option<i64>,
    /// 赛季挑战最佳成绩（旧档案为空）。
    #[serde(default)]
    pub season_best: Option<SeasonBest>,
    /// 已收集的专属遗物 id（`templar_plate` / `weaver_orb` 等）。
    #[serde(default)]
    pub relics: Vec<String>,
    /// 开始过多少局。
    pub runs_started: u32,
    /// 通关（整局 CLEAR）次数。
    pub runs_cleared: u32,
    /// 累计击杀。
    pub kills: u32,
    /// 累计获得金币。
    pub gold_earned: u32,
    /// 到达过的最深幕。
    pub best_act: u32,
    /// 到达过的最深波。
    pub best_wave: u32,
    /// 跨局货币（余烬）：每局结束按金币收入折算。
    #[serde(default)]
    pub embers: u32,
    /// 已购买的 meta 升级 id（`ember_heart` / `war_chest` / `vigor`）。
    #[serde(default)]
    pub upgrades: Vec<String>,
    /// 已解锁成就 id（跨局永久）。
    #[serde(default)]
    pub achievements: Vec<String>,
    /// 本地历史最佳前 5 局（新→旧按分数排序；档案面板展示）。
    #[serde(default)]
    pub history: Vec<RunRecord>,
    /// 已通关过的地图主题（`VERDANT` / `EMBER` / `FROST` / `RUIN`，跨局永久）。
    #[serde(default)]
    pub cleared_themes: Vec<String>,
    /// 静音开关（记住玩家选择）。
    #[serde(default)]
    pub sfx_muted: bool,
    /// 主音量 0..=1（旧档用默认 1.0）。
    #[serde(default = "default_sfx_volume")]
    pub sfx_volume: f32,
    /// 已见过的敌人 / Boss 图鉴 id（跨局累计）。
    #[serde(default)]
    pub bestiary: Vec<String>,
    /// 图鉴条目首次出没的幕次（1 起；旧档没有则为空）。
    #[serde(default)]
    pub bestiary_acts: std::collections::BTreeMap<String, u32>,
    /// 剧情旗标（连锁事件用；跨局累计，旧档默认空）。
    #[serde(default)]
    pub event_flags: Vec<String>,
    /// 色觉模式（无障碍配色，跨局记住）。
    #[serde(default)]
    pub color_vision: ColorVision,
    /// 累计 Boss 击杀数（成就 `boss_hunter` 用）。
    #[serde(default)]
    pub boss_kills: u32,
    /// 按 `{class}:{branch}` 键保存的 10 格快捷栏配置（技能书关闭时写入；旧档为空）。
    #[serde(default)]
    pub loadouts: std::collections::BTreeMap<String, SkillLoadout>,
}

/// 由 meta 档案换算出的"本局起始加成"（纯函数，见 [`meta_bonuses`]）。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct MetaBonuses {
    /// 起始金币。
    pub start_gold: u32,
    /// 起始"余烬传承"（力量/护甲各 +N，N=传承层数）。
    pub inheritance: u32,
}

/// 解锁规则（纯函数）：随跨局进度给起始加成。
///
/// - 通关过 1 局 → 起始金币 +5；
/// - 通关过 3 局 → 起始金币再 +5（共 10）；
/// - 累计击杀 ≥ 50 → 余烬传承 +1（起始力量/护甲 +1）；
/// - 累计击杀 ≥ 150 → 传承 +2。
pub fn meta_bonuses(profile: &MetaProfile) -> MetaBonuses {
    let mut start_gold = 0;
    let mut inheritance = 0;
    if profile.upgrades.iter().any(|id| id == "ember_heart") {
        inheritance += 1;
    }
    if profile.upgrades.iter().any(|id| id == "war_chest") {
        start_gold += 5;
    }
    if profile.runs_cleared >= 1 {
        start_gold += 5;
    }
    if profile.runs_cleared >= 3 {
        start_gold += 5;
    }
    inheritance += if profile.kills >= 150 {
        2
    } else if profile.kills >= 50 {
        1
    } else {
        0
    };
    MetaBonuses {
        start_gold,
        inheritance,
    }
}

/// 跨局进度运行时状态（app-sim 加载/更新，HUD 只读展示）。
#[expect(
    clippy::struct_excessive_bools,
    reason = "loaded/applied/clear_counted/dirty 是彼此独立的正交状态位，拆 enum 反而丢信息"
)]
#[derive(Resource, Debug, Default, Clone)]
pub struct MetaState {
    pub profile: MetaProfile,
    /// 档案是否已从磁盘加载。
    pub loaded: bool,
    /// 本局起始加成是否已应用。
    pub applied: bool,
    /// 本局通关是否已计入档案。
    pub clear_counted: bool,
    /// 是否有未落盘的变化。
    pub dirty: bool,
    /// 待应用的余烬传承层数（等 inheritance 资产加载完成后再写 ApplyEffect，避免丢消息）。
    pub inheritance_pending: u32,
    /// 本局是否已经结算过（通关/失败只结算一次余烬收入）。
    pub run_finished: bool,
    /// 无尽模式：首次打穿原始幕数时已计通关（只计一次）。
    pub endless_cleared: bool,
    /// 本局开始时的历史最佳 `(act, wave)`（结算对比用）。
    pub best_before: (u32, u32),
    /// 本局是否已写入历史记录（防重）。
    pub history_recorded: bool,
    /// 本局是否击杀过 Boss（成就判定用）。
    pub boss_killed: bool,
    /// 档案累计 Boss 击杀数（成就 `boss_hunter` 用）。
    pub boss_kills: u32,
}

/// meta 商店可购买项。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MetaShopItem {
    /// 余烬之心：永久传承 +1 层。
    EmberHeart { cost: u32 },
    /// 战争钱箱：起始金币 +5。
    WarChest { cost: u32 },
    /// 活力刻印：每幕回血额外 +10。
    Vigor { cost: u32 },
}

impl MetaShopItem {
    /// 价格。
    pub fn cost(self) -> u32 {
        match self {
            MetaShopItem::EmberHeart { cost }
            | MetaShopItem::WarChest { cost }
            | MetaShopItem::Vigor { cost } => cost,
        }
    }

    /// 档案里的升级 id。
    pub fn upgrade_id(self) -> &'static str {
        match self {
            MetaShopItem::EmberHeart { .. } => "ember_heart",
            MetaShopItem::WarChest { .. } => "war_chest",
            MetaShopItem::Vigor { .. } => "vigor",
        }
    }
}

/// 幕间 meta 商店（`app-sim` 生成与结算，HUD 只读展示）。
#[derive(Resource, Debug, Default, Clone)]
pub struct MetaShopOffer {
    pub items: Vec<MetaShopItem>,
    /// 当前幕（买完/跳过之后进入下一幕）。
    pub next_act: usize,
    /// 是否正在展示。
    pub active: bool,
}

impl MetaShopOffer {
    /// 是否待处理。
    pub fn is_active(&self) -> bool {
        self.active
    }

    /// 关闭面板。
    pub fn clear(&mut self) {
        self.active = false;
        self.items.clear();
    }
}

/// 单局存档（随时可存；读档后**从当前波重新开始**）。
///
/// 保留金币、玩家血量、技能等级；保留到"波开始"这个粒度：
/// 当前波进行中的敌人位置/冷却/地表/buff 不保存，读档后重打该波。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RunSave {
    /// 地图 id（`MapChoice`；读档时校验一致）。
    pub map_id: String,
    /// 幕（1 起；当前存档只支持同幕读档，跨幕会提示）。
    #[serde(default = "default_act")]
    pub act: u32,
    /// 当前波（1 起；读档后重打这一波）。
    pub wave: u32,
    /// 金币。
    pub gold: u32,
    /// 玩家当前生命。
    pub player_hp: i32,
    /// 旧档天赋等级（按技能书顺序；可能短于 16）。
    ///
    /// 迁移前（#54 第 4 步）的唯一等级来源；现在**只读**：仅用于旧档
    /// best-effort 映射到 [`RunSave::skill_levels`]，新档不再写入。
    #[serde(default)]
    pub talent_levels: Vec<u8>,
    /// 存档时的职业 id（`PlayerClass::id()`；旧档为空 = 迁移前）。
    #[serde(default)]
    pub class: String,
    /// 存档时的分支 id（`BranchInfo::id`；旧档为空 = 迁移前）。
    #[serde(default)]
    pub branch: String,
    /// 存档时的 10 格主动技能配置（按槽位顺序；`None` = 空槽；旧档为空 = 用默认 preset）。
    ///
    /// 存成 id 表而不是内部结构：存档格式不随 `SkillLoadout` 的表示变化，
    /// 读回时由 `SkillLoadout::from_slots` 重建不变量（去重/截断/跳过空串）。
    #[serde(default)]
    pub active_skills: Vec<Option<String>>,
    /// 技能 id → 等级（新档；旧档为空，由 `talent_levels` 映射）。
    #[serde(default)]
    pub skill_levels: std::collections::BTreeMap<String, u8>,
}

fn default_act() -> u32 {
    1
}

/// 难度：Normal / Hard（Hard 需先通关一次解锁）。
#[derive(Resource, Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Difficulty {
    #[default]
    Normal,
    Hard,
    /// 第三难度：深渊（通关 Hard 解锁；敌人 +2 层强化、Boss 二阶段多召唤 2）。
    Abyss,
}

impl Difficulty {
    /// 从命令行参数解析（`--hard` / `--abyss`）。
    pub fn from_args(args: &[String]) -> Self {
        if args.iter().any(|arg| arg == "--abyss") {
            Difficulty::Abyss
        } else if args.iter().any(|arg| arg == "--hard") {
            Difficulty::Hard
        } else {
            Difficulty::Normal
        }
    }

    /// 稳定 id（存档/CLI/日志用，小写）。
    pub fn id(self) -> &'static str {
        match self {
            Difficulty::Normal => "normal",
            Difficulty::Hard => "hard",
            Difficulty::Abyss => "abyss",
        }
    }

    /// 敌人额外 empower 层数。
    pub fn enemy_stacks_bonus(self) -> u8 {
        match self {
            Difficulty::Normal => 0,
            Difficulty::Hard => 1,
            Difficulty::Abyss => 2,
        }
    }

    /// Boss 二阶段额外召唤数。
    pub fn boss_summon_extra(self) -> usize {
        match self {
            Difficulty::Normal => 0,
            Difficulty::Hard => 1,
            Difficulty::Abyss => 2,
        }
    }

    /// 是否已解锁（Hard 需要通关 1 局；Abyss 需要通关 3 局）。
    pub fn unlocked(self, profile: &MetaProfile) -> bool {
        match self {
            Difficulty::Normal => true,
            Difficulty::Hard => profile.runs_cleared >= 1,
            Difficulty::Abyss => profile.runs_cleared >= 3,
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn meta_bonuses_unlock_with_progress() {
        let fresh = crate::MetaProfile::default();
        assert_eq!(
            crate::meta_bonuses(&fresh),
            crate::MetaBonuses::default(),
            "新档案没有加成"
        );
        let once = crate::MetaProfile {
            runs_cleared: 1,
            ..Default::default()
        };
        assert_eq!(crate::meta_bonuses(&once).start_gold, 5);
        let veteran = crate::MetaProfile {
            runs_cleared: 3,
            kills: 60,
            ..Default::default()
        };
        let bonuses = crate::meta_bonuses(&veteran);
        assert_eq!(bonuses.start_gold, 10);
        assert_eq!(bonuses.inheritance, 1);
        let legend = crate::MetaProfile {
            runs_cleared: 9,
            kills: 200,
            ..Default::default()
        };
        assert_eq!(crate::meta_bonuses(&legend).inheritance, 2);
        assert_eq!(crate::embers_earned(0), 0);
        assert_eq!(crate::embers_earned(39), 9);
        assert_eq!(crate::embers_earned(108), 27);
        assert_eq!(crate::act_enemy_power_stacks(1), 0);
        assert_eq!(crate::act_enemy_power_stacks(2), 0);
        assert_eq!(crate::act_enemy_power_stacks(3), 1);
        assert_eq!(crate::act_enemy_power_stacks(4), 2);
        assert_eq!(crate::act_enemy_power_stacks(5), 3);
        assert_eq!(crate::act_enemy_power_stacks(6), 4, "无尽每 2 幕 +1 层");
        assert_eq!(crate::act_enemy_power_stacks(8), 5);
        assert_eq!(crate::act_enemy_power_stacks(10), 7, "第 10 幕深渊压迫 +1");
        assert_eq!(
            crate::act_enemy_power_stacks(15),
            10,
            "第 15 幕再 +1（封顶）"
        );
        assert_eq!(crate::act_enemy_power_stacks(30), 10, "强度封顶 10 层");
        assert_eq!(crate::Difficulty::Normal.enemy_stacks_bonus(), 0);
        assert_eq!(crate::Difficulty::Hard.enemy_stacks_bonus(), 1);
        assert_eq!(crate::Difficulty::Abyss.enemy_stacks_bonus(), 2);
        assert_eq!(crate::Difficulty::Abyss.boss_summon_extra(), 2);
        assert_eq!(crate::Difficulty::Abyss.id(), "abyss");
        assert_eq!(
            crate::Difficulty::from_args(&["--abyss".to_string()]),
            crate::Difficulty::Abyss
        );
        assert!(!crate::Difficulty::Abyss.unlocked(&crate::MetaProfile::default()));
        assert!(crate::Difficulty::Abyss.unlocked(&crate::MetaProfile {
            runs_cleared: 3,
            ..Default::default()
        }));
        assert!(!crate::Difficulty::Abyss.unlocked(&crate::MetaProfile {
            runs_cleared: 2,
            ..Default::default()
        }));
        assert_eq!(crate::Difficulty::Hard.boss_summon_extra(), 1);
        assert!(!crate::Difficulty::Hard.unlocked(&crate::MetaProfile::default()));
        let cleared = crate::MetaProfile {
            runs_cleared: 1,
            ..Default::default()
        };
        assert!(crate::Difficulty::Hard.unlocked(&cleared));
        assert_eq!(crate::elite_affix_for(0), crate::EliteAffix::Empowered);
        assert_eq!(crate::elite_affix_for(1), crate::EliteAffix::Rallying);
        assert_eq!(crate::elite_affix_for(2), crate::EliteAffix::Vital);
        assert_eq!(crate::elite_affix_for(3), crate::EliteAffix::Swift);
        assert_eq!(crate::elite_affix_for(4), crate::EliteAffix::Hardened);
        // 深层第二词缀 8 档循环：5 基础 + 3 深层专属。
        assert_eq!(crate::elite_affix_for_deep(4), crate::EliteAffix::Hardened);
        assert_eq!(
            crate::elite_affix_for_deep(5),
            crate::EliteAffix::Bloodthirsty
        );
        assert_eq!(crate::elite_affix_for_deep(6), crate::EliteAffix::Volatile);
        assert_eq!(crate::elite_affix_for_deep(7), crate::EliteAffix::Warded);
        assert_eq!(crate::elite_affix_for_deep(8), crate::EliteAffix::Empowered);
        for affix in [
            crate::EliteAffix::Bloodthirsty,
            crate::EliteAffix::Volatile,
            crate::EliteAffix::Warded,
        ] {
            assert!(!affix.label().is_empty());
        }
        assert_eq!(
            crate::elite_affix_for(5),
            crate::EliteAffix::Empowered,
            "五档循环"
        );
        assert_eq!(crate::EliteAffix::Empowered.label(), "EMPOWERED");
        // 事件 id 按幕序号在 EVENT_IDS 上轮转：第 1 幕前没有事件。
        assert_eq!(crate::event_id_for(0), None);
        assert_eq!(crate::event_id_for(1), Some("shrine"));
        assert_eq!(crate::event_id_for(2), Some("treasure"));
        assert_eq!(
            crate::event_id_for(158),
            Some(crate::EVENT_IDS[0]),
            "无尽模式越过原始幕数后继续轮转"
        );
        // 事件面板文案由资产填充：`option_line` 按下标拼 label/detail。
        let mut offer = crate::EventOffer {
            title: "SHRINE".into(),
            options: vec![("PRAY".into(), "gain 30s empower".into())],
            active: true,
            ..Default::default()
        };
        // 无 icons 的旧数据保持两空格格式；有 icons 时行首带 ASCII 图标。
        assert_eq!(offer.option_line(0), "1  PRAY - gain 30s empower");
        offer.icons = vec!["[HP+]"];
        assert_eq!(offer.option_line(0), "1 [HP+] PRAY - gain 30s empower");
        offer.previews = vec!["HP +10".to_string()];
        assert_eq!(
            offer.option_line(0),
            "1 [HP+] PRAY - gain 30s empower  |  HP +10"
        );
        assert!(!offer.option_locked(0));
        offer.locked = vec!["NEED 20G".to_string()];
        assert!(offer.option_locked(0));
        assert_eq!(
            offer.option_line(0),
            "1 [HP+] PRAY - gain 30s empower  |  HP +10   [LOCKED: NEED 20G]"
        );
        assert!(offer.option_line(3).is_empty());
    }
}
