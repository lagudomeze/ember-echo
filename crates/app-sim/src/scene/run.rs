//! 单局推进：波次状态机、场景就绪、图鉴与计时，以及局内的掉落/偏好/挑战系统。
//!
//! 子模块：
//! - [`loot`]：击败清理、掉落与破板奖励；
//! - [`prefs`]：音频、色觉与战绩导出；
//! - [`challenges`]：挑战词条与职业分支。

mod challenges;
mod loot;
mod prefs;

pub(crate) use challenges::{
    apply_challenges_to_enemies, apply_challenges_to_player, apply_class_branch, load_challenges,
};
pub(crate) use loot::{
    despawn_defeated_enemies, grant_boss_loot, grant_elite_loot, handle_plate_breaks,
};
pub use loot::{roll_loot, roll_loot_with_bonus};
pub(crate) use prefs::{
    handle_cycle_color_vision, handle_export_result, handle_toggle_mute, handle_volume,
};

use bevy::prelude::*;
use combat::Health;
use combat_rules::combat::talent_instance::{TalentLevel, TalentList};
use combat_rules::effects::{EffectInstance, EffectOf};
use content_data::loaders::effect_loader::EffectAsset;
use resource::PoolView;
use talent::TalentParts;
use voxel::query::VoxelWorld;

use crate::gameplay::MetaShopChoice;
use app_core::{ArenaState, CombatLog, MetaState, Player, RunTimer};

use super::{
    ActResources, ArenaAssets, ChallengeCtx, Enemy, ProfilePath, SceneReady,
    WAVE_CLEAR_FALLBACK_DELAY, WAVE_SPAWN_GRACE, WaveEconomy, WaveTracker, event_asset,
    event_for_next_act, event_option_tone, meta_shop_items, pick_reward_options,
    scenario_display_name, shop_items_for, spawn_wave, write_meta_profile,
};

