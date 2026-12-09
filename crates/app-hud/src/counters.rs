//! 左/右侧小计数：金币、药水、装备、meta 进度、职业标题、音频/色觉/挑战/诅咒/每日/赛季。
//!
//! 都是只读刷新；缺失资源时显示空串或默认值。

use bevy::prelude::*;

use combat_rules::components::Loadout;
use content_data::loaders::object_loader::ObjectAsset;

use app_core::{MetaState, Player, Potions};

use crate::widgets::{label, set_text};

/// 跨局 meta 进度（右上，金币下方）。
#[derive(Component)]
pub(crate) struct HudMetaText;

/// 药水库存（右上，meta 下方）。
#[derive(Component)]
pub(crate) struct HudPotionText;

/// 已装备物品（右上，药水下方）。
#[derive(Component)]
pub(crate) struct HudGearText;

/// 左上角职业标题（`WARDEN  Lv.1`）。
#[derive(Component)]
pub(crate) struct HudClassTitle;

/// 音频状态（左侧，装备下一行）。
#[derive(Component)]
pub(crate) struct HudAudioText;

/// 色觉模式状态（左侧，音频下一行）。
#[derive(Component)]
pub(crate) struct HudColorText;

/// 挑战词条状态（左侧，色觉下一行）。
#[derive(Component)]
pub(crate) struct HudTrialsText;

/// 诅咒等级状态（左侧，挑战词条下一行）。
#[derive(Component)]
pub(crate) struct HudCurseText;

/// 每日挑战标签（诅咒等级下方；仅 `--daily` 时显示）。
#[derive(Component)]
pub(crate) struct HudDailyText;

/// 赛季挑战标签（每日标签下方；仅 `--season` 时显示）。
#[derive(Component)]
pub(crate) struct HudSeasonText;

/// 左侧（meta 下方）：药水库存。
pub(crate) fn spawn_potion_counter(root: &mut ChildSpawnerCommands<'_>) {
    root.spawn(Node {
        position_type: PositionType::Absolute,
        left: Val::Px(16.0),
        top: Val::Px(204.0),
        ..default()
    })
    .with_children(|wrap| {
        wrap.spawn((
            label(12.0, Color::srgba(0.95, 0.62, 0.55, 0.9), ""),
            HudPotionText,
        ));
    });
}

/// 药水库存刷新。
pub(crate) fn update_potion_text(
    potions: Option<Res<Potions>>,
    consumables: Option<Res<app_core::Consumables>>,
    mut texts: Query<&mut Text, With<HudPotionText>>,
) {
    let value = format!(
        "POTIONS {}   {}",
        potions.as_deref().map_or(0, |potions| potions.0),
        consumables
            .as_deref()
            .copied()
            .unwrap_or_default()
            .hud_label()
    );
    for mut text in &mut texts {
        set_text(&mut text, &value);
    }
}

/// 跨局 meta 文案（纯函数）：`RUNS 3  CLEARS 1  BEST A2-W6`。
/// 装备名 + 诅咒标记：`blood_oath_ring!`（`!` = 带诅咒）。
pub fn gear_name(id: &str, cursed: bool) -> String {
    if cursed {
        format!("{id}!")
    } else {
        id.to_string()
    }
}

/// 装备行文案（纯函数）：`GEAR sword / buckler[R] / leather_armor / -`。
///
/// 顺序：武器 → 副手 → 护甲 → 饰品；有掉落品质时在物品名后加单字母标签（`C/R/E`），
/// 一眼看出这件是不是 Boss 掉的好货。
pub fn gear_line(
    weapon: Option<(&str, Option<app_core::LootRarity>)>,
    offhand: Option<(&str, Option<app_core::LootRarity>)>,
    armor: Option<(&str, Option<app_core::LootRarity>)>,
    accessory: Option<(&str, Option<app_core::LootRarity>)>,
) -> String {
    fn show(slot: Option<(&str, Option<app_core::LootRarity>)>) -> String {
        match slot {
            Some((name, Some(rarity))) => format!("{name}[{}]", rarity.short()),
            Some((name, None)) => name.to_string(),
            None => "-".to_string(),
        }
    }
    format!(
        "GEAR {} / {} / {} / {}",
        show(weapon),
        show(offhand),
        show(armor),
        show(accessory)
    )
}

/// 盾牌耐久文案（纯函数）：`SHIELD 木盾 12/12`；没有护甲板时为 `SHIELD -`。
pub fn shield_line(plates: Option<&combat_rules::combat::plates::ArmorPlates>) -> String {
    let Some(plates) = plates else {
        return "SHIELD -".to_string();
    };
    let Some(plate) = plates.first_unbroken() else {
        return "SHIELD BROKEN".to_string();
    };
    format!(
        "SHIELD {} {}/{}",
        app_core::display::display_name(&plate.name),
        plate.hp.to_int(),
        plate.max_hp.to_int()
    )
}

