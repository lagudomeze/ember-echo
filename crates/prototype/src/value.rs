//! 定点数值：表示 + 修改。
//!
//! ## 分两层
//!
//! **表示层**（只存、不算）：
//! - [`Value`]：定点小数，1.0 = `Value::SCALE`(1000)、精度 0.001
//! - [`Factor`]：倍率，1.0 = `Factor::BASE`(100)、即 `150` 表示 ×1.5
//! - [`Bounds`]：一对上下限 + 夹取（用于**最终值**）
//!
//! **修改层**（值的**全部**改变方式，封闭集合）：
//! - 四个具体类型：[`Set`] / [`Flat`] / [`Increased`] / [`More`]
//! - 累加器：[`Accumulator<T>`]——把任意多条修正压成 3 个缓存量
//! - 截断配置：[`AccumulatorSpec`]——每个缓存量的越界阈值
//! - 属性规格：[`AttributeSpec`]——累加截断 + 最终值上下限，一套配置管两层
//! - 应用：[`Accumulator::apply`]（不夹）/ [`Accumulator::apply_bounded`]（夹到属性范围）
//!
//! ## 计算管道（顺序固定）
//!
//! ```text
//! 起点 = 最后一个 Set，否则 base
//!   ↓  + Σ Flat
//!   ↓  × Incr          （Σ Increased，加法百分比，只乘一次）
//!   ↓  × More          （Π 每条乘法百分比，逐条相乘）
//! ```
//!
//! `Increased` 与 `More` 的区别就是"相加一次"和"逐个相乘"：
//!
//! ```text
//! base 100 + Increased(+50%) + Increased(+50%) = 200   （+100%）
//! base 100 + More(+50%)      + More(+50%)      = 225   （×2.25）
//! ```
//!
//! ## 两层截断，不要混
//!
//! | 层 | 谁负责 | 管什么 |
//! |---|---|---|
//! | 累加截断 | [`AccumulatorSpec`] | 单条通道累加时会不会失控 |
//! | 结果截断 | [`AttributeSpec::BOUNDS`] | 最终值能不能超出这个属性允许的范围 |
//!
//! 两者都写在**属性自己的规格**里（[`AttributeSpec`] 同时继承两者），
//! 所以"这个属性累加封顶多少、最终值范围多少"是同一处定义，不会漂移。
//! `apply` 不做最终夹取（给中间计算用），`apply_bounded` 才按属性范围夹。

use core::fmt;
use std::{
    marker::PhantomData,
    ops::{Mul, MulAssign},
};

// ---------------------------------------------------------------------------
// Factor：倍率
// ---------------------------------------------------------------------------

/// 倍率。`Factor(100)` = ×1.0，`Factor(150)` = ×1.5，`Factor(50)` = ×0.5。
///
/// 用于 `Increased`（加法百分比）与 `More`（乘法百分比）两条通道。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Factor(i32);

impl Factor {
    /// 倍率精度：1.0 = 100。
    pub const SCALE: i32 = 100;

    /// ×1.0
    pub const BASE: Factor = Factor(Self::SCALE);
    /// ×0
    pub const ZERO: Factor = Factor(0);

    /// 从"加成百分比"构造：`percent(50)` = ×1.5，`percent(-50)` = ×0.5。
    ///
    /// 注意参数是**加成量**，不是倍率本身；要直接写倍率用 [`Factor::new`]。
    pub const fn percent(bonus: i32) -> Self {
        Self(Self::SCALE.wrapping_add(bonus))
    }

    /// 从裸倍率构造：`new(150)` = ×1.5。
    pub const fn new(raw: i32) -> Self {
        Self(raw)
    }

    pub const fn raw(self) -> i32 {
        self.0
    }

    /// 应用倍率：`val × self / 100`，全程 `i32`。
    ///
    /// 拆成"整数部分 + 余数"两步乘，避免大中间值溢出。
    pub const fn apply(self, val: i32) -> i32 {
        let whole = val / Self::SCALE;
        let rem = val % Self::SCALE;
        whole
            .saturating_mul(self.0)
            .saturating_add(rem.saturating_mul(self.0) / Self::SCALE)
    }
}

impl Default for Factor {
    fn default() -> Self {
        Self::BASE
    }
}

// 定点乘法：先按缩放后的整数相乘，再除回 `SCALE`。clippy 看到 `Mul` 里出现除法会
// 怀疑写错了，这里正是定点数该有的做法规避浮点。
#[expect(clippy::suspicious_op_assign_impl, reason = "定点乘法：先乘后除 SCALE")]
impl MulAssign for Factor {
    fn mul_assign(&mut self, rhs: Self) {
        self.0 = self.0.saturating_mul(rhs.0) / Self::SCALE;
    }
}

