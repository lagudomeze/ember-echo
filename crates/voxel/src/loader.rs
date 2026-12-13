//! 体素领域 loader：`data/voxel/{id}.voxel.scn.json`。
//!
//! 数据型资产：文件是 `{ meta, scenes }` 信封，loader 合并后反序列化成 [`VoxelAsset`]。
//!
//! ## match 边界（硬约束）
//!
//! [`VoxelShape`] / [`VoxelMaterialClass`] 的 `match` **只允许**出现在本文件 +
//! `voxel/systems.rs`（体素领域内部）。战斗/制造层只调用 [`crate::VoxelWorld`]
//! 的 `line_of_sight` / `cover_at` / `voxel_at`，不认识这里的任何 enum。
//!
//! ## 语义（与 `docs/design/配置化内容层-v1.md` §2.7 对齐）
//!
//! | `class` | 含义 | 是否实体整格（`solid`） |
//! |---|---|---|
//! | `solid` | 实体整格：挡路；是否挡视线看 `occluder` | 是 |
//! | `passable` | 可行走表面（地面/道路） | 否 |
//! | `cover` | 半高掩体：可站立但提供掩体值 | 否 |
//! | `liquid` | 液体：可进入（潮湿/灭火等由环境层处理） | 否 |
//!
//! `cover` 统一成 `0.0..=1.0` 的比例（0 无掩体 / 0.5 半掩体 / 1.0 全掩体），
//! 战斗结算直接 `damage × (1 - cover_at(pos))` 即可。
//! `structure_hp <= 0` 表示不可破坏（水/空气）；`volumes[].destructible.hp` 覆盖材质的结构值。
//!
//! 坐标约定：`cells[].pos` 与 `volumes[].origin` 都是**相对 `origin` 的局部坐标**，
//! `VoxelWorld::install` 时加上 `origin` 得到世界坐标（`TilePos` 是 2D 俯视格）。

use std::collections::BTreeMap;
use std::io;

use bevy::asset::io::Reader;
use bevy::asset::{Asset, AssetLoader, LoadContext};
use bevy::reflect::TypePath;
use serde::Deserialize;

use content_asset::read_composed_json;

/// 体素资产的形状 / 装载语义（领域私有 enum）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VoxelShape {
    /// 固定尺寸 chunk：`cells` 是格子列表（可含附加的 `volumes`）。
    Chunk,
    /// 区域 volume：按 `volumes` 的矩形区域填充材质（墙/房间）。
    Volume,
    /// 点云：只有 `cells` 的稀疏格子，没有体积语义。
    PointCloud,
}

/// 体素材质分类（领域私有 enum）。决定运行时格子是否 `solid`。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VoxelMaterialClass {
    /// 实体整格（挡路；挡不挡视线看材质 `occluder`）。
    Solid,
    /// 可行走表面（地面/道路）。
    Passable,
    /// 半高掩体（可站立，提供掩体值）。
    Cover,
    /// 液体（可进入）。
    Liquid,
}

impl VoxelMaterialClass {
    /// 是否占据整格体积（阻挡移动）。只有 `Solid` 是；半高掩体/液体不算。
    pub const fn is_solid(self) -> bool {
        matches!(self, Self::Solid)
    }

    /// 缺省墙高（单位：格）。`height` 未显式给出时按分类推导。
    ///
    /// 与 `docs/design/正交俯视迁移实施方案-v1.md` §3.3 一致：
    /// `solid → 1.0`、`cover → 0.5`、`passable`/`liquid → 0.0`。
    pub const fn default_height(self) -> f32 {
        match self {
            Self::Solid => 1.0,
            Self::Cover => 0.5,
            Self::Passable | Self::Liquid => 0.0,
        }
    }
}

