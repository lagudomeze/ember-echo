//! 天赋领域：`data/talents/{id}.talent.scn.json`。
//!
//! 规则（用户 spec 一）：loader 只负责**解析**，不解释行为。
//! `TalentKind` / `ScalingCurve` / `Targeting` / `CooldownFrom` / `InterruptClass` / `ReactKind`
//! 的 match 只允许出现在本文件 + `combat/` 里对应系统（见契约 §5）。
//!
//! 天赋不再是扁平的数据资产：每个文件产出一个 `ScenePatch`，由每角色一份的
//! **天赋实例实体**（`ScenePatchInstance(handle)`）异步 apply 参数组件。
//! 读取方通过 `Query<TalentParts>` 拿到实例上的参数视图（见 `talent_instance`）。
//!
//! `levels` 只给**成长曲线**；技能等级本身是运行时状态，存在实例的 `TalentLevel`（升级不重载资产）。

use std::io;

use bevy::asset::io::Reader;
use bevy::asset::{AssetLoader, Handle, LoadContext};
use bevy::ecs::query::QueryData;
use bevy::prelude::*;
use bevy::reflect::TypePath;
use bevy::scene::{
    ResolveContext, ResolveSceneError, ResolvedScene, Scene, SceneDependencies, ScenePatch,
};
use resource::PoolMutItem;
use serde::Deserialize;
use value::Milli;

use combat::{Mana, Stamina};
use content_asset::{
    MergeIntoEntity, component_scene, damage_path, effect_path, insert_component, invalid_data,
    read_json, split_includes, surface_path, variant_path,
};
use content_data::loaders::damage_loader::DamageTypeAsset;
use content_data::loaders::effect_loader::EffectAsset;
use content_data::loaders::surface_loader::SurfaceAsset;
use content_data::loaders::variant_loader::VariantAsset;

// 兼容旧契约：路径 helper 集中定义在 `content_asset`。
pub use content_asset::talent_path;

// ---------------------------------------------------------------------------
// 私有 enum：只属于天赋领域
// ---------------------------------------------------------------------------

/// 技能动作类型。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum TalentKind {
    /// 瞬击：前摇短、命中即结算。
    #[default]
    Instant,
    /// 吟唱：命中在前摇+生效帧末尾。
    Channel,
    /// 反应技：由反应系统触发，不主动施放。
    Reaction,
}

impl TalentKind {
    /// 是否反应技（表现层判断"能不能进主动槽"用，避免直接 match 领域 enum）。
    pub fn is_reaction(self) -> bool {
        matches!(self, TalentKind::Reaction)
    }
}

/// 伤害成长曲线来源（资产只写曲线名，数值公式在 loader 里）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ScalingCurve {
    /// 玩家技能：`1.062^(Lv-1)`。
    #[default]
    PlayerDpr,
    /// 怪物技能：`1.068^(Lv-1)`。
    MonsterDpr,
    /// 不缩放（反应技 / 无伤害技）。
    None,
}

/// 冷却从哪一帧起算。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum CooldownFrom {
    /// 施法开始（前摇开始）。
    #[default]
    WindupStart,
    /// 进入效果生效帧。
    Active,
    /// 后摇结束。
    RecoveryEnd,
}

/// 这个技能的施法**可被哪类打断**；`None` = 不可打断（反应技）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum InterruptClass {
    Physical,
    Magical,
    Mental,
    /// 不可打断。
    #[default]
    None,
}

/// 反应技种类。新增一种 = 加变体 + `react_system` 加一个臂。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ReactKind {
    /// 打断对方正在前摇的施法。
    #[default]
    Interrupt,
    /// 反制：反弹一次攻击/施加反击。
    Counter,
    /// 闪避：移出攻击范围。
    Dodge,
    /// 反射：把命中伤害按比例弹回。
    Reflect,
}

/// 资源种类。`ResourceCost::try_spend` 是唯一的 match 点。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ResourceKind {
    #[default]
    Mana,
    Stamina,
    /// 反应点池（v1 先不建模，永远够用）。
    ReactionPoints,
}

/// 目标模式。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Targeting {
    #[default]
    Unit,
    Ground,
    #[serde(rename = "self")]
    SelfCast,
    Move,
}

/// 距离度量。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum DistanceMetric {
    #[default]
    Chebyshev,
    Euclidean,
}

/// 投射物行为。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ProjectileBehavior {
    #[default]
    Locked,
    Lobbed,
    Instant,
}

/// 目标形状（serde internally tagged：`{"kind":"circle","radius":1}`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Default)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum TargetShape {
    #[default]
    Point,
    Circle {
        radius: u32,
    },
    Line {
        len: u32,
        width: u32,
    },
    Cone {
        len: u32,
        degrees: u32,
    },
}

// ---------------------------------------------------------------------------
// 复用的值类型（不是实体参数，跨读取方共享）
// ---------------------------------------------------------------------------

