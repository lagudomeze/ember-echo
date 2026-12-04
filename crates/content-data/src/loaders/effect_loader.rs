//! 状态/效果领域：`data/effects/{id}.effect.scn.json`。
//!
//! 字段规范见 `docs/design/配置化内容层-v1.md` §2.2：
//! `id` / `name` / `tick` / `stacking` / `max_stacks` / `duration` / `modifiers` / `consumed_by`。
//!
//! 领域私有 enum `EffectTick` / `Stacking` / `AmountKind` / `ModifierOp` 的 match 只允许
//! 出现在本文件和 `combat/status_system` 里；**不跨领域 match**。
//!
//! `tick` 里的 `damage_type` 在 JSON 里只写 id（如 `"fire"`），由 loader 用
//! `LoadContext::load(damage_path(id))` 解析成 `Handle<DamageTypeAsset>`；这会把依赖登记进
//! 资产图，`LoadedWithDependencies` 会等伤害类型资产就绪。

use bevy::asset::io::Reader;
use bevy::asset::{Asset, AssetLoader, AssetPath, Handle, LoadContext};
use bevy::reflect::TypePath;
use serde::Deserialize;

use crate::loaders::damage_loader::{DamageTypeAsset, damage_path};

// ---------------------------------------------------------------------------
// 私有 enum（serde snake_case）
// ---------------------------------------------------------------------------

/// 相同效果重复施加时的叠层规则（`refresh` / `stack` / `replace`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Stacking {
    /// 刷新持续时间，层数取较大值（不累加）。
    Refresh,
    /// 累加层数，上限 `max_stacks`。
    Stack,
    /// 用本次施加的层数替换旧层数。
    Replace,
}

/// 周期数值的计量方式（`flat` / `max_hp_pct` / `current_hp_pct`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AmountKind {
    /// 固定整数。
    Flat,
    /// 最大生命百分比（`amount` 是百分数的整数部分，如 3 = 3%）。
    MaxHpPct,
    /// 当前生命百分比。
    CurrentHpPct,
}

/// 数值修正运算（`set` / `add` / `mul` / `more`）。
///
/// 约定：`set` 覆盖、`add` 加法、`mul` 乘法叠加、`more` 独立乘区（最后乘）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ModifierOp {
    Set,
    Add,
    Mul,
    More,
}

/// 一条持续期内的属性修正（JSON 里没有 `kind`，与 `tick.kind = stat_modifier` 不同）。
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct EffectModifier {
    /// 运行时属性/派生键名，如 `fire_damage`、`armor`、`damage_dealt`。
    pub stat: String,
    /// 运算方式。
    pub op: ModifierOp,
    /// 数值（百分比写小数，如 `0.10` = 10%）。
    pub value: f32,
}

/// 效果的周期/持续行为。JSON 里是 internally tagged 的 `{ "kind": ... }`。
///
/// 变体顺序即匹配边界：新增效果种类 = 加变体 + 改本文件（解析）+ status_system（解释）。
#[derive(Debug, Clone, PartialEq, Default)]
pub enum EffectTick {
    /// 没有周期行为（纯标记/纯修正类效果，如 `wet` / `frozen`）。
    #[default]
    None,
    /// 周期伤害：`damage_type` 在资产里是句柄，结算时直接查 `DamageTypeAsset`。
    DamageOverTime {
        damage_type: Handle<DamageTypeAsset>,
        amount: i32,
        amount_kind: AmountKind,
        /// 两次 tick 的间隔（秒）。
        interval: f32,
    },
    /// 周期治疗。
    HealOverTime {
        amount: i32,
        amount_kind: AmountKind,
        interval: f32,
    },
    /// 只提供一条属性修正（可作为 `tick` 使用，对应 `kind: "stat_modifier"`）。
    StatModifier {
        stat: String,
        op: ModifierOp,
        value: f32,
    },
    /// 控制类效果，`control` 是行为标签（如 `stun` / `root` / `frozen`）。
    Control { control: String },
}

// ---------------------------------------------------------------------------
// 资产
// ---------------------------------------------------------------------------

