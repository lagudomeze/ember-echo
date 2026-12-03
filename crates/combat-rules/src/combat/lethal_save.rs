//! 九命：致命伤害拦截（S6a）。
//!
//! 设计 §8.6 的 `OnLethalDamage`：致命伤害在"扣血"之前被拦截，
//! 改为留 `min_hp..=max_hp` 血（一次性），并广播 [`LethalSaved`] 供 HUD/表现层演出。
//!
//! ## 为什么不做成 Trigger 消息往返
//!
//! 拦截必须在**同一次结算**里改写数值；如果先发事件再等系统回写，
//! 扣血已经发生、`DamageApplied` 也已经广播，会出现"先死再复活"的表现。
//! 所以拦截逻辑内联在 `damage_system` 里；对外只广播结果消息（可观测、可演出）。

use bevy::prelude::*;
use rng::{Chance, Random};
use value::Milli;

/// 被动：一次致命伤害改为留血（`used` 后失效）。
#[derive(Component, Debug, Clone, Copy)]
pub struct LethalSave {
    /// 存活下限（含）。
    pub min_hp: i32,
    /// 存活上限（含）；范围用两次 50% 掷骰在 `min_hp..=max_hp` 内取整。
    pub max_hp: i32,
    /// 是否已经用掉（每场战斗一次）。
    pub used: bool,
}

impl Default for LethalSave {
    fn default() -> Self {
        Self {
            min_hp: 1,
            max_hp: 4,
            used: false,
        }
    }
}

impl LethalSave {
    /// 指定存活范围。
    pub fn new(min_hp: i32, max_hp: i32) -> Self {
        Self {
            min_hp: min_hp.max(1),
            max_hp: max_hp.max(min_hp.max(1)),
            used: false,
        }
    }

    /// 这次伤害是否会致死。
    pub fn is_lethal(current: Milli, incoming: Milli) -> bool {
        current > Milli::ZERO && incoming >= current
    }

    /// 拦截一次致命伤害：返回改写后的剩余血量；不可用/非致命返回 `None`。
    ///
    /// **只改状态不写血**：由调用方把 `Milli` 写回生命池。
    pub fn try_save(
        &mut self,
        current: Milli,
        incoming: Milli,
        random: &mut Option<ResMut<Random>>,
    ) -> Option<Milli> {
        if self.used || !Self::is_lethal(current, incoming) {
            return None;
        }
        self.used = true;
        let span = (self.max_hp - self.min_hp).max(0);
        let mut offset = 0;
        if span >= 1 && roll_percent(random, 50) {
            offset += 1;
        }
        if span >= 2 && roll_percent(random, 50) {
            offset += 2;
        }
        // 存活值不能比当前血还高（防止"致命一击回血"），也不能低于 1。
        let upper = self.max_hp.min(current.to_int().max(1));
        let hp = (self.min_hp + offset).clamp(1, upper.max(1));
        Some(Milli::from_int(hp))
    }
}

/// 一次 50% 掷骰（无随机源时取 false，保证可复现/测试稳定）。
fn roll_percent(random: &mut Option<ResMut<Random>>, percent: i32) -> bool {
    match random.as_deref_mut() {
        Some(random) => Chance::from_percent(percent).roll_with(random),
        None => false,
    }
}

/// 九命触发（HUD 演出 / 战斗日志消费）。
#[derive(Message, Debug, Clone, Copy)]
pub struct LethalSaved {
    pub unit: Entity,
    /// 拦截后剩余血量（定点）。
    pub remaining_hp: Milli,
}

#[cfg(test)]
mod tests {
    use super::{LethalSave, LethalSaved};
    use value::Milli;

    #[test]
    fn lethal_detection_and_single_use() {
        let mut save = LethalSave::new(1, 4);
        // 非致命：不触发。
        assert!(
            save.try_save(Milli::from_int(10), Milli::from_int(5), &mut None)
                .is_none()
        );
        // 致命：触发一次，剩余 1..=4，且不超过当前血。
        let remaining = save
            .try_save(Milli::from_int(5), Milli::from_int(50), &mut None)
            .expect("致命伤害应触发九命");
        assert!(remaining.to_int() >= 1 && remaining.to_int() <= 4);
        assert!(remaining.to_int() <= 5);
        assert!(save.used);
        // 已经用掉：再来一次必死。
        assert!(
            save.try_save(Milli::from_int(3), Milli::from_int(50), &mut None)
                .is_none()
        );
        assert!(LethalSave::is_lethal(
            Milli::from_int(1),
            Milli::from_int(1)
        ));
        let _ = LethalSaved {
            unit: bevy::prelude::Entity::PLACEHOLDER,
            remaining_hp: Milli::ZERO,
        };
    }

    #[test]
    fn save_never_exceeds_current_hp() {
        let mut save = LethalSave::new(1, 4);
        // 当前只有 2 血：剩余不能变成 4（那等于回血）。
        let remaining = save
            .try_save(Milli::from_int(2), Milli::from_int(9), &mut None)
            .expect("应触发");
        assert!(remaining.to_int() <= 2);
    }
}
