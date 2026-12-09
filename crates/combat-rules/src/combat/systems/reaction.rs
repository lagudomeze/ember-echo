//! 反应选择：校验窗口 → 扣资源/冷却 → 发打断或反制消息。

use bevy::prelude::*;
use bevy::time::Fixed;
use combat::{Mana, Stamina};
use resource::PoolMut;
use value::Milli;

use crate::combat::interrupt::InterruptEvent;
use crate::combat::react::{CounterEvent, ReactChoice, ReactKind, ReactWindow};
use crate::combat::talent_instance::{CooldownRemaining, TalentLevel, TalentOf};
use talent::TalentParts;

use super::cast::close_react_window;

/// 消费反应选择：校验窗口 → 扣资源/冷却 → 发打断或反制消息。
#[expect(
    clippy::too_many_arguments,
    reason = "反应结算要同时校验窗口/技能书/资源并发两类消息，参数显式展开"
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
    mut commands: Commands,
    mut interrupts: MessageWriter<InterruptEvent>,
    mut counters: MessageWriter<CounterEvent>,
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
        let mut mana = manas.get_mut(choice.actor).ok();
        let mut stamina = staminas.get_mut(choice.actor).ok();
        if !react.cost.try_spend(mana.as_mut(), stamina.as_mut(), level) {
            close_react_window(&mut commands, choice.actor);
            continue;
        }
        if let Ok(mut cooldown) = cooldowns.get_mut(window.talent) {
            cooldown.0 = react.cooldown;
        }
        let source = window.source_cast;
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
            ReactKind::Counter | ReactKind::Dodge | ReactKind::Reflect => {
                counters.write(CounterEvent {
                    actor: choice.actor,
                    target: source,
                    kind: window.allowed,
                });
            }
        }
        close_react_window(&mut commands, choice.actor);
    }
}
