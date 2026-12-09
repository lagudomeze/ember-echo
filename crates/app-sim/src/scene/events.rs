//! 幕间事件、波间商店、清波奖励的结算。
//!
//! 数据来自 `data/events` / `data/objects`；本模块只解释资源变化与奖励选项，
//! 不定义战斗规则。

use bevy::prelude::*;
use combat::Health;
use combat_rules::combat::systems::ApplyEffect;
use combat_rules::combat::talent_instance::{TalentLevel, TalentLevelUp, TalentList};
use combat_rules::components::Loadout;
use combat_rules::stat_modifiers::{StatOp, insert_stat_modifier};
use content_data::loaders::damage_loader;
use content_data::loaders::object_loader::ObjectAsset;
use content_data::loaders::scenario_loader::{ScenarioAsset, SpawnSpec};
use resource::{Current, PoolView};
use spatial::Footprint;
use std::collections::HashSet;
use talent::TalentParts;
use voxel::query::VoxelWorld;

use crate::gameplay::{EventChoice, RewardChoiceRequest, ShopChoice};
use app_core::display::display_talent;
use app_core::{
    BattleStats, CombatLog, EventOffer, GearQuality, Gold, MetaState, POTION_CAP, Player, Potions,
    RewardOffer, RewardOption, ShopItem, ShopOffer,
};

use super::{
    ArenaAssets, EventCatalog, event_asset, is_boss_npc, look_for_npc, roll_loot_with_bonus,
    spawn_unit, summon_tiles,
};

/// 场景显示名（name 为空时退回 id）。
pub(crate) fn scenario_display_name(scenario: &ScenarioAsset) -> String {
    if scenario.name.trim().is_empty() {
        scenario.id.clone()
    } else {
        scenario.name.clone()
    }
}

/// 波次推进：当前波清空（或超时）→ 下一波；最后一波清空 → CLEAR。
/// 结算玩家选择的清波奖励：回血或给指定技能 +1 级，然后清空奖励（下一帧恢复刷波）。
/// 按当前金币生成商店货架（买得起才上架；空 = 不开店）。
pub(crate) fn shop_items_for(
    gold: u32,
    potions: u32,
    consumables: app_core::Consumables,
) -> Vec<ShopItem> {
    let mut items = Vec::new();
    if gold >= 5 {
        items.push(ShopItem::Heal {
            amount: 20,
            cost: 5,
        });
    }
    if gold >= 12 {
        items.push(ShopItem::Might {
            strength: 2,
            armor: 1,
            cost: 12,
        });
    }
    if gold >= 8 && potions < POTION_CAP {
        items.push(ShopItem::Potion { count: 1, cost: 8 });
    }
    if gold >= 9 && consumables.fire_flasks < app_core::CONSUMABLE_CAP {
        items.push(ShopItem::FireFlask { cost: 9 });
    }
    if gold >= 10 && consumables.traps < app_core::CONSUMABLE_CAP {
        items.push(ShopItem::Trap { cost: 10 });
    }
    items
}

/// 结算幕间随机事件：选择一项（金币 / 30 秒 empower），或跳过。
/// 事件结算要改的一批资源（打包成 `SystemParam`：新增字段不再增加系统参数数量）。
#[derive(bevy::ecs::system::SystemParam)]
pub(crate) struct EventResources<'w> {
    gold: ResMut<'w, Gold>,
    potions: ResMut<'w, Potions>,
    stats: ResMut<'w, BattleStats>,
    quality: ResMut<'w, GearQuality>,
    random: ResMut<'w, combat::Random>,
    arena_assets: Res<'w, ArenaAssets>,
}

/// 事件选项的色调判定（打开面板与结算音效共用同一份规则）。
pub(crate) fn event_option_tone(
    option: &content_data::loaders::event_loader::EventOption,
) -> app_core::EventTone {
    let gimmick = option.object.is_some()
        || option.gamble
        || option.spawn.is_some()
        || !option.modifiers.is_empty()
        || option.effect.is_some();
    app_core::EventTone::classify(
        option.gold,
        option.potions,
        option.heal,
        option.hp_cost,
        gimmick,
    )
}

