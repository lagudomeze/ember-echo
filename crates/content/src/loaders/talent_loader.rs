//! 天赋领域：`data/talents/{id}.talent.scn.json`。
//!
//! 规则（用户 spec 一）：资产只负责**解析**，不解释行为。
//! `TalentKind` / `ScalingCurve` / `Targeting` / `CooldownFrom` / `InterruptClass` / `ReactKind`
//! 的 match 只允许出现在本文件 + `combat/` 里对应系统（见契约 §5）。
//!
//! `levels` 只给**成长曲线**；技能等级本身是运行时状态，存在 `TalentBook`（升级不重载资产）。

use std::io;

use bevy::asset::io::Reader;
use bevy::asset::{Asset, AssetLoader, Handle, LoadContext};
use bevy::reflect::TypePath;
use prototype::resource::PoolViewMutItem;
use prototype::value::Value;
use serde::Deserialize;

use crate::asset::{compose_scene_file, damage_path, effect_path, invalid_data, variant_path};
use crate::loaders::damage_loader::DamageTypeAsset;
use crate::loaders::effect_loader::EffectAsset;
use crate::loaders::variant_loader::VariantAsset;
use crate::vitals::{Mana, Stamina};

// 兼容旧契约：路径 helper 集中定义在 `crate::asset`。
pub use crate::asset::talent_path;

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
// 公开的资产结构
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
        mana: Option<&mut PoolViewMutItem<'_, '_, Mana>>,
        stamina: Option<&mut PoolViewMutItem<'_, '_, Stamina>>,
        level: u8,
    ) -> bool {
        let amount = Value::from_int(self.amount(level));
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

/// 天赋资产。
#[derive(Asset, TypePath, Debug, Clone, PartialEq)]
pub struct TalentAsset {
    pub id: String,
    pub name: String,
    pub class_id: String,
    pub branch: String,
    pub kind: TalentKind,
    pub damage_type: Option<Handle<DamageTypeAsset>>,
    pub base_damage: i32,
    pub scaling: ScalingCurve,
    pub levels: TalentLevels,
    pub windup: f32,
    pub active: f32,
    pub recovery: f32,
    pub cooldown: f32,
    pub cooldown_from: CooldownFrom,
    pub interrupt_class: InterruptClass,
    pub interrupt_cooldown: f32,
    pub react: Option<ReactSpec>,
    pub resource_cost: ResourceCost,
    pub targeting: TargetingSpec,
    pub projectile: Option<ProjectileSpec>,
    pub applies: Vec<EffectApply>,
    /// 变体（独立资产，只写 id 引用）。
    pub variants: Vec<Handle<VariantAsset>>,
    pub requires_chain: Option<u32>,
}

impl TalentAsset {
    /// 前摇结束 / 命中时点（秒）。
    pub fn hit_at(&self) -> f32 {
        self.windup + self.active
    }

    /// 整个动作时长（秒）：T = windup + active + recovery。
    pub fn total_duration(&self) -> f32 {
        self.windup + self.active + self.recovery
    }

    /// 按施法者等级算成长因子（Lv1 = 1.0）。
    pub fn scaling_factor(&self, caster_level: u32) -> f32 {
        let levels = caster_level.saturating_sub(1) as f32;
        match self.scaling {
            ScalingCurve::PlayerDpr => 1.062_f32.powi(levels as i32),
            ScalingCurve::MonsterDpr => 1.068_f32.powi(levels as i32),
            ScalingCurve::None => 1.0,
        }
    }

    /// 最终伤害：`base × 等级曲线 × 技能等级曲线`（整数，向上取整为至少 0）。
    pub fn damage_with_levels(&self, caster_level: u32, talent_level: u8) -> i32 {
        if self.base_damage <= 0 {
            return 0;
        }
        let raw = self.base_damage as f32
            * self.scaling_factor(caster_level)
            * self.levels.damage_mult(talent_level);
        raw.round().max(0.0) as i32
    }

    /// 冷却（秒），含技能等级缩减。
    pub fn cooldown_with_level(&self, talent_level: u8) -> f32 {
        (self.cooldown * self.levels.cooldown_mult(talent_level)).max(0.0)
    }

    /// 该等级下是否解锁反应能力。
    pub fn react_at(&self, talent_level: u8) -> Option<&ReactSpec> {
        self.react
            .as_ref()
            .filter(|react| talent_level >= react.unlock_level)
    }

    /// 资产校验：曲线长度/时间合法性。loader 解析完调用一次。
    fn validate(&self) -> Result<(), String> {
        for (name, value) in [
            ("windup", self.windup),
            ("active", self.active),
            ("recovery", self.recovery),
            ("cooldown", self.cooldown),
            ("interrupt_cooldown", self.interrupt_cooldown),
        ] {
            if !value.is_finite() || value < 0.0 {
                return Err(format!("{name} 必须是 >= 0 的有限秒数，实际 {value}"));
            }
        }
        if self.levels.damage_curve.is_empty() {
            return Err("levels.damage_curve 不能为空".to_string());
        }
        if self.levels.cooldown_curve.is_empty() {
            return Err("levels.cooldown_curve 不能为空".to_string());
        }
        if self.levels.max_level == 0 {
            return Err("levels.max_level 必须 >= 1".to_string());
        }
        Ok(())
    }
}

// ---------------------------------------------------------------------------
// loader
// ---------------------------------------------------------------------------

/// `meta` 里的字段（不参与合并，也不进实体）。
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct TalentMeta {
    id: String,
    name: String,
    class_id: String,
    branch: String,
}

/// 合并后的字段组：每组对应 `scenes` 里的一条指令。
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct TalentFile {
    kind: Option<TalentKind>,
    damage: Option<DamageGroup>,
    timing: Option<TimingGroup>,
    cooldown: Option<CooldownGroup>,
    cost: Option<ResourceCost>,
    targeting: Option<TargetingSpec>,
    projectile: Option<ProjectileSpec>,
    applies: Option<Vec<RawEffectApply>>,
    levels: Option<TalentLevels>,
    react: Option<ReactSpec>,
    variants: Option<Vec<String>>,
    requires_chain: Option<u32>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct DamageGroup {
    #[serde(rename = "type")]
    damage_type: Option<String>,
    base: i32,
    scaling: ScalingCurve,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct TimingGroup {
    windup: f32,
    active: f32,
    recovery: f32,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct CooldownGroup {
    seconds: f32,
    from: CooldownFrom,
    interrupt: Option<f32>,
    interrupt_class: InterruptClass,
}

#[derive(Debug, Deserialize)]
struct RawEffectApply {
    effect: String,
    #[serde(default = "one_stack")]
    stacks: u8,
}

fn one_stack() -> u8 {
    1
}

impl TalentFile {
    fn build(
        self,
        meta: TalentMeta,
        load_context: &mut LoadContext<'_>,
    ) -> Result<TalentAsset, io::Error> {
        let damage = self.damage.unwrap_or_default();
        let timing = self.timing.unwrap_or_default();
        let cooldown = self.cooldown.unwrap_or_default();

        let damage_type = damage
            .damage_type
            .as_deref()
            .map(|id| load_context.load::<DamageTypeAsset>(damage_path(id)));
        let applies = self
            .applies
            .unwrap_or_default()
            .iter()
            .map(|apply| EffectApply {
                effect: load_context.load::<EffectAsset>(effect_path(&apply.effect)),
                stacks: apply.stacks,
            })
            .collect();
        let variants = self
            .variants
            .unwrap_or_default()
            .iter()
            .map(|id| load_context.load::<VariantAsset>(variant_path(id)))
            .collect();

        let talent = TalentAsset {
            id: meta.id,
            name: meta.name,
            class_id: meta.class_id,
            branch: meta.branch,
            kind: self.kind.unwrap_or_default(),
            damage_type,
            base_damage: damage.base,
            scaling: damage.scaling,
            levels: self.levels.unwrap_or_default(),
            windup: timing.windup,
            active: timing.active,
            recovery: timing.recovery,
            cooldown: cooldown.seconds,
            cooldown_from: cooldown.from,
            interrupt_class: cooldown.interrupt_class,
            interrupt_cooldown: cooldown.interrupt.unwrap_or(cooldown.seconds * 0.5),
            react: self.react,
            resource_cost: self.cost.unwrap_or_default(),
            targeting: self.targeting.unwrap_or_default(),
            projectile: self.projectile,
            applies,
            variants,
            requires_chain: self.requires_chain,
        };
        talent.validate().map_err(|message| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                format!("talent {} 校验失败：{message}", talent.id),
            )
        })?;
        Ok(talent)
    }
}

/// 天赋 loader：`data/talents/{id}.talent.scn.json`。
#[derive(TypePath)]
pub struct TalentLoader;

impl AssetLoader for TalentLoader {
    type Asset = TalentAsset;
    type Settings = ();
    type Error = io::Error;

    async fn load(
        &self,
        reader: &mut dyn Reader,
        _settings: &Self::Settings,
        load_context: &mut LoadContext<'_>,
    ) -> Result<Self::Asset, Self::Error> {
        let (meta, merged) =
            compose_scene_file(load_context, "talents", "talent.scn.json", reader).await?;
        let meta: TalentMeta = serde_json::from_value(meta).map_err(invalid_data)?;
        let file: TalentFile = serde_json::from_value(merged).map_err(invalid_data)?;
        file.build(meta, load_context)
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
}