/// 单个体素材质定义（在 `.voxel.scn.json` 的 `materials` 里内联）。
#[derive(Debug, Clone, Deserialize)]
pub struct VoxelMaterial {
    /// 材质分类。
    pub class: VoxelMaterialClass,
    /// 调色板颜色 `#RRGGBB`。
    pub color: String,
    /// 是否遮挡视线 / 投射物。
    #[serde(default)]
    pub occluder: bool,
    /// 掩体值 `0.0..=1.0`（0 无 / 0.5 半 / 1.0 全）。
    #[serde(default)]
    pub cover: f32,
    /// 结构值；`<= 0` 表示不可破坏（水/空气）。
    #[serde(default)]
    pub structure_hp: i32,
    /// 墙高（单位：格；`0` = 不画立面墙）。缺省按 `class` 推导，
    /// 旧数据不写这个字段时行为与 P2 完全一致（serde default）。
    #[serde(default)]
    pub height: Option<f32>,
}

impl VoxelMaterial {
    /// 生效墙高（单位：格）：显式 `height` 优先，否则按 [`VoxelMaterialClass::default_height`]。
    pub fn wall_height(&self) -> f32 {
        self.height.unwrap_or_else(|| self.class.default_height())
    }
}

/// 显式格子（`pos` 相对资产的 `origin`）。
#[derive(Debug, Clone, Deserialize)]
pub struct VoxelCellSpec {
    /// 局部坐标 `[x, y]`。
    pub pos: [i32; 2],
    /// 材质名（必须是 `materials` 的 key）。
    pub material: String,
}

/// 矩形体积（`origin` 相对资产的 `origin`）。
#[derive(Debug, Clone, Deserialize)]
pub struct VoxelVolumeSpec {
    /// 局部原点 `[x, y]`。
    pub origin: [i32; 2],
    /// 尺寸 `[宽, 高]`。
    pub size: [u32; 2],
    /// 材质名（必须是 `materials` 的 key）。
    pub material: String,
    /// 可破坏覆盖：给了就覆盖材质的 `structure_hp`。
    #[serde(default)]
    pub destructible: Option<VoxelDestructible>,
}

/// volume 的可破坏覆盖。
#[derive(Debug, Clone, Copy, Deserialize)]
pub struct VoxelDestructible {
    /// 结构值；`<= 0` 视为不可破坏。
    pub hp: i32,
}

/// 体素资产：一个 chunk / volume / point cloud 的完整数据。
#[derive(Asset, TypePath, Debug, Clone, Deserialize)]
pub struct VoxelAsset {
    /// 稳定 id（= 文件名 `{id}.voxel.scn.json` 的 `{id}`）。
    pub id: String,
    /// 形状 / 装载语义。
    pub shape: VoxelShape,
    /// 世界原点：`cells[].pos` / `volumes[].origin` 相对它。
    pub origin: [i32; 2],
    /// 覆盖尺寸 `[宽, 高]`（chunk/volume 的包围盒；装载不依赖它，供渲染/工具用）。
    pub size: [u32; 2],
    /// 内联材质表：材质名 → 材质定义。
    #[serde(default)]
    pub materials: BTreeMap<String, VoxelMaterial>,
    /// 显式格子（chunk / point cloud）。
    #[serde(default)]
    pub cells: Vec<VoxelCellSpec>,
    /// 矩形区域（volume；chunk 也可以附加）。
    #[serde(default)]
    pub volumes: Vec<VoxelVolumeSpec>,
}

impl VoxelAsset {
    /// 取材质定义。
    pub fn material(&self, name: &str) -> Option<&VoxelMaterial> {
        self.materials.get(name)
    }
}

/// 体素资产 loader：`&["voxel.scn.json"]`（完整复合后缀）。
#[derive(TypePath)]
pub struct VoxelLoader;

impl AssetLoader for VoxelLoader {
    type Asset = VoxelAsset;
    type Settings = ();
    type Error = io::Error;

