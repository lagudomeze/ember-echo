//! # combat-flows —— ToME4 战斗流程复现 / prototype 完备性验证（**测试夹具**）
//!
//! **定位**：这是一个测试夹具，不是运行时。生产代码在 `crates/content`，本 crate
//! **不产生任何被生产依赖的类型**，也不得重复定义 `content` 已有的组件——
//! 新功能一律落在 `content`。它存在的唯一理由是：用一套完整的 ToME4 战斗场景
//! 反向检验 `prototype` 的机制是否够用。
//!
//! 它把 ToME4 的战斗流程按 60Hz 固定步长拼出来：
//!
//! ```text
//! 属性/装备 → 命中/暴击 → 护甲 → 抗性/穿透 → 平减 → 亲和
//! 动作：瞬击/吟唱 → 冷却/资源 → 命中时点 → 打断/半冷却 → 变体预扣除
//! 状态：Power vs Save → 时长缩放 → 叠层/刷新 → 周期 tick → 到期/驱散
//! 投射物：飞行 → 落点/锁定 → AoE 衰减 → 命中/躲避 → 反射/拦截
//! 反制：反应点 + 冷却 + 朝向 + 惊讶
//! 结束：生命归零 → Dead；玩家槽位空 → 暂停
//! ```
//!
//! ## prototype 直接覆盖（拿来即用）
//!
//! | 流程 | 使用的机制 |
//! |---|---|
//! | 定点数值/修正 | `Value` / `Factor` / `Bounds` / `Accumulator` |
//! | 属性与装备 | `Stat` / `Computed` / `Adjust` / 关系目标 |
//! | 命中 | `combat::Contest` + `random::Chance` |
//! | 豁免/强度 | `combat::Potency` |
//! | 状态时长 | `combat::ScaledDuration` + `time::ExpiresAt` |
//! | 周期推进 | `action::Deadline` + `action::Due` |
//! | 玩家暂停 | `action::DecisionSlot` + `SimFlow` |
//! | AoE | `combat::Falloff` |
//! | 随机 | `random::Random` / `Dice` |
//! | 资源 | `resource::Pool` / `Gauge` |
//! | 位置/距离 | `spatial::TilePos` / `chebyshev` / `Footprint` |
//! | 关系实体 | `relationship::restore_empty` |
//!
//! ## 资源抽象覆盖（按 <https://te4.org/wiki/Resources>）
//!
//! - `Pool`：Life / Mana / Stamina / Vim / Psi / Souls / Steam / Air /
//!   Positive & Negative energy / Feedback / Hate（有上限、可花可恢复）。
//! - `Gauge`：Equilibrium（目标 0）与 Paradox（目标由 Spacetime Tuning 设定）；
//!   Insanity / Hate / Feedback 的“每回合衰减或向某个下限回落”是规则层策略，
//!   机制层只提供 `current` / `target` / `diff`。
//! - 上限调整统一走 `Pool::recompute`：重算 `Final<Max<P>>` 并顺手截断 current。
//!
//! ## 规则层补齐（prototype 给了零件，但没给成品）
//!
//! - 护甲/抗性/平减/亲和的具体顺序与上限；
//! - 暴击（`Chance` + `Factor` 组合）；
//! - 冷却、资源、动作阶段、打断、半冷却、变体预扣除；
//! - 状态叠层/刷新/驱散/免疫；
//! - 投射物飞行、落点、反射/拦截；
//! - 反应点、朝向、惊讶；
//! - 死亡标记。
//!
//! ## 真正的缺口（需要 prototype 或专门的上层机制）
//!
//! 1. **周期 tick 没有原语**：`ExpiresAt` 只表达“到期一次”，DoT 必须自己在
//!    `Deadline` 上改写下一拍。`effects::tick_effects` 是本 crate 的补丁。
//! 2. **动作中途没有“反应窗口”**：`pause_when_slot_empty` 只在槽位空时暂停。
//!    玩家正在吟唱时，无法暂停去选“格挡/反射”；设计 B 的“取消前摇去反制”
//!    需要一个额外的暂停触发条件（或第二个决策槽）。
//! 3. **`Adjust` 没有 `Set`**：`Stat` / `Computed` 的 `recompute` 只处理
//!    `Flat / Incr / More`，无法用一条修正“覆盖”属性。
//! 4. **属性规格没接进 `recompute`**：`Stat::recompute` 用默认累加器，
//!    不读 `AccumulatorSpec` / `AttributeSpec::BOUNDS`，所以“抗性封顶 70%”
//!    这类规则只能写在规则层的伤害管线里，不能声明在属性上。
//! 5. **`Computed` 一次只产出一个 `Value`，且只能依赖 `Stat`**：
//!    多输出派生（`CombatStats`）需要额外的同步系统；派生链也不能有二级派生。
//! 6. **没有数学曲线**：ToME4 的 `sqrt(level)` / `^1.04` 不在 prototype 里；
//!    本 crate 用 `math::sqrt_value` / `talent_level_factor` 临时补了整数平方根。
//! 7. **没有方向/朝向**：正面格挡/反射需要规则层自己存 `Facing`。
//! 8. **没有路径迭代/形状旋转**：`line_of_sight` 只返回 bool，`Shape::Line`
//!    只能朝 +x；投射物路径和任意方向射线都要规则层自己算。
//! 9. **没有事件/触发钩子**：`on_hit` / `on_crit` / `on_death` 这类联动
//!    只能在各结算函数里内联，或自己造标记组件 + 后续系统。
//! 10. **`Value` 没有算术运算符**：所有公式都要 `.raw()` 裸算；本 crate 的 `math` 模块是薄封装，建议评估是否收回机制层。
//! 11. **`DecisionSlot` 没有“指向已死亡 action”的清理**：动作实体被 despawn
//!     后槽位仍可能保存旧 `Entity`，需要规则层在 finish/interrupt 时清槽。
//! 12. **`collect_due` 与 `Due` 消费系统之间没有顺序约束**：排错会漏结算；
//!     本 crate 用 `CombatSet` 显式串起来。
//! 13. **`ScaledDuration` 是静态 trait**：数据驱动的效果表不能对动态
//!     `EffectKind` 直接调 `<D>::duration`，需要像 `EffectKind::scaled_duration`
//!     这样写 match，或者在 prototype 里加“按 Kind 取规则”的注册表。
//! 14. **`Factor` 只有 1% 粒度**：ToME4 的抗性/穿透是浮点，细分数值会被舍入；
//!     需要更细时只能用 `Value`（0.001）另写一套。
//!
//! ## 明确不在范围内
//!
//! 天赋树/等级/类别点、AI/视野/先手、装备生成、地形/环境 Zone、
//! 存档回放、渲染/UI/动画。UI 与表现层已确认后置。
//!
//! ## 结论
//!
//! **prototype 作为机制层“够用”，但不是“开箱即用的战斗框架”**：
//! 命中、豁免、时长、衰减、定点数值、时间点调度都能直接复用；
//! 真正卡流程的是“周期 tick”“动作中途的反应窗口”“属性规格没接入”
//! 这三件事。前两件建议在 prototype 里补原语；第三件是 `stats` 的接线问题。

