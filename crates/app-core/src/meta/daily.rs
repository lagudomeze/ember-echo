//! 每日/赛季挑战的档案类型与日期/种子纯函数。

use bevy::prelude::*;
use serde::{Deserialize, Serialize};

use super::profile::MetaProfile;

/// 每日挑战最佳成绩（按日期保留最近 7 天）。
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct DailyBest {
    /// UTC 日期 `YYYY-MM-DD`。
    pub date: String,
    /// 当日最佳分数。
    pub score: u32,
    /// 当日是否通关。
    pub cleared: bool,
}

impl DailyBest {
    /// 记录一次每日成绩：同日期取更高分，保留最近 7 天，返回是否有更新。
    pub fn upsert(entries: &mut Vec<Self>, entry: Self) -> bool {
        if let Some(existing) = entries.iter_mut().find(|slot| slot.date == entry.date) {
            if entry.score <= existing.score {
                return false;
            }
            *existing = entry;
            return true;
        }
        entries.push(entry);
        entries.sort_by(|left, right| right.date.cmp(&left.date));
        entries.truncate(7);
        true
    }
}

/// 每日挑战连续天数：今天已算过则不变，昨天打过则 +1，断档重置为 1。
///
/// 返回 `(新连续天数, 新的最后游玩日)`；`last_days = None` 视为首次。
pub fn update_daily_streak(streak: u32, last_days: Option<i64>, today: i64) -> (u32, i64) {
    match last_days {
        Some(last) if last == today => (streak.max(1), today),
        Some(last) if last == today - 1 => (streak.saturating_add(1), today),
        _ => (1, today),
    }
}

/// 连续天数 HUD 文案：`DAILY ... STREAK 3`。
pub fn daily_streak_label(streak: u32) -> String {
    format!("STREAK {streak}")
}

/// 档案面板的每日挑战后缀：`DAILY 2026-12-06 1200 (CLEAR) STREAK 3`（无记录返回 `None`）。
pub fn daily_panel_suffix(profile: &MetaProfile) -> Option<String> {
    let best = profile.daily_best.first();
    let streak = profile.daily_streak;
    match (best, streak) {
        (None, 0) => None,
        (None, streak) => Some(format!("STREAK {streak}")),
        (Some(best), 0) => Some(format!(
            "DAILY {} {} ({})",
            best.date,
            best.score,
            if best.cleared { "CLEAR" } else { "ENDED" }
        )),
        (Some(best), streak) => Some(format!(
            "DAILY {} {} ({})  STREAK {streak}",
            best.date,
            best.score,
            if best.cleared { "CLEAR" } else { "ENDED" }
        )),
    }
}

/// 赛季挑战最佳成绩（单条：当前赛季即最新赛季）。
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct SeasonBest {
    /// 赛季标签 `SEASON 2026-12`。
    pub label: String,
    /// 本季最佳分数。
    pub score: u32,
    /// 是否通关。
    pub cleared: bool,
}

impl SeasonBest {
    /// 记录赛季成绩：不同赛季覆盖（只留最新赛季），同赛季取更高分。
    pub fn upsert(slot: &mut Option<Self>, entry: Self) -> bool {
        match slot {
            Some(existing) if existing.label == entry.label => {
                if entry.score <= existing.score {
                    return false;
                }
                *slot = Some(entry);
                true
            }
            _ => {
                *slot = Some(entry);
                true
            }
        }
    }
}

/// 档案里的每日最佳文案行（无记录返回 `None`）。
pub fn daily_best_line(profile: &MetaProfile) -> Option<String> {
    let best = profile.daily_best.first()?;
    let mark = if best.cleared { "CLEAR" } else { "ENDED" };
    Some(format!(
        "DAILY BEST {}  {}  ({mark})",
        best.date, best.score
    ))
}