#[expect(
    clippy::suspicious_arithmetic_impl,
    reason = "定点乘法：先乘后除 SCALE"
)]
impl Mul for Factor {
    type Output = Factor;

    fn mul(self, rhs: Self) -> Self::Output {
        Self(self.0.saturating_mul(rhs.0) / Self::SCALE)
    }
}

// ---------------------------------------------------------------------------
// Value：定点值
// ---------------------------------------------------------------------------

/// 定点值：`Value(1000)` = 1.0。
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Value(i32);

impl Value {
    /// 定点精度：1.0 = 1000。
    pub const SCALE: i32 = 1000;

    pub const ZERO: Value = Value(0);
    pub const ONE: Value = Value(Self::SCALE);

    // -----------------------------------------------------------------------
    // 构造 / 读取
    // -----------------------------------------------------------------------

    /// 从裸定点值构造（存档 / 测试 / 常量用）。
    pub const fn from_raw(raw: i32) -> Self {
        Self(raw)
    }

    /// 裸定点值（存档 / 测试用；**不要**拿它做业务判断）。
    pub const fn raw(self) -> i32 {
        self.0
    }

    /// 整数 → 定点：`7` → `7.0`。溢出饱和。
    pub const fn from_int(value: i32) -> Self {
        Self(value.saturating_mul(Self::SCALE))
    }

    // -----------------------------------------------------------------------
    // 赋值
    // -----------------------------------------------------------------------

    /// 显式赋值。
    ///
    /// Rust 的 `=` 本身就能用（`Value` 是 `Copy`），这个方法只是把"赋值"显式化，
    /// 方便在 `&mut` 上下文里写 `value.set(x)`。
    ///
    /// 注意：Rust **不能重载 `=`**；能重载的只有 `+=` / `-=` 这类复合赋值。
    pub fn set(&mut self, value: Value) {
        self.0 = value.0;
    }

    // -----------------------------------------------------------------------
    // 换算
    // -----------------------------------------------------------------------

    /// 转回整数：四舍五入，`.5` 远离零（`22.5 → 23`、`-22.5 → -23`）。
    pub fn to_int(self) -> i32 {
        let whole = self.0 / Self::SCALE;
        let frac = self.0 % Self::SCALE;
        if frac >= Self::SCALE / 2 {
            whole + 1
        } else if frac <= -(Self::SCALE / 2) {
            whole - 1
        } else {
            whole
        }
    }

    /// 只在 UI / 日志里用的浮点表示。
    ///
    /// **不要拿它做逻辑判断**——逻辑一律用整数或 [`Value::to_int`]。
    pub fn to_f32_for_display(self) -> f32 {
        self.0 as f32 / Self::SCALE as f32
    }
}

impl AsRef<Value> for Value {
    fn as_ref(&self) -> &Value {
        self
    }
}

impl fmt::Display for Value {
    /// 调试 / 日志用：`Value(1500)` → `1.5`。
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let raw = self.0;
        let sign = if raw < 0 { "-" } else { "" };
        let abs = raw.unsigned_abs();
        let whole = abs / Self::SCALE as u32;
        let frac = abs % Self::SCALE as u32;

        if frac == 0 {
            write!(f, "{sign}{whole}")
        } else {
            let digits = format!("{frac:03}");
            write!(f, "{sign}{whole}.{}", digits.trim_end_matches('0'))
        }
    }
}

// ---------------------------------------------------------------------------
// Bounds：最终值的上下限
// ---------------------------------------------------------------------------

/// 最终值的一对上下限。
///
/// ## 不提供预设
///
/// 上下限是**属性的策略**，不是全局常量。尤其"百分比"根本不是一种值，
/// 而是一族属性，各自上限不同：
///
/// | 属性 | 典型范围 | 理由 |
/// |---|---|---|
/// | 抗性 | `0 … 70` | 再高就免疫了 |
/// | 暴击率 | `0 … 75` | 常见硬顶 |
/// | 减伤 | `0 … 90` | 留 10% 保底伤害 |
/// | 速度修正 | `-50 … 200` | 减速要能到 -50%，加速可超 100% |
/// | 持续伤害占比 | `0 … 100` | 真·百分比 |
///
/// 所以没有 `PERCENT_0_100` 这种全局常量，也没有预设菜单可挑——
/// **上下限写在该属性的定义里**（内容表 / 属性规格），由调用方传进来。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Bounds {
    pub min: Value,
    pub max: Value,
}

