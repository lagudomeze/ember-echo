//! 主动技能：默认 preset、`ActiveSkills` 投影与技能书写入口。
//!
//! 负责：给新玩家装配置（档案里的 `loadouts` 优先，其次默认 preset）；按 id 把配置
//! 解析成实例，让输入（`ArmSkill` / `PlayerCastIntent`）与 HUD 共用同一份槽位表；
//! 技能书（#54 第 3 步）的开关、选槽、放入/替换/移除与关闭时写档案。
//! 不负责：存档迁移（第 4 步）与"能不能放"的判定（资源/冷却在 content）。
//!
//! 投影按**技能 id**匹配而不是技能书顺序：`TalentList` 是关系目标，顺序不稳定，
//! 而配置里的 id 与 `data/talents/{id}.talent.scn.json` 的 `meta.id` 一一对应。

use bevy::prelude::*;
use combat::time::DecisionSlot;
use combat_rules::combat::talent_instance::TalentList;
use talent::{TalentId, TalentParts};

use app_core::{
    ActiveSkills, BranchChoice, ClassChoice, EquipError, EquippedSkills, EventOffer,
    MAX_ACTIVE_SKILLS, MetaShopOffer, MetaState, Player, PlayerClass, RewardOffer, ShopOffer,
    SkillBookAction, SkillBookState, SkillKind, ToggleSkillBook, default_loadout, loadout_key,
    skill_slot_key,
};

/// 给没有配置的玩家装上技能配置：档案里有 `{class}:{branch}` 记录就用它，否则默认 preset。
///
/// 只补缺：技能书 / 读档写入的配置不会被默认值覆盖。
pub(crate) fn init_skill_loadout(
    mut commands: Commands,
    class: Option<Res<ClassChoice>>,
    branch: Option<Res<BranchChoice>>,
    meta: Option<Res<MetaState>>,
    players: Query<
        (Entity, Option<&EquippedSkills>, Option<&ActiveSkills>),
        (
            With<Player>,
            Or<(Without<EquippedSkills>, Without<ActiveSkills>)>,
        ),
    >,
) {
    let class = class
        .as_deref()
        .map_or(PlayerClass::Pyromancer, |choice| choice.0);
    let branch = branch.as_deref().map_or(BranchChoice(0), |choice| *choice);
    let stored = meta
        .as_deref()
        .and_then(|meta| meta.profile.loadouts.get(&loadout_key(class, branch.0)))
        .cloned();
    for (player, equipped, active) in &players {
        if equipped.is_none() {
            let loadout = stored
                .clone()
                .unwrap_or_else(|| default_loadout(class, branch.0));
            commands.entity(player).insert(EquippedSkills::new(loadout));
        }
        if active.is_none() {
            commands.entity(player).insert(ActiveSkills::default());
        }
    }
}

/// 按 `EquippedSkills` 的 id 在 `TalentList` 里找实例，写回 `ActiveSkills`。
///
/// 每帧跑、值不变不写：实例参数是异步 apply 的，新学会/新装备的技能会自动补进投影。
pub(crate) fn sync_active_skills(
    mut players: Query<(&EquippedSkills, &TalentList, &mut ActiveSkills), With<Player>>,
    ids: Query<&TalentId>,
    parts: Query<TalentParts>,
) {
    for (equipped, learned, mut active) in &mut players {
        let mut slots: [Option<Entity>; MAX_ACTIVE_SKILLS] = [None; MAX_ACTIVE_SKILLS];
        for (slot, id) in equipped.loadout().slots().iter().enumerate() {
            let Some(id) = id.as_deref() else {
                continue;
            };
            // 反应技永远不占主动槽：档案/存档里混进来的 reaction id 在这里被挡掉。
            slots[slot] = learned.collection().iter().copied().find(|instance| {
                ids.get(*instance).is_ok_and(|talent| talent.0 == id)
                    && parts.get(*instance).is_ok_and(|parts| !parts.is_reaction())
            });
        }
        if active.slots() != &slots {
            active.set_slots(slots);
        }
    }
}

