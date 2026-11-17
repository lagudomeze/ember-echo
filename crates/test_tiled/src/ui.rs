//! 右侧查看器 UI：角色 / 动作 / 方向 / 速度 / 播放控制。
//!
//! 面板只在查看器模式（`V`）下显示；所有控件点击都直接改 [`ViewerState`]，
//! 由 `viewer` 插件负责实际加载 sheet 和播放。

use bevy::prelude::*;

use crate::DemoSet;
use crate::character::ROW_NAMES;
use crate::viewer::{CharacterCatalog, ViewerSheet, ViewerState};

/// 面板根节点。
#[derive(Component)]
pub struct ViewerPanel;

/// 面板按钮动作。
#[derive(Component, Clone, Copy)]
pub enum ViewerButton {
    CharacterPrev,
    CharacterNext,
    AnimPrev,
    AnimNext,
    Row(usize),
    SpeedDown,
    SpeedUp,
    PlayPause,
    ModeToggle,
}

#[derive(Component)]
struct CharLabel;
#[derive(Component)]
struct AnimLabel;
#[derive(Component)]
struct SpeedLabel;
#[derive(Component)]
struct InfoLabel;

pub struct ViewerUiPlugin;

impl Plugin for ViewerUiPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Startup, spawn_panel).add_systems(
            Update,
            (
                handle_buttons.in_set(DemoSet::Input),
                update_panel.in_set(DemoSet::Sync),
            ),
        );
    }
}

fn spawn_panel(mut commands: Commands) {
    let panel = commands
        .spawn((
            ViewerPanel,
            Node {
                position_type: PositionType::Absolute,
                top: px(8),
                right: px(8),
                width: px(336),
                flex_direction: FlexDirection::Column,
                row_gap: px(6),
                padding: UiRect::all(px(10)),
                ..default()
            },
            BackgroundColor(Color::srgba(0.05, 0.06, 0.09, 0.92)),
            Visibility::Hidden,
        ))
        .id();

    commands.spawn((
        Text::new("CHARACTER / ANIMATION"),
        TextFont {
            font_size: 15.0.into(),
            ..default()
        },
        TextColor(Color::srgb(1.0, 0.85, 0.3)),
        ChildOf(panel),
    ));

    // 角色
    let row = spawn_row(&mut commands, panel);
    spawn_button(&mut commands, row, "<", ViewerButton::CharacterPrev);
    let label = spawn_label(&mut commands, row, "3Wizard", 240.0);
    commands.entity(label).insert(CharLabel);
    spawn_button(&mut commands, row, ">", ViewerButton::CharacterNext);

    // 动作
    let row = spawn_row(&mut commands, panel);
    spawn_button(&mut commands, row, "<", ViewerButton::AnimPrev);
    let label = spawn_label(&mut commands, row, "Idle", 240.0);
    commands.entity(label).insert(AnimLabel);
    spawn_button(&mut commands, row, ">", ViewerButton::AnimNext);

    // 出招方向
    let row = spawn_row(&mut commands, panel);
    spawn_label(&mut commands, row, "DIR", 32.0);
    for (index, name) in ROW_NAMES.iter().enumerate() {
        spawn_button(&mut commands, row, name, ViewerButton::Row(index));
    }

    // 速度 / 播放
    let row = spawn_row(&mut commands, panel);
    spawn_label(&mut commands, row, "SPEED", 46.0);
    spawn_button(&mut commands, row, "-", ViewerButton::SpeedDown);
    let label = spawn_label(&mut commands, row, "1.00x", 54.0);
    commands.entity(label).insert(SpeedLabel);
    spawn_button(&mut commands, row, "+", ViewerButton::SpeedUp);
    spawn_button(&mut commands, row, "Play/Pause", ViewerButton::PlayPause);

    // 返回演示
    let row = spawn_row(&mut commands, panel);
    spawn_button(
        &mut commands,
        row,
        "BACK TO DEMO (V)",
        ViewerButton::ModeToggle,
    );

    // 信息行
    let label = spawn_label(&mut commands, panel, "", 316.0);
    commands.entity(label).insert(InfoLabel);
}

fn spawn_row(commands: &mut Commands, parent: Entity) -> Entity {
    commands
        .spawn((
            Node {
                flex_direction: FlexDirection::Row,
                column_gap: px(4),
                align_items: AlignItems::Center,
                ..default()
            },
            ChildOf(parent),
        ))
        .id()
}

fn spawn_button(commands: &mut Commands, parent: Entity, label: &str, action: ViewerButton) {
    commands
        .spawn((
            bevy::ui::DeprecatedInteraction::default(),
            bevy::ui::FocusPolicy::Block,
            Node {
                min_width: px(30),
                height: px(26),
                padding: UiRect::horizontal(px(6)),
                justify_content: JustifyContent::Center,
                align_items: AlignItems::Center,
                ..default()
            },
            BackgroundColor(Color::srgb(0.2, 0.25, 0.35)),
            action,
            ChildOf(parent),
        ))
        .with_children(|parent| {
            parent.spawn((
                Text::new(label.to_string()),
                TextFont {
                    font_size: 14.0.into(),
                    ..default()
                },
                TextColor(Color::WHITE),
            ));
        });
}