impl Bounds {
    /// 不夹取。只用于中间计算，或明确表示"这个值不要上限"的场合。
    pub const UNBOUNDED: Bounds = Bounds {
        min: Value::from_raw(i32::MIN),
        max: Value::from_raw(i32::MAX),
    };

    pub const fn new(min: Value, max: Value) -> Self {
        Self { min, max }
    }

    pub fn clamp(&self, value: Value) -> Value {
        if value < self.min {
            self.min
        } else if value > self.max {
            self.max
        } else {
            value
        }
    }
}

// ---------------------------------------------------------------------------
// AccumulatorSpec：累加通道的截断配置
// ---------------------------------------------------------------------------

/// 累加器**每条通道**的截断阈值，用关联 `const` 指定。
///
/// ## 三条通道
///
/// | 常量 | 通道 | 含义 |
/// |---|---|---|
/// | [`FLAT_MIN`] / [`FLAT_MAX`] | `flat` | `Σ Flat` 的允许范围 |
/// | [`INCR_MIN`] / [`INCR_MAX`] | `incr` | 加法百分比倍率的允许范围 |
/// | [`MORE_MIN`] / [`MORE_MAX`] | `more` | 乘法百分比倍率的允许范围 |
///
/// ## 为什么按"值种类"配
///
/// 不同属性对超限的容忍度不同：
///
/// - HP 的 `flat` 可以很大，但 `incr` 应该封顶（防止 +1000% 生命）；
/// - 护甲的 `flat` 应该封顶（防止无敌）；
/// - 连击这类计量甚至可以把 `more` 下限定成 `×1.0`（只增不减）。
///
/// 所以每种值种类实现一次这个 trait，累加器按类型自动套用。
///
/// ## 与 [`Bounds`] 的分工
///
/// 这里管"累加过程中单条通道会不会失控"；
/// [`Bounds`] 管"最终结果能不能超出属性范围"。两者互不替代。
pub trait AccumulatorSpec {
    /// `Σ Flat` 的下限。
    const FLAT_MIN: Value;
    /// `Σ Flat` 的上限。
    const FLAT_MAX: Value;

    /// 加法百分比倍率的下限（`Factor::BASE` = ×1.0）。
    const INCR_MIN: Factor;
    /// 加法百分比倍率的上限。
    const INCR_MAX: Factor;

    /// 乘法百分比倍率的下限。
    const MORE_MIN: Factor;
    /// 乘法百分比倍率的上限。
    const MORE_MAX: Factor;
}

/// 属性规格：**累加截断** + **最终值上下限**，一套配置管两层。
///
/// 一个属性（HP、护甲、抗性、速度…）只需要实现这一个 trait：
/// 它同时说明"累加时各通道封顶多少"和"最终值允许落在什么区间"。
///
/// # 例子
///
/// ```
/// use prototype::value::*;
///
/// /// 抗性：最终值 0..70
/// struct ResistSpec;
///
/// impl AccumulatorSpec for ResistSpec {
///     const FLAT_MIN: Value = Value::ZERO;
///     const FLAT_MAX: Value = Value::from_int(70);
///     const INCR_MIN: Factor = Factor::BASE;
///     const INCR_MAX: Factor = Factor::new(200);
///     const MORE_MIN: Factor = Factor::new(50);
///     const MORE_MAX: Factor = Factor::new(200);
/// }
///
/// impl AttributeSpec for ResistSpec {
///     const BOUNDS: Bounds = Bounds::new(Value::ZERO, Value::from_int(70));
/// }
///
/// let mut acc = Accumulator::<ResistSpec>::default();
/// acc.add_flat(Value::from_int(50));
/// // 50 + 50 = 100，但抗性上限 70
/// assert_eq!(acc.apply_bounded(&Value::from_int(50)), Value::from_int(70));
/// ```
pub trait AttributeSpec: AccumulatorSpec {
    /// 最终值的允许范围，[`Accumulator::apply_bounded`] 用它夹取。
    const BOUNDS: Bounds;
}

/// 默认规格：`flat` 不设人为上限，百分比通道封顶 `×10` 左右。
///
/// 具体属性需要更严格时，自己实现 [`AccumulatorSpec`]。
pub struct AccumulatorDefaultSpec(());

impl AccumulatorSpec for AccumulatorDefaultSpec {
    const FLAT_MIN: Value = Value::from_raw(i32::MIN);
    const FLAT_MAX: Value = Value::from_raw(i32::MAX);

