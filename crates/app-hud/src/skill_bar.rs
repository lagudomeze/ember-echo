//! 底部技能栏：18 个技能格（按键/图标/冷却/状态色）与格子状态判定。
//!
//! 只读天赋实例、冷却、行动槽与连击；图标缺失时回退技能名文字。

use bevy::picking::Pickable;
use bevy::picking::hover::Hovered;
use bevy::prelude::*;

use combat::{Mana, Stamina};
use combat_rules::combat::talent_instance::{CooldownRemaining, TalentLevel, TalentList};
use combat_rules::components::ActionGauge;
use resource::PoolView;
use talent::TalentParts;

use app_core::Player;
use app_visuals::VisualAssets;

use crate::widgets::{
    DIM, GOLD, GREEN, HUD_PANEL, ORANGE, SLOT_BORDER, WHITE, label, safe_label, set_text,
};

/// 技能栏格子数（1..9 / 0 / Q / E / R / T / Y / U / I）。
const SKILL_SLOTS: usize = 18;

/// 技能格命中区（鼠标悬停显示说明）。
#[derive(Component, Debug, Clone, Copy)]
pub(crate) struct HudSkillSlot(pub(crate) usize);

/// 技能栏格子的一部分（数字键 / 技能名 / 冷却）。
#[derive(Component)]
pub(crate) struct HudSkillPart {
    slot: usize,
    part: SkillPart,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SkillPart {
    Key,
    Name,
    Cooldown,
}

/// 技能栏格子里的真图标（`ImageNode`；素材缺失时隐藏并回退到 [`SkillPart::Name`] 文字）。
#[derive(Component)]
pub(crate) struct HudSkillIcon(usize);

/// 底部中央：17 个技能格（1..9/0/Q/E/R/T/Y/U/I / 真图标 / 冷却；图标缺失时回退技能名文字）。
pub(crate) fn spawn_skill_bar(root: &mut ChildSpawnerCommands<'_>) {
    root.spawn((
        Node {
            position_type: PositionType::Absolute,
            bottom: Val::Px(14.0),
            width: Val::Percent(100.0),
            justify_content: JustifyContent::Center,
            column_gap: Val::Px(8.0),
            ..default()
        },
        Name::new("hud_skill_bar"),
        crate::widgets::pointer_blocker(),
    ))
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

/// 技能栏键位行（单一来源，供引导/暂停等文案复用）：`1-9 / 0 / Q E R T Y U I O`。
///
/// 槽位数随 [`SKILL_SLOTS`] 变化；10 格方案落地后自动只返回 `1-9 / 0`。
pub(crate) fn skill_keys_line() -> String {
    let mut line = String::from("1-9 / 0");
    if SKILL_SLOTS > 10 {
        let letters: Vec<String> = (10..SKILL_SLOTS).map(skill_key_label).collect();
        line.push_str(" / ");
        line.push_str(&letters.join(" "));
    }
    line
}

/// 技能栏里的一个槽位节点：父节点带 `HudSkillPart`，图标子节点带 `HudSkillIcon`。
pub(crate) type SkillSlotNodes<'w, 's> = Query<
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
pub(crate) struct SkillSlotData {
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
pub(crate) fn update_skill_bar(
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

#[cfg(test)]
mod tests {
    use super::*;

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
    fn skill_short_label_truncates_long_ids() {
        assert_eq!(skill_short_label("spark"), "spark");
        assert_eq!(skill_short_label("shadow_slash"), "shadow_s.");
        assert_eq!(skill_short_label("throwing_fan"), "throwing.");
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
    fn skill_keys_line_matches_slot_labels() {
        let line = skill_keys_line();
        assert!(
            line.starts_with("1-9 / 0"),
            "键位行应以 1-9 / 0 开头，实际 {line}"
        );
        for slot in 10..SKILL_SLOTS {
            let label = skill_key_label(slot);
            assert!(
                line.contains(&label),
                "第 {slot} 格按键 {label} 不在键位行里：{line}"
            );
        }
        if SKILL_SLOTS >= 18 {
            assert!(
                line.contains('O'),
                "18 格方案不能漏 O 键（旧文案的 bug）：{line}"
            );
        }
    }
}