/// 技能书：开关 + 点击换装 + 关闭时把配置写进 `MetaProfile.loadouts`。
///
/// 只在**决策点或波间**开放：面板会冻结逻辑时间，行动执行中打开会把节奏打断。
/// 关闭落盘只置 `MetaState.dirty`，由 `track_meta_progress` 用统一的原子写落盘。
#[expect(
    clippy::too_many_arguments,
    reason = "技能书要同时读开关/点击/职业分支/玩家配置/档案，显式展开便于核对来源"
)]
pub(crate) fn skill_book_system(
    mut toggles: MessageReader<ToggleSkillBook>,
    mut actions: MessageReader<SkillBookAction>,
    class: Option<Res<ClassChoice>>,
    branch: Option<Res<BranchChoice>>,
    mut state: ResMut<SkillBookState>,
    mut players: Query<(&mut EquippedSkills, &TalentList), With<Player>>,
    slots: Query<&DecisionSlot, With<Player>>,
    instances: Query<TalentParts>,
    ids: Query<&TalentId>,
    mut meta: Option<ResMut<MetaState>>,
    reward: Option<Res<RewardOffer>>,
    shop: Option<Res<ShopOffer>>,
    event: Option<Res<EventOffer>>,
    meta_shop: Option<Res<MetaShopOffer>>,
    mut log: ResMut<app_core::CombatLog>,
) {
    let class = class
        .as_deref()
        .map_or(PlayerClass::Pyromancer, |choice| choice.0);
    let branch = branch.as_deref().map_or(BranchChoice(0), |choice| *choice);
    // 决策点 = 玩家的行动槽空；波间 = 奖励/商店/事件/meta 商店任一等选择。
    let decision_point = slots.iter().any(|slot| slot.is_empty());
    let between_waves = reward.as_deref().is_some_and(RewardOffer::is_active)
        || shop.as_deref().is_some_and(ShopOffer::is_active)
        || event.as_deref().is_some_and(EventOffer::is_active)
        || meta_shop.as_deref().is_some_and(MetaShopOffer::is_active);

    for _ in toggles.read() {
        if state.open {
            close_skill_book(&mut state, &mut players, &mut meta, class, branch.0);
            log.push(app_core::LogKind::Info, "SKILL BOOK: closed");
        } else if decision_point || between_waves {
            state.open = true;
            state.selected = None;
            state.message = format!(
                "{} / {} — PICK A SLOT, THEN A SKILL",
                class.label(),
                branch.resolve(class).label
            );
            log.push(app_core::LogKind::System, "SKILL BOOK: open");
        } else {
            log.push(
                app_core::LogKind::Info,
                "SKILL BOOK: only on your turn or between waves",
            );
        }
    }

    for action in actions.read() {
        if !state.open {
            continue;
        }
        let Ok((mut equipped, learned)) = players.single_mut() else {
            continue;
        };
        match action {
            SkillBookAction::SelectSlot(index) => {
                if *index >= MAX_ACTIVE_SKILLS {
                    continue;
                }
                if state.selected == Some(*index) {
                    // 再次点击同一格 = 清空（移除）。
                    if let Some(removed) = equipped.0.clear(*index) {
                        state.message =
                            format!("REMOVED {removed} FROM [{}]", skill_slot_key(*index));
                    } else {
                        state.selected = None;
                        state.message = "SLOT IS EMPTY".to_string();
                    }
                } else {
                    state.selected = Some(*index);
                    state.message = match equipped.0.slot(*index).map(str::to_string) {
                        Some(id) => format!(
                            "[{}] {id} — PICK A SKILL TO REPLACE",
                            skill_slot_key(*index)
                        ),
                        None => format!("[{}] EMPTY — PICK A SKILL", skill_slot_key(*index)),
                    };
                }
            }
            SkillBookAction::PickSkill(id) => {
                let Some(instance) = learned
                    .collection()
                    .iter()
                    .copied()
                    .find(|instance| ids.get(*instance).is_ok_and(|talent| talent.0 == *id))
                else {
                    continue;
                };
                let Ok(parts) = instances.get(instance) else {
                    continue;
                };
                let kind = if parts.is_reaction() {
                    SkillKind::Reaction
                } else {
                    SkillKind::Active
                };
                // 已装备 → 点击即移除（同一技能不重复）。
                if let Some(index) = equipped
                    .0
                    .slots()
                    .iter()
                    .position(|slot| slot.as_deref() == Some(id.as_str()))
                    .filter(|_| kind == SkillKind::Active)
                {
                    equipped.0.clear(index);
                    state.message = format!("REMOVED {id} FROM [{}]", skill_slot_key(index));
                    continue;
                }
                if kind == SkillKind::Reaction {
                    state.message =
                        format!("{id} IS A REACTION — PRESS SPACE IN THE REACTION WINDOW");
                    continue;
                }
                let target = state.selected.or_else(|| {
                    (0..MAX_ACTIVE_SKILLS).find(|index| equipped.0.slot(*index).is_none())
                });
                let Some(target) = target else {
                    state.message = "ALL 10 SLOTS FULL — SELECT A SLOT FIRST".to_string();
                    continue;
                };
                let replaced = equipped.0.slot(target).map(str::to_string);
                match equipped.0.equip(target, id, kind) {
                    Ok(()) => {
                        state.selected = Some(target);
                        state.message = match replaced {
                            Some(old) => {
                                format!("[{}] {old} -> {id}", skill_slot_key(target))
                            }
                            None => format!("[{}] + {id}", skill_slot_key(target)),
                        };
                    }
                    Err(EquipError::Reaction) => {
                        state.message =
                            format!("{id} IS A REACTION — PRESS SPACE IN THE REACTION WINDOW");
                    }
                    Err(EquipError::Duplicate) => {
                        state.message = format!("{id} IS ALREADY EQUIPPED");
                    }
                    Err(EquipError::SlotOutOfRange) => {}
                }
            }
        }
    }
}

