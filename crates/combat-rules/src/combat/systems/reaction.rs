//! 反应选择：校验窗口 → 扣资源/冷却 → 位移（闪避）或发打断/反制消息。

use bevy::prelude::*;
use bevy::time::Fixed;
use combat::{Mana, Stamina};
use resource::PoolMut;
use spatial::Footprint;
use value::Milli;
use voxel::query::VoxelWorld;

use crate::combat::interrupt::InterruptEvent;
use crate::combat::react::{CounterEvent, ReactChoice, ReactKind, ReactWindow};
use crate::combat::talent_instance::{CooldownRemaining, TalentLevel, TalentOf};
use crate::components::Facing;
use crate::skill::effect::dodge_spot;
use crate::skill::{DisplaceMode, DisplacementApplied};
use talent::TalentParts;

use super::cast::close_react_window;

impl CounterEvent {
    /// 这次反制是不是「闪避」（机制是位移，表现层据此换文案/特效）。
    ///
    /// 领域私有的 `ReactKind` 只允许在本文件与定义处出现（xtask 分层规则），
    /// 表现层通过这个方法判别，不直接 match 枚举。
    pub fn is_dodge(&self) -> bool {
        self.kind == ReactKind::Dodge
    }
}

/// 消费反应选择：校验窗口 → 闪避先找落点 → 扣资源/冷却 → 位移或发打断/反制消息。
///
/// 闪避是唯一有失败前置的反应：**没有可站的相邻格**（无体素世界 / 四周被墙或单位围住）
/// 时只关窗口，不扣资源、不进冷却、不位移。其余反应先扣费再发消息（时序与旧行为一致）。
#[expect(
    clippy::too_many_arguments,
    reason = "反应结算要同时校验窗口/技能书/资源、算闪避落点并发两类消息，参数显式展开"
)]
pub fn react_choice_system(
    mut choices: MessageReader<ReactChoice>,
    time: Res<Time<Fixed>>,
    windows: Query<&ReactWindow>,
    talents: Query<TalentParts>,
    levels: Query<&TalentLevel>,
    owners: Query<&TalentOf>,
    mut cooldowns: Query<&mut CooldownRemaining>,
    mut manas: Query<PoolMut<Mana>>,
    mut staminas: Query<PoolMut<Stamina>>,
    world: Option<Res<VoxelWorld>>,
    mut footprints: Query<(Entity, &mut Footprint)>,
    mut facings: Query<&mut Facing>,
    mut commands: Commands,
    mut interrupts: MessageWriter<InterruptEvent>,
    mut counters: MessageWriter<CounterEvent>,
    mut displaced: MessageWriter<DisplacementApplied>,
) {
    let now = time.elapsed();
    for choice in choices.read() {
        let Ok(window) = windows.get(choice.actor) else {
            continue;
        };
        if now > window.expires_at || window.allowed != choice.kind {
            close_react_window(&mut commands, choice.actor);
            continue;
        }
        // 窗口里的实例必须属于反应者（窗口是挂在反应者身上的）。
        if owners.get(window.talent).map(|owner| owner.0).ok() != Some(choice.actor) {
            continue;
        }
        let Some(parts) = talents.get(window.talent).ok() else {
            continue;
        };
        let level = levels.get(window.talent).map_or(1, |level| level.0);
        let Some(react) = parts.react_at(level) else {
            continue;
        };
        let source = window.source_cast;
        // 闪避：先确认躲得开，再扣费——躲不掉不消耗反应点/冷却（失败条件明确）。
        if window.allowed == ReactKind::Dodge {
            let Some((from, to)) = world
                .as_deref()
                .and_then(|voxels| dodge_spot(voxels, &mut footprints, choice.actor, source))
            else {
                close_react_window(&mut commands, choice.actor);
                continue;
            };
            let mut mana = manas.get_mut(choice.actor).ok();
            let mut stamina = staminas.get_mut(choice.actor).ok();
            if !react.cost.try_spend(mana.as_mut(), stamina.as_mut(), level) {
                close_react_window(&mut commands, choice.actor);
                continue;
            }
            if let Ok(mut cooldown) = cooldowns.get_mut(window.talent) {
                cooldown.0 = react.cooldown;
            }
            // 只搬格子 + 转朝向：闪避不撞墙，所以不结算撞墙伤害/状态。
            if let Ok((_, mut footprint)) = footprints.get_mut(choice.actor) {
                footprint.origin = to;
            }
            if let Ok(mut facing) = facings.get_mut(choice.actor) {
                *facing = Facing::towards(from, to);
            }
            displaced.write(DisplacementApplied {
                actor: choice.actor,
                target: choice.actor,
                from,
                to,
                blocked: false,
                // 闪避 = 背离来源的 1 格位移；复用 `PushAway` 让表现层走同一套拖尾。
                mode: DisplaceMode::PushAway,
            });
            // 机制是位移；`CounterEvent` 仅作为既有表现层（日志/音效/特效）的反馈信号，
            // 避免闪避对玩家静默。失败路径不发任何消息。
            counters.write(CounterEvent {
                actor: choice.actor,
                target: source,
                kind: ReactKind::Dodge,
            });
            close_react_window(&mut commands, choice.actor);
            continue;
        }
        let mut mana = manas.get_mut(choice.actor).ok();
        let mut stamina = staminas.get_mut(choice.actor).ok();
        if !react.cost.try_spend(mana.as_mut(), stamina.as_mut(), level) {
            close_react_window(&mut commands, choice.actor);
            continue;
        }
        if let Ok(mut cooldown) = cooldowns.get_mut(window.talent) {
            cooldown.0 = react.cooldown;
        }
        match window.allowed {
            ReactKind::Interrupt => {
                // 打断类别来自**发起反应的技能**（`window.talent`），不是被打断的目标。
                // `interrupt_system` 会拿它和目标前摇的 `interrupt_class` 比对。
                interrupts.write(InterruptEvent {
                    target: source,
                    class: parts.interrupt_class(),
                    power: Milli::from_int(3),
                    ignore_class: false,
                });
            }
            ReactKind::Counter | ReactKind::Reflect => {
                counters.write(CounterEvent {
                    actor: choice.actor,
                    target: source,
                    kind: window.allowed,
                });
            }
            // 闪避已在上方按位移结算并 `continue`，走不到这里。
            ReactKind::Dodge => {}
        }
        close_react_window(&mut commands, choice.actor);
    }
}