pub mod actor;
pub mod damage;
pub mod effects;
pub mod math;
pub mod projectile;
pub mod reaction;
pub mod schedule;
pub mod talent;

pub mod prelude {
    pub use crate::actor::{
        Accuracy, ActorConfig, Affinity, Armor, CombatStats, Constitution, Cunning,
        DEFAULT_PARADOX_TARGET, DEFAULT_POOL_MAX, DamageReduction, DamageType, Dead, Dexterity,
        EquipOf, Equipment, Evasion, Facing, Faction, Health, HealthPool, Magic, Mana, ManaPool,
        MindPower, MindSave, Paradox, Penetrations, PhysicalPower, PhysicalSave, PowerKind,
        Resistances, SpellPower, SpellSave, Stamina, StaminaPool, Strength, Willpower, spawn_actor,
        sync_combat_stats,
    };
    pub use crate::damage::{
        Attack, AttackOutcome, DamageApplied, Hit, apply_armor, apply_outcome,
        effective_resist_multiplier, resolve_attack,
    };
    pub use crate::effects::{
        EffectImmunity, EffectInstance, EffectKind, EffectOf, EffectRequest, Effects, SaveCheck,
        Stacking, TickSpec, apply_effect, cleanse_effect, consume_effect, effect_stacks,
        has_effect,
    };
    pub use crate::projectile::{
        Projectile, ProjectileKind, ProjectileSpawn, Rings, intercept_projectile,
        reflect_projectile, spawn_projectile,
    };
    pub use crate::reaction::{
        ReactionCooldowns, ReactionKind, ReactionPoints, Surprised, give_reactions, try_block,
        try_intercept, try_reflect,
    };
    pub use crate::schedule::{CombatSet, build_schedule, build_world, tick, tick_n, tick_until};
    pub use crate::talent::{
        ActionInProgress, Cooldowns, StartError, TalentAction, TalentId, TalentSpec,
        interrupt_action, start_talent,
    };
    pub use prototype::resource::{Current, Max, PoolBundle, PoolView, PoolViewMut};
}
