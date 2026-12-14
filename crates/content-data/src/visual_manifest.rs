//! 视觉素材清单 v2（`data/visuals/manifest.json`）与共享色板的**纯 schema + 校验**。
//!
//! 这一层不加载图片、不依赖 Bevy 资产系统：只回答"清单长什么样、数值是否满足
//! [美术规格 v2](../../../docs/design/美术规格-v2.md)"。CI 里由本模块的测试
//! 把规格数值钉住，运行时/出图工具按同一份清单工作。
//!
//! 清单是 `{ version, spec, assets }` 信封：`spec` 是共享出图规格，`assets`
//! 是已入库文件；`status = "legacy"` 的条目记录旧生成参数（`legacy` 块），
//! 不参与 v2 的像素级校验（PNG 尺寸仍按 `pixel_size` 核对）。

use serde::Deserialize;

/// 仓库内的清单原文（测试与校验工具共用，避免路径漂移）。
pub const MANIFEST_JSON: &str = include_str!("../../../data/visuals/manifest.json");
/// 仓库内的共享色板原文。
pub const PALETTE_JSON: &str = include_str!("../../../data/visuals/palette/shared32.json");

/// 允许的去背模型（RMBG 系列是 CC BY-NC，禁止）。
pub const ALLOWED_DEBACKGROUND: [&str; 3] = ["u2net", "birefnet", "isnet"];

/// 视觉素材清单 v2。
#[derive(Debug, Clone, Deserialize, PartialEq)]
pub struct VisualManifest {
    pub version: u32,
    pub spec: VisualSpec,
    pub assets: Vec<VisualAsset>,
}

/// 全项目共享的出图规格（美术规格 v2 §1）。
#[derive(Debug, Clone, Deserialize, PartialEq)]
pub struct VisualSpec {
    pub name: String,
    pub projection: String,
    pub view_mode: String,
    pub canvas: String,
    pub tile_art_px: u32,
    pub world_tile: u32,
    pub art_pixels_per_world_pixel: u32,
    pub pixel_target_h: u32,
    pub pixel_target_h_range: [u32; 2],
    pub unit_anchor: [u32; 2],
    pub palette: String,
    pub palette_file: String,
    pub palette_max_colors: u32,
    pub outline_px: u32,
    pub outline_color: String,
    pub light_direction: String,
    pub debackground_model: String,
    pub debackground_version: String,
    pub debackground_license: String,
    pub generator: String,
    pub license: String,
    pub ai_generated: bool,
    pub steam_disclosure: String,
}

/// 一个已入库素材。`view_mode` / `canvas` 是**入库目标**；旧文件的实际来源
/// 记录在 [`LegacyGeneration`] 里，避免把历史参数伪装成 v2。
#[derive(Debug, Clone, Deserialize, PartialEq)]
pub struct VisualAsset {
    pub name: String,
    pub file: String,
    pub category: String,
    pub status: String,
    pub view_mode: String,
    pub canvas: String,
    pub seed: u64,
    pub pixel_size: String,
    pub legacy: Option<LegacyGeneration>,
}

/// 旧批次（v2 之前）的生成参数，原样保留以便复现。
#[derive(Debug, Clone, Deserialize, PartialEq)]
pub struct LegacyGeneration {
    pub view_mode: String,
    pub pixel_target_h: u32,
    pub palette_colors: u32,
    pub debackground_model: String,
    pub generator: String,
    pub prompt: String,
    pub style_head: String,
    pub style_tail: String,
}

/// 共享色板文件。
#[derive(Debug, Clone, Deserialize, PartialEq)]
pub struct PaletteFile {
    pub name: String,
    pub description: String,
    pub colors: Vec<String>,
}

impl VisualManifest {
    /// 解析清单 JSON。
    ///
    /// # Errors
    ///
    /// 不是合法 JSON，或字段类型/缺失不符合 schema 时返回错误信息。
    pub fn parse(text: &str) -> Result<Self, String> {
        serde_json::from_str(text).map_err(|error| format!("manifest JSON 解析失败: {error}"))
    }

    /// 校验清单是否满足美术规格 v2 的硬数值。
    ///
    /// # Errors
    ///
    /// 任一数值不符、去背模型不合规、素材字段缺失或重复时返回第一条问题；
    /// 调用方可连续调用 [`VisualManifest::problems`] 取全部问题。
    pub fn validate(&self) -> Result<(), String> {
        let problems = self.problems();
        match problems.into_iter().next() {
            Some(problem) => Err(problem),
            None => Ok(()),
        }
    }

    /// 返回全部不符合规格的问题（空 = 通过）。
    #[must_use]
    pub fn problems(&self) -> Vec<String> {
        let mut problems = Vec::new();
        if self.version != 2 {
            problems.push(format!("manifest.version 应为 2（实际 {}）", self.version));
        }
        self.spec.problems(&mut problems);

        let mut names = std::collections::HashSet::new();
        let mut files = std::collections::HashSet::new();
        for asset in &self.assets {
            asset.problems(&self.spec, &mut problems);
            if !names.insert(asset.name.as_str()) {
                problems.push(format!("素材 name 重复: {}", asset.name));
            }
            if !files.insert(asset.file.as_str()) {
                problems.push(format!("素材 file 重复: {}", asset.file));
            }
        }
        if self.assets.is_empty() {
            problems.push("assets 不能为空".to_string());
        }
        problems
    }
}