/// 关闭技能书：清掉选中态，并把当前 10 格写回档案（下一步由 `track_meta_progress` 落盘）。
fn close_skill_book(
    state: &mut SkillBookState,
    players: &mut Query<(&mut EquippedSkills, &TalentList), With<Player>>,
    meta: &mut Option<ResMut<MetaState>>,
    class: PlayerClass,
    branch: usize,
) {
    state.open = false;
    state.selected = None;
    state.message.clear();
    let Ok((equipped, _)) = players.single_mut() else {
        return;
    };
    if let Some(meta) = meta.as_deref_mut() {
        meta.profile
            .loadouts
            .insert(loadout_key(class, branch), equipped.loadout().clone());
        meta.dirty = true;
    }
}

#[cfg(test)]
mod tests {
    use bevy::prelude::*;
    use combat::time::DecisionSlot;
    use combat_rules::combat::talent_instance::TalentList;

    use super::{init_skill_loadout, skill_book_system, sync_active_skills};
    use app_core::{
        ActiveSkills, BranchChoice, ClassChoice, CombatLog, EquippedSkills, MAX_ACTIVE_SKILLS,
        MetaState, Player, PlayerClass, SkillBookAction, SkillBookState, SkillKind, SkillLoadout,
        ToggleSkillBook, default_loadout, loadout_key,
    };

    /// 最小 App：投影系统 + 两个初始化钩子，玩家由测试自己 spawn。
    fn test_app(class: PlayerClass, branch: usize) -> App {
        let mut app = App::new();
        app.insert_resource(ClassChoice(class))
            .insert_resource(BranchChoice(branch))
            .add_systems(Update, (init_skill_loadout, sync_active_skills).chain());
        app
    }

