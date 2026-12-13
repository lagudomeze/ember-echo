//! 技能书面板（#54 第 3 步）：左侧 10 格快捷栏，右侧按分区排列的技能池。
//!
//! 分工：本文件只做**渲染与点击翻译**——点格子/技能只写
//! [`app_core::SkillBookAction`]，真正的换装校验与写档案在 `app-sim`。
//! 因此 HUD 仍满足"只读玩法状态"的约束。
//!
//! `B` 开关由 `app-sim` 的键盘输入负责；面板打开时冻结逻辑时间并捕获指针。

use bevy::picking::Pickable;
use bevy::picking::hover::Hovered;
use bevy::prelude::*;

use combat_rules::combat::talent_instance::TalentList;
use talent::{TalentId, TalentKindComp};

use app_core::{
    BranchChoice, ClassChoice, EquippedSkills, MAX_ACTIVE_SKILLS, Player, PlayerClass,
    SKILL_POOL_GROUPS, SkillBookAction, SkillBookState, SkillKind, SkillLoadout, SkillPoolGroup,
    default_loadout, skill_pool_group, skill_slot_key,
};

use crate::widgets::{DIM, GOLD, GREEN, HUD_PANEL, SLOT_BORDER, WHITE, label, set_text};

/// 每个分区预建的行数（学满 20 条技能时 CORE 最多 14 行）。
const GROUP_ROWS: [usize; 4] = [16, 5, 6, 6];

/// 面板底色。
const PANEL_BG: Color = Color::srgba(0.04, 0.05, 0.07, 0.96);

/// 选中槽的边框高亮。
const SELECTED_BORDER: Color = Color::srgb(1.0, 0.84, 0.36);

/// 面板根（默认隐藏；由 [`update_skill_book`] 按 [`SkillBookState`] 切换）。
#[derive(Component)]
pub(crate) struct HudSkillBookRoot;

/// 面板打开时的全屏指针遮挡（模态：面板外的点击也不落到世界）。
///
/// 铺满屏幕且带 [`crate::widgets::pointer_blocker`]，面板外悬停同样命中 UI；
/// 它必须在 HUD 子节点里**最先**生成，保证其它面板仍画在它上面、不被吞掉交互。
#[derive(Component)]
pub(crate) struct HudSkillBookBackdrop;

/// 左侧一个快捷栏格子（点击 → 选中/清空）。
#[derive(Component)]
pub(crate) struct HudSkillBookSlot(pub(crate) usize);

/// 左侧格子的技能名文本。
#[derive(Component)]
pub(crate) struct HudSkillBookSlotName(pub(crate) usize);

/// 右侧技能池的一行（点击 → 放入/移除）。
#[derive(Component)]
pub(crate) struct HudSkillBookRow {
    group: usize,
    row: usize,
}

/// 面板底部提示行。
#[derive(Component)]
pub(crate) struct HudSkillBookHint;

/// 一个技能池条目。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SkillBookEntry {
    pub id: String,
    pub equipped: bool,
}

/// 当前帧的技能池快照（渲染与点击共用，避免两套排序逻辑）。
#[derive(Resource, Debug, Default)]
pub(crate) struct SkillBookPool {
    groups: [Vec<SkillBookEntry>; 4],
}

impl SkillBookPool {
    fn entry(&self, group: usize, row: usize) -> Option<&SkillBookEntry> {
        self.groups.get(group).and_then(|entries| entries.get(row))
    }
}

/// 全屏遮挡：与面板同步显隐，接住面板外的指针（UI-06 模态）。
///
/// 由 `setup_hud` 最先调用：层级最低，不遮挡奖励/商店等仍在使用的面板。
pub(crate) fn spawn_skill_book_backdrop(root: &mut ChildSpawnerCommands<'_>) {
    root.spawn((
        Node {
            position_type: PositionType::Absolute,
            left: Val::Px(0.0),
            top: Val::Px(0.0),
            width: Val::Percent(100.0),
            height: Val::Percent(100.0),
            display: Display::None,
            ..default()
        },
        HudSkillBookBackdrop,
        crate::widgets::pointer_blocker(),
        Name::new("hud_skill_book_backdrop"),
    ));
}