pub(crate) fn resolve_event(
    mut choices: MessageReader<EventChoice>,
    mut event: ResMut<EventOffer>,
    event_assets: Res<Assets<content_data::loaders::event_loader::EventAsset>>,
    catalog: Res<EventCatalog>,
    mut players: ParamSet<(
        Query<PoolView<Health>, With<Player>>,
        Query<&mut Current<Health>, With<Player>>,
        Query<Entity, With<Player>>,
    )>,
    mut effects: MessageWriter<ApplyEffect>,
    mut commands: Commands,
    mut loadouts: Query<&mut Loadout, With<Player>>,
    objects: Res<Assets<ObjectAsset>>,
    voxel: Res<VoxelWorld>,
    footprints: Query<&Footprint, With<Player>>,
    mut resources: EventResources,
    mut tone_sfx: MessageWriter<crate::gameplay::EventResolvedTone>,
    mut meta: ResMut<MetaState>,
    mut log: ResMut<CombatLog>,
) {
    if !event.is_active() {
        return;
    }
    let Some(choice) = choices.read().last() else {
        return;
    };
    let Some(id) = event.event_id.clone() else {
        event.clear();
        return;
    };
    let Some(index) = choice.choose else {
        log.push(app_core::LogKind::System, "EVENT: skipped".to_string());
        event.clear();
        return;
    };
    let Some(asset) = event_asset(&event_assets, &catalog, &id).cloned() else {
        event.clear();
        return;
    };
    let Some(option) = asset.options.get(index).cloned() else {
        event.clear();
        return;
    };
    // 剧情旗标条件（连锁事件）：缺失时锁定，保持面板打开。
    let flag_locked = option
        .requires
        .as_deref()
        .is_some_and(|flag| !app_core::has_event_flag(&meta.profile, flag));
    if flag_locked {
        log.push(
            app_core::LogKind::Info,
            "EVENT: choice locked (story flag missing)".to_string(),
        );
        return;
    }

    // 资源条件不满足（金币/药水不足）：保持面板打开，只写提示。
    let gold_locked = option.gold < 0 && resources.gold.0 < option.gold.unsigned_abs();
    let potion_locked = option.potions < 0 && resources.potions.0 < option.potions.unsigned_abs();
    if gold_locked || potion_locked {
        log.push(
            app_core::LogKind::Info,
            "EVENT: choice locked (not enough gold/potions)".to_string(),
        );
        return;
    }

    // ① 资源变化：金币 / 药水。
    if option.gold != 0 {
        if option.gold > 0 {
            resources.gold.0 = resources.gold.0.saturating_add(option.gold.unsigned_abs());
        } else {
            resources.gold.0 = resources.gold.0.saturating_sub(option.gold.unsigned_abs());
        }
    }
    if option.potions != 0 {
        if option.potions > 0 {
            resources.potions.0 = resources
                .potions
                .0
                .saturating_add(option.potions.unsigned_abs())
                .min(POTION_CAP);
        } else {
            resources.potions.0 = resources
                .potions
                .0
                .saturating_sub(option.potions.unsigned_abs());
        }
    }

    // ② 生命：先扣代价再回血，最后按上限夹住。
    let max_hp = players.p0().single().ok().map(|view| view.max());
    if (option.heal != 0 || option.hp_cost != 0)
        && let Ok(mut current) = players.p1().single_mut()
    {
        let delta = value::Milli::from_int(option.heal - option.hp_cost);
        let mut next = current.current() + delta;
        if next < value::Milli::ZERO {
            next = value::Milli::ZERO;
        }
        if let Some(max_hp) = max_hp {
            next = next.min(max_hp);
        }
        *current.mut_current() = next;
    }

    // ③ 状态效果：走既有 Effect 管线。
    if let Some(effect) = &option.effect
        && let Ok(player) = players.p2().single()
    {
        effects.write(ApplyEffect {
            target: player,
            effect: effect.clone(),
            stacks: option.stacks,
            power: value::Milli::from_int(500),
            kind: damage_loader::PowerKind::Spell,
        });
    }

    // ④ 直接发放装备：按品类落到四槽（诅咒装备也在这里自动上身）。
    let mut granted = None;
    if let Some(handle) = &option.object
        && let Some(object) = objects.get(handle)
        && let Ok(mut loadout) = loadouts.single_mut()
    {
        if object.is_weapon() {
            loadout.weapon = Some(handle.clone());
        } else if object.is_shield() {
            loadout.offhand = Some(handle.clone());
        } else if object.is_armor() {
            loadout.armor = Some(handle.clone());
        } else if object.is_accessory() {
            loadout.accessory = Some(handle.clone());
        }
        if object.has_curse() {
            resources.stats.curses_equipped = resources.stats.curses_equipped.saturating_add(1);
        }
        granted = Some(object.id.clone());
    }

    // ④b 赌装备：从当前掉落池随机抽一件 + 随机稀有度/词缀（风险/收益都由随机决定）。
    let mut gambled = None;
    if option.gamble
        && let Ok(player) = players.p2().single()
        && let Ok(mut loadout) = loadouts.single_mut()
        && !resources.arena_assets.loot_pool.is_empty()
    {
        let index = resources
            .random
            .choose_index(resources.arena_assets.loot_pool.len());
        let handle = resources.arena_assets.loot_pool[index].clone();
        if let Some(object) = objects.get(&handle) {
            let roll = roll_loot_with_bonus(&mut resources.random, 0);
            let slot = if object.is_weapon() {
                loadout.weapon = Some(handle.clone());
                Some(&mut resources.quality.weapon)
            } else if object.is_shield() {
                loadout.offhand = Some(handle.clone());
                Some(&mut resources.quality.offhand)
            } else if object.is_armor() {
                loadout.armor = Some(handle.clone());
                Some(&mut resources.quality.armor)
            } else if object.is_accessory() {
                loadout.accessory = Some(handle.clone());
                Some(&mut resources.quality.accessory)
            } else {
                None
            };
            if let Some(slot) = slot {
                *slot = Some(roll.rarity);
                let bonus = roll.rarity.bonus();
                insert_stat_modifier(
                    &mut commands.entity(player),
                    roll.affix.stat(),
                    StatOp::Add,
                    bonus as f32,
                );
                if object.has_curse() {
                    resources.stats.curses_equipped =
                        resources.stats.curses_equipped.saturating_add(1);
                }
                gambled = Some(format!("{} [{}]", object.id, roll.rarity.label()));
            }
        }
    }

    // ④c 召唤伏击：在玩家身边刷一个敌人（选择"打"要付出战斗代价）。
    let mut ambushed = None;
    if let (Some(npc), Some(patch)) = (&option.spawn, &option.spawn_patch)
        && let Ok(player_footprint) = footprints.single()
    {
        let occupied = HashSet::new();
        let tiles = summon_tiles(player_footprint.origin, 2, 1, &occupied, |pos| {
            voxel.is_walkable(pos)
        });
        if let Some(at) = tiles.first() {
            spawn_unit(
                &mut commands,
                patch.clone(),
                &SpawnSpec {
                    npc: npc.clone(),
                    at: [at.x, at.y],
                    boss: is_boss_npc(npc),
                },
                look_for_npc(npc),
                true,
            );
            ambushed = Some(npc.clone());
        }
    }

    // ⑤ 本局永久属性修正：挂 `ModifierOf` 实体（与装备/挑战同一条重算链）。
    if !option.modifiers.is_empty()
        && let Ok(player) = players.p2().single()
    {
        let mut source = commands.spawn(combat::ModifierOf(player));
        for modifier in &option.modifiers {
            let op = match modifier.op {
                content_data::loaders::object_loader::ObjectModifierOp::Set
                | content_data::loaders::object_loader::ObjectModifierOp::Add => StatOp::Add,
                content_data::loaders::object_loader::ObjectModifierOp::Mul => StatOp::Mul,
                content_data::loaders::object_loader::ObjectModifierOp::More => StatOp::More,
            };
            insert_stat_modifier(&mut source, &modifier.stat, op, modifier.value);
        }
    }

    let summary = {
        let mut parts = Vec::new();
        if option.gold != 0 {
            parts.push(format!("{:+} GOLD", option.gold));
        }
        if option.potions != 0 {
            parts.push(format!("{:+} POTION", option.potions));
        }
        if option.heal != 0 {
            parts.push(format!("+{} HP", option.heal));
        }
        if option.hp_cost != 0 {
            parts.push(format!("-{} HP", option.hp_cost));
        }
        if option.effect.is_some() {
            parts.push("gain effect".to_string());
        }
        if !option.modifiers.is_empty() {
            parts.push("stat boost".to_string());
        }
        parts.join(" / ")
    };
    resources.stats.events_resolved = resources.stats.events_resolved.saturating_add(1);
    let grant = granted.map_or(String::new(), |id| format!("  GRANTED: {id}"));
    let gambled = gambled.map_or(String::new(), |text| format!("  GAMBLE: {text}"));
    let ambushed = ambushed.map_or(String::new(), |npc| format!("  AMBUSH: {npc}"));
    log.push(
        app_core::LogKind::System,
        format!(
            "EVENT {}: {}{}{grant}{gambled}{ambushed}",
            asset.title,
            option.label,
            if summary.is_empty() {
                String::new()
            } else {
                format!(" ({summary})")
            }
        ),
    );
    tone_sfx.write(crate::gameplay::EventResolvedTone {
        tone: event_option_tone(&option),
    });
    // 写入剧情旗标（连锁事件：后序事件选项据此解锁）。
    if let Some(flag) = option.sets.as_deref()
        && app_core::set_event_flag(&mut meta.profile, flag)
    {
        meta.dirty = true;
        log.push(app_core::LogKind::System, format!("FLAG: {flag}"));
        // 完成连锁时给一份即时战利品（+1 药水 + 赋能），让链的回报可感知。
        if flag == "covenant" || flag == "reward" || flag == "verdict" {
            resources.potions.0 = resources.potions.0.saturating_add(1).min(POTION_CAP);
            if let Ok(player) = players.p2().single() {
                effects.write(ApplyEffect {
                    target: player,
                    effect: resources.arena_assets.reward_empower.clone(),
                    stacks: 1,
                    power: value::Milli::from_int(500),
                    kind: damage_loader::PowerKind::Spell,
                });
            }
            log.push(
                app_core::LogKind::System,
                format!("CHAIN COMPLETE: {flag} (+1 potion, EMPOWER)"),
            );
        }
    }

    event.clear();
}
/// 清波奖励池：从 5 个常规奖励 + 可选技能升级里随机抽 3 个（Fisher-Yates）。
///
/// 用共享随机流挑选，`Random` 同种子 → 同一组奖励（回放/测试可复现）。
pub fn pick_reward_options(
    random: &mut combat::Random,
    upgrade: Option<Entity>,
) -> Vec<RewardOption> {
    let mut pool = vec![
        RewardOption::Heal { amount: 20 },
        RewardOption::Empower { seconds: 30 },
        RewardOption::Growth {
            strength: 2,
            armor: 1,
        },
        RewardOption::Boon {
            boon: app_core::BoonKind::Vigor,
        },
        RewardOption::Boon {
            boon: app_core::BoonKind::Focus,
        },
    ];
    if let Some(talent) = upgrade {
        pool.push(RewardOption::UpgradeTalent { talent });
    }
    for index in (1..pool.len()).rev() {
        let swap = random.choose_index(index + 1);
        pool.swap(index, swap);
    }
    pool.truncate(3);
    pool
}
/// 结算商店操作：购买（扣金币 + 应用效果）或跳过，然后关闭商店。
#[expect(
    clippy::too_many_arguments,
    reason = "商店结算要同时扣金币/改生命/写效果消息/写日志，显式展开便于核对"
)]
pub(crate) fn resolve_shop_choice(
    mut choices: MessageReader<ShopChoice>,
    mut shop: ResMut<ShopOffer>,
    mut gold: ResMut<Gold>,
    mut potions: ResMut<Potions>,
    mut consumables: ResMut<app_core::Consumables>,
    assets: Res<ArenaAssets>,
    players_q: Query<Entity, With<Player>>,
    mut healths: ParamSet<(
        Query<PoolView<Health>, With<Player>>,
        Query<&mut Current<Health>, With<Player>>,
    )>,
    mut effects: MessageWriter<ApplyEffect>,
    mut purchase_sfx: MessageWriter<crate::gameplay::PurchaseSfx>,
    mut log: ResMut<CombatLog>,
) {
    if !shop.is_active() {
        return;
    }
    let Some(choice) = choices.read().last() else {
        return;
    };
    let Some(buy) = choice.buy else {
        log.push(app_core::LogKind::System, "SHOP: continue".to_string());
        shop.clear();
        return;
    };
    let Some(item) = shop.items.get(buy).copied() else {
        return;
    };
    let cost = item.cost();
    if gold.0 < cost {
        log.push(
            app_core::LogKind::System,
            "SHOP: not enough gold".to_string(),
        );
        return;
    }
    gold.0 -= cost;
    let Ok(actor) = players_q.single() else {
        return;
    };
    match item {
        ShopItem::Heal { amount, .. } => {
            let max_hp = healths.p0().single().ok().map(|view| view.max());
            if let Ok(mut current) = healths.p1().single_mut() {
                let healed = match max_hp {
                    Some(max_hp) => {
                        (current.current() + value::Milli::from_int(amount)).min(max_hp)
                    }
                    None => current.current() + value::Milli::from_int(amount),
                };
                *current.mut_current() = healed;
            }
            log.push(
                app_core::LogKind::System,
                format!("BOUGHT: heal +{amount} (gold {})", gold.0),
            );
        }
        ShopItem::Potion { count, .. } => {
            potions.0 = (potions.0 + count).min(POTION_CAP);
            log.push(
                app_core::LogKind::System,
                format!("BOUGHT: potion x{count} ({} held)", potions.0),
            );
        }
        ShopItem::Might {
            strength, armor, ..
        } => {
            effects.write(ApplyEffect {
                target: actor,
                effect: assets.reward_might.clone(),
                stacks: 1,
                power: value::Milli::from_int(500),
                kind: damage_loader::PowerKind::Spell,
            });
            log.push(
                app_core::LogKind::System,
                format!(
                    "BOUGHT: might +{strength} STR/+{armor} ARMOR (gold {})",
                    gold.0
                ),
            );
        }
        ShopItem::FireFlask { .. } => {
            consumables.fire_flasks = (consumables.fire_flasks + 1).min(app_core::CONSUMABLE_CAP);
            log.push(
                app_core::LogKind::System,
                format!(
                    "BOUGHT: fire flask x1 ({} held, gold {})",
                    consumables.fire_flasks, gold.0
                ),
            );
        }
        ShopItem::Trap { .. } => {
            consumables.traps = (consumables.traps + 1).min(app_core::CONSUMABLE_CAP);
            log.push(
                app_core::LogKind::System,
                format!(
                    "BOUGHT: trap x1 ({} held, gold {})",
                    consumables.traps, gold.0
                ),
            );
        }
    }
    purchase_sfx.write(crate::gameplay::PurchaseSfx);
    shop.clear();
}