    // 加法百分比：×0 到 ×10
    const INCR_MIN: Factor = Factor::ZERO;
    const INCR_MAX: Factor = Factor::new(1000);

    // 乘法百分比乘积：×0.1 到 ×10
    const MORE_MIN: Factor = Factor::new(10);
    const MORE_MAX: Factor = Factor::new(1000);
}

impl AttributeSpec for AccumulatorDefaultSpec {
    /// 默认不对最终值设范围。
    const BOUNDS: Bounds = Bounds::UNBOUNDED;
}

// ---------------------------------------------------------------------------
// Accumulator：累加器
// ---------------------------------------------------------------------------

/// 修正累加器：把任意多条修正压成 3 个缓存量，最后一次性应用到某个值上。
///
/// ## 缓存量
///
/// | 字段 | 含义 | 初值 |
/// |---|---|---|
/// | `set` | 最后一个 `Set`；`None` 表示用传入的 base | `None` |
/// | `flat` | `Σ Flat` | `0` |
/// | `incr` | `Σ Increased`，倍率形式 | `×1.0` |
/// | `more` | `Π More`，倍率形式 | `×1.0` |
///
/// `incr` / `more` 必须是倍率而不是和：初值若为 `0`，会让结果恒为 `0`。
/// 这也是不能 derive `Default` 的原因——手写 `Default`。
///
/// ## 截断
///
/// 每次 `add_flat` / `add_incr` / `mul_more` 都按 [`AccumulatorSpec`] 立刻夹取，
/// 所以缓存量本身永远在规格允许范围内。`Set` 不做截断（它是覆盖，不是累加）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Accumulator<T: AccumulatorSpec = AccumulatorDefaultSpec> {
    marker: PhantomData<T>,
    set: Option<Value>,
    flat: Value,
    incr: Factor,
    more: Factor,
}

pub fn default_accumulator() -> Accumulator {
    Default::default()
}

impl<T: AccumulatorSpec> Default for Accumulator<T> {
    fn default() -> Self {
        Self {
            marker: PhantomData,
            set: None,
            flat: Value::ZERO,
            incr: Factor::BASE,
            more: Factor::BASE,
        }
    }
}

impl<T: AccumulatorSpec> Accumulator<T> {
    pub const fn new() -> Self {
        Self {
            marker: PhantomData,
            set: None,
            flat: Value::ZERO,
            incr: Factor::BASE,
            more: Factor::BASE,
        }
    }

    // --- 四个写入口 -------------------------------------------------------

    /// 设置起点（最后一条生效）。不做截断。
    pub fn set_base(&mut self, value: Value) -> &mut Self {
        self.set = Some(value);
        self
    }

    /// 累加固定加值，并按 `FLAT_MIN..=FLAT_MAX` 截断。
    pub fn add_flat(&mut self, flat: Value) -> &mut Self {
        self.flat = Value::from_raw(clamp_i32(
            self.flat.0.saturating_add(flat.0),
            T::FLAT_MIN.raw(),
            T::FLAT_MAX.raw(),
        ));
        self
    }

    /// 累加加法百分比，并按 `INCR_MIN..=INCR_MAX` 截断。
    ///
    /// 入参是**倍率**（`Factor::percent(50)` = ×1.5），累加时只取它相对 `×1.0`
    /// 的偏差（+50）。所以两条 `+50%` 得到 `×2.0`，而不是 `×1.5 × 1.5`。
    pub fn add_incr(&mut self, incr: Factor) -> &mut Self {
        let delta = incr.0.saturating_sub(Factor::SCALE);
        self.incr = Factor::new(clamp_i32(
            self.incr.0.saturating_add(delta),
            T::INCR_MIN.raw(),
            T::INCR_MAX.raw(),
        ));
        self
    }

    /// 累乘乘法百分比，并按 `MORE_MIN..=MORE_MAX` 截断。
    pub fn mul_more(&mut self, more: Factor) -> &mut Self {
        self.more = Factor::new(clamp_i32(
            (self.more * more).0,
            T::MORE_MIN.raw(),
            T::MORE_MAX.raw(),
        ));
        self
    }

    // --- 接收四种修正 -----------------------------------------------------

    /// 接收一条修正（四种类型共用一个入口）。
    pub fn accept<M: Modifier>(&mut self, modifier: M) {
        modifier.accept(self);
    }

    // --- 应用 -------------------------------------------------------------

    /// 是否"什么都没加"。
    pub fn is_empty(&self) -> bool {
        self.set.is_none()
            && self.flat == Value::ZERO
            && self.incr == Factor::BASE
            && self.more == Factor::BASE
    }