/// 左侧（药水下方）：已装备物品。
pub(crate) fn spawn_gear_counter(root: &mut ChildSpawnerCommands<'_>) {
    root.spawn(Node {
        position_type: PositionType::Absolute,
        left: Val::Px(16.0),
        top: Val::Px(222.0),
        ..default()
    })
    .with_children(|wrap| {
        wrap.spawn((
            label(12.0, Color::srgba(0.72, 0.78, 0.9, 0.9), ""),
            HudGearText,
        ));
    });
}

/// 装备行刷新：从 `Loadout` 句柄查 `ObjectAsset.id`。
pub(crate) fn update_gear_text(
    players: Query<&Loadout, With<Player>>,
    plates: Query<&combat_rules::combat::plates::ArmorPlates, With<Player>>,
    quality: Option<Res<app_core::GearQuality>>,
    objects: Option<Res<Assets<ObjectAsset>>>,
    mut texts: Query<&mut Text, With<HudGearText>>,
) {
    let labels = players.iter().next().map(|loadout| {
        let resolve = |handle: &Option<Handle<ObjectAsset>>| {
            handle
                .as_ref()
                .and_then(|handle| objects.as_deref()?.get(handle))
                .map(|object| gear_name(&object.id, object.has_curse()))
        };
        (
            resolve(&loadout.weapon),
            resolve(&loadout.offhand),
            resolve(&loadout.armor),
            resolve(&loadout.accessory),
        )
    });
    let quality = quality.as_deref().copied().unwrap_or_default();
    let value = labels.map_or_else(
        || gear_line(None, None, None, None),
        |(weapon, offhand, armor, accessory)| {
            gear_line(
                weapon.as_deref().map(|name| (name, quality.weapon)),
                offhand.as_deref().map(|name| (name, quality.offhand)),
                armor.as_deref().map(|name| (name, quality.armor)),
                accessory.as_deref().map(|name| (name, quality.accessory)),
            )
        },
    );
    let shield = shield_line(plates.iter().next());
    let value = format!("{value}  |  {shield}");
    for mut text in &mut texts {
        set_text(&mut text, &value);
    }
}

pub fn meta_line(profile: &app_core::MetaProfile) -> String {
    format!(
        "RUNS {}  CLEARS {}  EMBERS {}  {}  BEST A{}-W{}",
        profile.runs_started,
        profile.runs_cleared,
        profile.embers,
        app_core::achievement_progress(profile),
        profile.best_act,
        profile.best_wave
    )
}

/// 左侧（金币下方）：跨局 meta 进度。
pub(crate) fn spawn_meta_counter(root: &mut ChildSpawnerCommands<'_>) {
    root.spawn(Node {
        position_type: PositionType::Absolute,
        left: Val::Px(16.0),
        top: Val::Px(186.0),
        ..default()
    })
    .with_children(|wrap| {
        wrap.spawn((
            label(12.0, Color::srgba(0.72, 0.70, 0.62, 0.85), ""),
            HudMetaText,
        ));
    });
}

/// meta 进度刷新。
pub(crate) fn update_meta_text(
    meta: Option<Res<MetaState>>,
    mut texts: Query<&mut Text, With<HudMetaText>>,
) {
    let value = meta
        .as_deref()
        .map(|meta| meta_line(&meta.profile))
        .unwrap_or_default();
    for mut text in &mut texts {
        set_text(&mut text, &value);
    }
}

/// 左侧（装备下方）：音频状态。
pub(crate) fn spawn_audio_hint(root: &mut ChildSpawnerCommands<'_>) {
    root.spawn(Node {
        position_type: PositionType::Absolute,
        left: Val::Px(16.0),
        top: Val::Px(240.0),
        ..default()
    })
    .with_children(|wrap| {
        wrap.spawn((
            label(11.0, Color::srgba(0.70, 0.70, 0.66, 0.75), ""),
            HudAudioText,
        ));
    });
}

/// 职业标题文案：基础 `标签  Lv.1`；精通满级（5 级）追加 `  ★MASTER` 称号。
pub fn class_title_text(label: &str, mastery: u8) -> String {
    if mastery >= app_core::CLASS_MASTERY_MAX {
        format!("{label}  Lv.1  ★MASTER")
    } else {
        format!("{label}  Lv.1")
    }
}

