//! 档案历史、图鉴、职业精通、遗物与战绩文本。

use serde::{Deserialize, Serialize};

use crate::{Achievement, ArenaState, BattleStats, PlayerClass, affix_reference};

use super::daily::daily_panel_suffix;
use super::profile::MetaProfile;

/// 可选专属遗物（精英专属掉落）全集。
pub const RELIC_IDS: [&str; 2] = ["templar_plate", "weaver_orb"];

/// 记录一件专属遗物；返回是否是**首次**收集。
pub fn record_relic(profile: &mut MetaProfile, id: &str) -> bool {
    if !RELIC_IDS.contains(&id) || profile.relics.iter().any(|relic| relic == id) {
        return false;
    }
    profile.relics.push(id.to_string());
    true
}

/// 档案面板的遗物收集行：`RELICS 1/2 (templar_plate)`；无收集时 `RELICS 0/2`。
pub fn relic_line(profile: &MetaProfile) -> String {
    let mut ids = profile
        .relics
        .iter()
        .filter(|relic| RELIC_IDS.contains(&relic.as_str()))
        .map(String::as_str)
        .collect::<Vec<_>>();
    ids.sort_unstable();
    if ids.is_empty() {
        format!("RELICS 0/{}", RELIC_IDS.len())
    } else {
        format!(
            "RELICS {}/{} ({})",
            ids.len(),
            RELIC_IDS.len(),
            ids.join(",")
        )
    }
}

/// 单局历史记录（本地前 5 局，档案面板展示）。
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct RunRecord {
    /// 结束时所在幕（1 起）。
    pub act: u32,
    /// 结束时所在波。
    pub wave: u32,
    /// 本局击杀。
    pub kills: u32,
    /// 是否通关（整局 CLEAR）。
    pub cleared: bool,
    /// 本局分数（幕/波/击杀加权，用于排序与展示）。
    pub score: u32,
    /// 职业 id（如 `pyromancer`；旧记录为空）。
    #[serde(default)]
    pub class: String,
    /// 本局地图主题（`VERDANT` / `EMBER` / `FROST` / `RUIN`；旧记录为空）。
    #[serde(default)]
    pub theme: String,
    /// 本局挑战词条数（0 = 无）。
    #[serde(default)]
    pub trials: u32,
}

impl RunRecord {
    /// 从幕/波/击杀/通关推导分数（纯函数；无尽局随深度递增）。
    pub fn score_for(act: u32, wave: u32, kills: u32) -> u32 {
        act.saturating_mul(100)
            .saturating_add(wave.saturating_mul(10))
            .saturating_add(kills)
    }
}

/// 单局战绩卡文本（`K` 键导出；纯函数，便于测试与分享）。
pub fn result_export_text(
    arena: &ArenaState,
    stats: &BattleStats,
    difficulty: &str,
    theme: &str,
    trials: u32,
    class: &str,
    seconds: u32,
    profile: &MetaProfile,
) -> String {
    let outcome = if arena.cleared {
        "CLEAR"
    } else if arena.failed {
        "DEFEATED"
    } else {
        "IN PROGRESS"
    };
    let theme = if theme.is_empty() { "-" } else { theme };
    let depth = arena.act.saturating_sub(5);
    let mut lines = vec![
        "EMBER ECHO - RUN CARD".to_string(),
        format!(
            "{outcome}  A{}/{}  W{}  {} {}",
            arena.act,
            arena.act_count,
            arena.wave,
            theme,
            difficulty.to_uppercase()
        ),
        format!(
            "KILLS {}  DMG {}  CRITS {}  CHAIN x{}",
            stats.kills, stats.damage_to_enemies, stats.crits, stats.best_chain
        ),
        format!(
            "GOLD {}  TAKEN {}  EVENTS {}  ITEMS {}  BLOCKS {}",
            stats.gold_earned,
            stats.damage_taken,
            stats.events_resolved,
            stats.consumables_used,
            stats.shields_broken
        ),
        format!(
            "ELITES {}  SPAWNS {}  BOSSES {}  TRIALS {}",
            stats.elites_killed, stats.abyss_spawns_killed, stats.boss_kills_run, trials
        ),
    ];
    if depth > 0 {
        lines.push(format!("DEPTH {depth}"));
    }
    lines.push(format!(
        "CLASS {class}  TIME {:02}:{:02}  ACH {}/{}",
        seconds / 60,
        seconds % 60,
        profile.achievements.len(),
        Achievement::ALL.len()
    ));
    lines.push(format!(
        "RUNS {}  CLEARS {}  BOSSES {}  EMBERS {}",
        profile.runs_started, profile.runs_cleared, profile.boss_kills, profile.embers
    ));
    lines.push(format!(
        "BEST A{}-W{}  TAKEN {:.0}%",
        profile.best_act.max(1),
        profile.best_wave.max(1),
        if stats.clear_hp_percent > 0 {
            f64::from(100 - stats.clear_hp_percent.min(100))
        } else {
            0.0
        }
    ));
    lines.join("\n")
}

