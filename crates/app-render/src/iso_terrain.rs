//! 体素地图 → 等距图块的纯规划层。
//!
//! 游戏权威地图仍是 `voxel::VoxelWorld`；本模块只回答"每个格子该画哪块图"：
//! - 地面/水/未知固体：`data/spritesheet.png` 的 32×32 图块；
//! - 树/岩石：沿用 `data/visuals/props/*.png`（已是 iso45 素材），由渲染层组合。
//!
//! 不 spawn、不碰 ECS，便于无窗口单测。材质只按**名字**分类（不 match 体素私有 enum），
//! 未知材质回退为 dirt 图块 + 材质色 tint，绝不 panic。
//!
//! 分类与 4 邻域岸线判定来自 `terrain_kind`（与正交计划共用）；本模块只负责
//! "分类 → 等距图块 id"。

use std::collections::HashMap;

use spatial::TilePos;
use voxel::loader::VoxelAsset;

use crate::terrain_kind::{Shore, collect_materials, expand, shore_kind};

/// 材质分类与投影无关，等距/正交共用；这里保留既有名字避免调用方大改。
pub(crate) use crate::terrain_kind::TerrainKind as IsoKind;
pub(crate) use crate::terrain_kind::material_kind;

/// 图块 id 范围（`data/tiled/terrain.tsx`，11×11 = 121 块）。
pub const TILE_COUNT: u32 = 121;

const DIRT: [u32; 24] = [
    0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 25, 26,
];
const GRASS: [u32; 3] = [22, 23, 24];
/// 干草（枯草）图块：只给 `DryGrass` 材质用，避免草地混入亮黄块。
const GRASS_DRY: [u32; 4] = [37, 38, 39, 40];
/// 陆地岩石 prop（53–67）；树暂时移除以统一素材，后续再补。
const ROCK_PROP: [u32; 15] = [53, 54, 55, 56, 57, 58, 59, 60, 61, 62, 63, 64, 65, 66, 67];
const DEEP_WATER: [u32; 9] = [99, 100, 101, 102, 103, 104, 105, 106, 107];
/// 浅水平面。
const SHALLOW_WATER: u32 = 110;
/// 定向岸线：N / W / E / S / NW / ES / SW / EN / ring。
const SHORE_N: u32 = 111;
const SHORE_W: u32 = 112;
const SHORE_E: u32 = 113;
const SHORE_S: u32 = 114;
const SHORE_NW: u32 = 115;
const SHORE_ES: u32 = 116;
const SHORE_SW: u32 = 117;
const SHORE_EN: u32 = 118;
const SHORE_RING: u32 = 119;

/// 一个待绘制的地形元素。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IsoPiece {
    /// 世界格。
    pub tile: TilePos,
    /// 材质名（spawn 时查颜色/tint）。
    pub material: String,
    /// 表现分类。
    pub kind: IsoKind,
    /// 图块 id；`Tree`/`Rock` 不使用（用 prop 素材）。
    pub tile_id: u32,
}

/// 把 `VoxelAsset` 展开成等距绘制计划。
///
/// `cells[]` 逐格；`volumes[]` 按矩形展开。水格会看 4 邻域选定向岸线。
pub fn plan_iso_terrain(asset: &VoxelAsset) -> Vec<IsoPiece> {
    let materials = collect_materials(asset);
    expand(asset)
        .into_iter()
        .map(|(tile, material)| piece_for(tile, material, &materials))
        .collect()
}

/// 单格 → 绘制元素。水格用邻域选岸线；树/岩石走 prop。
fn piece_for(tile: TilePos, material: &str, materials: &HashMap<(i32, i32), &str>) -> IsoPiece {
    let kind = material_kind(material);
    let tile_id = match kind {
        IsoKind::Dirt | IsoKind::Block => variant_coarse(&DIRT, tile, 2),
        IsoKind::Grass => variant_coarse(&GRASS, tile, 2),
        IsoKind::DryGrass => variant_coarse(&GRASS_DRY, tile, 2),
        IsoKind::DeepWater => variant(&DEEP_WATER, tile),
        // 近岸水用浅水/岸线；四面都没有陆地的大片水用深水图块。
        IsoKind::Water => {
            if shore_kind(tile, materials) == Shore::None {
                variant(&DEEP_WATER, tile)
            } else {
                water_tile(tile, materials)
            }
        }
        IsoKind::Rock => variant(&ROCK_PROP, tile),
        // 树暂时只保留脚下地面；树素材统一后再接。
        IsoKind::Tree => 0,
    };
    IsoPiece {
        tile,
        material: material.to_string(),
        kind,
        tile_id,
    }
}

fn variant(ids: &[u32], tile: TilePos) -> u32 {
    let index = (app_visuals::hash2(tile.x, tile.y) as usize) % ids.len();
    ids[index]
}

/// 粗粒度变体：按 `block`×`block` 的块共享同一图块，把单格噪点压成块状材质。
///
/// A 档美术：草地/泥土的逐格随机是"亮噪点"的主要来源，用 2×2 块聚合后视觉更安静。
fn variant_coarse(ids: &[u32], tile: TilePos, block: i32) -> u32 {
    let block = block.max(1);
    let bx = tile.x.div_euclid(block);
    let by = tile.y.div_euclid(block);
    let index = (app_visuals::hash2(bx, by) as usize) % ids.len();
    ids[index]
}