#[expect(
    clippy::too_many_arguments,
    reason = "奖励结算要同时改生命/写升级消息/写日志，显式展开便于核对结算路径"
)]
pub(crate) fn resolve_reward_choice(
    mut choices: MessageReader<RewardChoiceRequest>,
    mut reward: ResMut<RewardOffer>,
    assets: Res<ArenaAssets>,
    players: Query<(Entity, &TalentList), With<Player>>,
    mut effects: MessageWriter<ApplyEffect>,
    mut healths: ParamSet<(
        Query<PoolView<Health>, With<Player>>,
        Query<&mut Current<Health>, With<Player>>,
    )>,
    talents: Query<TalentParts>,
    levels: Query<&TalentLevel>,
    mut level_ups: MessageWriter<TalentLevelUp>,
    mut log: ResMut<CombatLog>,
) {
    let Some(request) = choices.read().last() else {
        return;
    };
    if !reward.is_active() {
        return;
    }
    let Some(option) = reward.options.get(request.option).copied() else {
        return;
    };
    match option {
        RewardOption::Heal { amount } => {
            let max_hp = healths.p0().single().ok().map(|view| view.max());
            if let Ok(mut current) = healths.p1().single_mut() {
                let healed = match max_hp {
                    Some(max_hp) => {
                        (current.current() + value::Milli::from_int(amount)).min(max_hp)
                    }
                    None => current.current() + value::Milli::from_int(amount),
                };
                *current.mut_current() = healed;
                log.push(
                    app_core::LogKind::System,
                    format!("REWARD: healed {amount} HP"),
                );
            }
        }
        RewardOption::Empower { seconds } => {
            let Ok((actor, _)) = players.single() else {
                return;
            };
            effects.write(ApplyEffect {
                target: actor,
                effect: assets.reward_empower.clone(),
                stacks: 1,
                power: value::Milli::from_int(500),
                kind: damage_loader::PowerKind::Spell,
            });
            log.push(
                app_core::LogKind::System,
                format!("REWARD: empower (+2 STR/ARMOR, {seconds}s)"),
            );
        }
        RewardOption::Growth { strength, armor } => {
            let Ok((actor, _)) = players.single() else {
                return;
            };
            effects.write(ApplyEffect {
                target: actor,
                effect: assets.reward_might.clone(),
                stacks: 1,
                power: value::Milli::from_int(500),
                kind: damage_loader::PowerKind::Spell,
            });
            log.push(
                app_core::LogKind::System,
                format!("REWARD: growth (+{strength} STR, +{armor} ARMOR)"),
            );
        }
        RewardOption::Boon { boon } => {
            let Ok((actor, _)) = players.single() else {
                return;
            };
            let Some(effect) = assets
                .boon_effects
                .get(
                    app_core::BoonKind::ALL
                        .iter()
                        .position(|kind| *kind == boon)
                        .unwrap_or(0),
                )
                .cloned()
            else {
                return;
            };
            effects.write(ApplyEffect {
                target: actor,
                effect,
                stacks: 1,
                power: value::Milli::from_int(500),
                kind: damage_loader::PowerKind::Spell,
            });
            log.push(
                app_core::LogKind::System,
                format!("REWARD: boon {}", app_core::BoonKind::effect_id(boon)),
            );
        }
        RewardOption::UpgradeTalent { talent } => {
            let Ok((actor, _)) = players.single() else {
                return;
            };
            let level = levels.get(talent).map_or(1, |level| level.0);
            let name = talents.get(talent).map_or_else(
                |_| "skill".to_string(),
                |parts| display_talent(parts.name(), parts.id()),
            );
            level_ups.write(TalentLevelUp {
                actor,
                talent,
                levels: 1,
            });
            log.push(
                app_core::LogKind::System,
                format!("REWARD: {name} Lv{}", level.saturating_add(1)),
            );
        }
    }
    reward.clear();
}