/// 跨局档案的 ASCII 战绩卡（`--headless --summary` 与控制台分享用）。
pub fn profile_summary_text(profile: &MetaProfile) -> String {
    let mut lines = vec![
        "EMBER ECHO - RUN SUMMARY".to_string(),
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
            "ACHIEVEMENTS {}/{}   GOLD EARNED {}",
            profile.achievements.len().min(Achievement::ALL.len()),
            Achievement::ALL.len(),
            profile.gold_earned
        ),
        format!(
            "THEMES {}",
            if profile.cleared_themes.is_empty() {
                "-".to_string()
            } else {
                profile.cleared_themes.join(" ")
            }
        ),
        relic_line(profile),
        format!(
            "DAILY {}",
            daily_panel_suffix(profile).unwrap_or_else(|| "none".to_string())
        ),
        "HISTORY".to_string(),
    ];
    if profile.history.is_empty() {
        lines.push("NO RUNS YET".to_string());
    } else {
        for (index, record) in profile.history.iter().enumerate() {
            let outcome = if record.cleared { "CLEAR" } else { "ENDED" };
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
                "{}. A{}-W{}  K{}  {class} {theme}{trials}  {outcome}  {}",
                index + 1,
                record.act,
                record.wave,
                record.kills,
                record.score
            ));
        }
    }
    lines.join("\n")
}

/// 把一局记录写入档案历史：按分数降序保留前 5，返回是否进入榜单。
pub fn record_run(profile: &mut MetaProfile, record: RunRecord) -> bool {
    const HISTORY_LIMIT: usize = 5;
    let score = record.score;
    profile.history.push(record);
    profile
        .history
        .sort_by_key(|entry| std::cmp::Reverse(entry.score));
    profile.history.truncate(HISTORY_LIMIT);
    // 同名次同分的记录按"是否进入前 5"回报：截断后最高分仍是本局分数即视为上榜。
    profile
        .history
        .first()
        .is_some_and(|entry| entry.score == score)
}

/// 敌人 / Boss 图鉴的全量 id（不含玩家职业与训练木桩）。
pub const BESTIARY_IDS: [&str; 29] = [
    "wolf",
    "wolf_elite",
    "goblin_archer",
    "goblin_archer_elite",
    "shield_guard",
    "shield_guard_elite",
    "goblin_shaman",
    "ember_acolyte",
    "ember_hound",
    "frost_wisp",
    "ember_warlord",
    "tide_warlord",
    "rift_warlord",
    "cinder_tyrant",
    "glacier_matron",
    "frost_matron",
    "ruin_colossus",
    "ruin_sentinel",
    "ruin_guard",
    "ash_priest",
    "frost_stalker",
    "venom_mother",
    "ember_sovereign",
    "abyss_herald",
    "abyss_spawn",
    "abyss_stalker",
    "void_wraith",
    "abyss_templar",
    "void_weaver",
];

