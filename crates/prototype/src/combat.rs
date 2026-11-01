//! 战斗判定的**机制**。
//!
//! 这一层只提供：trait、关联常量、默认公式、一个通用系统。
//! **具体类型与具体数值都不在这里**——
//!
//! | 归属 | 内容 |
//! |---|---|
//! | `prototype`（本文件） | "差值 → 概率/倍率"的模板；参数是原始 [`Value`] |
//! | 上层（game） | 语义包装（命中/闪避/强度/豁免）、具体常量、具体效果类型 |
//!
//! 上层拿到这些 trait 之后，只需要：
//!
//! 1. 用 NewType 包出语义类型（`Accuracy`、`Evasion` 等），防止传反；
//! 2. 给每种规则一个零大小类型，填几个关联常量；
//! 3. 公式直接复用默认实现。
//!
//! ## 两种对抗
//!
//! | trait | 输入 | 输出 | 是否掷骰 |
//! |---|---|---|---|
//! | [`Contest`] | 攻方 / 守方数值 | [`Chance`] | 是（概率判定） |
//! | [`Potency`] | 强度 / 豁免 | [`Factor`] | 否（直接算效果） |
//!
//! ```
//! use prototype::random::Chance;
//! use prototype::combat::Contest;
//! use prototype::value::Value;
//!
//! /// 具体规则：命中对抗（上层定义）
//! struct Hit;
//! impl Contest for Hit {
//!     type Offense = Value;   // 上层会用语义 NewType 包装
//!     type Defense = Value;
//! }
//!
//! let chance: Chance = Hit::chance(
//!     Value::from_int(32),   // 攻方命中
//!     Value::from_int(18),   // 守方闪避
//! );
//! // 50 + 32 - 18 = 64%
//! assert_eq!(chance.display_percent(), 64);
//! ```

use core::time::Duration;

use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::prelude::{Added, Commands, Query, Res};
use bevy_time::{Fixed, Time};

use crate::random::Chance;
use crate::time::ExpiresAt;
use crate::value::{Factor, Value};

// ---------------------------------------------------------------------------
// 对抗检定
// ---------------------------------------------------------------------------

/// 对抗检定：攻方数值对守方数值 → 概率。
///
/// 参数是**原始数值**（`Value`）；"命中 / 闪避"这类语义由上层用 NewType 包装后传入。
/// 具体规则类型只填常量；想改公式才覆盖 [`Contest::chance`]。
///
/// 常量统一用 [`Value`] 表示**百分点**：`Value::from_int(50)` = 50%。
pub trait Contest {
    /// 攻方数值类型。上层用语义 NewType 包装（如"命中"）。
    type Offense: AsRef<Value>;
    /// 守方数值类型（如"闪避"）。
    type Defense: AsRef<Value>;

    /// 基准概率。
    const BASE: Value = Value::from_int(50);
    /// 下限：极端劣势也要能翻盘。
    const MIN: Value = Value::from_int(5);
    /// 上限：防止"堆到必中"。
    const MAX: Value = Value::from_int(95);
    /// 每 1 点差值折算多少百分点（`Value::ONE` = 1:1）。
    const WEIGHT: Value = Value::ONE;

    /// 默认公式：`clamp(BASE + (攻 − 守) × WEIGHT, MIN, MAX)`。
    ///
    /// 数值永远落在 `MIN..=MAX`；0 / 100 只可能来自规则（必中、不可选中），
    /// 不来自属性。
    fn chance(offense: Self::Offense, defense: Self::Defense) -> Chance {
        let diff = offense
            .as_ref()
            .raw()
            .saturating_sub(defense.as_ref().raw());
        let delta = diff.saturating_mul(Self::WEIGHT.raw()) / Value::SCALE;

        let raw = Self::BASE
            .raw()
            .saturating_add(delta)
            .clamp(Self::MIN.raw(), Self::MAX.raw());

        Chance::from_milli(raw)
    }
}

// ---------------------------------------------------------------------------
// 强度对抗
// ---------------------------------------------------------------------------

/// 强度对抗：攻方强度对守方豁免 → 效果倍率（**不掷骰**）。
///
/// 命中决定"有没有"，强度差决定"有多严重"：
/// 倍率为最小值（默认 0）表示完全抵抗，调用方据此不施加效果。
///
/// 参数是原始数值；具体语义（物理/法术/精神三套强度与豁免）由上层定义。
///
/// 常量统一用 [`Factor`]：`Factor::BASE` = ×1.0。
pub trait Potency {
    /// 攻方强度类型。
    type Offense: AsRef<Value>;
    /// 守方豁免类型。
    type Defense: AsRef<Value>;