/// 效果资产。运行时只持有 `Handle<EffectAsset>`（见 `components::StatusEffects`）。
#[derive(Asset, TypePath, Debug, Clone)]
pub struct EffectAsset {
    /// 稳定英文 id（= 文件名前缀）。
    pub id: String,
    /// 中文显示名。
    pub name: String,
    /// 周期/持续行为。
    pub tick: EffectTick,
    /// 叠层规则。
    pub stacking: Stacking,
    /// 最大层数。
    pub max_stacks: u8,
    /// 持续时间（秒，f32；到期由 status_system 处理）。
    pub duration: f32,
    /// 持续期内提供的属性修正（每层叠加规则由解释方决定）。
    pub modifiers: Vec<EffectModifier>,
    /// 被哪个技能消耗（talent id）；`null` = 不会被消耗。
    pub consumed_by: Option<String>,
    /// 是否吃目标的豁免检定。减益/控制类 `true`（默认）；友方增益/难度缩放写 `false`。
    pub resistible: bool,
}

impl Default for EffectAsset {
    fn default() -> Self {
        Self {
            id: String::new(),
            name: String::new(),
            tick: EffectTick::None,
            stacking: Stacking::Refresh,
            max_stacks: 1,
            duration: 0.0,
            modifiers: Vec::new(),
            consumed_by: None,
            resistible: true,
        }
    }
}

// ---------------------------------------------------------------------------
// raw serde 结构（Handle 不能直接从 JSON 读，先读 id 字符串再解析成句柄）
// ---------------------------------------------------------------------------

/// `tick` 的 raw 形式：与 `EffectTick` 同构，但 `damage_type` 是 id 字符串。
#[derive(Debug, Default, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum RawEffectTick {
    #[default]
    None,
    DamageOverTime {
        damage_type: String,
        amount: i32,
        amount_kind: AmountKind,
        interval: f32,
    },
    HealOverTime {
        amount: i32,
        amount_kind: AmountKind,
        interval: f32,
    },
    StatModifier {
        stat: String,
        op: ModifierOp,
        value: f32,
    },
    Control {
        control: String,
    },
}

/// `meta` 字段。
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct EffectMeta {
    id: String,
    name: String,
}