    /// 按默认 preset 的 id 造天赋实例，并让玩家学会它们（`TalentOf` 关系）。
    fn learn_default_preset(app: &mut App, player: Entity, class: PlayerClass, branch: usize) {
        let loadout = default_loadout(class, branch);
        for id in loadout.equipped() {
            combat_rules::combat::spawn_talent_instance(app.world_mut(), player, id, ());
        }
    }

    fn active_ids(app: &App, player: Entity) -> Vec<Option<String>> {
        let active = app
            .world()
            .get::<ActiveSkills>(player)
            .expect("投影应挂到玩家身上");
        active
            .slots()
            .iter()
            .map(|slot| {
                slot.and_then(|instance| {
                    app.world()
                        .get::<talent::TalentId>(instance)
                        .map(|id| id.0.clone())
                })
            })
            .collect()
    }

    #[test]
    fn default_preset_projects_into_active_slots() {
        let mut app = test_app(PlayerClass::Pyromancer, 0);
        let player = app.world_mut().spawn(Player).id();
        learn_default_preset(&mut app, player, PlayerClass::Pyromancer, 0);

        app.update();
        app.update();

        let projected = active_ids(&app, player);
        assert_eq!(projected.len(), MAX_ACTIVE_SKILLS, "投影固定 10 格");
        assert_eq!(
            projected.iter().filter(|slot| slot.is_some()).count(),
            10,
            "法师 EMBER 默认应恰好 10 格全满：{projected:?}"
        );
        assert_eq!(projected[0].as_deref(), Some("spark"));
        assert_eq!(
            projected[9].as_deref(),
            Some("ember_burst"),
            "分支签名应落在最后一格"
        );
    }

    #[test]
    fn every_class_branch_projects_at_most_ten_and_never_reaction() {
        for class in PlayerClass::ALL {
            for branch in 0..3 {
                let mut app = test_app(class, branch);
                let player = app.world_mut().spawn(Player).id();
                learn_default_preset(&mut app, player, class, branch);
                app.update();
                app.update();

                let projected = active_ids(&app, player);
                assert!(
                    projected.iter().filter(|slot| slot.is_some()).count() <= MAX_ACTIVE_SKILLS,
                    "{} / {branch} 投影超过 10 格",
                    class.label()
                );
                assert!(
                    !projected
                        .iter()
                        .any(|slot| slot.as_deref() == Some("intercept")),
                    "{} / {branch} 反应技不应占主动槽",
                    class.label()
                );
                let signature = class.branches()[branch].talents[0];
                assert!(
                    projected
                        .iter()
                        .any(|slot| slot.as_deref() == Some(signature)),
                    "{} / {branch} 投影缺分支签名 {signature}",
                    class.label()
                );
            }
        }
    }

    /// 档案/存档里混进来的 reaction id（绕过 `equip`）不得投影到主动槽。
    #[test]
    fn reaction_id_in_loadout_never_projects() {
        let mut app = test_app(PlayerClass::Pyromancer, 0);
        let player = app.world_mut().spawn(Player).id();
        combat_rules::combat::spawn_talent_instance(app.world_mut(), player, "spark", ());
        combat_rules::combat::spawn_talent_instance(
            app.world_mut(),
            player,
            "intercept",
            talent::TalentKindComp(talent::TalentKind::Reaction),
        );
        // 用 unchecked 版本构造脏配置，模拟 derive 反序列化绕过 `equip` 的旧档。
        let dirty = SkillLoadout::from_slots([Some("intercept".to_string())]);
        assert_eq!(dirty.slot(0), Some("intercept"), "构造出脏配置");
        app.world_mut()
            .entity_mut(player)
            .insert(EquippedSkills::new(dirty));

        app.update();
        app.update();

        let projected = active_ids(&app, player);
        assert_eq!(projected[0], None, "反应技不投影进主动槽：{projected:?}");
    }

