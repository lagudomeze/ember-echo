//! 资源：**有上限的池**与**无上限但有目标的刻度**。
//!
//! ToME4 的资源可以归成两类（按 <https://te4.org/wiki/Resources> 的分类）：
//!
//! | 类型 | 语义 | ToME4 例子 |
//! |---|---|---|
//! | [`Pool`] | `0..=max`，可花、可恢复 | Life / Mana / Stamina / Vim / Psi / Souls / Steam / Air / Positive / Negative energy / Feedback / Hate |
//! | [`Gauge`] | 无上限，只有一个目标值，上层决定怎么靠近 | Equilibrium（目标 0）、Paradox（目标由 Spacetime Tuning 设定） |
//!
//! **速率、回复、衰减、上限公式都不在机制层**：
//! - `Pool` 只暴露 `raw_max()` / `mut_current()` / `mut_max()`，
//!   以及 `set_current_safe` 做“用 `Resolved<Max>` 同步上限并截断当前值”；
//! - `Gauge` 只暴露 current / target 的 raw 存取与 `diff()`；
//!   每回合移动多少由规则层决定。
//!
//! ## 为什么是 trait
//!
//! HP / 耐力 / 法力是**不同语义的组件**，但共享同一套池规则。
//! 机制层不替上层定义泛型池组件；它定义 `Pool` trait，
//! 上层只需要提供 4 个 raw 存取方法，截取/花费/恢复都由默认方法完成。
//!
//! ```
//! use bevy_ecs::prelude::*;
//! use prototype::resource::{Pool, set_current_safe};
//! use prototype::stats::Resolved;
//! use prototype::value::Value;
//!
//! #[derive(Component, Clone, Copy)]
//! struct MaxHp;
//!
//! #[derive(Component)]
//! struct Health { current: Value, max: Value }
//!
//! impl Pool for Health {
//!     type Max = MaxHp;
//!     fn raw_current(&self) -> Value { self.current }
//!     fn raw_max(&self) -> Value { self.max }
//!     fn mut_current(&mut self) -> &mut Value { &mut self.current }
//!     fn mut_max(&mut self) -> &mut Value { &mut self.max }
//! }
//!
//! let mut world = World::new();
//! let entity = world.spawn((
//!     Health { current: Value::from_int(100), max: Value::from_int(100) },
//!     Resolved::<MaxHp>::from(Value::from_int(80)),
//! )).id();
//!
//! let resolved = *world.get::<Resolved<MaxHp>>(entity).unwrap();
//! let health = world.get_mut::<Health>(entity).unwrap();
//! set_current_safe(health, Value::from_int(100), &resolved);
//!
//! let health = world.get::<Health>(entity).unwrap();
//! assert_eq!(health.max(), Value::from_int(80));
//! assert_eq!(health.current(), Value::from_int(80));
//! ```

use bevy_ecs::component::Component;
use bevy_ecs::world::Mut;

use crate::stats::Resolved;
use crate::value::Value;

// ---------------------------------------------------------------------------
// Pool
// ---------------------------------------------------------------------------

/// 有上限的资源池。上层只提供 4 个 raw 存取方法，其余规则由默认方法完成。
pub trait Pool: Component {
    /// 上限来自哪个 `Derived` / 属性标记；对应 `Resolved<Max>` 缓存。
    type Max: Component;

    fn raw_current(&self) -> Value;
    fn raw_max(&self) -> Value;
    fn mut_current(&mut self) -> &mut Value;
    fn mut_max(&mut self) -> &mut Value;

    fn current(&self) -> Value {
        self.raw_current()
    }

    fn max(&self) -> Value {
        self.raw_max()
    }

    /// 设置当前值，自动夹到 `0..=max`。
    fn set_current(&mut self, current: Value) {
        let clamped = clamp_zero_max(current, self.raw_max());
        *self.mut_current() = clamped;
    }

    /// 调整上限，并把当前值截到新上限。
    fn set_max(&mut self, max: Value) {
        let max = clamp_max(max);
        let current = clamp_zero_max(self.raw_current(), max);
        *self.mut_max() = max;
        *self.mut_current() = current;
    }

    fn spend(&mut self, amount: Value) -> bool {
        let current = self.raw_current();
        if amount.raw() < 0 || current < amount {
            return false;
        }
        *self.mut_current() = Value::from_raw(current.raw() - amount.raw());
        true
    }

    fn spend_up_to(&mut self, amount: Value) -> Value {
        if amount.raw() <= 0 {
            return Value::ZERO;
        }
        let current = self.raw_current();
        let paid = if current < amount { current } else { amount };
        *self.mut_current() = Value::from_raw(current.raw() - paid.raw());
        paid
    }

