//! 挑战词条与职业分支：开局汇总词条、给单位挂数值修正、把分支天赋追加进技能书。

use bevy::prelude::*;
use combat_rules::combat::talent_instance::TalentLoadout;
use combat_rules::stat_modifiers::{StatOp, insert_stat_modifier};

use app_core::{BranchChoice, ChallengeChoice, ClassChoice, CombatLog, Player};

use super::super::{BranchApplied, ChallengeLoaded, ChallengeMods};
use crate::scene::Enemy;

pub(crate) fn load_challenges(
    asset_server: Res<AssetServer>,
    assets: Res<Assets<content_data::loaders::challenge_loader::ChallengeAsset>>,
    choice: Option<Res<ChallengeChoice>>,
    mut loaded: ResMut<ChallengeLoaded>,
    mut mods: ResMut<ChallengeMods>,
    mut labels: ResMut<app_core::ChallengeLabels>,
    mut log: ResMut<CombatLog>,
) {
    if loaded.done {
        return;
    }
    let Some(choice) = choice else {
        loaded.done = true;
        return;
    };
    if choice.is_empty() {
        loaded.done = true;
        return;
    }
    if loaded.handles.is_empty() {
        loaded.handles = choice
            .0
            .iter()
            .map(|id| {
                asset_server.load::<content_data::loaders::challenge_loader::ChallengeAsset>(
                    content_asset::challenge_path(id),
                )
            })
            .collect();
    }
    let mut active = Vec::new();
    for handle in &loaded.handles {
        match assets.get(handle) {
            Some(challenge) => active.push(challenge.clone()),
            None => {
                // 资产还没加载完：下一帧再试（不置位）。
                return;
            }
        }
    }
    *mods = ChallengeMods::from_active(active);
    loaded.done = true;
    // HUD 默认字体没有中文字形：标签用大写 id，日志也只用 id（中文留在数据文件里）。
    labels.0 = mods
        .active
        .iter()
        .map(|challenge| challenge.id.to_ascii_uppercase())
        .collect();
    let label = mods.hud_label();
    log.push(app_core::LogKind::System, format!("CHALLENGE: {label}"));
    for challenge in &mods.active {
        log.push(
            app_core::LogKind::Info,
            format!("TRIAL: {}", challenge.id.to_ascii_uppercase()),
        );
    }
}

pub(crate) fn apply_challenges_to_player(
    mods: Res<ChallengeMods>,
    mut players: Query<
        Entity,
        (
            With<Player>,
            With<combat::Modifiers>,
            Without<ChallengeApplied>,
        ),
    >,
    mut commands: Commands,
) {
    if !mods.is_active() {
        return;
    }
    for player in &mut players {
        // 属性修正必须挂在 `ModifierOf` 实体上（重算链只收集装备/修正关系组）。
        let mut source = commands.spawn(combat::ModifierOf(player));
        if (mods.player_hp_mult - 1.0).abs() > f32::EPSILON {
            insert_stat_modifier(
                &mut source,
                "constitution",
                StatOp::More,
                mods.player_hp_mult - 1.0,
            );
        }
        if (mods.player_damage_mult - 1.0).abs() > f32::EPSILON {
            let more = mods.player_damage_mult - 1.0;
            for stat in ["physical_power", "spell_power", "mind_power"] {
                insert_stat_modifier(&mut source, stat, StatOp::More, more);
            }
        }
        commands.entity(player).try_insert(ChallengeApplied);
    }
}

/// 挑战词条对敌人的数值修正（生命/伤害倍率 → 属性修正）。
pub(crate) fn apply_challenges_to_enemies(
    mods: Res<ChallengeMods>,
    pending: Query<
        Entity,
        (
            With<Enemy>,
            With<combat::Modifiers>,
            Without<ChallengeApplied>,
        ),
    >,
    mut commands: Commands,
) {
    if !mods.is_active() {
        return;
    }
    for enemy in &pending {
        let mut source = commands.spawn(combat::ModifierOf(enemy));
        if (mods.enemy_hp_mult - 1.0).abs() > f32::EPSILON {
            insert_stat_modifier(
                &mut source,
                "constitution",
                StatOp::More,
                mods.enemy_hp_mult - 1.0,
            );
        }
        if (mods.enemy_damage_mult - 1.0).abs() > f32::EPSILON {
            insert_stat_modifier(
                &mut source,
                "strength",
                StatOp::More,
                mods.enemy_damage_mult - 1.0,
            );
        }
        commands.entity(enemy).try_insert(ChallengeApplied);
    }
}

/// 已应用挑战词条修正的单位。
#[derive(Component, Debug, Clone, Copy)]
pub(crate) struct ChallengeApplied;

/// 职业分支：玩家装配完成后，把所选分支的签名天赋追加到技能书末尾。
///
/// 追加到 `TalentLoadout` 后由 `sync_talents` 增量对账成实例（重复 id 自动跳过）。
pub(crate) fn apply_class_branch(
    mut commands: Commands,
    asset_server: Res<AssetServer>,
    class: Option<Res<ClassChoice>>,
    branch: Option<Res<BranchChoice>>,
    mut applied: ResMut<BranchApplied>,
    mut players: Query<(Entity, &mut TalentLoadout), With<Player>>,
    mut log: ResMut<CombatLog>,
) {
    if applied.0 {
        return;
    }
    let class = class.map_or(app_core::PlayerClass::Pyromancer, |choice| choice.0);
    let branch = branch.map_or(BranchChoice(0), |choice| *choice);
    let info = branch.resolve(class);
    if info.talents.is_empty() {
        applied.0 = true;
        return;
    }
    let Ok((player, mut loadout)) = players.single_mut() else {
        return;
    };
    for talent in info.talents {
        let handle = asset_server.load(content_asset::talent_path(talent));
        if loadout
            .0
            .iter()
            .any(|existing| existing.id() == handle.id())
        {
            continue;
        }
        loadout.0.push(handle);
    }
    // `TalentLoadout` 是普通字段，重复 insert 触发 `Changed` → `sync_talents` 建实例。
    commands.entity(player).insert(loadout.clone());
    applied.0 = true;
    log.push(
        app_core::LogKind::System,
        format!("BRANCH: {} / {}", class.label(), info.label),
    );
}