    /// 中性倍率（×1.0）。
    const NEUTRAL: Factor = Factor::BASE;
    /// 每 1 点差值折算多少倍率（`Factor::new(1)` = 每点 +1%）。
    const PER_POINT: Factor = Factor::new(1);
    /// 最低倍率；等于它时视为完全抵抗。
    const MIN: Factor = Factor::new(0);
    /// 最高倍率：防后期时长/层数爆炸。
    const MAX: Factor = Factor::new(250);

    /// 默认公式：`clamp(NEUTRAL + (强度 − 豁免) × PER_POINT, MIN, MAX)`。
    fn factor(power: Self::Offense, save: Self::Defense) -> Factor {
        let diff_points = power
            .as_ref()
            .raw()
            .saturating_sub(save.as_ref().raw())
            / Value::SCALE;

        let raw = Self::NEUTRAL
            .raw()
            .saturating_add(diff_points.saturating_mul(Self::PER_POINT.raw()))
            .clamp(Self::MIN.raw(), Self::MAX.raw());

        Factor::new(raw)
    }

    /// 是否完全抵抗。
    fn resisted(power: Self::Offense, save: Self::Defense) -> bool {
        Self::factor(power, save) == Self::MIN
    }
}

// ---------------------------------------------------------------------------
// 时长缩放
// ---------------------------------------------------------------------------

/// 待换算的时长因子。施加效果时挂上，由 [`apply_scaled_durations`] 消费。
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub struct DurationFactor(pub Factor);

/// 时长缩放规则：具体效果类型定义基准时长。
///
/// 时长怎么算**不在机制层写死**——这里只给"默认算法"，
/// 具体类型可以覆盖 [`ScaledDuration::duration`]。
pub trait ScaledDuration {
    /// 基准时长。
    const BASE: Duration;
    /// 最短时长：即使倍率极小也保留一点时间。
    const MIN: Duration = Duration::from_millis(1);

    /// 默认算法：`BASE × 倍率`，至少 `MIN`。
    fn duration(factor: Factor) -> Duration {
        let scaled = Self::BASE
            .as_nanos()
            .saturating_mul(factor.raw().max(0) as u128)
            / 100;

        let min = Self::MIN.as_nanos();
        let nanos = scaled.max(min).min(u64::MAX as u128) as u64;
        Duration::from_nanos(nanos)
    }
}

/// 通用系统：把 [`DurationFactor`] 按 `D` 的规则换算成 [`ExpiresAt`]，然后移除因子。
///
/// 用法：`schedule.add_systems(apply_scaled_durations::<Burn>)`
pub fn apply_scaled_durations<D: ScaledDuration>(
    mut commands: Commands,
    now: Res<Time<Fixed>>,
    durations: Query<(Entity, &DurationFactor), Added<DurationFactor>>,
) {
    for (entity, factor) in &durations {
        let expires = ExpiresAt::after(now.elapsed(), D::duration(factor.0));
        commands.entity(entity).insert(expires);
        commands.entity(entity).remove::<DurationFactor>();
    }
}

// ---------------------------------------------------------------------------
// 距离衰减
// ---------------------------------------------------------------------------

/// 距离衰减：实现者决定每一环的倍率。
///
/// 机制层不预设形状（环表 / 线性 / 无衰减都行）。
///
/// **没有衰减组件时**：用 `Option<&F>` 调用即可——
/// [`Option<&F>` 自己实现了 `Falloff`](Falloff)，`None` 时按全额处理：
///
/// ```
/// # use prototype::combat::Falloff;
/// # use prototype::value::{Factor, Value};
/// struct Rings(&'static [Factor]);
/// impl Falloff for Rings {
///     fn factor(&self, ring: u32) -> Factor {
///         self.0[(ring as usize).min(self.0.len() - 1)]
///     }
/// }
///
/// static FIREBALL: [Factor; 2] = [Factor::new(100), Factor::new(50)];
/// let rings = Rings(&FIREBALL);
///
/// let with: Option<&Rings> = Some(&rings);
/// let without: Option<&Rings> = None;
///
/// assert_eq!(with.factor(1).raw(), 50);
/// assert_eq!(without.factor(1).raw(), 100);   // 没有衰减 = 全额
/// assert_eq!(with.apply(1, Value::from_int(20)), Value::from_int(10));
/// ```
pub trait Falloff {
    /// 第 `ring` 环的倍率。
    fn factor(&self, ring: u32) -> Factor;