impl VisualSpec {
    fn problems(&self, problems: &mut Vec<String>) {
        let expected = [
            ("projection", self.projection.as_str(), "ortho"),
            ("view_mode", self.view_mode.as_str(), "ortho34"),
            ("canvas", self.canvas.as_str(), "64x64"),
            ("palette", self.palette.as_str(), "shared32"),
            (
                "light_direction",
                self.light_direction.as_str(),
                "upper-left",
            ),
            ("outline_color", self.outline_color.as_str(), "#14100E"),
        ];
        for (field, actual, want) in expected {
            if actual != want {
                problems.push(format!("spec.{field} 应为 {want}（实际 {actual}）"));
            }
        }
        let numbers = [
            ("tile_art_px", self.tile_art_px, 32),
            ("world_tile", self.world_tile, 64),
            (
                "art_pixels_per_world_pixel",
                self.art_pixels_per_world_pixel,
                2,
            ),
            ("pixel_target_h", self.pixel_target_h, 46),
            ("palette_max_colors", self.palette_max_colors, 32),
            ("outline_px", self.outline_px, 1),
        ];
        for (field, actual, want) in numbers {
            if actual != want {
                problems.push(format!("spec.{field} 应为 {want}（实际 {actual}）"));
            }
        }
        if self.pixel_target_h_range != [40, 48] {
            problems.push(format!(
                "spec.pixel_target_h_range 应为 [40, 48]（实际 {:?}）",
                self.pixel_target_h_range
            ));
        }
        if self.unit_anchor != [32, 56] {
            problems.push(format!(
                "spec.unit_anchor 应为 [32, 56]（实际 {:?}）",
                self.unit_anchor
            ));
        }
        if !self.palette_file.ends_with("palette/shared32.json") {
            problems.push(format!(
                "spec.palette_file 应指向 palette/shared32.json（实际 {}）",
                self.palette_file
            ));
        }
        let model = self.debackground_model.to_ascii_lowercase();
        if model.contains("rmbg") {
            problems.push("spec.debackground_model 仍是 RMBG（CC BY-NC，禁止）".to_string());
        } else if !ALLOWED_DEBACKGROUND.contains(&model.as_str()) {
            problems.push(format!(
                "spec.debackground_model 不合法: {}（应为 u2net/BiRefNet/isnet）",
                self.debackground_model
            ));
        }
        if !self.ai_generated {
            problems.push("spec.ai_generated 应为 true".to_string());
        }
        for (field, value) in [
            ("license", &self.license),
            ("debackground_license", &self.debackground_license),
            ("generator", &self.generator),
            ("steam_disclosure", &self.steam_disclosure),
            ("debackground_version", &self.debackground_version),
        ] {
            if value.trim().is_empty() {
                problems.push(format!("spec.{field} 不能为空"));
            }
        }
    }
}

impl VisualAsset {
    fn problems(&self, spec: &VisualSpec, problems: &mut Vec<String>) {
        let expected_view = if self.category == "ui" {
            "front"
        } else {
            spec.view_mode.as_str()
        };
        if self.view_mode != expected_view {
            problems.push(format!(
                "{}: view_mode 应为 {expected_view}（实际 {}）",
                self.name, self.view_mode
            ));
        }
        if !matches!(self.status.as_str(), "legacy" | "spec_v2") {
            problems.push(format!("{}: status 应为 legacy/spec_v2", self.name));
        }
        if !matches!(self.category.as_str(), "role" | "prop" | "ui" | "tile") {
            problems.push(format!("{}: 未知 category {}", self.name, self.category));
        }
        if self.seed == 0 {
            problems.push(format!("{}: seed 不能为 0", self.name));
        }
        if parse_size(&self.pixel_size).is_none() {
            problems.push(format!(
                "{}: pixel_size 应为 WxH（实际 {}）",
                self.name, self.pixel_size
            ));
        }
        if self.status == "legacy" && self.legacy.is_none() {
            problems.push(format!("{}: legacy 素材必须记录旧生成参数", self.name));
        }
        if let Some(legacy) = &self.legacy {
            if legacy.prompt.trim().is_empty() {
                problems.push(format!("{}: legacy.prompt 不能为空", self.name));
            }
            if legacy
                .debackground_model
                .to_ascii_lowercase()
                .contains("rmbg")
                && self.status == "spec_v2"
            {
                problems.push(format!("{}: spec_v2 素材不得再用 RMBG 去背", self.name));
            }
        }
    }
}