/// 资源消耗。
#[derive(Debug, Clone, Copy, PartialEq, Deserialize, Default)]
pub struct ResourceCost {
    pub kind: ResourceKind,
    pub base: i32,
    #[serde(default)]
    pub per_level: f32,
}

impl ResourceCost {
    /// 按技能等级算本次消耗。
    pub fn amount(&self, level: u8) -> i32 {
        let levels = level.saturating_sub(1) as f32;
        (self.base as f32 + self.per_level * levels).round() as i32
    }

    /// 尝试扣资源；不够返回 false（不扣）。`ReactionPoints` v1 不建模，永远够。
    ///
    /// 两个池分别传入：单位可能只有其中一个（木桩没有资源池）。
    pub fn try_spend(
        &self,
        mana: Option<&mut PoolMutItem<'_, '_, Mana>>,
        stamina: Option<&mut PoolMutItem<'_, '_, Stamina>>,
        level: u8,
    ) -> bool {
        let amount = Milli::from_int(self.amount(level));
        match self.kind {
            ResourceKind::Mana => mana.is_some_and(|pool| pool.spend(amount)),
            ResourceKind::Stamina => stamina.is_some_and(|pool| pool.spend(amount)),
            ResourceKind::ReactionPoints => true,
        }
    }
}

/// 每级成长曲线（数组长度 = max_level；越界按最后一级）。
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct TalentLevels {
    pub max_level: u8,
    pub damage_curve: Vec<f32>,
    pub cooldown_curve: Vec<f32>,
}

impl Default for TalentLevels {
    fn default() -> Self {
        Self {
            max_level: 1,
            damage_curve: vec![1.0],
            cooldown_curve: vec![1.0],
        }
    }
}

impl TalentLevels {
    fn curve_value(curve: &[f32], level: u8) -> f32 {
        if curve.is_empty() {
            return 1.0;
        }
        let index = (level.saturating_sub(1) as usize).min(curve.len() - 1);
        curve[index]
    }

    pub fn damage_mult(&self, level: u8) -> f32 {
        Self::curve_value(&self.damage_curve, level)
    }

    pub fn cooldown_mult(&self, level: u8) -> f32 {
        Self::curve_value(&self.cooldown_curve, level)
    }
}

/// 目标规格。
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
pub struct TargetingSpec {
    pub mode: Targeting,
    pub shape: TargetShape,
    pub range: u32,
    pub metric: DistanceMetric,
}

impl Default for TargetingSpec {
    fn default() -> Self {
        Self {
            mode: Targeting::Unit,
            shape: TargetShape::Point,
            range: 1,
            metric: DistanceMetric::Chebyshev,
        }
    }
}

/// 投射物规格（有就说明是投射型技能）。
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
pub struct ProjectileSpec {
    pub behavior: ProjectileBehavior,
    pub speed: f32,
}

/// 技能附带施加的效果。
#[derive(Debug, Clone, PartialEq)]
pub struct EffectApply {
    pub effect: Handle<EffectAsset>,
    pub stacks: u8,
}

/// 反应能力（高等级解锁）。
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct ReactSpec {
    pub kind: ReactKind,
    pub unlock_level: u8,
    /// 反应窗口长度（秒）。
    pub window: f32,
    pub cost: ResourceCost,
    pub cooldown: f32,
}

// ---------------------------------------------------------------------------
// 组件：天赋参数挂在每角色一份的实例实体上
// ---------------------------------------------------------------------------

/// 稳定 id（= 文件名前缀）；图标槽位与日志回退名都靠它。
#[derive(Component, Debug, Clone, PartialEq, Eq)]
pub struct TalentId(pub String);

/// 显示名（数据里是中文；表现层负责 ASCII 映射）。
#[derive(Component, Debug, Clone, PartialEq, Eq)]
pub struct TalentName(pub String);

#[derive(Component, Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct TalentKindComp(pub TalentKind);

impl TalentKindComp {
    /// 是否反应技；参数组件缺失时调用方按"主动技"处理（见 [`TalentParts::kind`]）。
    pub fn is_reaction(&self) -> bool {
        self.0.is_reaction()
    }
}

/// 伤害：没有这个组件 = 0 伤害（反应技/纯位移）。
#[derive(Component, Debug, Clone, PartialEq)]
pub struct TalentDamage {
    pub damage_type: Option<Handle<DamageTypeAsset>>,
    pub base: i32,
    pub scaling: ScalingCurve,
}

#[derive(Component, Debug, Clone, Copy, PartialEq, Default)]
pub struct TalentTiming {
    pub windup: f32,
    pub active: f32,
    pub recovery: f32,
}

/// 冷却参数。`interrupt` 是打断惩罚冷却（loader 已按 `seconds * 0.5` 补过默认值）。
#[derive(Component, Debug, Clone, Copy, PartialEq, Default)]
pub struct TalentCooldown {
    pub seconds: f32,
    pub from: CooldownFrom,
    pub interrupt: f32,
    pub interrupt_class: InterruptClass,
}