/// 职业标题刷新：`WARDEN  Lv.1`；精通满级时追加 `★MASTER` 称号。
pub(crate) fn update_class_title(
    choice: Option<Res<app_core::ClassChoice>>,
    branch: Option<Res<app_core::BranchChoice>>,
    meta: Option<Res<MetaState>>,
    mut texts: Query<&mut Text, With<HudClassTitle>>,
) {
    let class = choice.map_or(app_core::PlayerClass::Pyromancer, |choice| choice.0);
    let branch = branch.map_or(app_core::BranchChoice(0), |choice| *choice);
    let mastery = meta.map_or(0, |meta| app_core::class_mastery(&meta.profile, class));
    let value = class_title_text(&app_core::class_branch_label(class, branch), mastery);
    for mut text in &mut texts {
        set_text(&mut text, &value);
    }
}

/// 左侧（音频下方）：色觉模式。
pub(crate) fn spawn_color_hint(root: &mut ChildSpawnerCommands<'_>) {
    root.spawn(Node {
        position_type: PositionType::Absolute,
        left: Val::Px(16.0),
        top: Val::Px(254.0),
        ..default()
    })
    .with_children(|wrap| {
        wrap.spawn((
            label(11.0, Color::srgba(0.70, 0.70, 0.66, 0.75), ""),
            HudColorText,
        ));
    });
}

/// 左侧（色觉下方）：本局挑战词条。
pub(crate) fn spawn_trials_hint(root: &mut ChildSpawnerCommands<'_>) {
    root.spawn(Node {
        position_type: PositionType::Absolute,
        left: Val::Px(16.0),
        top: Val::Px(266.0),
        ..default()
    })
    .with_children(|wrap| {
        wrap.spawn((
            label(11.0, Color::srgba(0.95, 0.78, 0.42, 0.85), ""),
            HudTrialsText,
        ));
    });
}

/// 左侧（挑战词条下方）：诅咒等级。
pub(crate) fn spawn_curse_hint(root: &mut ChildSpawnerCommands<'_>) {
    root.spawn(Node {
        position_type: PositionType::Absolute,
        left: Val::Px(16.0),
        top: Val::Px(278.0),
        ..default()
    })
    .with_children(|wrap| {
        wrap.spawn((
            label(11.0, Color::srgba(0.86, 0.56, 0.98, 0.85), ""),
            HudCurseText,
        ));
    });
}

/// 左侧（诅咒等级下方）：每日挑战标签（无 `DailyRun` 资源时隐藏）。
pub(crate) fn spawn_daily_hint(root: &mut ChildSpawnerCommands<'_>) {
    root.spawn(Node {
        position_type: PositionType::Absolute,
        left: Val::Px(16.0),
        top: Val::Px(290.0),
        ..default()
    })
    .with_children(|wrap| {
        wrap.spawn((
            label(11.0, Color::srgba(0.62, 0.88, 1.0, 0.85), ""),
            HudDailyText,
        ));
    });
}

/// 左侧（每日标签下方）：赛季挑战标签（无 `SeasonRun` 资源时隐藏）。
pub(crate) fn spawn_season_hint(root: &mut ChildSpawnerCommands<'_>) {
    root.spawn(Node {
        position_type: PositionType::Absolute,
        left: Val::Px(16.0),
        top: Val::Px(302.0),
        ..default()
    })
    .with_children(|wrap| {
        wrap.spawn((
            label(11.0, Color::srgba(0.98, 0.78, 0.42, 0.85), ""),
            HudSeasonText,
        ));
    });
}

/// 赛季挑战刷新：`SEASON 2026-12  FRENZY + SWARM`。
pub(crate) fn update_season_hint(
    season: Option<Res<app_core::SeasonRun>>,
    meta: Option<Res<MetaState>>,
    mut texts: Query<&mut Text, With<HudSeasonText>>,
) {
    let value = season.map_or_else(String::new, |season| {
        let trials = season
            .challenges
            .iter()
            .map(|challenge| challenge.replace('_', " ").to_ascii_uppercase())
            .collect::<Vec<_>>()
            .join(" + ");
        let mut text = format!("{}  {trials}", season.label);
        if let Some(best) = meta
            .as_deref()
            .and_then(|meta| meta.profile.season_best.as_ref())
            .filter(|best| best.label == season.label)
        {
            text.push_str(&format!("  BEST {}", best.score));
        }
        text
    });
    for mut text in &mut texts {
        set_text(&mut text, &value);
    }
}

/// 每日挑战刷新：`DAILY 2026-12-07  GLASS CANNON`。
pub(crate) fn update_daily_hint(
    daily: Option<Res<app_core::DailyRun>>,
    meta: Option<Res<MetaState>>,
    mut texts: Query<&mut Text, With<HudDailyText>>,
) {
    let value = daily.map_or_else(String::new, |daily| {
        let mut text = format!(
            "{}  {}",
            daily.label,
            daily.challenge.replace('_', " ").to_ascii_uppercase()
        );
        if let Some(best) = meta
            .as_deref()
            .and_then(|meta| app_core::daily_best_line(&meta.profile))
        {
            let score = best.rsplit(' ').next().unwrap_or_default();
            let _ = score;
            if let Some(score) = best.split_whitespace().rev().nth(1) {
                text.push_str(&format!("  BEST {score}"));
            }
        }
        let streak = meta.as_deref().map_or(0, |meta| meta.profile.daily_streak);
        if streak > 0 {
            text.push_str(&format!("  {}", app_core::daily_streak_label(streak)));
        }
        text
    });
    for mut text in &mut texts {
        set_text(&mut text, &value);
    }
}