    /// 把累积的修正应用到 `base` 上。
    ///
    /// 顺序：`Set 起点 → +Flat → ×Incr → ×More`。
    /// **不做 [`Bounds`] 夹取**——最终值范围由调用方按目标属性处理。
    pub fn apply(&self, base: &Value) -> Value {
        let start = match self.set {
            Some(value) => value.0,
            None => base.0,
        };

        let after_flat = start.saturating_add(self.flat.0);
        let after_incr = self.incr.apply(after_flat);
        let after_more = self.more.apply(after_incr);

        Value::from_raw(after_more)
    }
}

impl<T: AttributeSpec> Accumulator<T> {
    /// 应用并夹取到属性自己的范围（[`AttributeSpec::BOUNDS`]）。
    ///
    /// 这是**写回属性时该用的入口**；[`Accumulator::apply`] 保留给中间计算。
    pub fn apply_bounded(&self, base: &Value) -> Value {
        T::BOUNDS.clamp(self.apply(base))
    }
}

// ---------------------------------------------------------------------------
// 四种修正
// ---------------------------------------------------------------------------

/// 覆盖起点。多条时**最后一条生效**；之后的步骤仍会叠加。
pub struct Set(pub Value);

/// 固定加值。全部相加。
pub struct Flat(pub Value);

/// 加法百分比。同类**相加**后一次性乘。
///
/// 例：`Increased(Factor::percent(50))` 表示 +50%。
pub struct Increased(pub Factor);

/// 乘法百分比。**逐条**相乘。
///
/// 例：`More(Factor::percent(50))` 表示 +50%，两条就是 ×2.25。
pub struct More(pub Factor);

/// 能装进 [`Accumulator`] 的修正。
///
/// 四个具体类型各实现一次，于是 [`Accumulator::accept`] 可以用同一个名字接收四种类型。
pub trait Modifier {
    fn accept<T: AccumulatorSpec>(self, target: &mut Accumulator<T>);
}

impl Modifier for Set {
    fn accept<T: AccumulatorSpec>(self, target: &mut Accumulator<T>) {
        target.set_base(self.0);
    }
}

impl Modifier for Flat {
    fn accept<T: AccumulatorSpec>(self, target: &mut Accumulator<T>) {
        target.add_flat(self.0);
    }
}

impl Modifier for Increased {
    fn accept<T: AccumulatorSpec>(self, target: &mut Accumulator<T>) {
        target.add_incr(self.0);
    }
}

impl Modifier for More {
    fn accept<T: AccumulatorSpec>(self, target: &mut Accumulator<T>) {
        target.mul_more(self.0);
    }
}

// ---------------------------------------------------------------------------
// 小工具
// ---------------------------------------------------------------------------

/// 夹取到 `[min, max]`。
fn clamp_i32(value: i32, min: i32, max: i32) -> i32 {
    if value < min {
        min
    } else if value > max {
        max
    } else {
        value
    }
}