/// 记录本局见过的敌人 id（附带首次出没幕次，1 起），返回本次新增数量（仅记图鉴内的 id）。
pub fn record_bestiary(profile: &mut MetaProfile, seen: &[String], act: u32) -> usize {
    let mut added = 0;
    for id in seen {
        if !BESTIARY_IDS.contains(&id.as_str()) {
            continue;
        }
        if profile.bestiary.iter().any(|existing| existing == id) {
            continue;
        }
        profile.bestiary.push(id.clone());
        profile.bestiary_acts.insert(id.clone(), act.max(1));
        added += 1;
    }
    added
}

/// 职业精通等级上限（该职业通关次数封顶）。
pub const CLASS_MASTERY_MAX: u8 = 5;

/// 职业精通等级（0..=3）：该职业的闯关记录里通关次数，封顶 [`CLASS_MASTERY_MAX`]。
///
/// 纯函数：只读档案历史，用于让职业专属被动随"用这个职业通关的次数"变强。
pub fn class_mastery(profile: &MetaProfile, class: PlayerClass) -> u8 {
    let cleared = profile
        .history
        .iter()
        .filter(|record| record.cleared && record.class == class.id())
        .count();
    u8::try_from(cleared)
        .unwrap_or(CLASS_MASTERY_MAX)
        .min(CLASS_MASTERY_MAX)
}

/// 精通加成：`base + per_rank * mastery`。
pub fn mastery_scaled(base: i32, per_rank: i32, mastery: u8) -> i32 {
    base + per_rank * i32::from(mastery.min(CLASS_MASTERY_MAX))
}

/// 是否持有某个剧情旗标。
pub fn has_event_flag(profile: &MetaProfile, flag: &str) -> bool {
    profile.event_flags.iter().any(|existing| existing == flag)
}

/// 写入剧情旗标（幂等）；返回是否为新增。
pub fn set_event_flag(profile: &mut MetaProfile, flag: &str) -> bool {
    if has_event_flag(profile, flag) {
        return false;
    }
    profile.event_flags.push(flag.to_string());
    true
}

/// 图鉴条目的威胁等级（面板上标 `[N]/[E]/[B]`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BestiaryTier {
    Normal,
    Elite,
    Boss,
}

impl BestiaryTier {
    /// 面板用短标签：`N` / `E` / `B`。
    pub const fn tag(self) -> &'static str {
        match self {
            BestiaryTier::Normal => "N",
            BestiaryTier::Elite => "E",
            BestiaryTier::Boss => "B",
        }
    }
}

/// 敌人 id → 图鉴威胁等级；`BESTIARY_IDS` 之外的 id 视为普通。
pub fn bestiary_tier(id: &str) -> BestiaryTier {
    const BOSSES: [&str; 9] = [
        "ember_warlord",
        "tide_warlord",
        "rift_warlord",
        "cinder_tyrant",
        "glacier_matron",
        "frost_matron",
        "ruin_colossus",
        "ember_sovereign",
        "abyss_herald",
    ];
    const ELITES: [&str; 11] = [
        "wolf_elite",
        "goblin_archer_elite",
        "shield_guard_elite",
        "ruin_sentinel",
        "ash_priest",
        "frost_stalker",
        "abyss_stalker",
        "void_wraith",
        "venom_mother",
        "abyss_templar",
        "void_weaver",
    ];
    if BOSSES.contains(&id) {
        BestiaryTier::Boss
    } else if ELITES.contains(&id) {
        BestiaryTier::Elite
    } else {
        BestiaryTier::Normal
    }
}

/// 图鉴条目显示名：ASCII 大写（HUD 默认字体只有 ASCII），`goblin_archer` → `GOBLIN ARCHER`。
pub fn bestiary_label(id: &str) -> String {
    id.split('_')
        .filter(|word| !word.is_empty())
        .map(str::to_ascii_uppercase)
        .collect::<Vec<_>>()
        .join(" ")
}

