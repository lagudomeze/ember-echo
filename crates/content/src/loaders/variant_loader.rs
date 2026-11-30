//! 技能变体领域：`data/variants/{id}.variant.scn.json`。
//!
//! 变体是"同一个技能在特定条件下的强化形态"：消耗目标身上的某些状态层数，
//! 换取更高伤害 / 更大范围 / 额外效果。它**不是**独立技能——天赋资产用
//! `variants: ["decapitation"]` 引用，运行时由 `talent_effect_system` 解释。
//!
//! 数据只描述**条件与加成**，不描述行为顺序：
//!
//! ```json
//! {
//!   "meta": { "id": "decapitation", "name": "斩首" },
//!   "scenes": [
//!     {
//!       "requires": { "effect": "stagger", "stacks": 2 },
//!       "consume": true,
//!       "damage_mult": 2.0,
//!       "radius_bonus": 1,
//!       "applies": [ { "effect": "bleed", "stacks": 2 } ]
//!     }
//!   ]
//! }
//! ```
//!
//! `consume` 是"预扣除"：施放时扣掉，被打断也不返还（设计 B 的明确规则）。
//! 文件是 `{ meta, scenes }` 信封；loader 把 meta 与合并后的 scenes 拼成一个对象再解析。

use std::io;

use bevy::asset::io::Reader;
use bevy::asset::{Asset, AssetLoader, Handle, LoadContext};
use bevy::reflect::TypePath;
use serde::Deserialize;

use crate::loaders::effect_loader::EffectAsset;
use content_asset::{effect_path, read_composed_json};

/// 变体的触发条件：目标身上至少有 `stacks` 层 `effect`。
#[derive(Debug, Clone, PartialEq)]
pub struct VariantRequirement {
    pub effect: Handle<EffectAsset>,
    pub stacks: u8,
}

/// 变体附带施加的效果。
#[derive(Debug, Clone, PartialEq)]
pub struct VariantApply {
    pub effect: Handle<EffectAsset>,
    pub stacks: u8,
}

/// 技能变体资产。
#[derive(Asset, TypePath, Debug, Clone, PartialEq)]
pub struct VariantAsset {
    /// 稳定英文 id（= 文件名前缀）。
    pub id: String,
    /// 中文显示名。
    pub name: String,
    /// 触发条件；`None` = 无条件（只要有变体就能用）。
    pub requires: Option<VariantRequirement>,
    /// 满足条件时是否**预扣除**这些层数（打断不返还）。
    pub consume: bool,
    /// 伤害倍率（`1.0` = 不变）。
    pub damage_mult: f32,
    /// 范围加成（环）。
    pub radius_bonus: u32,
    /// 变体额外施加的效果。
    pub applies: Vec<VariantApply>,
}

impl VariantAsset {
    /// 目标状态是否满足触发条件（不带状态判定，只比对层数）。
    pub fn requires_stacks(&self) -> Option<(&Handle<EffectAsset>, u8)> {
        self.requires
            .as_ref()
            .map(|requirement| (&requirement.effect, requirement.stacks))
    }

    fn validate(&self) -> Result<(), String> {
        if !self.damage_mult.is_finite() || self.damage_mult < 0.0 {
            return Err(format!(
                "damage_mult 必须是 >= 0 的有限数，实际 {}",
                self.damage_mult
            ));
        }
        if self.requires.as_ref().is_some_and(|r| r.stacks == 0) {
            return Err("requires.stacks 必须 >= 1".to_string());
        }
        Ok(())
    }
}

// ---------------------------------------------------------------------------
// raw serde
// ---------------------------------------------------------------------------

#[derive(Debug, Deserialize)]
struct RawRequirement {
    effect: String,
    #[serde(default = "one_stack")]
    stacks: u8,
}

#[derive(Debug, Deserialize)]
struct RawApply {
    effect: String,
    #[serde(default = "one_stack")]
    stacks: u8,
}

fn one_stack() -> u8 {
    1
}

#[derive(Debug, Deserialize)]
struct RawVariant {
    id: String,
    name: String,
    #[serde(default)]
    requires: Option<RawRequirement>,
    #[serde(default)]
    consume: bool,
    #[serde(default = "unit_mult")]
    damage_mult: f32,
    #[serde(default)]
    radius_bonus: u32,
    #[serde(default)]
    applies: Vec<RawApply>,
}

fn unit_mult() -> f32 {
    1.0
}

impl RawVariant {
    fn resolve(self, load_context: &mut LoadContext<'_>) -> Result<VariantAsset, io::Error> {
        let requires = self.requires.map(|requirement| VariantRequirement {
            effect: load_context.load(effect_path(&requirement.effect)),
            stacks: requirement.stacks,
        });
        let applies = self
            .applies
            .iter()
            .map(|apply| VariantApply {
                effect: load_context.load(effect_path(&apply.effect)),
                stacks: apply.stacks,
            })
            .collect();

        let variant = VariantAsset {
            id: self.id,
            name: self.name,
            requires,
            consume: self.consume,
            damage_mult: self.damage_mult,
            radius_bonus: self.radius_bonus,
            applies,
        };
        variant.validate().map_err(|message| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                format!("variant {} 校验失败：{message}", variant.id),
            )
        })?;
        Ok(variant)
    }
}

/// 变体 loader：`data/variants/{id}.variant.scn.json`。
#[derive(Debug, TypePath)]
pub struct VariantLoader;

impl AssetLoader for VariantLoader {
    type Asset = VariantAsset;
    type Settings = ();
    type Error = io::Error;

    async fn load(
        &self,
        reader: &mut dyn Reader,
        _settings: &Self::Settings,
        load_context: &mut LoadContext<'_>,
    ) -> Result<Self::Asset, Self::Error> {
        let raw: RawVariant =
            read_composed_json(load_context, "variants", "variant.scn.json", reader).await?;
        raw.resolve(load_context)
    }

    fn extensions(&self) -> &[&str] {
        &["variant.scn.json"]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn raw_variant_defaults_are_neutral() {
        let raw: RawVariant = serde_json::from_str(r#"{ "id": "plain", "name": "无变体" }"#)
            .expect("最小变体应可解析");
        assert_eq!(raw.damage_mult, 1.0, "默认不改伤害");
        assert_eq!(raw.radius_bonus, 0);
        assert!(!raw.consume);
        assert!(raw.requires.is_none());
        assert!(raw.applies.is_empty());
    }

    #[test]
    fn raw_variant_parses_contract_example() {
        let raw: RawVariant = serde_json::from_str(
            r#"{
                "id": "decapitation", "name": "斩首",
                "requires": { "effect": "stagger", "stacks": 2 },
                "consume": true,
                "damage_mult": 2.0,
                "radius_bonus": 1,
                "applies": [ { "effect": "bleed", "stacks": 2 } ]
            }"#,
        )
        .expect("契约示例应可解析");
        assert_eq!(raw.id, "decapitation");
        let requires = raw.requires.expect("requires");
        assert_eq!(requires.effect, "stagger");
        assert_eq!(requires.stacks, 2);
        assert!(raw.consume);
        assert!((raw.damage_mult - 2.0).abs() < f32::EPSILON);
        assert_eq!(raw.radius_bonus, 1);
        assert_eq!(raw.applies.len(), 1);
    }

    #[test]
    fn negative_damage_mult_is_rejected() {
        let variant = VariantAsset {
            id: "bad".into(),
            name: "坏变体".into(),
            requires: None,
            consume: false,
            damage_mult: -1.0,
            radius_bonus: 0,
            applies: vec![],
        };
        assert!(variant.validate().is_err());
    }
}