#[derive(Component, Debug, Clone, Copy, PartialEq, Default)]
pub struct TalentCost(pub ResourceCost);

#[derive(Component, Debug, Clone, Copy, PartialEq, Default)]
pub struct TalentTargeting(pub TargetingSpec);

#[derive(Component, Debug, Clone, Copy, PartialEq)]
pub struct TalentProjectile(pub ProjectileSpec);

#[derive(Component, Debug, Clone, PartialEq, Default)]
pub struct TalentApplies(pub Vec<EffectApply>);

#[derive(Component, Debug, Clone, PartialEq, Default)]
pub struct TalentLevelsComp(pub TalentLevels);

#[derive(Component, Debug, Clone, PartialEq)]
pub struct TalentReact(pub ReactSpec);

#[derive(Component, Debug, Clone, PartialEq, Default)]
pub struct TalentVariants(pub Vec<Handle<VariantAsset>>);

/// 技能执行树（Effect 组合器，S4）。
///
/// 没有 `TalentExecution` = 走旧路径（`TalentDamage` + `TalentApplies`），保证已迁数据不变。
/// **解释器**在 `combat_rules::skill::execution`：本 crate 只定义 schema，不解释行为。
#[derive(Component, Debug, Clone, PartialEq)]
pub struct TalentExecution(pub ExecutionNode);

/// 执行树节点：瞬时效应的组合（无跨帧状态，跨帧是 Process 的职责）。
#[derive(Debug, Clone, PartialEq)]
pub enum ExecutionNode {
    /// 按顺序结算（有副作用时顺序重要）。
    Sequence(Vec<ExecutionNode>),
    /// 同时结算（对瞬时 Effect 等价于 Sequence，保留语义给未来顺序无关优化）。
    Parallel(Vec<ExecutionNode>),
    /// 条件分支：`then` 或 `otherwise`。
    Conditional {
        condition: ExecutionCondition,
        then_node: Box<ExecutionNode>,
        otherwise: Option<Box<ExecutionNode>>,
    },
    /// 重复（至少 1 次；上限由解释器夹住，防数据刷爆）。
    Repeat { times: u8, node: Box<ExecutionNode> },
    /// 本天赋的伤害（沿用 `TalentDamage`/等级曲线/变体倍率/形状衰减）。
    Damage,
    /// 施加状态效果。
    ApplyStatus {
        effect: Handle<EffectAsset>,
        stacks: u8,
    },
    /// 治疗：给目标回 `amount` 点生命（不超过上限；只对同类/自己有效由数据决定）。
    Heal { amount: i32 },
    /// 治疗自己：吸血/自愈类技能用（目标恒为施法者）。
    HealSelf { amount: i32 },
    /// 冲锋：施法者朝目标冲 `max_tiles` 格，停在目标相邻格（撞墙即停，不踩目标格）。
    Charge { max_tiles: u8 },
    /// 在目标格铺地表（造水术等）。
    Surface {
        surface: Handle<SurfaceAsset>,
        /// 切比雪夫半径（0 = 仅中心格）。
        radius: u8,
    },
    /// 击退：把目标从施法者方向推开 `tiles` 格；撞墙时结算额外伤害/效果。
    Knockback {
        tiles: u8,
        collision_damage: Option<i32>,
        collision_damage_type: Option<Handle<DamageTypeAsset>>,
        collision_effect: Option<Handle<EffectAsset>>,
        collision_stacks: u8,
    },
}

/// 执行树条件（只读目标/自己的快照，不查询 ECS）。
#[derive(Debug, Clone, PartialEq)]
pub enum ExecutionCondition {
    /// 目标生命百分比低于阈值（0.0..=1.0）。
    TargetHpBelowPercent(f32),
    /// 自己生命百分比低于阈值。
    SelfHpBelowPercent(f32),
}
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct RequiresChain(pub u32);

// ---------------------------------------------------------------------------
// 读取视图：组件缺失时给合理默认
// ---------------------------------------------------------------------------

/// 天赋实例上的参数视图。
///
/// `id` 必填：它同时是"实例参数已就绪"的标记（loader 把 `TalentId` 与其余组件
/// 放在同一次 apply 里写入，因此查到 `TalentId` 时参数一定完整）。
/// 实例先存在、参数后到位，所有读取点都必须容忍 `TalentId` 缺失。
#[derive(QueryData)]
pub struct TalentParts {
    pub id: &'static TalentId,
    pub name: Option<&'static TalentName>,
    pub kind: Option<&'static TalentKindComp>,
    pub damage: Option<&'static TalentDamage>,
    pub timing: Option<&'static TalentTiming>,
    pub cooldown: Option<&'static TalentCooldown>,
    pub cost: Option<&'static TalentCost>,
    pub targeting: Option<&'static TalentTargeting>,
    pub projectile: Option<&'static TalentProjectile>,
    pub applies: Option<&'static TalentApplies>,
    pub levels: Option<&'static TalentLevelsComp>,
    pub react: Option<&'static TalentReact>,
    pub variants: Option<&'static TalentVariants>,
    pub execution: Option<&'static TalentExecution>,
    pub chain: Option<&'static RequiresChain>,
}