pub(crate) fn spawn_skill_book(root: &mut ChildSpawnerCommands<'_>) {
    root.spawn((
        Node {
            position_type: PositionType::Absolute,
            left: Val::Px(90.0),
            top: Val::Px(80.0),
            width: Val::Px(1100.0),
            height: Val::Px(430.0),
            flex_direction: FlexDirection::Column,
            row_gap: Val::Px(8.0),
            padding: UiRect::all(Val::Px(16.0)),
            border: UiRect::all(Val::Px(2.0)),
            display: Display::None,
            ..default()
        },
        BackgroundColor(PANEL_BG),
        BorderColor::all(GOLD),
        HudSkillBookRoot,
        crate::widgets::pointer_blocker(),
        Name::new("hud_skill_book"),
    ))
    .with_children(|panel| {
        panel.spawn(label(18.0, GOLD, "SKILL BOOK"));
        panel.spawn(label(
            11.0,
            DIM,
            "PICK A SLOT ON THE LEFT, THEN A SKILL ON THE RIGHT.   B / ESC CLOSES.",
        ));
        panel
            .spawn(Node {
                width: Val::Percent(100.0),
                flex_direction: FlexDirection::Row,
                column_gap: Val::Px(18.0),
                ..default()
            })
            .with_children(|body| {
                spawn_loadout_column(body);
                spawn_pool_columns(body);
            });
        panel.spawn((label(12.0, WHITE, ""), HudSkillBookHint));
    });
}

