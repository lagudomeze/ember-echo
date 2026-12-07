//! 体素地图 → 等距图块的纯规划层。
//!
//! 游戏权威地图仍是 `voxel::VoxelWorld`；本模块只回答"每个格子该画哪块图"：
//! - 地面/水/未知固体：`data/spritesheet.png` 的 32×32 图块；
//! - 树/岩石：沿用 `data/visuals/props/*.png`（已是 iso45 素材），由渲染层组合。
//!
//! 不 spawn、不碰 ECS，便于无窗口单测。材质只按**名字**分类（不 match 体素私有 enum），
//! 未知材质回退为 dirt 图块 + 材质色 tint，绝不 panic。

use std::collections::HashMap;

use spatial::TilePos;
use voxel::loader::VoxelAsset;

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

/// 材质的表现分类（只看名字，不看体素领域 enum）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IsoKind {
    Dirt,
    Grass,
    DryGrass,
    Water,
    DeepWater,
    Tree,
    Rock,
    /// 未知固体/装饰：dirt 图块 + 材质色 tint。
    Block,
}

/// 材质名 → 表现分类。
pub fn material_kind(name: &str) -> IsoKind {
    let lower = name.to_ascii_lowercase();
    // 五个主题的材质名（生成器 palette）在旧字符串启发式里不可见，先显式归类。
    if let Some(kind) = themed_material_kind(&lower) {
        return kind;
    }
    if lower.contains("deep") && lower.contains("water") {
        IsoKind::DeepWater
    } else if lower.contains("water") || lower.contains("liquid") || lower.contains("shore") {
        IsoKind::Water
    } else if lower.contains("dry") && lower.contains("grass") {
        IsoKind::DryGrass
    } else if lower.contains("grass") || lower.contains("moss") {
        IsoKind::Grass
    } else if lower.contains("tree") || lower.contains("forest") {
        IsoKind::Tree
    } else if lower.contains("rock") || lower.contains("stone") || lower.contains("boulder") {
        IsoKind::Rock
    } else if lower.contains("dirt") || lower.contains("mud") || lower.contains("sand") {
        IsoKind::Dirt
    } else {
        IsoKind::Block
    }
}

/// 主题材质名 → 表现分类；未知返回 `None`（继续走字符串启发式）。
fn themed_material_kind(lower: &str) -> Option<IsoKind> {
    match lower {
        "lava" | "acid_pool" | "brine" | "void_pool" => Some(IsoKind::Water),
        "ash" | "basalt" | "snow" | "ice" | "void_dust" | "void_stone" => Some(IsoKind::Dirt),
        "obsidian" | "pillar" | "ice_rock" | "ice_shard" | "rubble" | "broken_pillar"
        | "void_rock" | "void_spire" => Some(IsoKind::Rock),
        _ => None,
    }
}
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
    // 先收集所有格子的材质名（cells + volumes），供岸线邻域判断。
    let mut materials: HashMap<(i32, i32), &str> = HashMap::new();
    for cell in &asset.cells {
        materials.insert(
            (asset.origin[0] + cell.pos[0], asset.origin[1] + cell.pos[1]),
            cell.material.as_str(),
        );
    }
    for volume in &asset.volumes {
        for dy in 0..volume.size[1] as i32 {
            for dx in 0..volume.size[0] as i32 {
                materials.insert(
                    (
                        asset.origin[0] + volume.origin[0] + dx,
                        asset.origin[1] + volume.origin[1] + dy,
                    ),
                    volume.material.as_str(),
                );
            }
        }
    }

    let mut pieces = Vec::new();
    for cell in &asset.cells {
        let tile = TilePos::new(asset.origin[0] + cell.pos[0], asset.origin[1] + cell.pos[1]);
        pieces.push(piece_for(tile, &cell.material, &materials));
    }
    for volume in &asset.volumes {
        for dy in 0..volume.size[1] as i32 {
            for dx in 0..volume.size[0] as i32 {
                let tile = TilePos::new(
                    asset.origin[0] + volume.origin[0] + dx,
                    asset.origin[1] + volume.origin[1] + dy,
                );
                pieces.push(piece_for(tile, &volume.material, &materials));
            }
        }
    }
    pieces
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
            if has_land_neighbor(tile, materials) {
                water_tile(tile, materials)
            } else {
                variant(&DEEP_WATER, tile)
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

fn has_land_neighbor(tile: TilePos, materials: &HashMap<(i32, i32), &str>) -> bool {
    [(0, -1), (1, 0), (0, 1), (-1, 0)]
        .into_iter()
        .any(|(dx, dy)| is_land(tile.x + dx, tile.y + dy, materials))
}

/// 浅水：按 4 邻域陆地选岸线；没有陆地用平面水。
fn water_tile(tile: TilePos, materials: &HashMap<(i32, i32), &str>) -> u32 {
    let north = is_land(tile.x, tile.y - 1, materials);
    let east = is_land(tile.x + 1, tile.y, materials);
    let south = is_land(tile.x, tile.y + 1, materials);
    let west = is_land(tile.x - 1, tile.y, materials);
    match (north, east, south, west) {
        (true, false, false, false) => SHORE_N,
        (false, false, false, true) => SHORE_W,
        (false, true, false, false) => SHORE_E,
        (false, false, true, false) => SHORE_S,
        (true, false, false, true) => SHORE_NW,
        (false, true, true, false) => SHORE_ES,
        (false, false, true, true) => SHORE_SW,
        (true, true, false, false) => SHORE_EN,
        (true, true, true, true) => SHORE_RING,
        // 对边/三边等组合没有专用图块：退回平面水（观感可接受，不 panic）。
        _ => SHALLOW_WATER,
    }
}

/// 邻格是否陆地。没有数据的邻格按水处理（地图边缘不强行生成岸线泡沫）。
fn is_land(x: i32, y: i32, materials: &HashMap<(i32, i32), &str>) -> bool {
    materials
        .get(&(x, y))
        .is_some_and(|name| !matches!(material_kind(name), IsoKind::Water | IsoKind::DeepWater))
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