#[expect(
    clippy::too_many_arguments,
    reason = "波次推进 + 波次奖励在一个系统里完成，避免两个系统对同一状态做跨帧协调"
)]
pub(crate) fn wave_progress(
    mut commands: Commands,
    assets: Res<ArenaAssets>,
    mut state: ResMut<ArenaState>,
    mut tracker: ResMut<WaveTracker>,
    enemies: Query<Entity, With<Enemy>>,
    time: Res<Time>,
    talents: Query<TalentParts>,
    levels: Query<&TalentLevel>,
    players: Query<(Entity, &TalentList), With<Player>>,
    mut economy: WaveEconomy,
    challenge: ChallengeCtx,
    mut meta_choices: MessageReader<MetaShopChoice>,
    path: Res<ProfilePath>,
    mut act: ActResources,
    mut abyss: MessageWriter<crate::gameplay::AbyssMilestone>,
    mut log: ResMut<CombatLog>,
) {
    // 幕间 meta 商店结算（放在最前：等玩家买/跳过后才允许 advance_act 进入下一幕）。
    if act.meta_shop.is_active() {
        if let Some(choice) = meta_choices.read().last() {
            let next_act = act.meta_shop.next_act;
            match choice.buy {
                Some(index) => {
                    if let Some(item) = act.meta_shop.items.get(index).copied() {
                        let cost = item.cost();
                        if act.meta.profile.embers >= cost {
                            act.meta.profile.embers -= cost;
                            act.meta
                                .profile
                                .upgrades
                                .push(item.upgrade_id().to_string());
                            act.meta.dirty = true;
                            log.push(
                                app_core::LogKind::System,
                                format!(
                                    "META: bought {} (embers {})",
                                    item.upgrade_id(),
                                    act.meta.profile.embers
                                ),
                            );
                        } else {
                            log.push(
                                app_core::LogKind::Info,
                                "META SHOP: not enough embers".to_string(),
                            );
                        }
                    }
                }
                None => {
                    log.push(app_core::LogKind::System, "META SHOP: continue".to_string());
                }
            }
            act.meta_shop.clear();
            act.pending_act.0 = Some(next_act);
            if let Err(error) = write_meta_profile(&path.0, &act.meta.profile) {
                log.push(
                    app_core::LogKind::Info,
                    format!("META: save failed: {error}"),
                );
            }
        }
        return;
    }

    if !assets.player_spawned || state.failed || state.cleared {
        return;
    }
    let Some(scenario) = assets.scenario_data.as_ref() else {
        return;
    };
    let now = time.elapsed_secs();
    let elapsed = tracker.wave_started_at.map_or(0.0, |started| now - started);
    let alive = enemies.iter().count();

    // 至少过 WAVE_SPAWN_GRACE 才允许"清空"判定；超时兜底防止卡关。
    if elapsed < WAVE_SPAWN_GRACE {
        return;
    }
    if alive > 0 && elapsed < WAVE_CLEAR_FALLBACK_DELAY {
        return;
    }

    // 正在选奖励：先不刷下一波（resolve_reward_choice 结算后清空）。
    if economy.reward.is_active() {
        return;
    }
    // 正在逛商店：先不刷下一波（resolve_shop_choice 结算后清空）。
    if economy.shop.is_active() {
        return;
    }
    // 正在逛跨局 meta 商店：先不进入下一幕（resolve_meta_shop 结算后清空）。
    if act.meta_shop.is_active() {
        return;
    }
    // 正在幕间随机事件：先不进入下一幕（resolve_event 结算后清空）。
    if act.event.is_active() {
        return;
    }

    if tracker.spawned_waves < scenario.wave_count() {
        // 清完一波：弹出二选一奖励（回血 / 指定技能升级），玩家按键后再刷下一波。
        if tracker.spawned_waves >= 1 && tracker.rewarded_wave < tracker.spawned_waves {
            let mut upgrade = None;
            if let Ok((_, list)) = players.single() {
                let count = list.collection().len();
                for offset in 0..count {
                    let index = (tracker.spawned_waves + offset) % count;
                    let Some(&instance) = list.collection().get(index) else {
                        continue;
                    };
                    let level = levels.get(instance).map_or(1, |level| level.0);
                    let Ok(parts) = talents.get(instance) else {
                        continue;
                    };
                    if level < parts.max_level() {
                        upgrade = Some(instance);
                        break;
                    }
                }
            }
            let options = pick_reward_options(&mut act.random, upgrade);
            economy.reward.options = options;
            economy.reward.cleared_wave = tracker.spawned_waves as u32;
            tracker.rewarded_wave = tracker.spawned_waves;
            log.push(
                app_core::LogKind::System,
                "WAVE CLEAR - choose reward: [1] HEAL, [2] UPGRADE, [3] EMPOWER, [4] GROWTH"
                    .to_string(),
            );
            return;
        }

        // 清完一波且奖励已领：按金币开波间商店（买得起才有）。
        if tracker.spawned_waves >= 1 && tracker.shop_wave < tracker.spawned_waves {
            let items = shop_items_for(economy.gold.0, act.potions.0, *act.consumables);
            if !items.is_empty() {
                economy.shop.items = items;
                economy.shop.cleared_wave = tracker.spawned_waves as u32;
                tracker.shop_wave = tracker.spawned_waves;
                log.push(
                    app_core::LogKind::System,
                    format!(
                        "SHOP - GOLD {}  [1]/[2] buy, SPACE continue",
                        economy.gold.0
                    ),
                );
                return;
            }
        }

        // 还有下一波：生成并推进计数。
        let next = tracker.spawned_waves;
        spawn_wave(
            &mut commands,
            &assets,
            &challenge.world,
            challenge.mods.as_ref().map_or(0, |mods| mods.extra_enemies),
            next,
            challenge
                .mods
                .as_ref()
                .map_or(0.0, |mods| mods.elite_chance),
        );
        tracker.spawned_waves += 1;
        tracker.wave_started_at = Some(now);
        state.wave = tracker.spawned_waves as u32;
        if let Some(wave) = scenario.wave(next)
            && !wave.log.is_empty()
        {
            log.push(app_core::LogKind::System, wave.log.clone());
        }
        return;
    }

    // 无尽模式：打穿原始幕数后继续生成下一幕（死亡才结算）。
    if let Some(endless) = act.endless.as_deref().copied().filter(|mode| mode.0)
        && assets.act_index + 1 >= act.plan.acts.len()
    {
        // 首次打穿原始幕数：计一次通关（无尽里 `arena.cleared` 永远不会置位）。
        if !act.meta.endless_cleared {
            act.meta.endless_cleared = true;
            act.meta.profile.runs_cleared = act.meta.profile.runs_cleared.saturating_add(1);
            act.meta.dirty = true;
            log.push(
                app_core::LogKind::System,
                format!(
                    "ENDLESS: base run cleared (runs {}) - keep going!",
                    act.meta.profile.runs_cleared
                ),
            );
        }
        let next = assets.act_index + 1;
        // 每幕多生成一张递增难度的程序化地图。
        act.plan.acts.push(endless.extra_act_map(next));
        act.pending_act.0 = Some(next);
        state.act_count = act.plan.acts.len() as u32;
        log.push(
            app_core::LogKind::System,
            format!(
                "ENDLESS ACT {} - the rift deepens (rewards +{}%)",
                next + 1,
                ((app_core::depth_reward_multiplier(next as u32 + 1) - 1.0) * 100.0).round() as u32
            ),
        );
        if matches!(
            next + 1,
            10 | 15
                | 20
                | 25
                | 30
                | 35
                | 40
                | 45
                | 50
                | 60
                | 70
                | 75
                | 90
                | 100
                | 120
                | 150
                | 170
                | 190
                | 200
        ) {
            abyss.write(crate::gameplay::AbyssMilestone {
                act: (next + 1) as u32,
            });
            log.push(
                app_core::LogKind::Crit,
                format!("ABYSS MILESTONE: act {} - enemies surge!", next + 1),
            );
        }
        return;
    }

    // 本幕最后一波清空：还有下一幕 → 先触发幕间事件，再开 meta 商店；否则整局通关。
    if assets.act_index + 1 < act.plan.acts.len() {
        let next_act = assets.act_index + 1;
        if tracker.event_act <= assets.act_index
            && let Some(id) = event_for_next_act(next_act)
            && let Some(event) = event_asset(&act.events, &act.catalog, id)
        {
            tracker.event_act = assets.act_index + 1;
            act.event.event_id = Some(event.id.clone());
            act.event.title = event.title.clone();
            act.event.body = event.body.clone();
            act.event.options = event
                .options
                .iter()
                .map(|option| (option.label.clone(), option.detail.clone()))
                .collect();
            act.event.tones = event.options.iter().map(event_option_tone).collect();
            act.event.locked = event
                .options
                .iter()
                .map(|option| {
                    let gold_need = option.gold < 0 && act.gold.0 < option.gold.unsigned_abs();
                    let potion_need =
                        option.potions < 0 && act.potions.0 < option.potions.unsigned_abs();
                    let missing_flag = option
                        .requires
                        .as_deref()
                        .is_some_and(|flag| !app_core::has_event_flag(&act.meta.profile, flag));
                    if missing_flag {
                        "LOCKED".to_string()
                    } else if gold_need {
                        format!("NEED {}G", option.gold.unsigned_abs())
                    } else if potion_need {
                        format!("NEED {} POT", option.potions.unsigned_abs())
                    } else {
                        String::new()
                    }
                })
                .collect();
            act.event.icons = event
                .options
                .iter()
                .map(|option| {
                    app_core::event_option_icon(
                        option.gold,
                        option.potions,
                        option.heal,
                        option.hp_cost,
                        option.object.is_some(),
                        option.spawn.is_some() || option.gamble,
                    )
                })
                .collect();
            act.event.previews = event
                .options
                .iter()
                .map(|option| {
                    app_core::event_option_preview(
                        option.gold,
                        option.potions,
                        option.heal,
                        option.hp_cost,
                        option.object.is_some(),
                        option.spawn.is_some() || option.gamble,
                        option.modifiers.len(),
                    )
                })
                .collect();
            act.event.active = true;
            log.push(
                app_core::LogKind::System,
                format!("EVENT - {}  [1]/[2] choose, SPACE skip", event.title),
            );
            return;
        }
        let items = meta_shop_items(&act.meta.profile);
        if !items.is_empty() {
            act.meta_shop.items = items;
            act.meta_shop.next_act = assets.act_index + 1;
            act.meta_shop.active = true;
            log.push(
                app_core::LogKind::System,
                format!(
                    "META SHOP - EMBERS {}  [1-3] buy, SPACE continue",
                    act.meta.profile.embers
                ),
            );
            return;
        }
        act.pending_act.0 = Some(assets.act_index + 1);
        log.push(
            app_core::LogKind::System,
            format!("ACT CLEAR! {} secured", scenario_display_name(scenario)),
        );
        return;
    }
    state.cleared = true;
    log.push(
        app_core::LogKind::System,
        format!("CLEAR! {} is safe", scenario_display_name(scenario)),
    );
}