/// 每日挑战：按 UTC 日期派生的地图种子（`--daily`）。
#[derive(Resource, Debug, Clone)]
pub struct DailyRun {
    /// 面板文案：`DAILY 2026-12-07`。
    pub label: String,
    /// 距 1970-01-01 的 UTC 天数（连续天数用）。
    pub days: i64,
    /// 地图/词条种子。
    pub seed: u32,
    /// 当日强制词条 id。
    pub challenge: String,
}

/// 每日挑战可选词条池（与 `data/challenges/` 一一对应）。
pub const DAILY_CHALLENGE_POOL: [&str; 7] = [
    "blood_pact",
    "elite_hunt",
    "frenzy",
    "glass_cannon",
    "iron_hide",
    "potion_ban",
    "swarm",
];

/// 赛季挑战（`--season`）：按年月派生地图种子 + 2 个固定词条组合。
#[derive(Resource, Debug, Clone)]
pub struct SeasonRun {
    /// 面板文案：`SEASON 2026-12`。
    pub label: String,
    /// 地图种子。
    pub seed: u32,
    /// 本季固定词条（2 个）。
    pub challenges: Vec<String>,
}

/// 由年月（`year * 12 + month0`）生成赛季种子。
pub fn season_seed(year_month: u32) -> u32 {
    let mut hash: u64 = 0x9e37_79b9_7f4a_7c15;
    hash ^= u64::from(year_month);
    hash = hash.wrapping_mul(0xbf58_476d_1ce4_e5b9);
    (hash >> 32) as u32
}

/// 由年月挑 2 个不同的赛季词条（7 选 2，稳定）。
pub fn season_combo(year_month: u32) -> [&'static str; 2] {
    let seed = season_seed(year_month);
    let len = DAILY_CHALLENGE_POOL.len();
    let first = seed as usize % len;
    let second = (first + 1 + (seed as usize / len) % (len - 1)) % len;
    [DAILY_CHALLENGE_POOL[first], DAILY_CHALLENGE_POOL[second]]
}

/// 赛季标签：`SEASON 2026-12`。
pub fn season_label(year_month: u32) -> String {
    format!("SEASON {:04}-{:02}", year_month / 12, year_month % 12 + 1)
}

/// 构造赛季资源。
pub fn season_run(year_month: u32) -> SeasonRun {
    SeasonRun {
        label: season_label(year_month),
        seed: season_seed(year_month),
        challenges: season_combo(year_month)
            .iter()
            .map(|challenge| (*challenge).to_string())
            .collect(),
    }
}

/// 由"距 1970-01-01 的天数"生成每日种子（稳定、可跨机复现）。
pub fn daily_seed(unix_days: i64) -> u32 {
    // FNV-1a 风格混合，保证相邻日期种子差异大（地图布局不同）。
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    let mut value = unix_days.unsigned_abs();
    if unix_days < 0 {
        value = value.wrapping_mul(31);
    }
    for byte in value.to_le_bytes() {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    (hash >> 32) as u32
}

/// 由天数生成 `(年, 月, 日)`（Howard Hinnant 的 civil-from-days）。
pub fn daily_date_parts(unix_days: i64) -> (i64, u32, u32) {
    let z = unix_days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    (
        y,
        u32::try_from(m).unwrap_or(1),
        u32::try_from(d).unwrap_or(1),
    )
}

/// 由天数生成 `YYYY-MM-DD`。
pub fn daily_date_label(unix_days: i64) -> String {
    let (y, m, d) = daily_date_parts(unix_days);
    format!("{y:04}-{m:02}-{d:02}")
}

/// 由天数得到"年月序号"（`year * 12 + month0`），用于赛季种子。
pub fn season_year_month(unix_days: i64) -> u32 {
    let (year, month, _) = daily_date_parts(unix_days);
    let year = u32::try_from(year.max(0)).unwrap_or(0);
    year * 12 + month.saturating_sub(1)
}

/// 由种子挑当日挑战词条（7 选 1，稳定）。
pub fn daily_challenge(seed: u32) -> &'static str {
    DAILY_CHALLENGE_POOL[seed as usize % DAILY_CHALLENGE_POOL.len()]
}

