//! 幕间与波间面板：随机事件、meta 商店、波间商店与金币计数。
//!
//! 只读 `EventOffer` / `MetaShopOffer` / `ShopOffer` 与背包资源；缺资源时隐藏或显示默认值。

use bevy::prelude::*;

use app_core::{
    EventOffer, Gold, MetaShopItem, MetaShopOffer, MetaState, Potions, ShopItem, ShopOffer,
};

use crate::widgets::{GOLD, HUD_PANEL, WHITE, label, set_text};

#[cfg(test)]
use crate::counters::meta_line;

/// 幕间随机事件（默认隐藏）。
#[derive(Component)]
pub(crate) struct HudEventRoot;

#[derive(Component)]
pub(crate) struct HudEventTitle;

#[derive(Component, Debug, Clone, Copy)]
pub(crate) struct HudEventLine(usize);

/// 屏幕中央：幕间随机事件面板（默认隐藏）。
pub(crate) fn spawn_event_panel(root: &mut ChildSpawnerCommands<'_>) {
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
        crate::widgets::pointer_blocker(),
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
pub(crate) fn update_event_panel(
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

/// 幕间 meta 商店（默认隐藏）。
#[derive(Component)]
pub(crate) struct HudMetaShopRoot;

#[derive(Component)]
pub(crate) struct HudMetaShopTitle;

#[derive(Component, Debug, Clone, Copy)]
pub(crate) struct HudMetaShopLine(usize);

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

/// 屏幕中央：幕间 meta 商店面板（默认隐藏）。
pub(crate) fn spawn_meta_shop_panel(root: &mut ChildSpawnerCommands<'_>) {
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
        crate::widgets::pointer_blocker(),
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
pub(crate) fn update_meta_shop_panel(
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

/// 波间商店面板（默认隐藏）。
#[derive(Component)]
pub(crate) struct HudShopRoot;

#[derive(Component)]
pub(crate) struct HudShopTitle;

/// 商店选项行（0/1）。
#[derive(Component, Debug, Clone, Copy)]
pub(crate) struct HudShopLine(usize);

/// 金币显示（右上）。
#[derive(Component)]
pub(crate) struct HudGoldText;

/// 屏幕中央：波间商店面板（默认隐藏）。
pub(crate) fn spawn_shop_panel(root: &mut ChildSpawnerCommands<'_>) {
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
        crate::widgets::pointer_blocker(),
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
pub(crate) fn spawn_gold_counter(root: &mut ChildSpawnerCommands<'_>) {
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
pub(crate) fn update_shop_panel(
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
pub(crate) fn update_gold_text(
    gold: Option<Res<Gold>>,
    mut texts: Query<&mut Text, With<HudGoldText>>,
) {
    let value = format!("GOLD {}", gold.as_deref().map_or(0, |gold| gold.0));
    for mut text in &mut texts {
        set_text(&mut text, &value);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
            loadouts: Default::default(),
        };
        assert_eq!(
            meta_line(&profile),
            "RUNS 3  CLEARS 1  EMBERS 0  ACH 0/302  BEST A2-W6"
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
}