/// 场景就绪：玩家已有非空 `TalentList`，且所有实例的参数组件都已 apply。
pub(crate) fn check_scene_ready(
    assets: Res<ArenaAssets>,
    world: Res<VoxelWorld>,
    players: Query<(PoolView<Health>, &TalentList), With<Player>>,
    talents: Query<TalentParts>,
    mut ready: ResMut<SceneReady>,
) {
    if ready.ready || !assets.player_spawned || world.is_empty() {
        return;
    }
    let player_loaded = players.iter().any(|(_, list)| {
        !list.is_empty()
            && list
                .collection()
                .iter()
                .all(|&instance| talents.get(instance).is_ok())
    });
    if player_loaded {
        ready.ready = true;
    }
}

/// 余烬契约随「召唤余烬精灵」天赋等级加层：等级 → 契约层数（1..=5）。
///
/// 效果数据每层 +1 力量/+1 护甲，所以契约强度 = 天赋等级，升级天赋会即时反映到属性上。
/// 只在层数变化时写 `EffectInstance`（改变会触发属性重算）。
pub(crate) fn scale_familiar_bond_with_talent_level(
    players: Query<(Entity, &TalentList), With<Player>>,
    talents: Query<(&talent::TalentId, &TalentLevel)>,
    mut bonds: Query<(&mut EffectInstance, &EffectOf)>,
    assets: Res<Assets<EffectAsset>>,
) {
    let Ok((player, list)) = players.single() else {
        return;
    };
    let level = list
        .collection()
        .iter()
        .filter_map(|instance| talents.get(*instance).ok())
        .find(|(id, _)| id.0 == "summon_familiar")
        .map_or(0, |(_, level)| level.0.clamp(1, 5));
    if level == 0 {
        return;
    }
    for (mut instance, host) in &mut bonds {
        if host.0 != player {
            continue;
        }
        let is_familiar_bond = assets
            .get(&instance.effect)
            .is_some_and(|asset| asset.id == "familiar_bond");
        if is_familiar_bond && instance.stacks != level {
            instance.stacks = level;
        }
    }
}