    fn restore(&mut self, amount: Value) -> Value {
        if amount.raw() <= 0 {
            return Value::ZERO;
        }
        let before = self.raw_current();
        let next = before
            .raw()
            .saturating_add(amount.raw())
            .min(self.raw_max().raw());
        *self.mut_current() = Value::from_raw(next);
        Value::from_raw(next - before.raw())
    }

    fn fill(&mut self) {
        *self.mut_current() = self.raw_max();
    }

    fn empty(&mut self) {
        *self.mut_current() = Value::ZERO;
    }

    fn is_empty(&self) -> bool {
        self.raw_current().raw() <= 0
    }

    fn is_full(&self) -> bool {
        self.raw_current().raw() >= self.raw_max().raw()
    }

    fn ratio(&self) -> Value {
        let max = self.raw_max();
        if max.raw() <= 0 {
            return Value::ZERO;
        }
        let raw = (self.raw_current().raw() as i64).saturating_mul(Value::SCALE as i64)
            / max.raw() as i64;
        Value::from_raw(raw as i32)
    }
}

/// 用 `Resolved<Max>` 同步上限，并把当前值截断。
///
/// 这是规则层修改 max 后应该调用的唯一入口：
/// `set_current_safe(Mut<Health>, current, &Resolved<MaxHp>)`。
pub fn set_current_safe<P: Pool>(
    mut pool: Mut<P>,
    current: Value,
    resolved_max: &Resolved<P::Max>,
) {
    let max = clamp_max(*resolved_max.val());
    if pool.raw_max() != max {
        *pool.mut_max() = max;
    }
    let current = clamp_zero_max(current, max);
    if pool.raw_current() != current {
        *pool.mut_current() = current;
    }
}

fn clamp_max(max: Value) -> Value {
    if max.raw() < 0 { Value::ZERO } else { max }
}

fn clamp_zero_max(value: Value, max: Value) -> Value {
    if value.raw() < 0 {
        Value::ZERO
    } else if value.raw() > max.raw() {
        max
    } else {
        value
    }
}

// ---------------------------------------------------------------------------
// Gauge
// ---------------------------------------------------------------------------

/// 无上限的刻度：只存 current / target，不定义"怎么移动"。
///
/// 上层通过 [`Gauge::set_current`] / [`Gauge::add`] 决定每回合移动多少，
/// 用 [`Gauge::diff`] 读取差值来实现"向目标靠拢"的规则。
pub trait Gauge: Component {
    fn raw_current(&self) -> Value;
    fn raw_target(&self) -> Value;
    fn mut_current(&mut self) -> &mut Value;
    fn mut_target(&mut self) -> &mut Value;

    fn current(&self) -> Value {
        self.raw_current()
    }

    fn target(&self) -> Value {
        self.raw_target()
    }

    /// 直接设置当前值——**不夹取**（无上限语义）。
    fn set_current(&mut self, current: Value) {
        *self.mut_current() = current;
    }

    /// 在当前位置上加减，**不夹取**。
    fn add(&mut self, delta: Value) {
        *self.mut_current() =
            Value::from_raw(self.raw_current().raw().saturating_add(delta.raw()));
    }

    fn set_target(&mut self, target: Value) {
        *self.mut_target() = target;
    }

    /// `target − current`，带符号。
    fn diff(&self) -> Value {
        Value::from_raw(self.raw_target().raw().saturating_sub(self.raw_current().raw()))
    }

    /// 与目标的距离（绝对值）。
    fn distance(&self) -> Value {
        let diff = self.raw_target().raw() as i64 - self.raw_current().raw() as i64;
        Value::from_raw(diff.unsigned_abs().min(i32::MAX as u64) as i32)
    }

    fn is_at_target(&self) -> bool {
        self.raw_current().raw() == self.raw_target().raw()
    }
}

