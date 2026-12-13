//! 主动技能投影：`EquippedSkills`（10 格技能 id）→ `ActiveSkills`（槽位 → 天赋实例）。
//!
//! 负责：给新玩家装默认 preset；按 id 把配置解析成实例，让输入（`ArmSkill` /
//! `PlayerCastIntent`）与 HUD 共用同一份槽位表。
//! 不负责：技能书面板（#54 第 3 步）与存档迁移（第 4 步）；
//! 也不做"能不能放"的判定（资源/冷却在 content）。
//!
//! 投影按**技能 id**匹配而不是技能书顺序：`TalentList` 是关系目标，顺序不稳定，
//! 而配置里的 id 与 `data/talents/{id}.talent.scn.json` 的 `meta.id` 一一对应。

use bevy::prelude::*;
use combat_rules::combat::talent_instance::TalentList;
use talent::TalentId;

use app_core::{
    ActiveSkills, BranchChoice, ClassChoice, EquippedSkills, MAX_ACTIVE_SKILLS, Player,
    PlayerClass, default_loadout,
};

/// 给没有配置的玩家装上所选职业/分支的默认主动 preset。
///
/// 只补缺：技能书（#54 第 3 步）或读档写入的配置不会被默认值覆盖。
pub(crate) fn init_skill_loadout(
    mut commands: Commands,
    class: Option<Res<ClassChoice>>,
    branch: Option<Res<BranchChoice>>,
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
    for (player, equipped, active) in &players {
        if equipped.is_none() {
            commands
                .entity(player)
                .insert(EquippedSkills::new(default_loadout(class, branch.0)));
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
) {
    for (equipped, learned, mut active) in &mut players {
        let mut slots: [Option<Entity>; MAX_ACTIVE_SKILLS] = [None; MAX_ACTIVE_SKILLS];
        for (slot, id) in equipped.loadout().slots().iter().enumerate() {
            let Some(id) = id.as_deref() else {
                continue;
            };
            slots[slot] = learned
                .collection()
                .iter()
                .copied()
                .find(|instance| ids.get(*instance).is_ok_and(|talent| talent.0 == id));
        }
        if active.slots() != &slots {
            active.set_slots(slots);
        }
    }
}

#[cfg(test)]
mod tests {
    use bevy::prelude::*;
    use combat_rules::combat::talent_instance::TalentList;

    use super::{init_skill_loadout, sync_active_skills};
    use app_core::{
        ActiveSkills, BranchChoice, ClassChoice, EquippedSkills, MAX_ACTIVE_SKILLS, Player,
        PlayerClass, SkillKind, SkillLoadout, default_loadout,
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
}