    async fn load(
        &self,
        reader: &mut dyn Reader,
        _settings: &Self::Settings,
        load_context: &mut LoadContext<'_>,
    ) -> Result<Self::Asset, Self::Error> {
        let asset: VoxelAsset =
            read_composed_json(load_context, "voxel", "voxel.scn.json", reader).await?;
        validate(&asset)?;
        Ok(asset)
    }

    fn extensions(&self) -> &[&str] {
        // 复合扩展名：`forest_floor.voxel.scn.json` 的 full extension 是 `voxel.scn.json`。
        &["voxel.scn.json"]
    }
}

/// 内容校验：字段名固定，但值写错要在加载期报错（而不是运行时静默跳过）。
fn validate(asset: &VoxelAsset) -> io::Result<()> {
    if asset.id.trim().is_empty() {
        return invalid("id 不能为空");
    }
    if asset.size[0] == 0 || asset.size[1] == 0 {
        return invalid(format!("{}: size 的宽高必须 > 0", asset.id));
    }
    if asset.materials.is_empty() {
        return invalid(format!("{}: materials 不能为空", asset.id));
    }
    for (name, material) in &asset.materials {
        if !is_hex_color(&material.color) {
            return invalid(format!(
                "{}: 材质 {name} 的 color 不是 #RRGGBB 形式（得到 {:?}）",
                asset.id, material.color
            ));
        }
        if !(0.0..=1.0).contains(&material.cover) {
            return invalid(format!(
                "{}: 材质 {name} 的 cover 必须落在 0.0..=1.0（得到 {}）",
                asset.id, material.cover
            ));
        }
        if material.structure_hp < 0 {
            return invalid(format!(
                "{}: 材质 {name} 的 structure_hp 不能为负（得到 {}）",
                asset.id, material.structure_hp
            ));
        }
        if let Some(height) = material.height
            && (!height.is_finite() || height < 0.0)
        {
            return invalid(format!(
                "{}: 材质 {name} 的 height 必须是有限非负数（得到 {height}）",
                asset.id
            ));
        }
    }
    for (index, cell) in asset.cells.iter().enumerate() {
        if !asset.materials.contains_key(&cell.material) {
            return invalid(format!(
                "{}: cells[{index}] 引用了未定义材质 {:?}",
                asset.id, cell.material
            ));
        }
    }
    for (index, volume) in asset.volumes.iter().enumerate() {
        if !asset.materials.contains_key(&volume.material) {
            return invalid(format!(
                "{}: volumes[{index}] 引用了未定义材质 {:?}",
                asset.id, volume.material
            ));
        }
        if volume.size[0] == 0 || volume.size[1] == 0 {
            return invalid(format!(
                "{}: volumes[{index}] 的 size 宽高必须 > 0",
                asset.id
            ));
        }
        if volume
            .destructible
            .is_some_and(|destructible| destructible.hp < 0)
        {
            return invalid(format!(
                "{}: volumes[{index}].destructible.hp 不能为负",
                asset.id
            ));
        }
    }

    // shape 的装载语义校验（`VoxelShape` 的 match 只在这个文件 + systems）。
    match asset.shape {
        VoxelShape::Chunk => {
            if asset.cells.is_empty() && asset.volumes.is_empty() {
                return invalid(format!("{}: chunk 至少要有 cells 或 volumes", asset.id));
            }
        }
        VoxelShape::Volume => {
            if asset.volumes.is_empty() {
                return invalid(format!("{}: volume 必须提供 volumes", asset.id));
            }
        }
        VoxelShape::PointCloud => {
            if asset.cells.is_empty() {
                return invalid(format!("{}: point_cloud 必须提供 cells", asset.id));
            }
            if !asset.volumes.is_empty() {
                return invalid(format!("{}: point_cloud 不能带 volumes", asset.id));
            }
        }
    }

    Ok(())
}

/// `#RRGGBB`（大小写均可）。
fn is_hex_color(color: &str) -> bool {
    let bytes = color.as_bytes();
    bytes.len() == 7 && bytes[0] == b'#' && bytes[1..].iter().all(u8::is_ascii_hexdigit)
}

