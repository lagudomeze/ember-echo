//! 地形材质的**表现分类**（投影无关）：只按材质名字符串归类，不看体素领域 enum。
//!
//! 等距（`iso_terrain`）与正交（`terrain_ortho`）两套绘制计划共用这份分类与
//! 4 邻域岸线判定；各自只负责把分类映射到自己的图块 id。这样投影切换不会改变
//! "什么材质长什么样"的判断，也避免两套计划各写一份规则后逐渐漂移。
//!
//! 不负责什么：不 spawn、不碰 ECS，便于无窗口单测。

use std::collections::HashMap;

use spatial::TilePos;
use voxel::loader::VoxelAsset;

/// 材质的表现分类（只看名字，不看体素领域 enum）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TerrainKind {
    Dirt,
    Grass,
    DryGrass,
    Water,
    DeepWater,
    Tree,
    Rock,
    /// 未知固体/装饰：色块 + 材质色 tint。
    Block,
}

/// 材质名 → 表现分类。
pub(crate) fn material_kind(name: &str) -> TerrainKind {
    let lower = name.to_ascii_lowercase();
    // 五个主题的材质名（生成器 palette）在旧字符串启发式里不可见，先显式归类。
    if let Some(kind) = themed_material_kind(&lower) {
        return kind;
    }
    if lower.contains("deep") && lower.contains("water") {
        TerrainKind::DeepWater
    } else if lower.contains("water") || lower.contains("liquid") || lower.contains("shore") {
        TerrainKind::Water
    } else if lower.contains("dry") && lower.contains("grass") {
        TerrainKind::DryGrass
    } else if lower.contains("grass") || lower.contains("moss") {
        TerrainKind::Grass
    } else if lower.contains("tree") || lower.contains("forest") {
        TerrainKind::Tree
    } else if lower.contains("rock") || lower.contains("stone") || lower.contains("boulder") {
        TerrainKind::Rock
    } else if lower.contains("dirt") || lower.contains("mud") || lower.contains("sand") {
        TerrainKind::Dirt
    } else {
        TerrainKind::Block
    }
}

/// 主题材质名 → 表现分类；未知返回 `None`（继续走字符串启发式）。
fn themed_material_kind(lower: &str) -> Option<TerrainKind> {
    match lower {
        "lava" | "acid_pool" | "brine" | "void_pool" => Some(TerrainKind::Water),
        "ash" | "basalt" | "snow" | "ice" | "void_dust" | "void_stone" => Some(TerrainKind::Dirt),
        "obsidian" | "pillar" | "ice_rock" | "ice_shard" | "rubble" | "broken_pillar"
        | "void_rock" | "void_spire" => Some(TerrainKind::Rock),
        _ => None,
    }
}

/// 水格 4 邻域的陆地分布（岸线方向）。
///
/// `None` = 四面都不是陆地（开阔水）；`Mixed` = 有陆地但没有专用方向的组合
/// （对边 / 三边），调用方回退到平面水图块，绝不 panic。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Shore {
    None,
    N,
    E,
    S,
    W,
    NW,
    ES,
    SW,
    EN,
    Ring,
    Mixed,
}

/// 按 4 邻域判断水格该用哪种岸线。
pub(crate) fn shore_kind(tile: TilePos, materials: &HashMap<(i32, i32), &str>) -> Shore {
    let north = is_land(tile.x, tile.y - 1, materials);
    let east = is_land(tile.x + 1, tile.y, materials);
    let south = is_land(tile.x, tile.y + 1, materials);
    let west = is_land(tile.x - 1, tile.y, materials);
    match (north, east, south, west) {
        (false, false, false, false) => Shore::None,
        (true, false, false, false) => Shore::N,
        (false, false, false, true) => Shore::W,
        (false, true, false, false) => Shore::E,
        (false, false, true, false) => Shore::S,
        (true, false, false, true) => Shore::NW,
        (false, true, true, false) => Shore::ES,
        (false, false, true, true) => Shore::SW,
        (true, true, false, false) => Shore::EN,
        (true, true, true, true) => Shore::Ring,
        // 对边/三边等组合没有专用图块：退回平面水（观感可接受，不 panic）。
        _ => Shore::Mixed,
    }
}

