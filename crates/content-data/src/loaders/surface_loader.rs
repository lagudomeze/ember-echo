//! 地表领域：`data/surfaces/{id}.surface.scn.json`。
//!
//! 地表 = 铺在格子上的短暂环境（水洼 / 火焰 / 带电地表…）。它本身不是状态效果，
//! 而是**环境层**：占格、可被元素命中触发反应、可对站在上面的单位施加效果。
//!
//! 设计见 `docs/design/半季时制-技能系统-v1.md` §8.7：
//!
//! ```text
//! 造水术 → CreateSurface(water)  → 水洼铺在目标格
//! 电击   → 伤害类型 shock 命中水洼 → ConvertSurface(charged) + ApplyStatus(wet)
//! ```
//!
//! 本模块只定义资产 schema + loader；运行时（生成/到期/反应）在
//! `combat_rules::combat::surface`。

use std::io;

use bevy::asset::io::Reader;
use bevy::asset::{Asset, AssetLoader, AssetPath, Handle, LoadContext};
use bevy::reflect::TypePath;
use serde::Deserialize;

use crate::loaders::effect_loader::EffectAsset;

/// 一条元素反应：被某元素（伤害类型 id）命中时发生什么。
#[derive(Debug, Clone, PartialEq)]
pub struct SurfaceReaction {
    /// 触发元素（伤害类型 id，例如 `shock`）。
    pub on_element: String,
    /// 转化为哪种地表（可选）。
    pub convert_to: Option<Handle<SurfaceAsset>>,
    /// 给范围内单位施加的状态效果（可选）。
    pub apply_effect: Option<Handle<EffectAsset>>,
    /// 施加层数。
    pub stacks: u8,
    /// 反应影响半径（切比雪夫；0 = 仅命中格）。
    pub radius: u8,
}

/// 地表资产。
#[derive(Asset, TypePath, Debug, Clone)]
pub struct SurfaceAsset {
    /// 稳定英文 id（= 文件名前缀）。
    pub id: String,
    /// 中文显示名。
    pub name: String,
    /// 覆盖层颜色 `#RRGGBB`。
    pub color: String,
    /// 元素标签（如 `water` / `charged` / `fire`；只作文档/调试，不参与匹配）。
    pub element: String,
    /// 持续时间（秒）；`<= 0` 表示不自动消失。
    pub duration: f32,
    /// 元素反应表。
    pub reactions: Vec<SurfaceReaction>,
}

impl SurfaceAsset {
    /// 某元素命中时的反应（第一个匹配）。
    pub fn reaction_for(&self, element: &str) -> Option<&SurfaceReaction> {
        self.reactions
            .iter()
            .find(|reaction| reaction.on_element == element)
    }
}

// ---------------------------------------------------------------------------
// raw serde（句柄先读 id，再在 build 里换成 Handle）
// ---------------------------------------------------------------------------

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct SurfaceFile {
    color: String,
    element: String,
    duration: f32,
    reactions: Vec<RawReaction>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct RawReaction {
    on_element: String,
    convert_to: Option<String>,
    apply_effect: Option<String>,
    stacks: u8,
    radius: u8,
}

impl SurfaceFile {
    fn build(
        self,
        meta: SurfaceMeta,
        load_context: &mut LoadContext<'_>,
    ) -> io::Result<SurfaceAsset> {
        let reactions = self
            .reactions
            .into_iter()
            .map(|reaction| {
                if reaction.on_element.trim().is_empty() {
                    return Err(invalid("surface: 反应的 on_element 不能为空"));
                }
                let convert_to = reaction
                    .convert_to
                    .as_deref()
                    .map(|id| load_context.load::<SurfaceAsset>(surface_path_inner(id)));
                let apply_effect = reaction
                    .apply_effect
                    .as_deref()
                    .map(|id| load_context.load::<EffectAsset>(content_asset::effect_path(id)));
                Ok(SurfaceReaction {
                    on_element: reaction.on_element,
                    convert_to,
                    apply_effect,
                    stacks: reaction.stacks.max(1),
                    radius: reaction.radius,
                })
            })
            .collect::<io::Result<Vec<_>>>()?;
        Ok(SurfaceAsset {
            id: meta.id,
            name: meta.name,
            color: self.color,
            element: self.element,
            duration: self.duration,
            reactions,
        })
    }
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct SurfaceMeta {
    id: String,
    name: String,
}

/// 地表资产 loader：`&["surface.scn.json"]`。
#[derive(TypePath)]
pub struct SurfaceLoader;

impl AssetLoader for SurfaceLoader {
    type Asset = SurfaceAsset;
    type Settings = ();
    type Error = io::Error;

    async fn load(
        &self,
        reader: &mut dyn Reader,
        _settings: &Self::Settings,
        load_context: &mut LoadContext<'_>,
    ) -> Result<Self::Asset, Self::Error> {
        let (meta, merged) =
            content_asset::compose_scene_file(load_context, "surfaces", "surface.scn.json", reader)
                .await?;
        let meta: SurfaceMeta =
            serde_json::from_value(meta).map_err(content_asset::invalid_data)?;
        let file: SurfaceFile =
            serde_json::from_value(merged).map_err(content_asset::invalid_data)?;
        if meta.id.trim().is_empty() {
            return Err(invalid("surface: id 不能为空"));
        }
        if file.color.trim().is_empty() || !is_hex_color(&file.color) {
            return Err(invalid(format!(
                "{}: color 必须是 #RRGGBB，实际 {:?}",
                meta.id, file.color
            )));
        }
        file.build(meta, load_context)
    }

    fn extensions(&self) -> &[&str] {
        &["surface.scn.json"]
    }
}

fn surface_path_inner(id: &str) -> AssetPath<'static> {
    content_asset::surface_path(id)
}

fn invalid(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.into())
}

fn is_hex_color(text: &str) -> bool {
    let bytes = text.as_bytes();
    bytes.len() == 7 && bytes[0] == b'#' && bytes[1..].iter().all(|byte| byte.is_ascii_hexdigit())
}

/// 转发 `content_asset::surface_path`：`surfaces/{id}.surface.scn.json`。
pub fn surface_path(id: &str) -> AssetPath<'static> {
    content_asset::surface_path(id)
}

#[cfg(test)]
mod tests {
    use super::is_hex_color;

    #[test]
    fn hex_color_validation() {
        assert!(is_hex_color("#2f6f8f"));
        assert!(!is_hex_color("2f6f8f"));
        assert!(!is_hex_color("#2f6f8"));
        assert!(!is_hex_color("#gggggg"));
    }
}
