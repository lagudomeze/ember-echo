//! 冷却锚点/倒计时与法力、耐力回复。

use bevy::prelude::*;
use bevy::time::Fixed;
use combat::{Mana, Stamina};
use resource::PoolMut;
use value::Milli;

use crate::combat::cast::{CastActivated, CastFinished, CastStarted};
use crate::combat::talent_instance::{CooldownRemaining, TalentLevel};
use crate::components::{RegenKind, ResourceRegen};
use talent::{CooldownFrom, TalentParts};

/// 冷却锚点：按实例参数的 `cooldown_from` 决定从哪一帧开始倒计时。
pub fn cooldown_start_system(
    mut started: MessageReader<CastStarted>,
    mut activated: MessageReader<CastActivated>,
    mut finished: MessageReader<CastFinished>,
    talents: Query<TalentParts>,
    levels: Query<&TalentLevel>,
    mut cooldowns: Query<&mut CooldownRemaining>,
) {
    for event in started.read() {
        set_cooldown(
            &talents,
            &levels,
            &mut cooldowns,
            event.talent,
            CooldownFrom::WindupStart,
        );
    }
    for event in activated.read() {
        set_cooldown(
            &talents,
            &levels,
            &mut cooldowns,
            event.talent,
            CooldownFrom::Active,
        );
    }
    for event in finished.read() {
        set_cooldown(
            &talents,
            &levels,
            &mut cooldowns,
            event.talent,
            CooldownFrom::RecoveryEnd,
        );
    }
}

fn set_cooldown(
    talents: &Query<TalentParts>,
    levels: &Query<&TalentLevel>,
    cooldowns: &mut Query<&mut CooldownRemaining>,
    talent: Entity,
    anchor: CooldownFrom,
) {
    let Some(parts) = talents.get(talent).ok() else {
        return;
    };
    if parts.cooldown_from() != anchor {
        return;
    }
    let Ok(mut cooldown) = cooldowns.get_mut(talent) else {
        return;
    };
    let level = levels.get(talent).map_or(1, |level| level.0);
    cooldown.0 = parts.cooldown_with_level(level);
}

/// 回复目标：带回复余数的单位可选的耐力/法力池。
type RegenTargets<'w, 's> =
    Query<'w, 's, (Entity, Option<PoolMut<Mana>>, Option<PoolMut<Stamina>>), With<ResourceRegen>>;

/// 资源回复：法力/耐力每秒按上限 3% 回复（设计文档"每回合 +3%"；实时下按 1s 结算）。
///
/// 池只存"当前值 / 上限"，回复速率是规则层的策略：这里结算余数再写回池。
pub fn resource_regen_system(
    time: Res<Time<Fixed>>,
    mut actors: RegenTargets,
    mut regens: Query<&mut ResourceRegen>,
) {
    let dt = time.delta_secs();
    for (entity, mana, stamina) in &mut actors {
        let Ok(mut regen) = regens.get_mut(entity) else {
            continue;
        };
        if let Some(mut mana) = mana {
            let point = regen.accrue(dt, mana.max(), 0.03, RegenKind::Mana);
            if point > Milli::ZERO {
                mana.restore(point);
            }
        }
        if let Some(mut stamina) = stamina {
            let point = regen.accrue(dt, stamina.max(), 0.03, RegenKind::Stamina);
            if point > Milli::ZERO {
                stamina.restore(point);
            }
        }
    }
}

/// 冷却倒计时（每个天赋实例一份）。
pub fn cooldown_tick_system(time: Res<Time<Fixed>>, mut cooldowns: Query<&mut CooldownRemaining>) {
    let dt = time.delta_secs();
    for mut cooldown in &mut cooldowns {
        if cooldown.0 > 0.0 {
            cooldown.0 = (cooldown.0 - dt).max(0.0);
        }
    }
}