/// 图鉴面板行：首行进度，随后每个条目一行（未解锁 = `???`），末尾提示关闭键。
pub fn bestiary_panel_lines(profile: &MetaProfile) -> Vec<String> {
    let mut lines = Vec::with_capacity(BESTIARY_IDS.len() + 2);
    lines.push(bestiary_progress(profile));
    for id in BESTIARY_IDS {
        if profile.bestiary.iter().any(|seen| seen == id) {
            let act = profile
                .bestiary_acts
                .get(id)
                .map_or_else(|| "-".to_string(), |act| format!("A{act}"));
            lines.push(format!(
                "{} [{}] {act}",
                bestiary_label(id),
                bestiary_tier(id).tag()
            ));
        } else {
            lines.push("???".to_string());
        }
    }
    // 深层精英词缀速查（8 档，后 3 个为第 6 幕起专属的第二词缀池）。
    lines.push("AFFIXES  (DEEP ELITES ROLL 2 FROM ACT 6)".to_string());
    for (label, detail) in affix_reference() {
        lines.push(format!("{label:<14}{detail}"));
    }
    lines.push("B CLOSE".to_string());
    lines
}

/// 各职业精通进度的短码文案：`MASTERY P2 WA1 R0 MO0 PR3 WL0 SH0`。
///
/// 面板只有一行宽度，用短码；顺序固定为 7 职业，未通关为 0。
pub fn mastery_line(profile: &MetaProfile) -> String {
    let mut parts = Vec::new();
    for class in PlayerClass::ALL {
        parts.push(format!(
            "{} {}",
            class_mastery_short(class),
            class_mastery(profile, class)
        ));
    }
    format!("MASTERY {}", parts.join("  "))
}

/// 职业短码（精通/统计面板用）。
pub fn class_mastery_short(class: PlayerClass) -> &'static str {
    match class {
        PlayerClass::Pyromancer => "P",
        PlayerClass::Warden => "WA",
        PlayerClass::Ranger => "R",
        PlayerClass::Monk => "MO",
        PlayerClass::Priest => "PR",
        PlayerClass::Warlock => "WL",
        PlayerClass::Shade => "SH",
    }
}

/// 图鉴进度文案：`BESTIARY 3/29`。
pub fn bestiary_progress(profile: &MetaProfile) -> String {
    let unlocked = BESTIARY_IDS
        .iter()
        .filter(|id| profile.bestiary.iter().any(|seen| seen == *id))
        .count();
    format!("BESTIARY {unlocked}/{}", BESTIARY_IDS.len())
}

#[cfg(test)]
mod tests {
    #[test]
    fn profile_summary_lists_history_and_counts() {
        use crate::{MetaProfile, RunRecord, profile_summary_text};
        let profile = MetaProfile {
            runs_started: 8,
            runs_cleared: 2,
            kills: 91,
            best_act: 12,
            best_wave: 4,
            embers: 166,
            boss_kills: 2,
            achievements: vec!["boss_slayer".into()],
            cleared_themes: vec!["EMBER".into(), "FROST".into()],
            history: vec![RunRecord {
                act: 12,
                wave: 4,
                kills: 96,
                cleared: false,
                score: 1564,
                class: "shade".into(),
                theme: "EMBER".into(),
                trials: 1,
            }],
            ..Default::default()
        };
        let text = profile_summary_text(&profile);
        assert!(text.starts_with("EMBER ECHO - RUN SUMMARY"));
        assert!(text.contains("RUNS 8   CLEARS 2   KILLS 91"));
        assert!(text.contains("BEST A12-W4   EMBERS 166   BOSSES 2"));
        assert!(text.contains("ACHIEVEMENTS 1/302"));
        assert!(text.contains("THEMES EMBER FROST"));
        assert!(text.contains("1. A12-W4  K96  shade EMBER T1  ENDED  1564"));
        assert!(text.is_ascii(), "分享文案必须 ASCII 可直接粘贴");
        // 空档案也有稳定输出。
        let empty = profile_summary_text(&MetaProfile::default());
        assert!(empty.contains("NO RUNS YET"));
    }