/// 邻格是否陆地。没有数据的邻格按水处理（地图边缘不强行生成岸线泡沫）。
pub(crate) fn is_land(x: i32, y: i32, materials: &HashMap<(i32, i32), &str>) -> bool {
    materials.get(&(x, y)).is_some_and(|name| {
        !matches!(
            material_kind(name),
            TerrainKind::Water | TerrainKind::DeepWater
        )
    })
}

/// 树/岩石脚下垫层优先用的地面材质名（草地，其次泥土）。
pub(crate) fn ground_material(asset: &VoxelAsset) -> Option<&str> {
    asset
        .materials
        .keys()
        .find(|name| matches!(material_kind(name), TerrainKind::Grass | TerrainKind::Dirt))
        .map(String::as_str)
}

/// 收集所有格子的材质名（cells + volumes），供岸线邻域判断。
pub(crate) fn collect_materials(asset: &VoxelAsset) -> HashMap<(i32, i32), &str> {
    let mut materials = HashMap::new();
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
    materials
}

/// 按 `cells[]` → `volumes[]` 的顺序展开成"格 + 材质名"。
///
/// 顺序与既有等距绘制计划一致：先显式格、后体积展开，后画的会覆盖先画的。
pub(crate) fn expand(asset: &VoxelAsset) -> Vec<(TilePos, &str)> {
    let mut tiles = Vec::with_capacity(asset.cells.len() + asset.volumes.len());
    for cell in &asset.cells {
        tiles.push((
            TilePos::new(asset.origin[0] + cell.pos[0], asset.origin[1] + cell.pos[1]),
            cell.material.as_str(),
        ));
    }
    for volume in &asset.volumes {
        for dy in 0..volume.size[1] as i32 {
            for dx in 0..volume.size[0] as i32 {
                tiles.push((
                    TilePos::new(
                        asset.origin[0] + volume.origin[0] + dx,
                        asset.origin[1] + volume.origin[1] + dy,
                    ),
                    volume.material.as_str(),
                ));
            }
        }
    }
    tiles
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn material_names_map_to_terrain_kinds() {
        assert_eq!(material_kind("grass"), TerrainKind::Grass);
        assert_eq!(material_kind("dry_grass"), TerrainKind::DryGrass);
        assert_eq!(material_kind("dirt"), TerrainKind::Dirt);
        assert_eq!(material_kind("water"), TerrainKind::Water);
        assert_eq!(material_kind("deep_water"), TerrainKind::DeepWater);
        assert_eq!(material_kind("tree"), TerrainKind::Tree);
        assert_eq!(material_kind("stone"), TerrainKind::Rock);
        assert_eq!(material_kind("wood_wall"), TerrainKind::Block);
    }

    #[test]
    fn themed_materials_stay_classified() {
        for liquid in ["lava", "acid_pool", "brine", "void_pool"] {
            assert_eq!(material_kind(liquid), TerrainKind::Water, "{liquid}");
        }
        for rock in ["obsidian", "pillar", "void_rock", "void_spire"] {
            assert_eq!(material_kind(rock), TerrainKind::Rock, "{rock}");
        }
    }

    #[test]
    fn shore_kind_is_four_neighbor() {
        let mut materials = HashMap::new();
        materials.insert((0, 0), "water");
        assert_eq!(shore_kind(TilePos::new(0, 0), &materials), Shore::None);

        materials.insert((-1, 0), "grass");
        assert_eq!(shore_kind(TilePos::new(0, 0), &materials), Shore::W);

        for (x, y) in [(0, -1), (1, 0), (0, 1)] {
            materials.insert((x, y), "grass");
        }
        assert_eq!(shore_kind(TilePos::new(0, 0), &materials), Shore::Ring);
    }

    #[test]
    fn diagonal_only_land_does_not_count_as_shore() {
        let mut materials = HashMap::new();
        materials.insert((0, 0), "water");
        materials.insert((-1, -1), "grass");
        assert_eq!(
            shore_kind(TilePos::new(0, 0), &materials),
            Shore::None,
            "岸线只看 4 邻域，斜角陆地不算"
        );
    }
}