/// 构造每日挑战资源；`unix_days` 为距 1970-01-01 的天数（UTC）。
pub fn daily_run(unix_days: i64) -> DailyRun {
    let seed = daily_seed(unix_days);
    DailyRun {
        label: format!("DAILY {}", daily_date_label(unix_days)),
        days: unix_days,
        seed,
        challenge: daily_challenge(seed).to_string(),
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn season_best_upsert_keeps_top_score_per_season() {
        use crate::{MetaProfile, SeasonBest};
        let mut slot = None;
        assert!(SeasonBest::upsert(
            &mut slot,
            SeasonBest {
                label: "SEASON 2026-12".to_string(),
                score: 800,
                cleared: false,
            }
        ));
        assert!(!SeasonBest::upsert(
            &mut slot,
            SeasonBest {
                label: "SEASON 2026-12".to_string(),
                score: 500,
                cleared: true,
            }
        ));
        assert!(SeasonBest::upsert(
            &mut slot,
            SeasonBest {
                label: "SEASON 2026-12".to_string(),
                score: 1200,
                cleared: true,
            }
        ));
        assert_eq!(slot.as_ref().map(|best| best.score), Some(1200));
        // 新赛季覆盖旧赛季记录。
        assert!(SeasonBest::upsert(
            &mut slot,
            SeasonBest {
                label: "SEASON 2027-01".to_string(),
                score: 200,
                cleared: false,
            }
        ));
        assert_eq!(
            slot.as_ref().map(|best| best.label.as_str()),
            Some("SEASON 2027-01")
        );
        let profile = MetaProfile {
            season_best: slot,
            ..Default::default()
        };
        let best = profile.season_best.expect("有赛季记录");
        assert_eq!(best.score, 200);
    }

    #[test]
    fn season_combo_picks_two_distinct_challenges() {
        use crate::{DAILY_CHALLENGE_POOL, season_combo, season_label, season_run, season_seed};
        // 同月稳定、相邻月不同种子。
        assert_eq!(season_seed(2026 * 12 + 11), season_seed(2026 * 12 + 11));
        assert_ne!(season_seed(2026 * 12 + 11), season_seed(2026 * 12));
        for month in 0..24 {
            let combo = season_combo(2026 * 12 + month);
            assert_ne!(combo[0], combo[1], "赛季两词条必须不同：{combo:?}");
            assert!(DAILY_CHALLENGE_POOL.contains(&combo[0]));
            assert!(DAILY_CHALLENGE_POOL.contains(&combo[1]));
        }
        assert_eq!(season_label(2026 * 12 + 11), "SEASON 2026-12");
        assert_eq!(season_label(2026 * 12), "SEASON 2026-01");
        let run = season_run(2026 * 12 + 11);
        assert_eq!(run.challenges.len(), 2);
        assert_eq!(run.seed, season_seed(2026 * 12 + 11));
    }

    #[test]
    fn daily_panel_suffix_shows_best_and_streak() {
        use crate::{DailyBest, MetaProfile, daily_panel_suffix};
        assert!(!daily_panel_suffix(&MetaProfile::default()).is_some());
        let mut profile = MetaProfile {
            daily_streak: 3,
            ..Default::default()
        };
        assert_eq!(
            daily_panel_suffix(&profile).as_deref(),
            Some("STREAK 3"),
            "只有 streak 时只显示 streak"
        );
        profile.daily_best.push(DailyBest {
            date: "2026-12-06".to_string(),
            score: 1200,
            cleared: true,
        });
        assert_eq!(
            daily_panel_suffix(&profile).as_deref(),
            Some("DAILY 2026-12-06 1200 (CLEAR)  STREAK 3")
        );
        profile.daily_streak = 0;
        assert_eq!(
            daily_panel_suffix(&profile).as_deref(),
            Some("DAILY 2026-12-06 1200 (CLEAR)")
        );
    }

    #[test]
    fn daily_streak_counts_consecutive_days() {
        use crate::{daily_streak_label, update_daily_streak};
        assert_eq!(update_daily_streak(0, None, 100), (1, 100), "首次");
        assert_eq!(
            update_daily_streak(1, Some(100), 100),
            (1, 100),
            "同日不重复"
        );
        assert_eq!(
            update_daily_streak(1, Some(100), 101),
            (2, 101),
            "连续第二天"
        );
        assert_eq!(update_daily_streak(5, Some(100), 102), (1, 102), "断档重置");
        assert_eq!(update_daily_streak(9, Some(1), 900), (1, 900), "断很久重置");
        assert_eq!(daily_streak_label(7), "STREAK 7");
    }

    #[test]
    fn daily_best_upsert_keeps_top_score_per_day() {
        use crate::{DailyBest, daily_best_line};
        let mut entries: Vec<DailyBest> = Vec::new();
        assert!(DailyBest::upsert(
            &mut entries,
            DailyBest {
                date: "2026-12-06".to_string(),
                score: 900,
                cleared: true,
            }
        ));
        // 同日更低分不覆盖。
        assert!(!DailyBest::upsert(
            &mut entries,
            DailyBest {
                date: "2026-12-06".to_string(),
                score: 500,
                cleared: false,
            }
        ));
        // 同日更高分覆盖。
        assert!(DailyBest::upsert(
            &mut entries,
            DailyBest {
                date: "2026-12-06".to_string(),
                score: 1200,
                cleared: true,
            }
        ));
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].score, 1200);
        // 最多保留 7 天。
        for day in 1..=9 {
            DailyBest::upsert(
                &mut entries,
                DailyBest {
                    date: format!("2026-11-{day:02}"),
                    score: day as u32 * 100,
                    cleared: false,
                },
            );
        }
        assert_eq!(entries.len(), 7, "只保留最近 7 天");
        let profile = crate::MetaProfile {
            daily_best: entries,
            ..Default::default()
        };
        let line = daily_best_line(&profile).expect("有记录");
        assert!(line.starts_with("DAILY BEST 2026-12-06  1200"), "{line}");
        assert!(!daily_best_line(&crate::MetaProfile::default()).is_some());
    }

    #[test]
    fn daily_run_is_stable_and_date_labelled() {
        use crate::{
            DAILY_CHALLENGE_POOL, daily_challenge, daily_date_label, daily_run, daily_seed,
        };
        assert_eq!(daily_date_label(0), "1970-01-01");
        assert_eq!(daily_date_label(20_454), "2026-01-01");
        assert_eq!(daily_date_label(20_651), "2026-07-17");
        assert_eq!(crate::season_year_month(20_454), 2026 * 12, "2026-01");
        assert_eq!(crate::season_year_month(20_651), 2026 * 12 + 6, "2026-07");
        // 同日同种子、相邻日不同种子。
        assert_eq!(daily_seed(20_454), daily_seed(20_454));
        assert_ne!(daily_seed(20_454), daily_seed(20_455));
        let run = daily_run(20_454);
        assert_eq!(run.label, "DAILY 2026-01-01");
        assert!(DAILY_CHALLENGE_POOL.contains(&run.challenge.as_str()));
        assert_eq!(daily_challenge(run.seed).len(), run.challenge.len());
        // 7 个种子覆盖整个池（不重复抽样）。
        let mut seen: Vec<&str> = (0..7)
            .map(|offset| daily_challenge(run.seed.wrapping_add(offset)))
            .collect();
        seen.sort_unstable();
        seen.dedup();
        assert_eq!(seen.len(), 7, "池里 7 个词条都应可被选中");
    }
}
