//! 波次/连击/敌方蓄力/低血危险边框/"轮到你"等战斗提示。
//!
//! 只读战局、施法、生命与时间；不写玩法状态。

use bevy::prelude::*;
use bevy::text::FontSize;
use bevy::time::Fixed;

use combat::Health;
use combat::time::DecisionSlot;
use combat_rules::action::ActionOf;
use combat_rules::combat::cast::{CastPhase, CastState};
use combat_rules::components::{ActionGauge, Faction};
use resource::PoolView;
use talent::TalentParts;

use app_core::{ArenaState, Player};

use crate::HudAnim;
use crate::widgets::{GOLD, ORANGE, label, set_text};

#[derive(Component)]
pub(crate) struct HudWaveText;

/// 顶部中央：波次指示。
pub(crate) fn spawn_wave_banner(root: &mut ChildSpawnerCommands<'_>) {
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

/// 换波脉冲的衰减速度（每秒）。
pub const WAVE_PULSE_DECAY: f32 = 1.6;

/// 换波时波次文字的颜色（纯函数）：脉冲期间闪金白，之后回到金色。
pub fn wave_text_color(pulse: f32) -> Color {
    let flash = 1.0 + 0.2 * (pulse * 20.0).sin().max(0.0) * pulse;
    Color::srgb(flash.min(1.0), (0.78 + 0.18 * pulse).min(1.0), 0.32)
}

pub(crate) fn update_wave_text(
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

/// 连击计数（右侧，`CHAIN xN`）。
#[derive(Component)]
pub(crate) struct HudChainRoot;

#[derive(Component)]
pub(crate) struct HudChainText;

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

/// 右侧中段：连击计数（`CHAIN x3`，无连击时隐藏）。
pub(crate) fn spawn_chain(root: &mut ChildSpawnerCommands<'_>) {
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

/// 连击计数：≥2 才显示；每次增加弹一下（右侧 `CHAIN xN`）。
pub(crate) fn update_chain(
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

/// 敌方蓄力汇总提示（屏幕顶部中央）。
#[derive(Component)]
pub(crate) struct HudEnemyCastingText;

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
pub(crate) fn update_enemy_casting(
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

/// 顶部中央（波次下方）：敌方蓄力汇总提示（无敌人蓄力时隐藏）。
pub(crate) fn spawn_enemy_casting(root: &mut ChildSpawnerCommands<'_>) {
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

/// 一条施法的目标分类（决定行尾标签与排序优先级）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CastTargetKind {
    /// 打玩家本人。
    You,
    /// 打友军（同阵营但不是玩家）。
    Ally,
    /// 空地或其它单位。
    Tile,
}

impl CastTargetKind {
    /// 排序优先级：越小越靠前（玩家 → 友军 → 空地）。
    fn priority(self) -> u8 {
        match self {
            CastTargetKind::You => 0,
            CastTargetKind::Ally => 1,
            CastTargetKind::Tile => 2,
        }
    }
}

/// 一条敌方施法：顶栏列表里一行的输入（纯数据，便于纯函数排序/测试）。
#[derive(Debug, Clone, PartialEq)]
pub struct EnemyCast {
    /// 敌人显示名（ASCII）。
    pub name: String,
    /// 技能显示名（ASCII）。
    pub skill: String,
    /// 前摇剩余秒数。
    pub remaining: f32,
    /// 这次施法打谁（`YOU` / `ALLY` / `TILE`）。
    pub target: CastTargetKind,
}

/// 顶栏施法列表最多显示几行（再多就折成 `+N MORE`）。
pub const CAST_LIST_ROWS: usize = 3;

/// 剩余秒数文案（纯函数）：保留 1 位小数；不足 0.1s 显示 `<0.1s`。
pub fn format_cast_secs(remaining: f32) -> String {
    if !remaining.is_finite() || remaining < 0.1 {
        "<0.1s".to_string()
    } else {
        format!("{remaining:.1}s")
    }
}

/// 单行施法文案（纯函数）：`EMBER ACOLYTE  FIREBALL  1.2s  -> YOU`。
///
/// 目标分三类：`YOU`（打玩家本人）、`ALLY`（打友军）、`TILE`（空地/其它）。
/// 箭头用 ASCII `->`，默认字体没有 `→` 字形。
pub fn enemy_cast_line(cast: &EnemyCast) -> String {
    let target = match cast.target {
        CastTargetKind::You => "YOU",
        CastTargetKind::Ally => "ALLY",
        CastTargetKind::Tile => "TILE",
    };
    format!(
        "{}  {}  {}  -> {target}",
        cast.name,
        cast.skill,
        format_cast_secs(cast.remaining)
    )
}

/// 顶栏施法列表文案（纯函数）：瞄准玩家的优先 → 友军次之 → 剩余时间升序 → 最多
/// [`CAST_LIST_ROWS`] 行，超出部分折成 `+N MORE`；空列表返回空串（调用方据此隐藏节点）。
pub fn enemy_cast_list_text(casts: &mut [EnemyCast]) -> String {
    // 稳定排序：同样的优先级/剩余秒保持查询顺序，文本不来回跳。
    casts.sort_by(|a, b| {
        a.target
            .priority()
            .cmp(&b.target.priority())
            .then_with(|| a.remaining.total_cmp(&b.remaining))
    });
    let mut lines: Vec<String> = casts
        .iter()
        .take(CAST_LIST_ROWS)
        .map(enemy_cast_line)
        .collect();
    let extra = casts.len().saturating_sub(CAST_LIST_ROWS);
    if extra > 0 {
        lines.push(format!("+{extra} MORE"));
    }
    lines.join("\n")
}

/// 顶部中央施法列表（最多 3 行 + `+N MORE`，无施法时隐藏）。
#[derive(Component)]
pub(crate) struct HudCastListRoot;

#[derive(Component)]
pub(crate) struct HudCastListText;

/// 顶部施法列表：换行的一整块文本，比逐行节点少一半装配代码。
pub(crate) fn spawn_cast_list(root: &mut ChildSpawnerCommands<'_>) {
    // 位置：波次（14px）→ 蓄力计数（40px）→ Boss 条（38px 起，名字 16px + 血条 14px
    // 约到 73px）。列表放 78px 起，三者都不压；无施法时 display:none 不占位。
    root.spawn((
        Node {
            position_type: PositionType::Absolute,
            top: Val::Px(78.0),
            width: Val::Percent(100.0),
            justify_content: JustifyContent::Center,
            display: Display::None,
            ..default()
        },
        HudCastListRoot,
    ))
    .with_children(|wrap| {
        wrap.spawn((label(13.0, ORANGE, ""), HudCastListText));
    });
}

/// 顶栏施法列表刷新：谁在放什么、还有多久、打谁（最多 3 行）。
pub(crate) fn update_cast_list(
    time: Res<Time<Fixed>>,
    casts: Query<(&ActionOf, &CastState)>,
    factions: Query<&Faction>,
    names: Query<&Name>,
    talents: Query<TalentParts>,
    players: Query<Entity, With<Player>>,
    mut roots: Query<&mut Node, With<HudCastListRoot>>,
    mut texts: Query<&mut Text, With<HudCastListText>>,
) {
    let now = time.elapsed();
    let player = players.single().ok();
    let mut rows: Vec<EnemyCast> = Vec::new();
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
        // 没有名字就无法回答"谁"，这一行没有价值。
        let Ok(name) = names.get(action_of.0) else {
            continue;
        };
        let skill = cast
            .talent
            .and_then(|talent| talents.get(talent).ok())
            .map_or_else(
                || "?".to_string(),
                |parts| app_core::display::display_talent(parts.name(), parts.id()),
            );
        let target = cast.target.map_or(CastTargetKind::Tile, |target| {
            if player == Some(target) {
                CastTargetKind::You
            } else if factions
                .get(target)
                .is_ok_and(|faction| *faction == Faction::Player)
            {
                CastTargetKind::Ally
            } else {
                CastTargetKind::Tile
            }
        });
        rows.push(EnemyCast {
            name: app_core::display::display_name(name.as_str()),
            skill,
            remaining: cast
                .started_at
                .saturating_add(cast.windup)
                .saturating_sub(now)
                .as_secs_f32(),
            target,
        });
    }
    let value = enemy_cast_list_text(&mut rows);
    for mut root in &mut roots {
        let display = if value.is_empty() {
            Display::None
        } else {
            Display::Flex
        };
        if root.display != display {
            root.display = display;
        }
    }
    for mut text in &mut texts {
        set_text(&mut text, &value);
    }
}

/// 低血量危险边框（全屏覆盖，红边脉动）。
#[derive(Component)]
pub(crate) struct HudDangerOverlay;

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

/// 全屏危险边框：低血量时红色边缘脉动（vignette 的廉价近似，纯 UI 覆盖）。
pub(crate) fn spawn_danger_overlay(root: &mut ChildSpawnerCommands<'_>) {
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

/// 低血量危险边框：按玩家 HP 比例渲染红色边缘（只读生命池）。
pub(crate) fn update_danger_overlay(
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

/// "轮到你"提示（槽空暂停时出现，靠近技能栏）。
#[derive(Component)]
pub(crate) struct HudYourTurnRoot;

#[derive(Component)]
pub(crate) struct HudYourTurnText;

/// "轮到你"判定（纯函数）：逻辑时间暂停 + 玩家决策槽为空 + 行动槽已满。
pub fn your_turn_visible(paused: bool, slot_empty: bool, gauge_ready: bool) -> bool {
    paused && slot_empty && gauge_ready
}

/// "轮到你"的呼吸透明度（纯函数）：2.2Hz 呼吸，范围 0.45..1.0。
pub fn your_turn_alpha(clock: f32) -> f32 {
    let breath = (clock * 2.2 * std::f32::consts::TAU).sin() * 0.5 + 0.5;
    0.45 + 0.55 * breath
}

/// 技能栏上方：`YOUR TURN`（槽空暂停 + 行动槽蓄满 = 轮到你决策）。
pub(crate) fn spawn_your_turn(root: &mut ChildSpawnerCommands<'_>) {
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

/// 槽空暂停时在技能栏上方提示"轮到你"（半即时节奏的决策点）。
pub(crate) fn update_your_turn(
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

#[cfg(test)]
mod tests {
    use super::*;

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
    fn cast_line_names_skill_target_and_remaining() {
        let cast = EnemyCast {
            name: "EMBER ACOLYTE".to_string(),
            skill: "FIREBALL".to_string(),
            remaining: 1.24,
            target: CastTargetKind::You,
        };
        assert_eq!(
            enemy_cast_line(&cast),
            "EMBER ACOLYTE  FIREBALL  1.2s  -> YOU"
        );
        // 打友军：ALLY；打空地/敌对单位：TILE；不足 0.1s 也不显示 0.0s。
        let ally = EnemyCast {
            target: CastTargetKind::Ally,
            ..cast.clone()
        };
        assert_eq!(
            enemy_cast_line(&ally),
            "EMBER ACOLYTE  FIREBALL  1.2s  -> ALLY"
        );
        let ground = EnemyCast {
            target: CastTargetKind::Tile,
            remaining: 0.04,
            ..cast
        };
        assert_eq!(
            enemy_cast_line(&ground),
            "EMBER ACOLYTE  FIREBALL  <0.1s  -> TILE"
        );
    }

    #[test]
    fn cast_list_targets_player_first_then_soonest_and_truncates() {
        let make = |name: &str, remaining: f32, target: CastTargetKind| EnemyCast {
            name: name.to_string(),
            skill: "SHOT".to_string(),
            remaining,
            target,
        };
        let mut casts = vec![
            make("A", 0.4, CastTargetKind::Tile),
            make("B", 2.0, CastTargetKind::You),
            make("C", 0.9, CastTargetKind::You),
            make("D", 0.2, CastTargetKind::Ally),
            make("E", 3.0, CastTargetKind::Tile),
        ];
        let text = enemy_cast_list_text(&mut casts);
        assert_eq!(
            text, "C  SHOT  0.9s  -> YOU\nB  SHOT  2.0s  -> YOU\nD  SHOT  0.2s  -> ALLY\n+2 MORE",
            "玩家优先 → 友军次之 → 剩余升序 → 3 行截断 + MORE"
        );
        assert!(
            enemy_cast_list_text(&mut []).is_empty(),
            "没有施法时列表应为空（隐藏节点）"
        );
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
}