/// 合并后的字段组。
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct EffectFile {
    timing: Option<TimingGroup>,
    stacking: Option<StackingGroup>,
    tick: RawEffectTick,
    modifiers: Option<Vec<EffectModifier>>,
    consumed_by: Option<String>,
    resistible: Option<bool>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct TimingGroup {
    duration: f32,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct StackingGroup {
    rule: Option<Stacking>,
    max: Option<u8>,
}

impl EffectFile {
    fn build(
        self,
        meta: EffectMeta,
        load_context: &mut LoadContext<'_>,
    ) -> Result<EffectAsset, std::io::Error> {
        let timing = self.timing.unwrap_or_default();
        let stacking = self.stacking.unwrap_or_default();
        let tick = match self.tick {
            RawEffectTick::None => EffectTick::None,
            RawEffectTick::DamageOverTime {
                damage_type,
                amount,
                amount_kind,
                interval,
            } => EffectTick::DamageOverTime {
                damage_type: load_context.load(damage_path(&damage_type)),
                amount,
                amount_kind,
                interval,
            },
            RawEffectTick::HealOverTime {
                amount,
                amount_kind,
                interval,
            } => EffectTick::HealOverTime {
                amount,
                amount_kind,
                interval,
            },
            RawEffectTick::StatModifier { stat, op, value } => {
                EffectTick::StatModifier { stat, op, value }
            }
            RawEffectTick::Control { control } => EffectTick::Control { control },
        };
        Ok(EffectAsset {
            id: meta.id,
            name: meta.name,
            tick,
            stacking: stacking.rule.unwrap_or(Stacking::Refresh),
            max_stacks: stacking.max.unwrap_or(1),
            duration: timing.duration,
            modifiers: self.modifiers.unwrap_or_default(),
            consumed_by: self.consumed_by,
            resistible: self.resistible.unwrap_or(true),
        })
    }
}

/// `data/effects/{id}.effect.scn.json` 的 loader（复合扩展名精确匹配）。
#[derive(Debug, TypePath)]
pub struct EffectLoader;

impl AssetLoader for EffectLoader {
    type Asset = EffectAsset;
    type Settings = ();
    type Error = std::io::Error;

    async fn load(
        &self,
        reader: &mut dyn Reader,
        _settings: &Self::Settings,
        load_context: &mut LoadContext<'_>,
    ) -> Result<Self::Asset, Self::Error> {
        let (meta, merged) =
            content_asset::compose_scene_file(load_context, "effects", "effect.scn.json", reader)
                .await?;
        let meta: EffectMeta = serde_json::from_value(meta).map_err(content_asset::invalid_data)?;
        let file: EffectFile =
            serde_json::from_value(merged).map_err(content_asset::invalid_data)?;
        file.build(meta, load_context)
    }

    fn extensions(&self) -> &[&str] {
        &["effect.scn.json"]
    }
}

/// 转发 `content_asset::effect_path`：`effects/{id}.effect.scn.json`。
pub fn effect_path(id: &str) -> AssetPath<'static> {
    content_asset::effect_path(id)
}

// ---------------------------------------------------------------------------
// 私有 enum 解析单测（raw 类型是私有的，只能在模块内测）
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    fn parse_tick(json: &str) -> RawEffectTick {
        serde_json::from_str(json).expect("tick JSON 应可解析")
    }

    #[test]
    fn raw_effect_tick_variants_parse() {
        assert!(matches!(
            parse_tick(r#"{"kind":"none"}"#),
            RawEffectTick::None
        ));
        assert!(matches!(
            parse_tick(
                r#"{"kind":"damage_over_time","damage_type":"fire","amount":3,"amount_kind":"max_hp_pct","interval":1.0}"#
            ),
            RawEffectTick::DamageOverTime {
                ref damage_type,
                amount: 3,
                amount_kind: AmountKind::MaxHpPct,
                interval,
            } if damage_type == "fire" && (interval - 1.0).abs() < f32::EPSILON
        ));
        assert!(matches!(
            parse_tick(
                r#"{"kind":"heal_over_time","amount":5,"amount_kind":"flat","interval":2.0}"#
            ),
            RawEffectTick::HealOverTime {
                amount: 5,
                amount_kind: AmountKind::Flat,
                ..
            }
        ));
        assert!(matches!(
            parse_tick(r#"{"kind":"stat_modifier","stat":"armor","op":"mul","value":0.75}"#),
            RawEffectTick::StatModifier {
                ref stat,
                op: ModifierOp::Mul,
                ..
            } if stat == "armor"
        ));
        assert!(matches!(
            parse_tick(r#"{"kind":"control","control":"stun"}"#),
            RawEffectTick::Control { ref control } if control == "stun"
        ));
    }

    #[test]
    fn stacking_and_op_variants_parse() {
        assert_eq!(
            serde_json::from_str::<Stacking>(r#""refresh""#).unwrap(),
            Stacking::Refresh
        );
        assert_eq!(
            serde_json::from_str::<Stacking>(r#""stack""#).unwrap(),
            Stacking::Stack
        );
        assert_eq!(
            serde_json::from_str::<Stacking>(r#""replace""#).unwrap(),
            Stacking::Replace
        );
        for (raw, expected) in [
            (r#""flat""#, AmountKind::Flat),
            (r#""max_hp_pct""#, AmountKind::MaxHpPct),
            (r#""current_hp_pct""#, AmountKind::CurrentHpPct),
        ] {
            assert_eq!(serde_json::from_str::<AmountKind>(raw).unwrap(), expected);
        }
        for (raw, expected) in [
            (r#""set""#, ModifierOp::Set),
            (r#""add""#, ModifierOp::Add),
            (r#""mul""#, ModifierOp::Mul),
            (r#""more""#, ModifierOp::More),
        ] {
            assert_eq!(serde_json::from_str::<ModifierOp>(raw).unwrap(), expected);
        }
    }

    #[test]
    fn effect_file_parses_grouped_shape() {
        let file: EffectFile = serde_json::from_str(
            r#"{
                "timing": { "duration": 4.0 },
                "stacking": { "rule": "stack", "max": 3 },
                "tick": { "kind": "damage_over_time", "damage_type": "fire",
                          "amount": 3, "amount_kind": "max_hp_pct", "interval": 1.0 },
                "modifiers": [ { "stat": "fire_damage", "op": "more", "value": 0.1 } ],
                "consumed_by": "detonate"
            }"#,
        )
        .expect("分组形状应可解析");
        assert_eq!(file.timing.expect("timing").duration, 4.0);
        let stacking = file.stacking.expect("stacking");
        assert_eq!(stacking.rule, Some(Stacking::Stack));
        assert_eq!(stacking.max, Some(3));
        assert_eq!(file.consumed_by.as_deref(), Some("detonate"));
        let modifiers = file.modifiers.expect("modifiers");
        assert_eq!(modifiers[0].stat, "fire_damage");
        assert_eq!(modifiers[0].op, ModifierOp::More);
        assert!(matches!(file.tick, RawEffectTick::DamageOverTime { .. }));
    }
}