impl TalentPartsItem<'_, '_> {
    pub fn id(&self) -> &str {
        self.id.0.as_str()
    }

    pub fn name(&self) -> &str {
        self.name.map_or("", |name| name.0.as_str())
    }

    pub fn kind(&self) -> TalentKind {
        self.kind.map_or_else(TalentKind::default, |kind| kind.0)
    }

    /// 是否反应技（只走反应窗口，不进主动槽）。
    ///
    /// 参数组件缺失时按主动技处理，与 [`TalentKind::default`] 一致。
    pub fn is_reaction(&self) -> bool {
        self.kind().is_reaction()
    }

    pub fn timing(&self) -> TalentTiming {
        self.timing.copied().unwrap_or_default()
    }

    /// 前摇结束 / 命中时点（秒）。
    pub fn hit_at(&self) -> f32 {
        let timing = self.timing();
        timing.windup + timing.active
    }

    pub fn damage_type(&self) -> Option<&Handle<DamageTypeAsset>> {
        self.damage.and_then(|damage| damage.damage_type.as_ref())
    }

    pub fn scaling(&self) -> ScalingCurve {
        self.damage
            .map_or(ScalingCurve::None, |damage| damage.scaling)
    }

    /// 按施法者等级算成长因子（Lv1 = 1.0）。
    pub fn scaling_factor(&self, caster_level: u32) -> f32 {
        let levels = caster_level.saturating_sub(1) as f32;
        match self.scaling() {
            ScalingCurve::PlayerDpr => 1.062_f32.powi(levels as i32),
            ScalingCurve::MonsterDpr => 1.068_f32.powi(levels as i32),
            ScalingCurve::None => 1.0,
        }
    }

    /// 最终伤害：`base × 等级曲线 × 技能等级曲线`（`Milli`，至少 0）。
    ///
    /// 配置里的 `base` 是整数，进入战斗管线即定点化：成长曲线是浮点乘数，
    /// 用 `Milli::from_f32` 保留千分位精度，后续百分比阶段不再取整。
    pub fn damage_with_levels(&self, caster_level: u32, talent_level: u8) -> Milli {
        let base = self.damage.map_or(0, |damage| damage.base);
        if base <= 0 {
            return Milli::ZERO;
        }
        let damage_mult = self
            .levels
            .map_or(1.0, |levels| levels.0.damage_mult(talent_level));
        let raw = base as f32 * self.scaling_factor(caster_level) * damage_mult;
        Milli::from_f32(raw.max(0.0))
    }

    pub fn cooldown_from(&self) -> CooldownFrom {
        self.cooldown
            .map_or(CooldownFrom::WindupStart, |cooldown| cooldown.from)
    }

    /// 冷却（秒），含技能等级缩减。
    pub fn cooldown_with_level(&self, talent_level: u8) -> f32 {
        let seconds = self.cooldown.map_or(0.0, |cooldown| cooldown.seconds);
        let mult = self
            .levels
            .map_or(1.0, |levels| levels.0.cooldown_mult(talent_level));
        (seconds * mult).max(0.0)
    }

    /// 打断惩罚冷却（秒）。
    pub fn interrupt_cooldown(&self) -> f32 {
        self.cooldown.map_or(0.0, |cooldown| cooldown.interrupt)
    }

    pub fn interrupt_class(&self) -> InterruptClass {
        self.cooldown
            .map_or(InterruptClass::None, |cooldown| cooldown.interrupt_class)
    }

    pub fn cost(&self) -> ResourceCost {
        self.cost.map_or_else(ResourceCost::default, |cost| cost.0)
    }

    /// 当前资源是否够施放（HUD 的"能不能放"提示；真正的扣费仍在 `cast_start_system`）。
    ///
    /// 没有资源池的单位（`mana`/`stamina` 传 `Milli::ZERO`）视为不够——与 `try_spend`
    /// 在池缺失时的行为一致（`cast_start_system` 对无池单位本就放行，那是测试木桩口径；
    /// HUD 只对真实玩家显示）。
    pub fn affordable(&self, mana: Milli, stamina: Milli, level: u8) -> bool {
        let amount = Milli::from_int(self.cost().amount(level));
        match self.cost().kind {
            ResourceKind::Mana => mana >= amount,
            ResourceKind::Stamina => stamina >= amount,
            ResourceKind::ReactionPoints => true,
        }
    }

    pub fn targeting_spec(&self) -> TargetingSpec {
        self.targeting
            .map_or_else(TargetingSpec::default, |targeting| targeting.0)
    }

    pub fn projectile_spec(&self) -> Option<ProjectileSpec> {
        self.projectile.map(|projectile| projectile.0)
    }