    #[test]
    fn loadout_without_learned_talents_leaves_empty_slots() {
        let mut app = test_app(PlayerClass::Pyromancer, 0);
        let player = app.world_mut().spawn(Player).id();
        app.update();

        let projected = active_ids(&app, player);
        assert!(
            projected.iter().all(Option::is_none),
            "没学会任何天赋时投影应全是空槽：{projected:?}"
        );
        // 空槽合法，HUD 渲染成暗格，不属于错误。
        assert!(
            app.world()
                .get::<ActiveSkills>(player)
                .is_some_and(ActiveSkills::is_empty)
        );
    }

    #[test]
    fn existing_loadout_is_not_overwritten_by_default() {
        let mut app = test_app(PlayerClass::Pyromancer, 0);
        let player = app.world_mut().spawn(Player).id();
        combat_rules::combat::spawn_talent_instance(app.world_mut(), player, "spark", ());
        let mut custom = SkillLoadout::new();
        assert_eq!(custom.equip(3, "spark", SkillKind::Active), Ok(()));
        app.world_mut()
            .entity_mut(player)
            .insert(EquippedSkills::new(custom));

        app.update();
        app.update();

        let projected = active_ids(&app, player);
        assert_eq!(projected[3].as_deref(), Some("spark"), "自定义槽位应生效");
        assert_eq!(
            projected[0], None,
            "已有配置不能被默认 preset 覆盖（默认会在 0 号放 spark）"
        );
    }

    #[test]
    fn projection_follows_loadout_edits() {
        let mut app = test_app(PlayerClass::Pyromancer, 0);
        let player = app.world_mut().spawn(Player).id();
        combat_rules::combat::spawn_talent_instance(app.world_mut(), player, "spark", ());
        combat_rules::combat::spawn_talent_instance(app.world_mut(), player, "fireball", ());
        let mut loadout = SkillLoadout::new();
        assert_eq!(loadout.equip(0, "spark", SkillKind::Active), Ok(()));
        assert_eq!(loadout.equip(1, "fireball", SkillKind::Active), Ok(()));
        app.world_mut()
            .entity_mut(player)
            .insert(EquippedSkills::new(loadout));
        app.update();
        app.update();

        let before = active_ids(&app, player);
        assert_eq!(before[0].as_deref(), Some("spark"));
        assert_eq!(before[1].as_deref(), Some("fireball"));

        // 技能书换装：0 号换成 fireball，1 号清空。
        let mut edited = SkillLoadout::new();
        assert_eq!(edited.equip(0, "fireball", SkillKind::Active), Ok(()));
        app.world_mut()
            .entity_mut(player)
            .insert(EquippedSkills::new(edited));
        app.update();

        let after = active_ids(&app, player);
        assert_eq!(after[0].as_deref(), Some("fireball"));
        assert_eq!(after[1], None);
        // 玩家身上的 `TalentList` 本身没变（只是投影换位）。
        assert_eq!(
            app.world()
                .get::<TalentList>(player)
                .map(TalentList::len)
                .unwrap_or(0),
            2
        );
    }

    /// 技能书测试 App：默认 preset + 额外学 `oil_flask`（可放入）与 `intercept`（反应技）。
    fn book_app(slot: DecisionSlot) -> (App, Entity) {
        let mut app = App::new();
        app.add_message::<ToggleSkillBook>()
            .add_message::<SkillBookAction>()
            .init_resource::<SkillBookState>()
            .init_resource::<MetaState>()
            .init_resource::<CombatLog>()
            .insert_resource(ClassChoice(PlayerClass::Pyromancer))
            .insert_resource(BranchChoice(0))
            .add_systems(Update, skill_book_system);
        let player = app.world_mut().spawn((Player, slot)).id();
        for id in default_loadout(PlayerClass::Pyromancer, 0).equipped() {
            combat_rules::combat::spawn_talent_instance(app.world_mut(), player, id, ());
        }
        combat_rules::combat::spawn_talent_instance(app.world_mut(), player, "oil_flask", ());
        combat_rules::combat::spawn_talent_instance(
            app.world_mut(),
            player,
            "intercept",
            talent::TalentKindComp(talent::TalentKind::Reaction),
        );
        app.world_mut()
            .entity_mut(player)
            .insert(EquippedSkills::new(default_loadout(
                PlayerClass::Pyromancer,
                0,
            )));
        (app, player)
    }

