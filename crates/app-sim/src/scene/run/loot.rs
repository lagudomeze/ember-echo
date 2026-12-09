//! 击败结算：阵亡敌人清理、掉落掷点、精英/Boss 专属掉落与破板奖励。

use bevy::prelude::*;
use combat::Health;
use combat_rules::combat::plates::ArmorPlates;
use combat_rules::components::Loadout;
use combat_rules::stat_modifiers::{StatOp, insert_stat_modifier};
use content_data::loaders::object_loader::ObjectAsset;
use resource::PoolView;
use spatial::Footprint;

use app_core::display::display_name;
use app_core::{
    ArenaState, BattleStats, Boss, BossPhase, CombatLog, Elite, GearQuality, Gold, LootAffix,
    LootRarity, LootRoll, MetaState, Player, UnitDefeated,
};

use crate::scene::{ArenaAssets, Enemy, TEMPLAR_LOOT_GOLD, WEAVER_LOOT_GOLD};

/// 待检查阵亡的敌人：实体 + 生命池 + 显示名。
pub(crate) type DefeatedEnemies<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        PoolView<Health>,
        Option<&'static Name>,
        Has<Boss>,
        Has<Elite>,
    ),
    With<Enemy>,
>;

/// 敌人 HP 归零 → 写日志并 despawn（玩家死亡由 gameplay 的 `handle_player_death` 处理）。
pub(crate) fn despawn_defeated_enemies(
    mut commands: Commands,
    enemies: DefeatedEnemies,
    footprints: Query<&Footprint>,
    mut log: ResMut<CombatLog>,
    mut defeated: MessageWriter<UnitDefeated>,
) {
    for (entity, health, name, is_boss, is_elite) in &enemies {
        if !health.is_empty() {
            continue;
        }
        let raw_name = name.map_or_else(|| "Enemy".to_string(), |name| name.as_str().to_string());
        let name = display_name(&raw_name);
        log.push(app_core::LogKind::Kill, format!("{name} defeated"));
        // despawn 之前广播：渲染层要位置播死亡爆散，HUD 要播"击倒"提示。
        if let Ok(footprint) = footprints.get(entity) {
            defeated.write(UnitDefeated {
                unit: entity,
                pos: footprint.origin,
                hostile: true,
                boss: is_boss,
                elite: is_elite,
                name,
                npc: raw_name,
            });
        }
        commands.entity(entity).despawn();
    }
}

/// 掷一次掉落稀有度 + 词缀（纯函数，吃上层共享随机流）。
///
/// 稀有度权重：普通 60% / 稀有 30% / 史诗 10%；词缀从 4 种里等概率取。
pub fn roll_loot(random: &mut combat::Random) -> LootRoll {
    roll_loot_with_bonus(random, 0)
}

/// 带深度加成的掉落掷点（`bonus` = 加到掷点上的百分点点数；越高越好）。
pub fn roll_loot_with_bonus(random: &mut combat::Random, bonus: u32) -> LootRoll {
    let roll = random.choose_index(100) + bonus as usize;
    let rarity = match roll {
        0..=59 => LootRarity::Common,
        60..=89 => LootRarity::Rare,
        _ => LootRarity::Epic,
    };
    let affix = LootAffix::ALL[random.choose_index(LootAffix::ALL.len())];
    LootRoll { rarity, affix }
}

/// 护甲板破碎 → 战斗日志 + 额外金币 + Boss 提前暴怒。
///
/// 破板联动（2026-12-05）：
/// 1. 数据里的 `break_gold` 直接进玩家金币（奖励"打部位"）；
/// 2. Boss 的板子全破 → 立刻进入阶段 2（复用阶段系统的增益+召唤），
///    形成"剥甲 = 加速进入狂暴"的取舍：不打甲可以慢磨血，打甲更快但更危险。
pub(crate) fn handle_plate_breaks(
    mut broken: MessageReader<combat_rules::combat::plates::PlateBroken>,
    plates: Query<&ArmorPlates>,
    mut bosses: Query<&mut BossPhase, With<Boss>>,
    names: Query<&Name>,
    mut gold: ResMut<Gold>,
    mut sfx: MessageWriter<crate::gameplay::BossPhaseChanged>,
    mut log: ResMut<CombatLog>,
) {
    for event in broken.read() {
        let owner = names
            .get(event.unit)
            .map(|name| display_name(name.as_str()))
            .unwrap_or_else(|_| format!("{:?}", event.unit));
        let part = display_name(&event.name);
        // 找这块板子的金币奖励（按名字匹配，破碎后板子已标记 broken 但仍在列表里）。
        let reward = plates
            .get(event.unit)
            .ok()
            .and_then(|armor| {
                armor
                    .plates
                    .iter()
                    .find(|plate| plate.name == event.name)
                    .map(|plate| plate.break_gold)
            })
            .unwrap_or(0);
        if reward > 0 {
            let reward = u32::try_from(reward).unwrap_or(0);
            gold.0 = gold.0.saturating_add(reward);
            log.push(
                app_core::LogKind::Kill,
                format!("{owner} ARMOR BREAK: {part}  +{reward} GOLD"),
            );
        } else {
            log.push(
                app_core::LogKind::Interrupt,
                format!("{owner} ARMOR BREAK: {part}"),
            );
        }
        // Boss 甲壳全破 → 提前进入阶段 2。
        let all_broken = plates.get(event.unit).is_ok_and(|armor| armor.all_broken());
        if all_broken
            && let Ok(mut phase) = bosses.get_mut(event.unit)
            && phase.0 < 2
        {
            phase.0 = 2;
            sfx.write(crate::gameplay::BossPhaseChanged { phase: 2 });
            log.push(
                app_core::LogKind::Crit,
                format!("{owner} ARMOR BROKEN  RAGES!"),
            );
        }
    }
}