    #[test]
    fn profile_summary_includes_relics_and_daily() {
        use crate::{DailyBest, MetaProfile, SeasonBest, profile_summary_text};
        let mut profile = MetaProfile::default();
        assert!(profile_summary_text(&profile).contains("RELICS 0/2"));
        assert!(profile_summary_text(&profile).contains("DAILY none"));
        profile.relics.push("templar_plate".to_string());
        profile.daily_best.push(DailyBest {
            date: "2026-12-06".to_string(),
            score: 1204,
            cleared: true,
        });
        profile.daily_streak = 3;
        let text = profile_summary_text(&profile);
        assert!(text.contains("RELICS 1/2 (templar_plate)"), "{text}");
        assert!(
            text.contains("DAILY 2026-12-06 1204 (CLEAR)  STREAK 3"),
            "{text}"
        );
        // 赛季记录不影响战绩卡本文（保持 ASCII 简洁）。
        profile.season_best = Some(SeasonBest {
            label: "SEASON 2026-12".to_string(),
            score: 1564,
            cleared: true,
        });
        let _ = profile_summary_text(&profile);
    }

    #[test]
    fn relic_collection_tracks_unique_drops() {
        use crate::{MetaProfile, RELIC_IDS, record_relic, relic_line};
        let mut profile = MetaProfile::default();
        assert_eq!(relic_line(&profile), "RELICS 0/2");
        assert!(record_relic(&mut profile, RELIC_IDS[0]));
        assert!(!record_relic(&mut profile, RELIC_IDS[0]), "重复不重复计");
        assert!(
            !record_relic(&mut profile, "not_a_relic"),
            "非专用遗物不记录"
        );
        assert_eq!(relic_line(&profile), "RELICS 1/2 (templar_plate)");
        assert!(record_relic(&mut profile, RELIC_IDS[1]));
        assert_eq!(
            relic_line(&profile),
            "RELICS 2/2 (templar_plate,weaver_orb)"
        );
    }

    #[test]
    fn bestiary_tier_covers_bosses_elites_and_normals() {
        use crate::{BESTIARY_IDS, BestiaryTier, bestiary_tier};
        assert_eq!(bestiary_tier("wolf"), BestiaryTier::Normal);
        assert_eq!(bestiary_tier("wolf_elite"), BestiaryTier::Elite);
        assert_eq!(bestiary_tier("ember_warlord"), BestiaryTier::Boss);
        assert_eq!(bestiary_tier("ember_sovereign"), BestiaryTier::Boss);
        let bosses = BESTIARY_IDS
            .iter()
            .filter(|id| bestiary_tier(id) == BestiaryTier::Boss)
            .count();
        let elites = BESTIARY_IDS
            .iter()
            .filter(|id| bestiary_tier(id) == BestiaryTier::Elite)
            .count();
        assert_eq!(bosses, 9, "9 个 Boss");
        assert_eq!(elites, 11, "11 个精英");
        assert_eq!(BestiaryTier::Normal.tag(), "N");
        assert_eq!(BestiaryTier::Elite.tag(), "E");
        assert_eq!(BestiaryTier::Boss.tag(), "B");
    }

    #[test]
    fn bestiary_panel_lists_locked_and_unlocked_entries() {
        use crate::{BESTIARY_IDS, MetaProfile, bestiary_label, bestiary_panel_lines};
        assert_eq!(bestiary_label("goblin_archer"), "GOBLIN ARCHER");
        assert_eq!(bestiary_label("wolf"), "WOLF");
        let mut profile = MetaProfile::default();
        let locked = bestiary_panel_lines(&profile);
        // 进度 1 + 条目 28 + AFFIXES 表头 1 + 8 条词缀 + 关闭提示 1。
        assert_eq!(
            locked.len(),
            BESTIARY_IDS.len() + 11,
            "进度 + 条目 + 词缀速查 + 关闭提示"
        );
        assert_eq!(locked[0], "BESTIARY 0/29");
        assert!(
            locked[1..=BESTIARY_IDS.len()]
                .iter()
                .all(|line| line == "???")
        );
        assert_eq!(locked.last().map(String::as_str), Some("B CLOSE"));
        profile.bestiary.push("wolf".to_string());
        let partial = bestiary_panel_lines(&profile);
        assert_eq!(partial[1], "WOLF [N] -", "没有幕次记录时显示 -");
        assert_eq!(partial[0], "BESTIARY 1/29");
        assert_eq!(partial[2], "???");
    }