// ---------------------------------------------------------------------------
// 测试
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use bevy_ecs::prelude::*;

    fn v(n: i32) -> Value {
        Value::from_int(n)
    }

    #[derive(Component, Clone, Copy)]
    struct MaxHp;

    #[derive(Component)]
    struct Health {
        current: Value,
        max: Value,
    }

    impl Pool for Health {
        type Max = MaxHp;

        fn raw_current(&self) -> Value {
            self.current
        }

        fn raw_max(&self) -> Value {
            self.max
        }

        fn mut_current(&mut self) -> &mut Value {
            &mut self.current
        }

        fn mut_max(&mut self) -> &mut Value {
            &mut self.max
        }
    }

    #[derive(Component)]
    struct Mana {
        current: Value,
        max: Value,
    }

    impl Pool for Mana {
        type Max = MaxMana;

        fn raw_current(&self) -> Value {
            self.current
        }

        fn raw_max(&self) -> Value {
            self.max
        }

        fn mut_current(&mut self) -> &mut Value {
            &mut self.current
        }

        fn mut_max(&mut self) -> &mut Value {
            &mut self.max
        }
    }

    #[derive(Component, Clone, Copy)]
    struct MaxMana;

    #[derive(Component)]
    struct Paradox {
        current: Value,
        target: Value,
    }

    impl Gauge for Paradox {
        fn raw_current(&self) -> Value {
            self.current
        }

        fn raw_target(&self) -> Value {
            self.target
        }

        fn mut_current(&mut self) -> &mut Value {
            &mut self.current
        }

        fn mut_target(&mut self) -> &mut Value {
            &mut self.target
        }
    }

    fn health(current: i32, max: i32) -> Health {
        Health {
            current: v(current),
            max: v(max),
        }
    }

    #[test]
    fn pool_starts_full_and_clamps() {
        let mut health = health(100, 100);
        assert_eq!(health.current(), v(100));
        assert!(health.is_full());

        health.set_current(v(150));
        assert_eq!(health.current(), v(100), "不能超过上限");
        health.set_current(v(-5));
        assert_eq!(health.current(), Value::ZERO);
        assert!(health.is_empty());
    }

    #[test]
    fn pool_spend_and_restore() {
        let mut health = health(100, 100);
        assert!(health.spend(v(30)));
        assert_eq!(health.current(), v(70));
        assert!(!health.spend(v(80)));
        assert_eq!(health.current(), v(70), "不够时不扣");

        assert_eq!(health.spend_up_to(v(80)), v(70));
        assert!(health.is_empty());

        assert_eq!(health.restore(v(50)), v(50));
        assert_eq!(health.restore(v(100)), v(50), "只恢复到上限");
        assert_eq!(health.current(), v(100));
    }

    #[test]
    fn max_change_clamps_current() {
        let mut health = health(100, 100);
        health.set_max(v(40));
        assert_eq!(health.max(), v(40));
        assert_eq!(health.current(), v(40), "max 调小后当前值自动截断");
    }

    #[test]
    fn pool_ratio() {
        let mut health = health(50, 200);
        health.set_current(v(50));
        assert_eq!(health.ratio(), Value::from_raw(250), "25%");
    }

    #[test]
    fn set_current_safe_syncs_resolved_max_and_clamps() {
        let mut world = World::new();
        let entity = world
            .spawn((
                health(100, 100),
                Resolved::<MaxHp>::from(v(80)),
            ))
            .id();

        let resolved = *world.get::<Resolved<MaxHp>>(entity).unwrap();
        let pool = world.get_mut::<Health>(entity).unwrap();
        set_current_safe(pool, v(100), &resolved);

        let health = world.get::<Health>(entity).unwrap();
        assert_eq!(health.max(), v(80), "max 来自 Resolved<MaxHp>");
        assert_eq!(health.current(), v(80), "当前值被截断");
    }

    #[test]
    fn pool_trait_is_shared_by_semantic_components() {
        let mut world = World::new();
        let entity = world
            .spawn((
                health(100, 100),
                Mana {
                    current: v(20),
                    max: v(50),
                },
            ))
            .id();

        {
            let mut health = world.get_mut::<Health>(entity).unwrap();
            assert!(health.spend(v(30)));
            assert_eq!(health.current(), v(70));
        }

        let mana = world.get::<Mana>(entity).unwrap();
        assert_eq!(mana.current(), v(20));
        assert_eq!(mana.max(), v(50));
    }

    #[test]
    fn gauge_diff_is_signed() {
        let mut gauge = Paradox {
            current: v(10),
            target: v(30),
        };
        assert_eq!(gauge.diff(), v(20), "需要增加");
        assert_eq!(gauge.distance(), v(20));

        gauge.set_current(v(40));
        assert_eq!(gauge.diff(), v(-10), "需要减少");
        assert_eq!(gauge.distance(), v(10));
    }

    #[test]
    fn gauge_is_unbounded_and_upper_layer_moves_it() {
        let mut gauge = Paradox {
            current: Value::ZERO,
            target: v(300),
        };
        gauge.set_current(v(1000));
        assert_eq!(gauge.current(), v(1000), "当前值可以超过目标");

        // 上层规则：每回合向目标靠近 10
        let diff = gauge.diff();
        let step = v(10);
        let delta = if diff.raw() > 0 {
            if diff < step { diff } else { step }
        } else if diff.raw() < 0 {
            let back = Value::from_raw(-step.raw());
            if diff.raw() > back.raw() { diff } else { back }
        } else {
            Value::ZERO
        };
        gauge.add(delta);
        assert_eq!(gauge.current(), v(990));
    }

    #[test]
    fn gauge_trait_is_shared_by_semantic_components() {
        let mut gauge = Paradox {
            current: Value::ZERO,
            target: v(300),
        };
        let delta = gauge.diff();
        gauge.add(delta);
        assert!(gauge.is_at_target());
    }
}