// ---------------------------------------------------------------------------
// 测试
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    fn int(n: i32) -> Value {
        Value::from_int(n)
    }

    /// 一个很窄的规格，用来验证每条通道都会截断。
    struct TinySpec;

    impl AccumulatorSpec for TinySpec {
        const FLAT_MIN: Value = Value::from_raw(-100_000); // -100
        const FLAT_MAX: Value = Value::from_raw(100_000); // +100
        const INCR_MIN: Factor = Factor::new(100); // ×1.0
        const INCR_MAX: Factor = Factor::new(200); // ×2.0
        const MORE_MIN: Factor = Factor::new(50); // ×0.5
        const MORE_MAX: Factor = Factor::new(200); // ×2.0
    }

    // =======================================================================
    // Factor
    // =======================================================================

    #[test]
    fn factor_base_is_one() {
        assert_eq!(Factor::BASE.raw(), 100);
        assert_eq!(Factor::ZERO.raw(), 0);
    }

    #[test]
    fn factor_percent_takes_bonus() {
        assert_eq!(Factor::percent(0), Factor::BASE);
        assert_eq!(Factor::percent(50).raw(), 150);
        assert_eq!(Factor::percent(-50).raw(), 50);
        assert_eq!(Factor::percent(-100).raw(), 0);
    }

    #[test]
    fn factor_new_takes_raw_multiplier() {
        assert_eq!(Factor::new(150).raw(), 150);
        assert_eq!(Factor::new(150).apply(100_000), 150_000);
    }

    #[test]
    fn factor_apply_multiplies() {
        // 15.0 × 1.5 = 22.5
        assert_eq!(Factor::new(150).apply(15_000), 22_500);
        // 100.0 × 0.5 = 50.0
        assert_eq!(Factor::new(50).apply(100_000), 50_000);
        // ×1.0 不变
        assert_eq!(Factor::BASE.apply(12_345), 12_345);
    }

    #[test]
    fn factor_apply_is_overflow_safe() {
        // 大值 × 大倍率会饱和，而不是回绕
        assert_eq!(
            Factor::new(1000).apply(i32::MAX),
            i32::MAX,
            "i32::MAX × 10 应饱和"
        );
    }

    #[test]
    fn factor_multiply_composes() {
        // ×1.5 × ×1.5 = ×2.25
        assert_eq!((Factor::new(150) * Factor::new(150)).raw(), 225);
        let mut f = Factor::new(150);
        f *= Factor::new(150);
        assert_eq!(f.raw(), 225);
    }

    // =======================================================================
    // Value / Bounds
    // =======================================================================

    #[test]
    fn value_scale() {
        assert_eq!(Value::ONE.raw(), 1000);
        assert_eq!(Value::ZERO.raw(), 0);
        assert_eq!(Value::from_int(7).raw(), 7000);
        assert_eq!(Value::from_int(-3).raw(), -3000);
    }

    #[test]
    fn value_to_int_rounds_half_away_from_zero() {
        assert_eq!(Value::from_raw(22_500).to_int(), 23);
        assert_eq!(Value::from_raw(-22_500).to_int(), -23);
        assert_eq!(Value::from_raw(22_499).to_int(), 22);
        assert_eq!(Value::from_raw(-22_499).to_int(), -22);
        assert_eq!(Value::from_raw(500).to_int(), 1);
        assert_eq!(Value::from_raw(-500).to_int(), -1);
        assert_eq!(Value::from_raw(499).to_int(), 0);
    }

    #[test]
    fn value_construct_saturates() {
        assert_eq!(Value::from_int(i32::MAX).raw(), i32::MAX);
        assert_eq!(Value::from_int(i32::MIN).raw(), i32::MIN);
    }

    #[test]
    fn value_set_is_assignment() {
        let mut v = int(3);
        v.set(int(9));
        assert_eq!(v, int(9));
    }

    #[test]
    fn bounds_clamp() {
        let non_negative = Bounds::new(Value::ZERO, Value::from_raw(i32::MAX));
        assert_eq!(non_negative.clamp(int(-50)), Value::ZERO);
        assert_eq!(non_negative.clamp(int(50)), int(50));
        assert_eq!(Bounds::UNBOUNDED.clamp(int(42)), int(42));
    }

    #[test]
    fn percentage_caps_are_per_attribute() {
        // 同一个"百分比值"，抗性和暴击率上限不同
        let resist = Bounds::new(Value::ZERO, Value::from_int(70));
        let crit = Bounds::new(Value::ZERO, Value::from_int(100));
        let speed = Bounds::new(Value::from_int(-50), Value::from_int(200));

        assert_eq!(resist.clamp(int(90)), int(70), "抗性封顶 70");
        assert_eq!(crit.clamp(int(90)), int(90), "暴击率上限 100，90 合法");
        assert_eq!(speed.clamp(int(-80)), int(-50), "速度最多 -50%");
        assert_eq!(speed.clamp(int(250)), int(200), "速度最多 +200%");
    }

    #[test]
    fn value_display() {
        assert_eq!(Value::from_int(1).to_string(), "1");
        assert_eq!(Value::from_raw(1500).to_string(), "1.5");
        assert_eq!(Value::from_raw(1234).to_string(), "1.234");
        assert_eq!(Value::from_raw(-1500).to_string(), "-1.5");
        assert_eq!(Value::ZERO.to_string(), "0");
    }

    // =======================================================================
    // Accumulator：默认规格
    // =======================================================================

    #[test]
    fn default_accumulator_is_identity() {
        let acc = Accumulator::<AccumulatorDefaultSpec>::default();
        assert!(acc.is_empty());
        assert_eq!(acc.apply(&int(10)), int(10));
    }

    #[test]
    fn incr_and_more_start_at_one_not_zero() {
        // 关键回归：两条倍率通道初值都是 ×1.0；若为 0 会得到错误结果
        let acc = Accumulator::<AccumulatorDefaultSpec>::default();
        assert_eq!(acc.apply(&int(37)), int(37));
    }

    #[test]
    fn flats_are_summed() {
        let mut acc = Accumulator::<AccumulatorDefaultSpec>::default();
        acc.add_flat(int(3)).add_flat(int(4)).add_flat(int(5));
        assert_eq!(acc.apply(&int(10)), int(22));
    }

    #[test]
    fn flat_can_be_negative() {
        let mut acc = Accumulator::<AccumulatorDefaultSpec>::default();
        acc.add_flat(int(-4));
        assert_eq!(acc.apply(&int(10)), int(6));
    }

    #[test]
    fn increased_percents_are_summed_then_applied_once() {
        // 100 × (1 + 0.5 + 0.5) = 200，不是 225
        let mut acc = Accumulator::<AccumulatorDefaultSpec>::default();
        acc.add_incr(Factor::percent(50))
            .add_incr(Factor::percent(50));
        assert_eq!(acc.apply(&int(100)), int(200));
    }

    #[test]
    fn more_percents_multiply_sequentially() {
        // 100 × 1.5 × 1.5 = 225
        let mut acc = Accumulator::<AccumulatorDefaultSpec>::default();
        acc.mul_more(Factor::percent(50))
            .mul_more(Factor::percent(50));
        assert_eq!(acc.apply(&int(100)), int(225));
    }

    #[test]
    fn set_overrides_base() {
        let mut acc = Accumulator::<AccumulatorDefaultSpec>::default();
        acc.set_base(int(99));
        assert_eq!(acc.apply(&int(10)), int(99));
    }

    #[test]
    fn last_set_wins() {
        let mut acc = Accumulator::<AccumulatorDefaultSpec>::default();
        acc.set_base(int(1)).set_base(int(2)).set_base(int(3));
        assert_eq!(acc.apply(&int(10)), int(3));
    }

    #[test]
    fn full_pipeline() {
        // (10 + 5) × 1.5 × 1.5 = 33.75 → 34
        let mut acc = Accumulator::<AccumulatorDefaultSpec>::default();
        acc.accept(Flat(int(5)));
        acc.accept(Increased(Factor::percent(50)));
        acc.accept(More(Factor::percent(50)));
        assert_eq!(acc.apply(&int(10)).to_int(), 34);
    }

    #[test]
    fn accept_dispatch_works_for_all_four_kinds() {
        let mut acc = Accumulator::<AccumulatorDefaultSpec>::default();
        acc.accept(Set(int(10)));
        acc.accept(Flat(int(5)));
        acc.accept(Increased(Factor::percent(100)));
        acc.accept(More(Factor::percent(50)));
        // (10 + 5) × 2.0 × 1.5 = 45
        assert_eq!(acc.apply(&int(0)), int(45));
    }

    #[test]
    fn apply_does_not_mutate() {
        let mut acc = Accumulator::<AccumulatorDefaultSpec>::default();
        acc.add_incr(Factor::percent(50));
        let first = acc.apply(&int(100));
        let second = acc.apply(&int(100));
        assert_eq!(first, second);
    }

    #[test]
    fn fractional_results_round_half_away_from_zero() {
        let mut acc = Accumulator::<AccumulatorDefaultSpec>::default();
        acc.add_incr(Factor::percent(50));
        assert_eq!(acc.apply(&int(7)).to_int(), 11);
        assert_eq!(acc.apply(&int(-7)).to_int(), -11);
    }

    // =======================================================================
    // Accumulator：截断
    // =======================================================================

    #[test]
    fn flat_is_clamped_by_spec() {
        let mut acc = Accumulator::<TinySpec>::default();
        acc.add_flat(int(60)).add_flat(int(60));
        assert_eq!(acc.flat.raw(), 100_000, "Σ Flat 被夹到 FLAT_MAX");
    }

    #[test]
    fn flat_is_clamped_on_both_sides() {
        let mut acc = Accumulator::<TinySpec>::default();
        acc.add_flat(int(-60)).add_flat(int(-60));
        assert_eq!(acc.flat.raw(), -100_000, "Σ Flat 被夹到 FLAT_MIN");
    }

    #[test]
    fn incr_is_clamped_by_spec() {
        let mut acc = Accumulator::<TinySpec>::default();
        acc.add_incr(Factor::percent(50)); // 150
        acc.add_incr(Factor::percent(50)); // 200
        acc.add_incr(Factor::percent(50)); // 250 → 夹到 200
        assert_eq!(acc.incr.raw(), 200);
    }

    #[test]
    fn more_is_clamped_by_spec() {
        let mut acc = Accumulator::<TinySpec>::default();
        acc.mul_more(Factor::percent(100)); // ×2
        acc.mul_more(Factor::percent(100)); // ×4 → 夹到 ×2
        assert_eq!(acc.more.raw(), 200);
    }

    #[test]
    fn set_is_not_clamped() {
        // Set 是覆盖，不是累加，不参与截断
        let mut acc = Accumulator::<TinySpec>::default();
        acc.set_base(int(9_999));
        assert_eq!(acc.apply(&int(0)), int(9_999));
    }

    #[test]
    fn spec_changes_do_not_affect_result_clamping() {
        // 累加通道的截断 ≠ 最终值截断
        let mut acc = Accumulator::<AccumulatorDefaultSpec>::default();
        acc.add_flat(int(-500));
        let raw = acc.apply(&int(0));
        assert_eq!(raw, int(-500), "apply 不夹最终值");
        let non_negative = Bounds::new(Value::ZERO, Value::from_raw(i32::MAX));
        assert_eq!(non_negative.clamp(raw), Value::ZERO);
    }

    #[test]
    fn empty_check() {
        let mut acc = Accumulator::<AccumulatorDefaultSpec>::default();
        assert!(acc.is_empty());
        acc.add_flat(int(1));
        assert!(!acc.is_empty());

        let mut acc2 = Accumulator::<AccumulatorDefaultSpec>::default();
        acc2.set_base(int(5));
        assert!(!acc2.is_empty());
    }

    // =======================================================================
    // AttributeSpec：两层截断写在同一个属性里
    // =======================================================================

    /// 抗性：累加阶段 `flat` 封顶 70，最终值也夹在 0..70。
    struct ResistSpec;

    impl AccumulatorSpec for ResistSpec {
        const FLAT_MIN: Value = Value::ZERO;
        const FLAT_MAX: Value = Value::from_int(70);
        const INCR_MIN: Factor = Factor::BASE;
        const INCR_MAX: Factor = Factor::new(200);
        const MORE_MIN: Factor = Factor::new(50);
        const MORE_MAX: Factor = Factor::new(200);
    }

    impl AttributeSpec for ResistSpec {
        const BOUNDS: Bounds = Bounds::new(Value::ZERO, Value::from_int(70));
    }

    /// 速度修正：允许负值，最终夹在 -50..200。
    struct SpeedSpec;

    impl AccumulatorSpec for SpeedSpec {
        const FLAT_MIN: Value = Value::from_int(-200);
        const FLAT_MAX: Value = Value::from_int(200);
        const INCR_MIN: Factor = Factor::new(50);
        const INCR_MAX: Factor = Factor::new(200);
        const MORE_MIN: Factor = Factor::new(50);
        const MORE_MAX: Factor = Factor::new(200);
    }

    impl AttributeSpec for SpeedSpec {
        const BOUNDS: Bounds = Bounds::new(Value::from_int(-50), Value::from_int(200));
    }

    #[test]
    fn apply_bounded_floors_at_attribute_min() {
        let mut acc = Accumulator::<SpeedSpec>::default();
        acc.add_flat(int(-100));

        assert_eq!(acc.apply(&int(0)), int(-100), "apply 不夹");
        assert_eq!(acc.apply_bounded(&int(0)), int(-50), "最终夹到下限 -50");
    }

    #[test]
    fn apply_bounded_ceils_at_attribute_max() {
        let mut acc = Accumulator::<SpeedSpec>::default();
        acc.add_flat(int(500));
        assert_eq!(acc.apply_bounded(&int(0)), int(200), "最终夹到上限 200");
    }

    #[test]
    fn attribute_spec_accumulation_clamps_flat() {
        let mut acc = Accumulator::<ResistSpec>::default();
        acc.add_flat(int(50)).add_flat(int(50));
        assert_eq!(acc.flat.raw(), int(70).raw(), "Σ Flat 按属性规格封顶 70");
    }

    #[test]
    fn apply_bounded_clamps_to_attribute_bounds() {
        let mut acc = Accumulator::<ResistSpec>::default();
        acc.add_flat(int(50));

        // 50 + 50 = 100，但抗性上限 70
        assert_eq!(acc.apply_bounded(&int(50)), int(70));
        // apply 不夹，能看到中间的 100
        assert_eq!(acc.apply(&int(50)), int(100));
    }

    #[test]
    fn default_spec_has_unbounded_final_value() {
        let mut acc = Accumulator::<AccumulatorDefaultSpec>::default();
        acc.add_flat(int(-500));
        assert_eq!(acc.apply_bounded(&int(0)), acc.apply(&int(0)));
        assert_eq!(acc.apply_bounded(&int(0)), int(-500));
    }
}