/// 精英专属掉落：圣堂武士 → `templar_plate`（副手），虚空织法者 → `weaver_orb`（饰品）。
pub(crate) fn grant_elite_loot(
    mut defeated: MessageReader<UnitDefeated>,
    mut players: Query<&mut Loadout, With<Player>>,
    mut meta: ResMut<MetaState>,
    assets: Res<ArenaAssets>,
    objects: Res<Assets<ObjectAsset>>,
    mut gold: ResMut<Gold>,
    mut log: ResMut<CombatLog>,
) {
    for event in defeated.read() {
        if !event.elite {
            continue;
        }
        let (handle, slot_is_offhand) = match event.npc.as_str() {
            "abyss_templar" => (assets.elite_loot.as_ref(), true),
            "void_weaver" => (assets.weaver_loot.as_ref(), false),
            _ => continue,
        };
        let Some(handle) = handle else {
            continue;
        };
        let Some(object) = objects.get(handle) else {
            continue;
        };
        // 首次获得即记入档案（即使槽位已满折算金币，也算"见过"）。
        if app_core::record_relic(&mut meta.profile, object.id.as_str()) {
            meta.dirty = true;
            log.push(
                app_core::LogKind::System,
                format!("RELIC UNLOCKED: {}", object.id),
            );
        }
        let Ok(mut loadout) = players.single_mut() else {
            continue;
        };
        let occupied_gold = if slot_is_offhand {
            (
                loadout.offhand.is_some(),
                TEMPLAR_LOOT_GOLD,
                "TEMPLAR RELIC",
            )
        } else {
            (
                loadout.accessory.is_some(),
                WEAVER_LOOT_GOLD,
                "WEAVER RELIC",
            )
        };
        if slot_is_offhand && loadout.offhand.as_ref() == Some(handle) {
            continue;
        }
        if !slot_is_offhand && loadout.accessory.as_ref() == Some(handle) {
            continue;
        }
        if occupied_gold.0 {
            gold.0 = gold.0.saturating_add(occupied_gold.1);
            log.push(
                app_core::LogKind::Kill,
                format!("{}: +{}G (slot occupied)", occupied_gold.2, occupied_gold.1),
            );
            continue;
        }
        if slot_is_offhand {
            loadout.offhand = Some(handle.clone());
        } else {
            loadout.accessory = Some(handle.clone());
        }
        log.push(
            app_core::LogKind::Kill,
            format!("{}: equipped {} [EPIC]", occupied_gold.2, object.id),
        );
    }
}

/// Boss 击杀掉落：按当前幕从装备池取一件，按大类装进玩家对应槽位。
#[expect(
    clippy::too_many_arguments,
    reason = "掉落要同时读击杀消息/装备资产/玩家 Loadout/随机流与品质资源，显式展开便于核对"
)]
pub(crate) fn grant_boss_loot(
    mut commands: Commands,
    mut defeated: MessageReader<UnitDefeated>,
    mut players: Query<(Entity, &mut Loadout), With<Player>>,
    assets: Res<ArenaAssets>,
    objects: Res<Assets<ObjectAsset>>,
    arena: Res<ArenaState>,
    mut random: ResMut<combat::Random>,
    mut quality: ResMut<GearQuality>,
    mut stats: ResMut<BattleStats>,
    mut log: ResMut<CombatLog>,
) {
    // 诅咒等级：每级 +2 掉落稀有度掷点（与深度加成相加）。
    // 注意：本系统后面会因装备诅咒装 +1，所以先按"击杀时已装备"的数量取加成。
    let curse_bonus = app_core::curse_tier_loot_bonus(app_core::curse_tier(stats.curses_equipped));
    for event in defeated.read() {
        if !event.boss {
            continue;
        }
        if assets.loot_pool.is_empty() {
            continue;
        }
        let index = (arena.act.saturating_sub(1) as usize) % assets.loot_pool.len();
        let handle = assets.loot_pool[index].clone();
        let Some(object) = objects.get(&handle) else {
            log.push(
                app_core::LogKind::Info,
                "LOOT: equipment asset not loaded".to_string(),
            );
            continue;
        };
        let roll = roll_loot_with_bonus(
            &mut random,
            app_core::depth_loot_bonus(arena.act) + curse_bonus,
        );
        let Ok((player, mut loadout)) = players.single_mut() else {
            continue;
        };
        let slot = if object.is_weapon() {
            loadout.weapon = Some(handle.clone());
            &mut quality.weapon
        } else if object.is_shield() {
            loadout.offhand = Some(handle.clone());
            &mut quality.offhand
        } else if object.is_armor() {
            loadout.armor = Some(handle.clone());
            &mut quality.armor
        } else if object.is_accessory() {
            loadout.accessory = Some(handle.clone());
            &mut quality.accessory
        } else {
            continue;
        };
        // 品质只升不降：同一槽位反复掉落时保留最好的一次。
        *slot = Some(slot.map_or(roll.rarity, |old| old.max(roll.rarity)));
        // 词缀写成玩家身上的永久属性修正（本局有效）。
        let bonus = roll.rarity.bonus();
        let mut entity = commands.entity(player);
        insert_stat_modifier(&mut entity, roll.affix.stat(), StatOp::Add, bonus as f32);
        if object.has_curse() {
            stats.curses_equipped = stats.curses_equipped.saturating_add(1);
        }
        let curse = object
            .curse
            .as_ref()
            .map_or(String::new(), |curse| format!("  CURSED: {}", curse.name));
        log.push(
            app_core::LogKind::Kill,
            format!(
                "LOOT: equipped {} [{}] +{} {}{curse}",
                object.id,
                roll.rarity.label(),
                bonus,
                roll.affix.label()
            ),
        );
    }
}