    pub fn applies(&self) -> &[EffectApply] {
        self.applies.map_or(&[], |applies| applies.0.as_slice())
    }

    pub fn variants(&self) -> &[Handle<VariantAsset>] {
        self.variants.map_or(&[], |variants| variants.0.as_slice())
    }

    pub fn max_level(&self) -> u8 {
        self.levels.map_or(1, |levels| levels.0.max_level)
    }

    /// 该等级下是否解锁反应能力。
    pub fn react_at(&self, talent_level: u8) -> Option<&ReactSpec> {
        let react = self.react?;
        (talent_level >= react.0.unlock_level).then_some(&react.0)
    }

    pub fn requires_chain(&self) -> Option<u32> {
        self.chain.map(|chain| chain.0)
    }

    /// 执行树（有则解释器接管伤害/施加；没有走旧路径）。
    pub fn execution(&self) -> Option<&ExecutionNode> {
        self.execution.map(|execution| &execution.0)
    }
}

// ---------------------------------------------------------------------------
// 场景指令：字段组 → 组件
// ---------------------------------------------------------------------------

/// 一条天赋组件指令。变体名与 `scenes` 里的字段组一一对应。
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "snake_case")]
enum TalentComp {
    Kind(TalentKind),
    Damage(DamageGroup),
    Timing(TimingGroup),
    Cooldown(CooldownGroup),
    Cost(ResourceCost),
    Targeting(TargetingSpec),
    Projectile(ProjectileSpec),
    Applies(Vec<RawEffectApply>),
    Levels(TalentLevels),
    React(ReactSpec),
    Variants(Vec<String>),
    RequiresChain(u32),
    Execution(ExecutionProps),
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
struct DamageGroup {
    #[serde(rename = "type")]
    damage_type: Option<String>,
    base: i32,
    scaling: ScalingCurve,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
struct TimingGroup {
    windup: f32,
    active: f32,
    recovery: f32,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
struct CooldownGroup {
    seconds: f32,
    from: CooldownFrom,
    interrupt: Option<f32>,
    interrupt_class: InterruptClass,
}

#[derive(Debug, Clone, Deserialize)]
struct RawEffectApply {
    effect: String,
    #[serde(default = "one_stack")]
    stacks: u8,
}

fn one_stack() -> u8 {
    1
}
/// 执行树 JSON 形态（句柄先读 id 字符串，resolve 时换成资产句柄）。
#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum ExecutionProps {
    Sequence {
        nodes: Vec<ExecutionProps>,
    },
    Parallel {
        nodes: Vec<ExecutionProps>,
    },
    Conditional {
        when: ConditionProps,
        then_node: Box<ExecutionProps>,
        #[serde(default)]
        otherwise: Option<Box<ExecutionProps>>,
    },
    Repeat {
        times: u8,
        node: Box<ExecutionProps>,
    },
    Damage,
    Apply {
        effect: String,
        #[serde(default = "one_stack")]
        stacks: u8,
    },
    Charge {
        max_tiles: u8,
    },
    Surface {
        surface: String,
        #[serde(default)]
        radius: u8,
    },
    Heal {
        amount: i32,
    },
    HealSelf {
        amount: i32,
    },
    Knockback {
        tiles: u8,
        #[serde(default)]
        collision_damage: Option<i32>,
        #[serde(default)]
        collision_damage_type: Option<String>,
        #[serde(default)]
        collision_effect: Option<String>,
        #[serde(default = "one_stack")]
        collision_stacks: u8,
    },
}

/// 执行树条件的 JSON 形态。
#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum ConditionProps {
    TargetHpBelow { percent: f32 },
    SelfHpBelow { percent: f32 },
}

impl ConditionProps {
    fn resolve(self) -> ExecutionCondition {
        match self {
            ConditionProps::TargetHpBelow { percent } => {
                ExecutionCondition::TargetHpBelowPercent(percent)
            }
            ConditionProps::SelfHpBelow { percent } => {
                ExecutionCondition::SelfHpBelowPercent(percent)
            }
        }
    }
}

impl ExecutionProps {
    /// 解析句柄（effect id → `Handle<EffectAsset>`）。
    fn resolve(self, context: &mut ResolveContext<'_>) -> ExecutionNode {
        match self {
            ExecutionProps::Sequence { nodes } => ExecutionNode::Sequence(
                nodes
                    .into_iter()
                    .map(|node| node.resolve(context))
                    .collect(),
            ),
            ExecutionProps::Parallel { nodes } => ExecutionNode::Parallel(
                nodes
                    .into_iter()
                    .map(|node| node.resolve(context))
                    .collect(),
            ),
            ExecutionProps::Conditional {
                when,
                then_node,
                otherwise,
            } => ExecutionNode::Conditional {
                condition: when.resolve(),
                then_node: Box::new(then_node.resolve(context)),
                otherwise: otherwise.map(|node| Box::new(node.resolve(context))),
            },
            ExecutionProps::Repeat { times, node } => ExecutionNode::Repeat {
                times,
                node: Box::new(node.resolve(context)),
            },
            ExecutionProps::Damage => ExecutionNode::Damage,
            ExecutionProps::Apply { effect, stacks } => ExecutionNode::ApplyStatus {
                effect: context.assets.load(effect_path(&effect)),
                stacks,
            },
            ExecutionProps::Charge { max_tiles } => ExecutionNode::Charge { max_tiles },
            ExecutionProps::Heal { amount } => ExecutionNode::Heal {
                amount: amount.max(0),
            },
            ExecutionProps::HealSelf { amount } => ExecutionNode::HealSelf {
                amount: amount.max(0),
            },
            ExecutionProps::Surface { surface, radius } => ExecutionNode::Surface {
                surface: context.assets.load(surface_path(&surface)),
                radius: radius.min(4),
            },
            ExecutionProps::Knockback {
                tiles,
                collision_damage,
                collision_damage_type,
                collision_effect,
                collision_stacks,
            } => ExecutionNode::Knockback {
                tiles,
                collision_damage,
                collision_damage_type: collision_damage_type
                    .as_deref()
                    .map(|id| context.assets.load(damage_path(id))),
                collision_effect: collision_effect
                    .as_deref()
                    .map(|id| context.assets.load(effect_path(id))),
                collision_stacks,
            },
        }
    }

