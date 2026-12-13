//! 左上状态面板：HP/MP 条（含掉血残影）、行动槽、状态效果与数值文本。
//!
//! 只读生命/法力/行动槽与效果资源；资源缺失时静默跳过，不写玩法状态。

use bevy::prelude::*;
use bevy::time::Fixed;

use combat::time::ExpiresAt;
use combat::{Health, Mana};
use combat_rules::components::ActionGauge;
use combat_rules::effects::{Effects, Frozen};
use content_data::loaders::effect_loader::EffectAsset;
use resource::PoolView;

use app_core::{MetaState, Player};

use crate::HudAnim;
use crate::counters::HudClassTitle;
use crate::targeting::HudTargetText;
use crate::widgets::{
    BAR_BG, DIM, GOLD, GREEN, HP_COLOR, HUD_PANEL, MP_COLOR, PANEL_BORDER, WHITE, label, set_text,
};

#[derive(Component)]
pub(crate) struct HudHpFill;

#[derive(Component)]
pub(crate) struct HudMpFill;

#[derive(Component)]
pub(crate) struct HudGaugeFill;

#[derive(Component)]
pub(crate) struct HudGaugeLabel;

/// HP 掉血残影条（比真实血条滞后落下，让掉血量可见）。
#[derive(Component)]
pub(crate) struct HudHpGhost;

/// 状态效果行（玩家身上的 buff/debuff 名称 + 剩余时间）。
#[derive(Component)]
pub(crate) struct HudStatusText;

#[derive(Component)]
pub(crate) struct HudVitalsText;

/// 左上：玩家 HP/MP 条 + 数值。
pub(crate) fn spawn_status_panel(root: &mut ChildSpawnerCommands<'_>) {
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
        // 目标行：Tab 选中的敌人名字/射程/护甲（没有选中时 `NO TARGET`）。
        panel.spawn((
            label(12.0, Color::srgba(0.78, 0.86, 0.95, 0.55), "NO TARGET"),
            HudTargetText,
        ));
    });
}

/// HP / MP 填充条（用可选标记区分是哪一条，避免两套查询）。
///
/// 残影条（`HudHpGhost`）用 `Without` 互斥，避免同系统两个 `&mut Node` 查询冲突。
pub(crate) type VitalFills<'w, 's> = Query<
    'w,
    's,
    (
        &'static mut Node,
        Option<&'static HudHpFill>,
        Option<&'static HudMpFill>,
    ),
    (Or<(With<HudHpFill>, With<HudMpFill>)>, Without<HudHpGhost>),
>;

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

pub(crate) fn update_vitals(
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
pub(crate) fn update_status_effects(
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
pub(crate) fn update_action_gauge(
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn percent_clamps() {
        assert_eq!(percent(30, 60), 50.0);
        assert_eq!(percent(-5, 60), 0.0);
        assert_eq!(percent(90, 60), 100.0);
        assert_eq!(percent(1, 0), 0.0);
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
    fn ready_pulse_fires_on_rising_edge_only() {
        let (was, pulse) = ready_pulse_after(false, true, 0.0, 0.016);
        assert!(was && (pulse - 1.0).abs() < 1e-6, "刚蓄满应触发满脉冲");
        let (was, pulse) = ready_pulse_after(true, true, 1.0, 0.1);
        assert!(was && pulse < 1.0, "保持蓄满时脉冲应衰减");
        let (_, pulse) = ready_pulse_after(true, false, 0.0, 0.016);
        assert_eq!(pulse, 0.0, "掉出蓄满状态不触发");
    }
}
