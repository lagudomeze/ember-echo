//! 结算横幅：CLEAR / DEFEATED、评级、本局统计、战利品/用时/历史对比与史书开关。
//!
//! 只读战局、统计、计时与 meta；失败也给一个可读的收尾。

use bevy::prelude::*;

use combat::Health;
use resource::PoolView;

use app_core::{ArenaState, MetaState, Player};

use crate::StoryShowcase;
use crate::widgets::{GOLD, HUD_PANEL, WHITE, label, set_text};

#[derive(Component)]
pub(crate) struct HudResultRoot;

#[derive(Component)]
pub(crate) struct HudResultText;

/// 结算评级（S/A/B/C）。
#[derive(Component)]
pub(crate) struct HudRankText;

/// 结算统计行（CLEAR/DEFEATED 下方）。
#[derive(Component)]
pub(crate) struct HudResultStats;

/// 结算明细行：0 = 击杀/金币/连击，1 = 战利品/用时，2 = 评级进度提示。
#[derive(Component, Debug, Clone, Copy)]
pub(crate) struct HudResultDetail(usize);

/// 结算页的史书文本（默认显示；本局结束后才填充）。
#[derive(Component)]
pub(crate) struct HudStoryText;

/// 屏幕中央：CLEAR / DEFEATED（默认隐藏）。
pub(crate) fn spawn_result_banner(root: &mut ChildSpawnerCommands<'_>) {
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
        crate::widgets::pointer_blocker(),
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

/// 结算页史书刷新：本局已结束且史书开关打开（窗口版默认开启）时，把 `StoryLedger::chronicle_ascii()` 写进面板。
///
/// `StoryShowcase(false)` 或无账本时保持空白，保留测试按需关闭的路径（无头版不插该资源）。
pub(crate) fn update_result_story(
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
pub(crate) fn update_result_banner(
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

#[cfg(test)]
mod tests {
    use super::*;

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
        assert_eq!(run(false, true, true), "", "开关关闭不显示");
        assert_eq!(run(true, false, true), "", "未结束不显示");
        let shown = run(true, true, true);
        assert!(shown.starts_with("THIS RUN"), "开启且结束应显示：{shown:?}");
        assert!(shown.contains("brought down 1 enemies"), "{shown:?}");
        assert_eq!(run(true, true, false), "", "无账本不显示");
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
    fn result_stats_text_summarizes_a_run() {
        assert_eq!(
            result_stats_text(67, 24, 1, 16, 3, 0, 0),
            "DMG 67   MAX HIT 24   CRITS 1   CASTS 16   BEST CHAIN x3"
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
}