/// 树/岩石脚下垫层用的图块（优先草地，其次泥土；水/未知也落到草地）。
pub fn ground_tile_id(name: &str, tile: TilePos) -> u32 {
    match material_kind(name) {
        IsoKind::Dirt | IsoKind::Block => variant(&DIRT, tile),
        _ => variant_coarse(&GRASS, tile, 2),
    }
}

/// 浅水：按 4 邻域陆地选岸线；没有陆地用平面水。
fn water_tile(tile: TilePos, materials: &HashMap<(i32, i32), &str>) -> u32 {
    match shore_kind(tile, materials) {
        Shore::N => SHORE_N,
        Shore::W => SHORE_W,
        Shore::E => SHORE_E,
        Shore::S => SHORE_S,
        Shore::NW => SHORE_NW,
        Shore::ES => SHORE_ES,
        Shore::SW => SHORE_SW,
        Shore::EN => SHORE_EN,
        Shore::Ring => SHORE_RING,
        // 开阔水与"对边/三边"等无专用图块的组合：平面浅水（不 panic）。
        Shore::None | Shore::Mixed => SHALLOW_WATER,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn themed_materials_map_to_visible_tiles() {
        for liquid in ["lava", "acid_pool", "brine", "void_pool"] {
            assert_eq!(material_kind(liquid), IsoKind::Water, "{liquid}");
        }
        for ground in ["ash", "basalt", "snow", "ice", "void_dust", "void_stone"] {
            assert_eq!(material_kind(ground), IsoKind::Dirt, "{ground}");
        }
        for rock in [
            "obsidian",
            "pillar",
            "ice_rock",
            "ice_shard",
            "rubble",
            "broken_pillar",
            "void_rock",
            "void_spire",
        ] {
            assert_eq!(material_kind(rock), IsoKind::Rock, "{rock}");
        }
    }

    #[test]
    fn material_names_map_to_iso_kinds() {
        assert_eq!(material_kind("grass"), IsoKind::Grass);
        assert_eq!(material_kind("dry_grass"), IsoKind::DryGrass);
        assert_eq!(material_kind("dirt"), IsoKind::Dirt);
        assert_eq!(material_kind("water"), IsoKind::Water);
        assert_eq!(material_kind("deep_water"), IsoKind::DeepWater);
        assert_eq!(material_kind("tree"), IsoKind::Tree);
        assert_eq!(material_kind("rock"), IsoKind::Rock);
        assert_eq!(material_kind("stone"), IsoKind::Rock);
        assert_eq!(material_kind("wood_wall"), IsoKind::Block);
        assert_eq!(material_kind("unknown_thing"), IsoKind::Block);
    }

    #[test]
    fn all_generated_tile_ids_are_in_tileset_range() {
        let mut materials = HashMap::new();
        materials.insert((0, 0), "water");
        for kind in [
            IsoKind::Dirt,
            IsoKind::Grass,
            IsoKind::DryGrass,
            IsoKind::Water,
            IsoKind::DeepWater,
            IsoKind::Block,
        ] {
            let tile = TilePos::new(0, 0);
            let id = match kind {
                IsoKind::Dirt | IsoKind::Block => variant(&DIRT, tile),
                IsoKind::Grass | IsoKind::DryGrass => variant_coarse(&GRASS, tile, 2),
                IsoKind::DeepWater => variant(&DEEP_WATER, tile),
                IsoKind::Water => water_tile(tile, &materials),
                IsoKind::Tree => 0,
                IsoKind::Rock => variant(&ROCK_PROP, tile),
            };
            assert!(id < TILE_COUNT, "{kind:?} 生成了越界图块 {id}");
        }
    }

    #[test]
    fn open_water_uses_deep_tiles_and_shore_water_uses_shallow() {
        let mut materials = HashMap::new();
        materials.insert((0, 0), "water");
        let open = piece_for(TilePos::new(0, 0), "water", &materials);
        assert!(
            DEEP_WATER.contains(&open.tile_id),
            "四面无陆地的大片水应使用深水图块（实际 {}）",
            open.tile_id
        );

        materials.insert((1, 0), "grass");
        let shore = piece_for(TilePos::new(0, 0), "water", &materials);
        assert!(
            !DEEP_WATER.contains(&shore.tile_id),
            "近岸水应使用浅水/岸线图块（实际 {}）",
            shore.tile_id
        );
    }

    #[test]
    fn shore_direction_is_chosen_from_neighbors() {
        let mut materials = HashMap::new();
        materials.insert((0, 0), "water");
        // 西边是陆地 → 西岸泡沫。
        materials.insert((-1, 0), "grass");
        assert_eq!(water_tile(TilePos::new(0, 0), &materials), SHORE_W);
        // 四面都是陆地 → 整圈。
        for (x, y) in [(0, -1), (1, 0), (0, 1), (-1, 0)] {
            materials.insert((x, y), "grass");
        }
        assert_eq!(water_tile(TilePos::new(0, 0), &materials), SHORE_RING);
    }
}