    /// 注册执行树里引用到的效果资产（依赖加载）。
    fn register_dependencies(&self, dependencies: &mut SceneDependencies) {
        match self {
            ExecutionProps::Sequence { nodes } | ExecutionProps::Parallel { nodes } => {
                for node in nodes {
                    node.register_dependencies(dependencies);
                }
            }
            ExecutionProps::Conditional {
                then_node,
                otherwise,
                ..
            } => {
                then_node.register_dependencies(dependencies);
                if let Some(node) = otherwise {
                    node.register_dependencies(dependencies);
                }
            }
            ExecutionProps::Repeat { node, .. } => node.register_dependencies(dependencies),
            ExecutionProps::Damage
            | ExecutionProps::Charge { .. }
            | ExecutionProps::Heal { .. }
            | ExecutionProps::HealSelf { .. } => {}
            ExecutionProps::Surface { surface, .. } => {
                dependencies.register::<SurfaceAsset>(surface_path(surface));
            }
            ExecutionProps::Apply { effect, .. } => {
                dependencies.register::<EffectAsset>(effect_path(effect));
            }
            ExecutionProps::Knockback {
                collision_damage_type,
                collision_effect,
                ..
            } => {
                if let Some(id) = collision_damage_type {
                    dependencies.register::<DamageTypeAsset>(damage_path(id));
                }
                if let Some(id) = collision_effect {
                    dependencies.register::<EffectAsset>(effect_path(id));
                }
            }
        }
    }
}

impl Scene for TalentComp {
    fn resolve(
        self,
        context: &mut ResolveContext<'_>,
        scene: &mut ResolvedScene,
    ) -> Result<(), ResolveSceneError> {
        match self {
            TalentComp::Kind(kind) => insert_component(scene, TalentKindComp(kind)),
            TalentComp::Damage(group) => {
                let damage_type = group
                    .damage_type
                    .as_deref()
                    .map(|id| context.assets.load(damage_path(id)));
                insert_component(
                    scene,
                    TalentDamage {
                        damage_type,
                        base: group.base,
                        scaling: group.scaling,
                    },
                );
            }
            TalentComp::Timing(group) => insert_component(
                scene,
                TalentTiming {
                    windup: group.windup,
                    active: group.active,
                    recovery: group.recovery,
                },
            ),
            TalentComp::Cooldown(group) => insert_component(
                scene,
                TalentCooldown {
                    seconds: group.seconds,
                    from: group.from,
                    interrupt: group.interrupt.unwrap_or(group.seconds * 0.5),
                    interrupt_class: group.interrupt_class,
                },
            ),
            TalentComp::Cost(cost) => insert_component(scene, TalentCost(cost)),
            TalentComp::Targeting(spec) => insert_component(scene, TalentTargeting(spec)),
            TalentComp::Projectile(spec) => insert_component(scene, TalentProjectile(spec)),
            TalentComp::Applies(applies) => {
                let applies = applies
                    .iter()
                    .map(|apply| EffectApply {
                        effect: context.assets.load(effect_path(&apply.effect)),
                        stacks: apply.stacks,
                    })
                    .collect();
                insert_component(scene, TalentApplies(applies));
            }
            TalentComp::Levels(levels) => insert_component(scene, TalentLevelsComp(levels)),
            TalentComp::React(react) => insert_component(scene, TalentReact(react)),
            TalentComp::Variants(ids) => {
                let variants = ids
                    .iter()
                    .map(|id| context.assets.load(variant_path(id)))
                    .collect();
                insert_component(scene, TalentVariants(variants));
            }
            TalentComp::RequiresChain(chain) => insert_component(scene, RequiresChain(chain)),
            TalentComp::Execution(props) => {
                insert_component(scene, TalentExecution(props.resolve(context)));
            }
        }
        Ok(())
    }