    #[test]
    fn mastery_line_lists_all_classes_in_fixed_order() {
        use crate::{MetaProfile, RunRecord, mastery_line};
        let record = |class: &str, cleared: bool| RunRecord {
            act: 5,
            wave: 6,
            kills: 20,
            cleared,
            score: 500,
            class: class.to_string(),
            theme: String::new(),
            trials: 0,
        };
        let profile = MetaProfile {
            history: vec![
                record("pyromancer", true),
                record("pyromancer", true),
                record("monk", true),
            ],
            ..Default::default()
        };
        let line = mastery_line(&profile);
        assert!(line.starts_with("MASTERY "), "前缀固定：{line}");
        assert!(line.contains("P 2"), "法师 2 级：{line}");
        assert!(line.contains("MO 1"), "武僧 1 级：{line}");
        assert!(line.contains("WA 0"), "守卫 0 级：{line}");
        assert!(line.contains("WL 0"), "术士 0 级：{line}");
    }

    #[test]
    fn class_mastery_counts_cleared_runs_per_class() {
        use crate::{
            CLASS_MASTERY_MAX, MetaProfile, PlayerClass, RunRecord, class_mastery, mastery_scaled,
        };
        let record = |class: &str, cleared: bool| RunRecord {
            act: 3,
            wave: 6,
            kills: 10,
            cleared,
            score: 100,
            class: class.to_string(),
            theme: String::new(),
            trials: 0,
        };
        let profile = MetaProfile {
            history: vec![
                record("pyromancer", true),
                record("pyromancer", false),
                record("pyromancer", true),
                record("warden", true),
            ],
            ..Default::default()
        };
        assert_eq!(class_mastery(&profile, PlayerClass::Pyromancer), 2);
        assert_eq!(class_mastery(&profile, PlayerClass::Warden), 1);
        assert_eq!(class_mastery(&profile, PlayerClass::Monk), 0);
        assert_eq!(mastery_scaled(16, 4, 0), 16);
        assert_eq!(mastery_scaled(16, 4, 2), 24);
        // 精通等级封顶。
        let many = MetaProfile {
            history: (0..9).map(|_| record("shade", true)).collect(),
            ..Default::default()
        };
        assert_eq!(class_mastery(&many, PlayerClass::Shade), CLASS_MASTERY_MAX);
        assert_eq!(CLASS_MASTERY_MAX, 5, "精通上限为 5 级");
    }

    #[test]
    fn event_flags_are_idempotent() {
        use crate::{MetaProfile, has_event_flag, set_event_flag};
        let mut profile = MetaProfile::default();
        assert!(!has_event_flag(&profile, "vow"));
        assert!(set_event_flag(&mut profile, "vow"), "首次写入返回 true");
        assert!(!set_event_flag(&mut profile, "vow"), "重复写入返回 false");
        assert!(has_event_flag(&profile, "vow"));
        assert_eq!(profile.event_flags.len(), 1);
    }