/// 统一的加载期错误构造。
fn invalid(message: impl Into<String>) -> io::Result<()> {
    Err(io::Error::new(io::ErrorKind::InvalidData, message.into()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn material(class: VoxelMaterialClass, height: Option<f32>) -> VoxelMaterial {
        VoxelMaterial {
            class,
            color: "#aabbcc".to_string(),
            occluder: class.is_solid(),
            cover: 0.0,
            structure_hp: 10,
            height,
        }
    }

    /// 只含一种材质、一格 cell 的最小资产（用于跑 `validate`）。
    fn asset_with(material: VoxelMaterial) -> VoxelAsset {
        let mut materials = BTreeMap::new();
        materials.insert("wall".to_string(), material);
        VoxelAsset {
            id: "height_probe".to_string(),
            shape: VoxelShape::Chunk,
            origin: [0, 0],
            size: [1, 1],
            materials,
            cells: vec![VoxelCellSpec {
                pos: [0, 0],
                material: "wall".to_string(),
            }],
            volumes: Vec::new(),
        }
    }

    #[test]
    fn height_defaults_follow_material_class() {
        assert_eq!(VoxelMaterialClass::Solid.default_height(), 1.0);
        assert_eq!(VoxelMaterialClass::Cover.default_height(), 0.5);
        assert_eq!(VoxelMaterialClass::Passable.default_height(), 0.0);
        assert_eq!(VoxelMaterialClass::Liquid.default_height(), 0.0);

        assert_eq!(material(VoxelMaterialClass::Solid, None).wall_height(), 1.0);
        assert_eq!(material(VoxelMaterialClass::Cover, None).wall_height(), 0.5);
        assert_eq!(
            material(VoxelMaterialClass::Passable, None).wall_height(),
            0.0
        );
        assert_eq!(
            material(VoxelMaterialClass::Liquid, None).wall_height(),
            0.0
        );
    }

    #[test]
    fn explicit_height_overrides_class_default() {
        assert_eq!(
            material(VoxelMaterialClass::Solid, Some(2.0)).wall_height(),
            2.0
        );
        // 数据可以把树/装饰用的 solid 材质压成 0：不画墙，继续走 prop 美术。
        assert_eq!(
            material(VoxelMaterialClass::Solid, Some(0.0)).wall_height(),
            0.0
        );
    }

    #[test]
    fn old_materials_without_height_still_deserialize() {
        let old = r##"{
            "class": "solid",
            "color": "#aabbcc",
            "occluder": true,
            "cover": 0.5,
            "structure_hp": 60
        }"##;
        let parsed: VoxelMaterial = serde_json::from_str(old).expect("旧数据应能反序列化");
        assert_eq!(parsed.height, None, "缺省不从旧数据里凭空造字段");
        assert_eq!(parsed.wall_height(), 1.0, "solid 旧数据按 1.0 缺省");

        let with_height: VoxelMaterial = serde_json::from_str(&old.replace(
            "\"structure_hp\": 60",
            "\"structure_hp\": 60, \"height\": 2.0",
        ))
        .expect("显式 height 应能反序列化");
        assert_eq!(with_height.height, Some(2.0));
        assert_eq!(with_height.wall_height(), 2.0);
    }

    #[test]
    fn invalid_height_is_rejected_at_load_time() {
        for bad in [-0.1, f32::NAN, f32::INFINITY] {
            let asset = asset_with(material(VoxelMaterialClass::Solid, Some(bad)));
            assert!(
                validate(&asset).is_err(),
                "height={bad} 应在加载期报错，而不是运行时静默跳过"
            );
        }
        // 0 与正数合法。
        for good in [0.0, 0.5, 1.0, 2.0] {
            let asset = asset_with(material(VoxelMaterialClass::Solid, Some(good)));
            assert!(validate(&asset).is_ok(), "height={good} 应通过校验");
        }
    }
}