fn spawn_label(commands: &mut Commands, parent: Entity, label: &str, width: f32) -> Entity {
    commands
        .spawn((
            Node {
                width: px(width),
                ..default()
            },
            Text::new(label.to_string()),
            TextFont {
                font_size: 14.0.into(),
                ..default()
            },
            TextColor(Color::srgb(0.9, 0.95, 1.0)),
            ChildOf(parent),
        ))
        .id()
}

fn handle_buttons(
    interactions: Query<
        (&bevy::ui::DeprecatedInteraction, &ViewerButton),
        Changed<bevy::ui::DeprecatedInteraction>,
    >,
    catalog: Res<CharacterCatalog>,
    mut viewer: ResMut<ViewerState>,
) {
    for (interaction, action) in &interactions {
        if *interaction != bevy::ui::DeprecatedInteraction::Pressed {
            continue;
        }
        let characters = catalog.character_count().max(1);
        match action {
            ViewerButton::ModeToggle => viewer.active = !viewer.active,
            ViewerButton::CharacterPrev => {
                viewer.character = (viewer.character + characters - 1) % characters;
                viewer.animation = 0;
            }
            ViewerButton::CharacterNext => {
                viewer.character = (viewer.character + 1) % characters;
                viewer.animation = 0;
            }
            ViewerButton::AnimPrev => {
                let count = catalog.animation_count(viewer.character).max(1);
                viewer.animation = (viewer.animation + count - 1) % count;
            }
            ViewerButton::AnimNext => {
                let count = catalog.animation_count(viewer.character).max(1);
                viewer.animation = (viewer.animation + 1) % count;
            }
            ViewerButton::Row(index) => viewer.row = (*index).min(ROW_NAMES.len() - 1),
            ViewerButton::SpeedDown => viewer.speed = (viewer.speed - 0.25).max(0.25),
            ViewerButton::SpeedUp => viewer.speed = (viewer.speed + 0.25).min(2.0),
            ViewerButton::PlayPause => viewer.playing = !viewer.playing,
        }
    }
}

/// 面板上需要按帧刷新的文本（靠 marker 区分是哪个 label）。
type PanelTexts<'w, 's> = Query<
    'w,
    's,
    (
        &'static mut Text,
        Option<&'static CharLabel>,
        Option<&'static AnimLabel>,
        Option<&'static SpeedLabel>,
        Option<&'static InfoLabel>,
    ),
>;

fn update_panel(
    viewer: Res<ViewerState>,
    catalog: Res<CharacterCatalog>,
    sheet: Res<ViewerSheet>,
    sprites: Query<&Sprite, With<crate::character::CharacterSprite>>,
    mut panels: Query<&mut Visibility, With<ViewerPanel>>,
    mut texts: PanelTexts,
    mut buttons: Query<(&ViewerButton, &mut BackgroundColor)>,
) {
    for mut visibility in &mut panels {
        *visibility = if viewer.active {
            Visibility::Visible
        } else {
            Visibility::Hidden
        };
    }

    let character_name = catalog.character_name(viewer.character);
    let animation_name = catalog.animation_name(viewer.character, viewer.animation);
    let animation_count = catalog.animation_count(viewer.character).max(1);
    let cols = sheet.cols.max(1);
    let frame = sprites
        .single()
        .ok()
        .and_then(|sprite| sprite.texture_atlas.as_ref())
        .map(|atlas| atlas.index % cols + 1)
        .unwrap_or(0);
    let state_text = if viewer.playing { "playing" } else { "paused" };

    for (mut text, char_label, anim_label, speed_label, info_label) in &mut texts {
        if char_label.is_some() {
            text.0 = character_name.clone();
        } else if anim_label.is_some() {
            text.0 = format!(
                "{} ({}/{})",
                animation_name,
                viewer.animation + 1,
                animation_count
            );
        } else if speed_label.is_some() {
            text.0 = format!("{:.2}x", viewer.speed);
        } else if info_label.is_some() {
            text.0 = format!(
                "sheet {cols}x{} | frame {frame}/{cols} | {}",
                crate::character::SHEET_ROWS,
                state_text
            );
        }
    }

    for (action, mut background) in &mut buttons {
        match action {
            ViewerButton::Row(index) => {
                background.0 = if *index == viewer.row {
                    Color::srgb(0.85, 0.55, 0.1)
                } else {
                    Color::srgb(0.2, 0.25, 0.35)
                };
            }
            ViewerButton::PlayPause => {
                background.0 = if viewer.playing {
                    Color::srgb(0.15, 0.5, 0.2)
                } else {
                    Color::srgb(0.55, 0.2, 0.2)
                };
            }
            _ => {}
        }
    }
}