/// 图鉴：场景就绪后把本波次里的敌人 id 记进 meta 档案（每个 id 只记一次）。
///
/// 用场景数据的 npc 列表而不是击杀事件：见过/交过手就解锁，Boss 也覆盖。
pub(crate) fn track_bestiary(
    assets: Res<ArenaAssets>,
    mut meta: ResMut<MetaState>,
    mut log: ResMut<CombatLog>,
) {
    if !meta.loaded {
        return;
    }
    let Some(scenario) = assets.scenario_data.as_ref() else {
        return;
    };
    let mut seen: Vec<String> = Vec::new();
    for wave in &scenario.waves {
        for spawn in &wave.enemies {
            seen.push(spawn.npc.clone());
        }
    }
    let act = assets.act_index as u32 + 1;
    let added = app_core::record_bestiary(&mut meta.profile, &seen, act);
    if added > 0 {
        meta.dirty = true;
        log.push(
            app_core::LogKind::Info,
            format!(
                "BESTIARY: +{added} ({})",
                app_core::bestiary_progress(&meta.profile)
            ),
        );
    }
}

/// 本局计时：只在"进行中"（未通关/未阵亡）累计固定步长时间。
pub(crate) fn tick_run_timer(
    time: Res<Time<Fixed>>,
    arena: Res<ArenaState>,
    mut timer: ResMut<RunTimer>,
) {
    if arena.cleared || arena.failed {
        return;
    }
    timer.advance(time.delta_secs());
}