/// 诅咒等级刷新：`CURSE TIER 2/3`（按本局已装备诅咒装数量换算）。
pub(crate) fn update_curse_hint(
    stats: Option<Res<app_core::BattleStats>>,
    mut texts: Query<&mut Text, With<HudCurseText>>,
) {
    let equipped = stats.map_or(0, |stats| stats.curses_equipped);
    let value = app_core::curse_tier_label(app_core::curse_tier(equipped));
    for mut text in &mut texts {
        set_text(&mut text, &value);
    }
}

/// 挑战词条刷新：`TRIALS 2: 玻璃大炮, 虫群`。
pub(crate) fn update_trials_hint(
    labels: Option<Res<app_core::ChallengeLabels>>,
    mut texts: Query<&mut Text, With<HudTrialsText>>,
) {
    let value = labels
        .as_deref()
        .map_or_else(|| "TRIALS -".to_string(), |labels| labels.hud_label());
    for mut text in &mut texts {
        set_text(&mut text, &value);
    }
}

/// 色觉模式刷新：`COLOR DEFAULT` / `COLOR DEUTERANOPIA`（C 切换）。
pub(crate) fn update_color_hint(
    mode: Option<Res<app_core::ColorMode>>,
    mut texts: Query<&mut Text, With<HudColorText>>,
) {
    let vision = mode.map_or(app_core::ColorVision::Default, |mode| mode.0);
    let value = format!("COLOR {}", vision.label());
    for mut text in &mut texts {
        set_text(&mut text, &value);
    }
}

/// 音频状态刷新：`SFX ON` / `SFX MUTED`（M 切换）。
pub(crate) fn update_audio_hint(
    audio: Option<Res<app_core::AudioSettings>>,
    mut texts: Query<&mut Text, With<HudAudioText>>,
) {
    let value = audio.as_deref().copied().unwrap_or_default().label();
    for mut text in &mut texts {
        set_text(&mut text, &value);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn class_title_shows_master_star_at_max_mastery() {
        use super::class_title_text;
        assert_eq!(
            class_title_text("WARDEN / BULWARK", 0),
            "WARDEN / BULWARK  Lv.1"
        );
        assert_eq!(
            class_title_text("WARDEN / BULWARK", 3),
            "WARDEN / BULWARK  Lv.1"
        );
        assert_eq!(
            class_title_text("WARDEN / BULWARK", app_core::CLASS_MASTERY_MAX),
            "WARDEN / BULWARK  Lv.1  ★MASTER"
        );
        assert_eq!(
            class_title_text("SHADE / UMBRA", 5),
            "SHADE / UMBRA  Lv.1  ★MASTER"
        );
    }

    #[test]
    fn gear_line_lists_equipped_items() {
        use combat_rules::combat::plates::{ArmorPlates, Plate, PlateSide};

        assert_eq!(shield_line(None), "SHIELD -");
        assert_eq!(
            shield_line(Some(&ArmorPlates::new(vec![
                Plate::with_gold("木盾", 12, None, 1, 6).with_side(PlateSide::Front)
            ]))),
            "SHIELD Wooden Buckler 12/12"
        );
        let mut broken = ArmorPlates::new(vec![Plate::with_gold("木盾", 12, None, 1, 6)]);
        broken.plates[0].hp = value::Milli::ZERO;
        broken.plates[0].broken = true;
        assert_eq!(shield_line(Some(&broken)), "SHIELD BROKEN");
        assert_eq!(gear_name("blood_oath_ring", true), "blood_oath_ring!");
        assert_eq!(gear_name("iron_sword", false), "iron_sword");
        assert_eq!(gear_line(None, None, None, None), "GEAR - / - / - / -");
        assert_eq!(
            gear_line(
                Some(("iron_sword", None)),
                Some(("wooden_buckler", None)),
                Some(("leather_armor", None)),
                Some(("ember_ring", None)),
            ),
            "GEAR iron_sword / wooden_buckler / leather_armor / ember_ring"
        );
        assert_eq!(
            gear_line(
                Some(("iron_sword", Some(app_core::LootRarity::Epic))),
                Some(("tower_shield", Some(app_core::LootRarity::Common))),
                Some(("leather_armor", Some(app_core::LootRarity::Rare))),
                None,
            ),
            "GEAR iron_sword[E] / tower_shield[C] / leather_armor[R] / -"
        );
    }
}