    fn register_dependencies(&self, dependencies: &mut SceneDependencies) {
        match self {
            TalentComp::Damage(group) => {
                if let Some(id) = &group.damage_type {
                    dependencies.register::<DamageTypeAsset>(damage_path(id));
                }
            }
            TalentComp::Applies(applies) => {
                for apply in applies {
                    dependencies.register::<EffectAsset>(effect_path(&apply.effect));
                }
            }
            TalentComp::Variants(ids) => {
                for id in ids {
                    dependencies.register::<VariantAsset>(variant_path(id));
                }
            }
            TalentComp::Execution(props) => props.register_dependencies(dependencies),
            _ => {}
        }
    }
}

/// 执行树结构校验：条件阈值/重复次数/层数在合理范围（数据写错在加载期报错）。
fn validate_execution(props: &ExecutionProps) -> Result<(), String> {
    match props {
        ExecutionProps::Sequence { nodes } | ExecutionProps::Parallel { nodes } => {
            for node in nodes {
                validate_execution(node)?;
            }
        }
        ExecutionProps::Conditional {
            when,
            then_node,
            otherwise,
        } => {
            let percent = match when {
                ConditionProps::TargetHpBelow { percent }
                | ConditionProps::SelfHpBelow { percent } => *percent,
            };
            if !(0.0..=1.0).contains(&percent) || !percent.is_finite() {
                return Err(format!(
                    "执行树条件 percent 必须在 0.0..=1.0，实际 {percent}"
                ));
            }
            validate_execution(then_node)?;
            if let Some(node) = otherwise {
                validate_execution(node)?;
            }
        }
        ExecutionProps::Repeat { times, node } => {
            if !(1..=8).contains(times) {
                return Err(format!("执行树 Repeat.times 必须在 1..=8，实际 {times}"));
            }
            validate_execution(node)?;
        }
        ExecutionProps::Damage => {}
        ExecutionProps::Apply { effect, stacks } => {
            if effect.trim().is_empty() {
                return Err("执行树 Apply.effect 不能为空".to_string());
            }
            if *stacks == 0 {
                return Err("执行树 Apply.stacks 至少为 1".to_string());
            }
        }
        ExecutionProps::Surface { surface, radius } => {
            if surface.trim().is_empty() {
                return Err("执行树 Surface.surface 不能为空".to_string());
            }
            if *radius > 4 {
                return Err(format!("执行树 Surface.radius 不能超过 4，实际 {radius}"));
            }
        }
        ExecutionProps::Heal { amount } => {
            if !(1..=500).contains(amount) {
                return Err(format!("执行树 Heal.amount 必须在 1..=500，实际 {amount}"));
            }
        }
        ExecutionProps::HealSelf { amount } => {
            if !(1..=500).contains(amount) {
                return Err(format!(
                    "执行树 HealSelf.amount 必须在 1..=500，实际 {amount}"
                ));
            }
        }
        ExecutionProps::Charge { max_tiles } => {
            if !(1..=8).contains(max_tiles) {
                return Err(format!(
                    "执行树 Charge.max_tiles 必须在 1..=8，实际 {max_tiles}"
                ));
            }
        }
        ExecutionProps::Knockback {
            tiles,
            collision_damage,
            ..
        } => {
            if !(1..=8).contains(tiles) {
                return Err(format!("执行树 Knockback.tiles 必须在 1..=8，实际 {tiles}"));
            }
            if collision_damage.is_some_and(|damage| damage < 0) {
                return Err("执行树 Knockback.collision_damage 不能为负".to_string());
            }
        }
    }
    Ok(())
}

/// 合并后的字段组合法性检查（曲线/时长）。include 片段由它自己的 loader 校验。
fn validate(units: &[TalentComp]) -> Result<(), String> {
    fn seconds(name: &str, value: f32) -> Result<(), String> {
        if !value.is_finite() || value < 0.0 {
            return Err(format!("{name} 必须是 >= 0 的有限秒数，实际 {value}"));
        }
        Ok(())
    }

    for unit in units {
        match unit {
            TalentComp::Execution(props) => validate_execution(props)?,
            TalentComp::Timing(group) => {
                seconds("windup", group.windup)?;
                seconds("active", group.active)?;
                seconds("recovery", group.recovery)?;
            }
            TalentComp::Cooldown(group) => {
                seconds("cooldown.seconds", group.seconds)?;
                if let Some(interrupt) = group.interrupt {
                    seconds("cooldown.interrupt", interrupt)?;
                }
            }
            TalentComp::React(react) => {
                seconds("react.window", react.window)?;
                seconds("react.cooldown", react.cooldown)?;
            }
            TalentComp::Levels(levels) => {
                if levels.max_level == 0 {
                    return Err("levels.max_level 必须 >= 1".to_string());
                }
                if levels.damage_curve.is_empty() {
                    return Err("levels.damage_curve 不能为空".to_string());
                }
                if levels.cooldown_curve.is_empty() {
                    return Err("levels.cooldown_curve 不能为空".to_string());
                }
            }
            TalentComp::Projectile(spec) => seconds("projectile.speed", spec.speed)?,
            _ => {}
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// loader
// ---------------------------------------------------------------------------

/// `meta` 里的字段（不参与 `scenes` 合并，直接写成定义实体的元组件）。
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct TalentMeta {
    id: String,
    name: String,
}

/// 天赋 loader：产出 `ScenePatch`，实例实体由 `TalentLoadout` 同步生成。
#[derive(TypePath)]
pub struct TalentLoader;

impl AssetLoader for TalentLoader {
    type Asset = ScenePatch;
    type Settings = ();
    type Error = io::Error;

    async fn load(
        &self,
        reader: &mut dyn Reader,
        _settings: &Self::Settings,
        load_context: &mut LoadContext<'_>,
    ) -> Result<Self::Asset, Self::Error> {
        let file: content_asset::SceneFile = read_json(reader).await?;
        let meta: TalentMeta = serde_json::from_value(file.meta.clone()).map_err(invalid_data)?;
        let (includes, entries) = split_includes(&file, "talents", "talent.scn.json")?;
        let units: Vec<TalentComp> = entries
            .iter()
            .map(|value| serde_json::from_value(value.clone()))
            .collect::<Result<_, _>>()
            .map_err(invalid_data)?;
        validate(&units).map_err(|message| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                format!("talent {} 校验失败：{message}", meta.id),
            )
        })?;

        // 定义实体的元信息最后写入：include 进来的片段即使带 meta 也会被本体覆盖。
        let name = if meta.name.is_empty() {
            meta.id.clone()
        } else {
            meta.name
        };
        Ok(ScenePatch::load_with(
            load_context,
            (
                MergeIntoEntity { includes, units },
                component_scene(TalentId(meta.id)),
                component_scene(TalentName(name)),
            ),
        ))
    }

    fn extensions(&self) -> &[&str] {
        &["talent.scn.json"]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn levels_curve_clamps_to_last_entry() {
        let levels = TalentLevels {
            max_level: 3,
            damage_curve: vec![1.0, 1.2],
            cooldown_curve: vec![1.0, 0.9],
        };
        assert_eq!(levels.damage_mult(1), 1.0);
        assert_eq!(levels.damage_mult(2), 1.2);
        assert_eq!(levels.damage_mult(9), 1.2, "越界沿用最后一级");
    }

    #[test]
    fn resource_cost_scales_per_level() {
        let cost = ResourceCost {
            kind: ResourceKind::Mana,
            base: 10,
            per_level: 2.0,
        };
        assert_eq!(cost.amount(1), 10);
        assert_eq!(cost.amount(3), 14);
    }

    #[test]
    fn enums_parse_from_contract_strings() {
        let kind: TalentKind = serde_json::from_str("\"channel\"").unwrap();
        assert_eq!(kind, TalentKind::Channel);
        let class: InterruptClass = serde_json::from_str("\"magical\"").unwrap();
        assert_eq!(class, InterruptClass::Magical);
        let cooldown_from: CooldownFrom = serde_json::from_str("\"recovery_end\"").unwrap();
        assert_eq!(cooldown_from, CooldownFrom::RecoveryEnd);
        let shape: TargetShape = serde_json::from_str(r#"{"kind":"circle","radius":2}"#).unwrap();
        assert_eq!(shape, TargetShape::Circle { radius: 2 });
    }

    #[test]
    fn comps_parse_group_shape() {
        let comp: TalentComp = serde_json::from_str(r#"{ "kind": "channel" }"#).unwrap();
        assert!(matches!(comp, TalentComp::Kind(TalentKind::Channel)));
        let comp: TalentComp = serde_json::from_str(r#"{ "requires_chain": 3 }"#).unwrap();
        assert!(matches!(comp, TalentComp::RequiresChain(3)));
        let comp: TalentComp =
            serde_json::from_str(r#"{ "damage": { "type": "fire", "base": 7 } }"#).unwrap();
        match comp {
            TalentComp::Damage(group) => {
                assert_eq!(group.damage_type.as_deref(), Some("fire"));
                assert_eq!(group.base, 7);
                assert_eq!(group.scaling, ScalingCurve::PlayerDpr);
            }
            other => panic!("应是 damage 组，实际 {other:?}"),
        }
    }

    #[test]
    fn validate_rejects_negative_timing() {
        let units = vec![TalentComp::Timing(TimingGroup {
            windup: -1.0,
            ..Default::default()
        })];
        assert!(validate(&units).is_err());
    }
}