/// 左侧：10 格快捷栏（2 列 × 5 行）。
fn spawn_loadout_column(body: &mut ChildSpawnerCommands<'_>) {
    body.spawn(Node {
        width: Val::Px(360.0),
        flex_shrink: 0.0,
        flex_direction: FlexDirection::Column,
        row_gap: Val::Px(6.0),
        ..default()
    })
    .with_children(|column| {
        column.spawn(label(12.0, GOLD, "LOADOUT  [1-9 / 0]"));
        column
            .spawn(Node {
                width: Val::Percent(100.0),
                flex_wrap: FlexWrap::Wrap,
                column_gap: Val::Px(8.0),
                row_gap: Val::Px(8.0),
                ..default()
            })
            .with_children(|grid| {
                for slot in 0..MAX_ACTIVE_SKILLS {
                    grid.spawn((
                        Node {
                            width: Val::Px(166.0),
                            height: Val::Px(50.0),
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
                        HudSkillBookSlot(slot),
                    ))
                    .with_children(|cell| {
                        cell.spawn(label(12.0, GOLD, format!("[{}]", skill_slot_key(slot))));
                        cell.spawn((label(11.0, WHITE, "-"), HudSkillBookSlotName(slot)));
                    });
                }
            });
    });
}

/// 右侧：CORE / COMMON / BRANCH / REACTION 四列。
fn spawn_pool_columns(body: &mut ChildSpawnerCommands<'_>) {
    body.spawn(Node {
        flex_grow: 1.0,
        flex_direction: FlexDirection::Row,
        column_gap: Val::Px(10.0),
        ..default()
    })
    .with_children(|pool| {
        for group in SKILL_POOL_GROUPS {
            let rows = GROUP_ROWS[group.index()];
            pool.spawn(Node {
                width: Val::Px(155.0),
                flex_shrink: 0.0,
                flex_direction: FlexDirection::Column,
                row_gap: Val::Px(1.0),
                ..default()
            })
            .with_children(|column| {
                column.spawn(label(12.0, GOLD, group.label()));
                for row in 0..rows {
                    column.spawn((
                        label(11.0, WHITE, ""),
                        Node {
                            display: Display::None,
                            ..default()
                        },
                        Hovered::default(),
                        Pickable::default(),
                        HudSkillBookRow {
                            group: group.index(),
                            row,
                        },
                    ));
                }
            });
        }
    });
}

/// 打开时按玩家数据刷新槽位、技能池与提示。
#[expect(
    clippy::too_many_arguments,
    reason = "技能书要同时读状态/职业分支/玩家配置/天赋实例，显式展开便于核对"
)]
pub(crate) fn update_skill_book(
    book: Option<Res<SkillBookState>>,
    mut pool: ResMut<SkillBookPool>,
    class: Option<Res<ClassChoice>>,
    branch: Option<Res<BranchChoice>>,
    players: Query<(&TalentList, Option<&EquippedSkills>), With<Player>>,
    ids: Query<&TalentId>,
    kinds: Query<&TalentKindComp>,
    mut roots: Query<
        &mut Node,
        (
            Or<(With<HudSkillBookRoot>, With<HudSkillBookBackdrop>)>,
            Without<HudSkillBookRow>,
        ),
    >,
    mut slot_names: Query<
        (&HudSkillBookSlotName, &mut Text),
        (Without<HudSkillBookRow>, Without<HudSkillBookHint>),
    >,
    mut slot_cells: Query<
        (&HudSkillBookSlot, &mut BorderColor, &mut BackgroundColor),
        Without<HudSkillBookRow>,
    >,
    mut rows: Query<
        (&HudSkillBookRow, &mut Text, &mut TextColor, &mut Node),
        (Without<HudSkillBookRoot>, Without<HudSkillBookHint>),
    >,
    mut hints: Query<&mut Text, (With<HudSkillBookHint>, Without<HudSkillBookRow>)>,
) {
    let open = book.as_deref().is_some_and(|book| book.open);
    for mut root in &mut roots {
        let display = if open { Display::Flex } else { Display::None };
        if root.display != display {
            root.display = display;
        }
    }
    if !open {
        return;
    }
    let class = class
        .as_deref()
        .map_or(PlayerClass::Pyromancer, |choice| choice.0);
    let branch_index = branch.as_deref().map_or(0, |choice| choice.0);
    let info = class.branches()[branch_index.min(2)];

    // 玩家当前配置；没有组件时退回默认 preset（空场景/测试）。
    let learned = players.iter().next();
    let loadout: SkillLoadout = learned
        .and_then(|(_, equipped)| equipped.map(|equipped| equipped.loadout().clone()))
        .unwrap_or_else(|| default_loadout(class, branch_index));
    let empty_list: &[Entity] = &[];
    let instances: &[Entity] = learned.map_or(empty_list, |(list, _)| list.collection());

    let mut groups: [Vec<SkillBookEntry>; 4] = std::array::from_fn(|_| Vec::new());
    for instance in instances {
        let Ok(id) = ids.get(*instance) else {
            continue;
        };
        let skill_kind = if kinds.get(*instance).is_ok_and(TalentKindComp::is_reaction) {
            SkillKind::Reaction
        } else {
            SkillKind::Active
        };
        let group = skill_pool_group(&id.0, skill_kind, &info);
        groups[group.index()].push(SkillBookEntry {
            id: id.0.clone(),
            equipped: loadout.contains(&id.0),
        });
    }
    for group in &mut groups {
        group.sort_by(|left, right| left.id.cmp(&right.id));
    }
    if pool.groups != groups {
        pool.groups = groups;
    }

    // 左侧格子：技能名 + 选中高亮。
    let selected = book.as_deref().and_then(|book| book.selected);
    for (marker, mut text) in &mut slot_names {
        let value = loadout.slot(marker.0).unwrap_or("-").to_string();
        set_text(&mut text, &value);
    }
    for (marker, mut border, mut background) in &mut slot_cells {
        let want = if selected == Some(marker.0) {
            SELECTED_BORDER
        } else {
            SLOT_BORDER
        };
        if border.top != want {
            border.top = want;
            border.right = want;
            border.bottom = want;
            border.left = want;
        }
        let bg = if selected == Some(marker.0) {
            Color::srgba(0.16, 0.13, 0.05, 0.95)
        } else {
            HUD_PANEL
        };
        if background.0 != bg {
            background.0 = bg;
        }
    }

    // 右侧行：`id`，已装备标 `*`；反应技压暗（只能走 SPACE）。
    for (marker, mut text, mut color, mut node) in &mut rows {
        let entry = pool.entry(marker.group, marker.row);
        match entry {
            Some(entry) => {
                let line = if entry.equipped {
                    format!("{} *", entry.id)
                } else {
                    entry.id.clone()
                };
                set_text(&mut text, &line);
                color.0 = if marker.group == SkillPoolGroup::Reaction.index() {
                    DIM
                } else if entry.equipped {
                    GREEN
                } else {
                    WHITE
                };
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
    }

    if let Some(book) = book.as_deref()
        && let Ok(mut hint) = hints.single_mut()
    {
        let line = if book.message.is_empty() {
            format!(
                "{} / {} — PICK A SLOT, THEN A SKILL",
                class.label(),
                info.label
            )
        } else {
            book.message.clone()
        };
        set_text(&mut hint, &line);
    }
}

/// 点击翻译：格子 → 选中/清空；技能池行 → 放入/移除。
pub(crate) fn skill_book_click(
    mouse: Option<Res<ButtonInput<MouseButton>>>,
    book: Option<Res<SkillBookState>>,
    pool: Res<SkillBookPool>,
    slots: Query<(&Hovered, &HudSkillBookSlot)>,
    rows: Query<(&Hovered, &HudSkillBookRow)>,
    mut actions: MessageWriter<SkillBookAction>,
) {
    if !book.as_deref().is_some_and(SkillBookState::is_open) {
        return;
    }
    let Some(mouse) = mouse else {
        return;
    };
    if !mouse.just_pressed(MouseButton::Left) {
        return;
    }
    if let Some((_, slot)) = slots.iter().find(|(hovered, _)| hovered.get()) {
        actions.write(SkillBookAction::SelectSlot(slot.0));
        return;
    }
    if let Some((_, row)) = rows.iter().find(|(hovered, _)| hovered.get())
        && let Some(entry) = pool.entry(row.group, row.row)
    {
        actions.write(SkillBookAction::PickSkill(entry.id.clone()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use app_core::loadout_key;

    #[test]
    fn pool_groups_cover_all_four_sections() {
        assert_eq!(SKILL_POOL_GROUPS.len(), 4);
        assert_eq!(SkillPoolGroup::Core.index(), 0);
        assert_eq!(SkillPoolGroup::Common.index(), 1);
        assert_eq!(SkillPoolGroup::Branch.index(), 2);
        assert_eq!(SkillPoolGroup::Reaction.index(), 3);
    }

    #[test]
    fn click_targets_are_distinct() {
        assert_ne!(
            SkillBookAction::SelectSlot(0),
            SkillBookAction::PickSkill("spark".to_string())
        );
    }

    #[test]
    fn panel_builds_hidden_and_captures_pointer() {
        let mut app = App::new();
        app.add_systems(Startup, |mut commands: Commands| {
            commands
                .spawn(Node::default())
                .with_children(spawn_skill_book);
        });
        app.update();
        let world = app.world_mut();
        let mut query = world.query_filtered::<Entity, With<HudSkillBookRoot>>();
        let root = query.iter(world).next().expect("技能书面板应存在");
        assert!(world.get::<app_core::UiPointerBlocker>(root).is_some());
        let node = world.get::<Node>(root).expect("面板有 Node");
        assert_eq!(node.display, Display::None, "默认隐藏");
    }

    /// 遮挡随面板显隐，且本身带指针捕获（面板外的点击因此不落到世界）。
    #[test]
    fn backdrop_tracks_panel_visibility_and_captures_pointer() {
        use crate::HudAnim;
        use crate::setup::setup_hud;

        fn backdrop(app: &mut App) -> (Display, bool) {
            let world = app.world_mut();
            let mut query = world.query_filtered::<Entity, With<HudSkillBookBackdrop>>();
            let entity = query.iter(world).next().expect("遮挡应存在");
            (
                world.get::<Node>(entity).expect("遮挡有 Node").display,
                world.get::<app_core::UiPointerBlocker>(entity).is_some(),
            )
        }

        let mut app = App::new();
        app.init_resource::<HudAnim>()
            .init_resource::<SkillBookState>()
            .init_resource::<SkillBookPool>()
            .add_systems(Startup, setup_hud)
            .add_systems(Update, update_skill_book);
        app.update();

        let (display, blocked) = backdrop(&mut app);
        assert_eq!(display, Display::None, "面板关闭时遮挡隐藏");
        assert!(blocked, "遮挡必须捕获指针（UI-06 模态）");

        app.world_mut().resource_mut::<SkillBookState>().open = true;
        app.update();
        assert_eq!(
            backdrop(&mut app).0,
            Display::Flex,
            "面板打开时遮挡铺满屏幕"
        );

        app.world_mut().resource_mut::<SkillBookState>().open = false;
        app.update();
        assert_eq!(backdrop(&mut app).0, Display::None, "关闭后遮挡收起");
    }

    #[test]
    fn loadout_key_matches_class_and_branch() {
        assert_eq!(loadout_key(PlayerClass::Pyromancer, 1), "pyromancer:1");
    }

    fn click_app(open: bool) -> App {
        let mut app = App::new();
        app.insert_resource(ButtonInput::<MouseButton>::default())
            .insert_resource(SkillBookState {
                open,
                selected: None,
                message: String::new(),
            })
            .init_resource::<SkillBookPool>()
            .add_message::<SkillBookAction>()
            .add_systems(Update, skill_book_click);
        app
    }

    fn drain_actions(app: &mut App) -> Vec<SkillBookAction> {
        app.world_mut()
            .resource_mut::<Messages<SkillBookAction>>()
            .drain()
            .collect()
    }

    fn left_click(app: &mut App) {
        app.world_mut()
            .resource_mut::<ButtonInput<MouseButton>>()
            .press(MouseButton::Left);
    }

    #[test]
    fn clicking_slot_emits_select_action() {
        let mut app = click_app(true);
        app.world_mut().spawn((Hovered(true), HudSkillBookSlot(3)));
        left_click(&mut app);
        app.update();
        assert_eq!(
            drain_actions(&mut app),
            vec![SkillBookAction::SelectSlot(3)]
        );
    }

    #[test]
    fn clicking_pool_row_emits_pick_action() {
        let mut app = click_app(true);
        app.world_mut().resource_mut::<SkillBookPool>().groups[0] = vec![SkillBookEntry {
            id: "spark".to_string(),
            equipped: false,
        }];
        app.world_mut()
            .spawn((Hovered(true), HudSkillBookRow { group: 0, row: 0 }));
        left_click(&mut app);
        app.update();
        assert_eq!(
            drain_actions(&mut app),
            vec![SkillBookAction::PickSkill("spark".to_string())]
        );
    }

    #[test]
    fn closed_panel_ignores_clicks() {
        let mut app = click_app(false);
        app.world_mut().spawn((Hovered(true), HudSkillBookSlot(3)));
        left_click(&mut app);
        app.update();
        assert!(drain_actions(&mut app).is_empty(), "关闭时点击不产生动作");
    }
}