    /// 把衰减作用到伤害上。
    fn apply(&self, ring: u32, damage: Value) -> Value
    where
        Self: Sized,
    {
        Value::from_raw(self.factor(ring).apply(damage.raw()))
    }
}

impl<F: Falloff + ?Sized> Falloff for Option<&F> {
    fn factor(&self, ring: u32) -> Factor {
        self.map_or(Factor::BASE, |falloff| falloff.factor(ring))
    }
}

// ---------------------------------------------------------------------------
// 测试（用局部具体类型，证明机制层不依赖任何游戏内容）
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use bevy_ecs::prelude::*;
    use bevy_ecs::schedule::Schedule;

    fn points(value: i32) -> Value {
        Value::from_int(value)
    }

    fn milli_points(raw: i32) -> Value {
        Value::from_raw(raw)
    }

    // --- 对抗检定 -----------------------------------------------------------

    /// 具体规则：用默认常量。
    struct Hit;
    impl Contest for Hit {
        type Offense = Value;
        type Defense = Value;
    }

    /// 具体规则：自定义常量（更容易命中）。
    struct AccurateHit;
    impl Contest for AccurateHit {
        type Offense = Value;
        type Defense = Value;

        const BASE: Value = Value::from_int(60);
        const MAX: Value = Value::from_int(98);
    }

    #[test]
    fn hit_default_formula() {
        let chance = Hit::chance(points(0), points(0));
        assert_eq!(chance.milli(), 50_000);
    }

    #[test]
    fn hit_is_linear_in_difference() {
        // 50 + 32.4 - 18.1 = 64.3
        let chance = Hit::chance(milli_points(32_400), milli_points(18_100));
        assert_eq!(chance.milli(), 64_300);
        assert_eq!(chance.display_percent(), 64);
    }

    #[test]
    fn hit_clamps_to_five_and_ninety_five() {
        let high = Hit::chance(points(10_000), points(0));
        assert_eq!(high.milli(), <Hit as Contest>::MAX.raw());

        let low = Hit::chance(points(0), points(10_000));
        assert_eq!(low.milli(), <Hit as Contest>::MIN.raw());
    }

    #[test]
    fn hit_is_not_affected_by_extreme_values() {
        for acc in [-1_000_000, 0, 1_000_000] {
            for eva in [-1_000_000, 0, 1_000_000] {
                let chance = Hit::chance(points(acc), points(eva));
                let range = <Hit as Contest>::MIN.raw()..=<Hit as Contest>::MAX.raw();
                assert!(range.contains(&chance.milli()));
            }
        }
    }

    #[test]
    fn hit_rules_can_override_constants() {
        // 基准 60，上限 98
        let chance = AccurateHit::chance(points(0), points(0));
        assert_eq!(chance.milli(), 60_000);

        let chance = AccurateHit::chance(points(100), points(0));
        assert_eq!(chance.milli(), 98_000);
    }

    #[test]
    fn weight_can_change_sensitivity() {
        /// 每点差 = 2%
        struct Sensitive;
        impl Contest for Sensitive {
            type Offense = Value;
            type Defense = Value;

            const WEIGHT: Value = Value::from_int(2);
        }

        let chance = Sensitive::chance(points(10), points(0));
        // 50 + 10×2 = 70
        assert_eq!(chance.display_percent(), 70);
    }

    // --- 强度对抗 -----------------------------------------------------------

    struct Physical;
    impl Potency for Physical {
        type Offense = Value;
        type Defense = Value;
    }

    struct Fire;
    impl Potency for Fire {
        type Offense = Value;
        type Defense = Value;

        // 火系更敏感：每点差 2%
        const PER_POINT: Factor = Factor::new(2);
    }

    #[test]
    fn potency_neutral_is_one() {
        let factor = Physical::factor(points(50), points(50));
        assert_eq!(factor, Factor::BASE);
        assert!(!Physical::resisted(points(50), points(50)));
    }

    #[test]
    fn potency_doubles_at_hundred_points() {
        let factor = Physical::factor(points(150), points(50));
        assert_eq!(factor.raw(), 200);
    }

    #[test]
    fn potency_halves_at_minus_fifty() {
        let factor = Physical::factor(points(50), points(100));
        assert_eq!(factor.raw(), 50);
    }

    #[test]
    fn potency_zero_is_resist() {
        let factor = Physical::factor(points(50), points(150));
        assert_eq!(factor, <Physical as Potency>::MIN);
        assert!(Physical::resisted(points(50), points(150)));
    }

    #[test]
    fn potency_is_capped() {
        let factor = Physical::factor(points(10_000), points(0));
        assert_eq!(factor, <Physical as Potency>::MAX);
    }

    #[test]
    fn potency_rules_can_be_more_sensitive() {
        // 火系每点 2%：+50 点 = ×2.0
        let factor = Fire::factor(points(100), points(50));
        assert_eq!(factor.raw(), 200);
    }

    // --- 时长 ---------------------------------------------------------------

    struct Burn;
    impl ScaledDuration for Burn {
        const BASE: Duration = Duration::from_secs(4);
    }

    struct ShortShock;
    impl ScaledDuration for ShortShock {
        const BASE: Duration = Duration::from_millis(100);
    }

    #[test]
    fn duration_default_scales() {
        assert_eq!(Burn::duration(Factor::new(100)), Duration::from_secs(4));
        assert_eq!(Burn::duration(Factor::new(150)), Duration::from_secs(6));
        assert_eq!(Burn::duration(Factor::new(50)), Duration::from_secs(2));
    }

    #[test]
    fn duration_has_minimum() {
        assert_eq!(
            Burn::duration(Factor::new(0)),
            Duration::from_millis(1),
            "倍率 0 也要保留 1ms，避免当帧立即过期"
        );
        assert_eq!(ShortShock::duration(Factor::new(0)), Duration::from_millis(1));
        // ×0.01 → 40ms
        assert_eq!(Burn::duration(Factor::new(1)), Duration::from_millis(40));
    }

    #[test]
    fn duration_system_writes_expires_at() {
        let mut world = World::new();
        world.insert_resource(crate::time::fixed_clock());
        // 模拟时间推进到 100ms
        for _ in 0..6 {
            let step = world.resource::<Time<Fixed>>().timestep();
            world.resource_mut::<Time<Fixed>>().advance_by(step);
        }

        let entity = world.spawn(DurationFactor(Factor::new(150))).id();

        let mut schedule = Schedule::default();
        schedule.add_systems(apply_scaled_durations::<Burn>);
        schedule.run(&mut world);

        let expires = world.get::<ExpiresAt>(entity).expect("应写入 ExpiresAt");
        let now = world.resource::<Time<Fixed>>().elapsed();
        assert_eq!(
            expires.0,
            now + Duration::from_secs(6),
            "4s × 1.5 = 6s"
        );
        assert!(
            world.get::<DurationFactor>(entity).is_none(),
            "换算后应移除因子"
        );
    }

    #[test]
    fn duration_system_does_not_touch_entities_without_factor() {
        let mut world = World::new();
        world.insert_resource(crate::time::fixed_clock());
        let entity = world.spawn_empty().id();

        let mut schedule = Schedule::default();
        schedule.add_systems(apply_scaled_durations::<Burn>);
        schedule.run(&mut world);

        assert!(world.get::<ExpiresAt>(entity).is_none());
    }

    // --- 衰减 ---------------------------------------------------------------

    /// 具体实现：环表。
    struct RingTable(&'static [Factor]);

    impl Falloff for RingTable {
        fn factor(&self, ring: u32) -> Factor {
            if self.0.is_empty() {
                return Factor::BASE;
            }
            self.0[(ring as usize).min(self.0.len() - 1)]
        }
    }

    static FIREBALL_RINGS: [Factor; 2] = [Factor::new(100), Factor::new(50)];

    #[test]
    fn no_falloff_component_means_full_damage() {
        let damage = Value::from_int(20);
        let none: Option<&RingTable> = None;
        assert_eq!(none.apply(3, damage), damage);
        assert_eq!(none.factor(0), Factor::BASE);
    }

    #[test]
    fn falloff_applies_by_ring() {
        let rings = RingTable(&FIREBALL_RINGS);
        let falloff = Some(&rings);
        let damage = Value::from_int(20);

        assert_eq!(falloff.apply(0, damage), Value::from_int(20));
        assert_eq!(falloff.apply(1, damage), Value::from_int(10));
        assert_eq!(
            falloff.apply(99, damage),
            Value::from_int(10),
            "超出表长沿用最后一环"
        );
    }
}