    fn equipped_ids(app: &App, player: Entity) -> Vec<Option<String>> {
        app.world()
            .get::<EquippedSkills>(player)
            .expect("配置")
            .loadout()
            .slots()
            .to_vec()
    }

    #[test]
    fn skill_book_opens_on_decision_point_and_saves_on_close() {
        let (mut app, player) = book_app(DecisionSlot::empty());
        app.world_mut().write_message(ToggleSkillBook);
        app.update();
        assert!(
            app.world().resource::<SkillBookState>().open,
            "决策点应能打开技能书"
        );
        assert_eq!(
            app.world().resource::<SkillBookState>().selected,
            None,
            "打开时不预选槽位"
        );

        // 选 0 号格，把 oil_flask 放进去（替换 spark）。
        app.world_mut()
            .write_message(SkillBookAction::SelectSlot(0));
        app.world_mut()
            .write_message(SkillBookAction::PickSkill("oil_flask".to_string()));
        app.update();
        assert_eq!(
            equipped_ids(&app, player)[0].as_deref(),
            Some("oil_flask"),
            "选中槽应被替换"
        );
        assert!(
            app.world().resource::<SkillBookState>().open,
            "换装不关面板"
        );

        // 关闭 → 写档案。
        app.world_mut().write_message(ToggleSkillBook);
        app.update();
        assert!(!app.world().resource::<SkillBookState>().open);
        let meta = app.world().resource::<MetaState>();
        let saved = meta
            .profile
            .loadouts
            .get(&loadout_key(PlayerClass::Pyromancer, 0))
            .expect("关闭时应写入 loadouts");
        assert_eq!(saved.slot(0), Some("oil_flask"));
        assert!(meta.dirty, "档案应标脏，等待统一落盘");
    }

    #[test]
    fn skill_book_rejects_reaction_and_allows_removal() {
        let (mut app, player) = book_app(DecisionSlot::empty());
        app.world_mut().write_message(ToggleSkillBook);
        app.update();

        // 反应技不能进主动槽。
        app.world_mut()
            .write_message(SkillBookAction::PickSkill("intercept".to_string()));
        app.update();
        let state = app.world().resource::<SkillBookState>();
        assert!(state.message.contains("REACTION"), "应提示反应技走 SPACE");
        assert!(
            !equipped_ids(&app, player)
                .iter()
                .any(|id| id.as_deref() == Some("intercept")),
            "反应技不得进入快捷栏"
        );

        // 点击已装备技能 → 移除。
        app.world_mut()
            .write_message(SkillBookAction::PickSkill("spark".to_string()));
        app.update();
        assert!(
            !equipped_ids(&app, player)
                .iter()
                .any(|id| id.as_deref() == Some("spark")),
            "点击已装备技能应移除"
        );

        // 再次点击同一槽 → 清空。
        app.world_mut()
            .write_message(SkillBookAction::SelectSlot(1));
        app.world_mut()
            .write_message(SkillBookAction::SelectSlot(1));
        app.update();
        assert_eq!(equipped_ids(&app, player)[1], None, "再次点击同一槽应清空");
    }

    #[test]
    fn skill_book_stays_closed_while_action_is_running() {
        let (mut app, player) = book_app(DecisionSlot::empty());
        // 行动执行中（槽位被占）不允许打开。
        let action = app.world_mut().spawn_empty().id();
        app.world_mut()
            .entity_mut(player)
            .insert(DecisionSlot::busy(action));
        app.world_mut().write_message(ToggleSkillBook);
        app.update();
        assert!(
            !app.world().resource::<SkillBookState>().open,
            "行动执行中禁止打开技能书"
        );
    }
}