impl PaletteFile {
    /// 解析色板 JSON。
    ///
    /// # Errors
    ///
    /// 不是合法 JSON 或字段缺失时返回错误信息。
    pub fn parse(text: &str) -> Result<Self, String> {
        serde_json::from_str(text).map_err(|error| format!("色板 JSON 解析失败: {error}"))
    }

    /// 校验色板：名称正确、颜色数等于上限、格式合法且不重复。
    ///
    /// # Errors
    ///
    /// 名称、数量或颜色格式不符合规格时返回第一条问题。
    pub fn validate(&self, expected_name: &str, expected_colors: usize) -> Result<(), String> {
        let mut problems = Vec::new();
        if self.name != expected_name {
            problems.push(format!(
                "色板 name 应为 {expected_name}（实际 {}）",
                self.name
            ));
        }
        if self.colors.len() != expected_colors {
            problems.push(format!(
                "色板应为 {expected_colors} 色（实际 {}）",
                self.colors.len()
            ));
        }
        let mut seen = std::collections::HashSet::new();
        for color in &self.colors {
            if !is_hex_color(color) {
                problems.push(format!("色板颜色格式不对: {color}"));
            } else if !seen.insert(color.to_ascii_uppercase()) {
                problems.push(format!("色板颜色重复: {color}"));
            }
        }
        match problems.into_iter().next() {
            Some(problem) => Err(problem),
            None => Ok(()),
        }
    }
}

/// 解析 `"WxH"`。
#[must_use]
pub fn parse_size(text: &str) -> Option<(u32, u32)> {
    let (width, height) = text.split_once('x')?;
    Some((width.parse().ok()?, height.parse().ok()?))
}

fn is_hex_color(text: &str) -> bool {
    text.len() == 7 && text.starts_with('#') && text[1..].chars().all(|c| c.is_ascii_hexdigit())
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;

    fn manifest() -> VisualManifest {
        VisualManifest::parse(MANIFEST_JSON).expect("manifest 原文应可解析")
    }

    #[test]
    fn manifest_matches_art_spec_v2() {
        let manifest = manifest();
        assert_eq!(
            manifest.problems(),
            Vec::<String>::new(),
            "规格 v2 校验应通过"
        );
        assert_eq!(manifest.spec.projection, "ortho");
        assert_eq!(manifest.spec.canvas, "64x64");
        assert_eq!(manifest.spec.pixel_target_h_range, [40, 48]);
        assert!(
            !manifest
                .spec
                .debackground_model
                .to_lowercase()
                .contains("rmbg")
        );
    }

    #[test]
    fn every_asset_file_exists_and_size_format_is_valid() {
        let manifest = manifest();
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/visuals");
        for asset in &manifest.assets {
            assert!(
                root.join(&asset.file).is_file(),
                "{} 缺文件 {}",
                asset.name,
                asset.file
            );
            let (width, height) = parse_size(&asset.pixel_size)
                .unwrap_or_else(|| panic!("{} pixel_size", asset.name));
            assert!(width > 0 && height > 0);
        }
    }

    #[test]
    fn legacy_assets_record_their_real_provenance() {
        let manifest = manifest();
        // 只约束历史批次；status = "spec_v2" 是重出后的新素材，不带 legacy 块。
        for asset in manifest
            .assets
            .iter()
            .filter(|asset| asset.status == "legacy")
        {
            let legacy = asset.legacy.as_ref().expect("legacy 素材应有旧参数");
            let expected = if asset.category == "ui" {
                "front"
            } else {
                "iso45"
            };
            assert_eq!(legacy.view_mode, expected, "{} 旧视角", asset.name);
            if legacy.debackground_model.to_lowercase().contains("rmbg") {
                assert_eq!(
                    asset.status, "legacy",
                    "{} 的 RMBG 只允许留在 legacy",
                    asset.name
                );
            }
        }
    }

    #[test]
    fn palette_is_shared32() {
        let palette = PaletteFile::parse(PALETTE_JSON).expect("色板应可解析");
        palette.validate("shared32", 32).expect("色板应满足规格");
        assert_eq!(palette.colors.len(), 32);
    }

    #[test]
    fn rmbg_debackground_is_rejected() {
        let text = MANIFEST_JSON.replace(
            "\"debackground_model\": \"u2net\"",
            "\"debackground_model\": \"rmbg2.0\"",
        );
        let manifest = VisualManifest::parse(&text).expect("替换后仍可解析");
        let problems = manifest.problems();
        assert!(
            problems.iter().any(|problem| problem.contains("RMBG")),
            "应拒绝 RMBG: {problems:?}"
        );
    }

    #[test]
    fn migrated_pixel_size_is_rejected() {
        let text = MANIFEST_JSON.replace("\"canvas\": \"64x64\"", "\"canvas\": \"128x128\"");
        let manifest = VisualManifest::parse(&text).expect("替换后仍可解析");
        assert!(
            manifest
                .problems()
                .iter()
                .any(|problem| problem.contains("spec.canvas")),
            "应拒绝非 64x64 画布"
        );
    }
}