    #[test]
    fn bestiary_records_only_known_enemies_once() {
        use crate::{BESTIARY_IDS, MetaProfile, bestiary_progress, record_bestiary};
        let mut profile = MetaProfile::default();
        assert_eq!(bestiary_progress(&profile), "BESTIARY 0/29");
        let added = record_bestiary(
            &mut profile,
            &[
                "wolf".to_string(),
                "wolf".to_string(),
                "training_dummy".to_string(),
                "player_pyromancer".to_string(),
            ],
            3,
        );
        assert_eq!(added, 1, "同一敌人只记一次，且忽略非图鉴 id");
        assert_eq!(
            profile.bestiary_acts.get("wolf"),
            Some(&3),
            "记录首次出没幕次"
        );
        assert_eq!(bestiary_progress(&profile), "BESTIARY 1/29");
        let all: Vec<String> = BESTIARY_IDS.iter().map(ToString::to_string).collect();
        let added = record_bestiary(&mut profile, &all, 7);
        assert_eq!(added, BESTIARY_IDS.len() - 1);
        assert_eq!(
            bestiary_progress(&profile),
            format!("BESTIARY {}/{}", BESTIARY_IDS.len(), BESTIARY_IDS.len())
        );
    }

    #[test]
    fn result_export_contains_run_facts() {
        use crate::{ArenaState, BattleStats, MetaProfile, result_export_text};
        let arena = ArenaState {
            act: 12,
            act_count: 12,
            wave: 5,
            cleared: false,
            failed: true,
            theme: "RUIN".to_string(),
            ..ArenaState::default()
        };
        let stats = BattleStats {
            kills: 42,
            damage_to_enemies: 900,
            crits: 3,
            best_chain: 9,
            gold_earned: 120,
            damage_taken: 340,
            events_resolved: 2,
            consumables_used: 1,
            shields_broken: 1,
            elites_killed: 4,
            abyss_spawns_killed: 6,
            boss_kills_run: 1,
            ..BattleStats::default()
        };
        let text = result_export_text(
            &arena,
            &stats,
            "abyss",
            "RUIN",
            2,
            "shade/umbra",
            754,
            &MetaProfile {
                best_act: 20,
                best_wave: 6,
                ..Default::default()
            },
        );
        assert!(text.starts_with("EMBER ECHO - RUN CARD"));
        assert!(text.contains("DEFEATED  A12/12  W5  RUIN ABYSS"));
        assert!(text.contains("KILLS 42"));
        assert!(text.contains("ELITES 4  SPAWNS 6  BOSSES 1  TRIALS 2"));
        assert!(text.contains("DEPTH 7"));
        assert!(text.contains("CLASS shade/umbra  TIME 12:34  ACH 0/302"));
        assert!(text.contains("RUNS 0  CLEARS 0  BOSSES 0  EMBERS 0"));
        assert!(text.contains("BEST A20-W6"));
        assert!(text.is_ascii(), "导出卡应为 ASCII");
    }

    #[test]
    fn run_history_keeps_top_five_by_score() {
        use crate::{MetaProfile, RunRecord, record_run};
        let mut profile = MetaProfile::default();
        for (act, wave, kills) in [
            (3, 6, 20),
            (1, 2, 5),
            (5, 6, 40),
            (4, 3, 15),
            (2, 6, 9),
            (6, 1, 3),
        ] {
            let record = RunRecord {
                act,
                wave,
                kills,
                cleared: false,
                score: RunRecord::score_for(act, wave, kills),
                ..Default::default()
            };
            record_run(&mut profile, record);
        }
        assert_eq!(profile.history.len(), 5, "最多保留 5 局");
        assert_eq!(profile.history[0].score, RunRecord::score_for(6, 1, 3));
        assert!(
            profile
                .history
                .windows(2)
                .all(|pair| pair[0].score >= pair[1].score),
            "历史应按分数降序：{:?}",
            profile.history
        );
        assert_eq!(RunRecord::score_for(4, 3, 15), 445);
        // 旧档案（没有 history 字段）反序列化不报错（`#[serde(default)]` 用默认值补齐）。
        let mut legacy_json = serde_json::to_value(MetaProfile {
            runs_started: 2,
            ..Default::default()
        })
        .expect("serialize");
        if let Some(object) = legacy_json.as_object_mut() {
            object.remove("history");
        }
        let legacy: MetaProfile = serde_json::from_value(legacy_json).expect("legacy");
        assert!(legacy.history.is_empty());
        assert_eq!(legacy.runs_started, 2);
    }
}
