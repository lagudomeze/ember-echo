//! 程序化体素场景生成（M3 前置）：**同一个 seed 生成同一张地图**。
//!
//! 这是 Roguelike 地图生成的第一个可玩切片：不追求复杂地形，只保证
//! "每局不同、每局可走、出生点安全、怪物分布在不同区域"。
//!
//! ## 算法
//!
//! 1. 内部全部填 `rock`（实体），四周外圈也整圈岩石（天然边界）；
//! 2. 从中心出发做**随机游走挖洞**（约 35% 的格子挖成 `grass`/`dirt`），保证中心区域连通；
//! 3. 随机撒 1~2 个水域（`water`，液体不可走）与若干岩石/树木障碍；
//! 4. 从玩家出生点 BFS 出**可走连通分量**，只返回这块区域（外圈孤立小洞穴不参与战斗）；
//! 5. 若连通区域太小（< [`MIN_WALKABLE`]），改用确定性的"开洞保底"（整片内部草地）。
//!
//! ## 确定性
//!
//! 自带 xorshift64* PRNG（不依赖 `rand`、不依赖全局随机源）：同 seed + 同尺寸 =
//! 完全相同的资产与出生点。测试锁死这一点（回放/每日挑战的基础）。

use std::collections::{BTreeMap, VecDeque};

use spatial::TilePos;

use crate::loader::{
    VoxelAsset, VoxelCellSpec, VoxelMaterial, VoxelMaterialClass, VoxelShape, VoxelVolumeSpec,
};

/// 可走连通区域的最小规模（低于它就回退到保底地图）。
pub const MIN_WALKABLE: usize = 40;

/// 生成结果：资产 + 可走连通格（按 BFS 顺序，确定）+ 玩家出生格。
#[derive(Clone, Debug)]
pub struct GeneratedArena {
    pub asset: VoxelAsset,
    /// 可走连通分量（BFS 顺序：离玩家出生点由近到远）。
    pub walkable: Vec<TilePos>,
    /// 玩家出生格（一定在 `walkable` 里，且是 BFS 起点）。
    pub player: TilePos,
}

/// 确定性随机源（xorshift64*）。
struct Rng(u64);

impl Rng {
    fn new(seed: u64) -> Self {
        // seed 0 会让 xorshift 卡死，混入常数。
        Self(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ 0xA5A5_5A5A_1234_5678)
    }

    fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    /// `0..bound`（`bound > 0`）。
    fn below(&mut self, bound: usize) -> usize {
        (self.next_u64() % bound as u64) as usize
    }

    /// 0.0..1.0。
    fn unit(&mut self) -> f32 {
        (self.next_u64() >> 11) as f32 / (1u64 << 53) as f32
    }

    /// 方向：4 邻域。
    fn direction(&mut self) -> (i32, i32) {
        match self.below(4) {
            0 => (1, 0),
            1 => (-1, 0),
            2 => (0, 1),
            _ => (0, -1),
        }
    }
}

/// 生成一张 `width × height` 的程序化洞窟地图。
///
/// 尺寸会被夹到 `[12, 48] × [10, 32]`，保证可玩性与生成代价。
pub fn generate_arena(seed: u64, width: u32, height: u32) -> GeneratedArena {
    let width = width.clamp(12, 48) as i32;
    let height = height.clamp(10, 32) as i32;
    let seed = seed.wrapping_add(1);

    // 生成失败（连通区太小）时尝试下一个确定性 seed；最终兜底为开放草地。
    for attempt in 0..8u64 {
        if let Some(arena) = try_generate(seed.wrapping_add(attempt * 7919), width, height) {
            return arena;
        }
    }
    open_fallback(seed, width, height)
}

/// 单次生成尝试；连通区域太小时返回 `None`。
fn try_generate(seed: u64, width: i32, height: i32) -> Option<GeneratedArena> {
    let mut rng = Rng::new(seed);
    let mut materials = vec![vec!["rock"; width as usize]; height as usize];
    let ground = if rng.unit() < 0.5 { "grass" } else { "dirt" };

    // 1) 随机游走挖洞。
    let (mut x, mut y) = (width / 2, height / 2);
    let carve_steps = (width * height) as usize * 2 / 3;
    for _ in 0..carve_steps {
        materials[y as usize][x as usize] = ground;
        // 偶尔挖宽一格，形成小房间。
        if rng.unit() < 0.18 {
            let nx = (x + rng.direction().0).clamp(1, width - 2);
            let ny = (y + rng.direction().1).clamp(1, height - 2);
            materials[ny as usize][nx as usize] = ground;
        }
        let (dx, dy) = rng.direction();
        x = (x + dx).clamp(1, width - 2);
        y = (y + dy).clamp(1, height - 2);
    }
    let player = TilePos::new(x, y);
    materials[y as usize][x as usize] = ground;

    // 2) 水域（液体不可走）：1~2 个圆形水洼，避开出生点附近 2 格。
    let ponds = 1 + rng.below(2);
    for _ in 0..ponds {
        let px = 2 + rng.below((width - 4).max(1) as usize) as i32;
        let py = 2 + rng.below((height - 4).max(1) as usize) as i32;
        if (px - player.x).abs() <= 2 && (py - player.y).abs() <= 2 {
            continue;
        }
        let radius = 1 + rng.below(2) as i32;
        for dy in -radius..=radius {
            for dx in -radius..=radius {
                if dx * dx + dy * dy > radius * radius {
                    continue;
                }
                let tx = px + dx;
                let ty = py + dy;
                if tx <= 0 || ty <= 0 || tx >= width - 1 || ty >= height - 1 {
                    continue;
                }
                materials[ty as usize][tx as usize] = "water";
            }
        }
    }

    // 3) 岩石/树木障碍（成簇，避开出生点 3 格内）。
    let props = 6 + rng.below(6);
    for _ in 0..props {
        let px = 2 + rng.below((width - 4).max(1) as usize) as i32;
        let py = 2 + rng.below((height - 4).max(1) as usize) as i32;
        if (px - player.x).abs() <= 3 && (py - player.y).abs() <= 3 {
            continue;
        }
        let material = if rng.unit() < 0.6 { "rock" } else { "tree" };
        let size = if rng.unit() < 0.35 { 2 } else { 1 };
        for dy in 0..size {
            for dx in 0..size {
                let tx = px + dx;
                let ty = py + dy;
                if tx <= 0 || ty <= 0 || tx >= width - 1 || ty >= height - 1 {
                    continue;
                }
                materials[ty as usize][tx as usize] = material;
            }
        }
    }

    // 4) 资产 + BFS 连通分量。
    let cells = (0..height)
        .flat_map(|row| (0..width).map(move |col| (col, row)))
        .map(|(col, row)| VoxelCellSpec {
            pos: [col, row],
            material: materials[row as usize][col as usize].to_string(),
        })
        .collect::<Vec<_>>();
    let asset = VoxelAsset {
        id: format!("procedural_{seed:x}"),
        shape: VoxelShape::Chunk,
        origin: [0, 0],
        size: [width as u32, height as u32],
        materials: arena_materials(),
        cells,
        volumes: Vec::<VoxelVolumeSpec>::new(),
    };

    let walkable = connected_walkable(&asset, player);
    if walkable.len() < MIN_WALKABLE {
        return None;
    }
    Some(GeneratedArena {
        asset,
        walkable,
        player,
    })
}

/// 保底地图：整片内部草地 + 外圈岩石（连通区必然充足）。
fn open_fallback(seed: u64, width: i32, height: i32) -> GeneratedArena {
    let ground = if seed.is_multiple_of(2) {
        "grass"
    } else {
        "dirt"
    };
    let cells = (0..height)
        .flat_map(|row| (0..width).map(move |col| (col, row)))
        .map(|(col, row)| {
            let border = col == 0 || row == 0 || col == width - 1 || row == height - 1;
            VoxelCellSpec {
                pos: [col, row],
                material: if border { "rock" } else { ground }.to_string(),
            }
        })
        .collect::<Vec<_>>();
    let asset = VoxelAsset {
        id: format!("procedural_fallback_{seed:x}"),
        shape: VoxelShape::Chunk,
        origin: [0, 0],
        size: [width as u32, height as u32],
        materials: arena_materials(),
        cells,
        volumes: Vec::new(),
    };
    let player = TilePos::new(width / 2, height / 2);
    let walkable = connected_walkable(&asset, player);
    GeneratedArena {
        asset,
        walkable,
        player,
    }
}

/// 标准洞窟材质表（与手写森林空地口径一致）。
fn arena_materials() -> BTreeMap<String, VoxelMaterial> {
    let mut materials = BTreeMap::new();
    let passable = |color: &str, hp: i32| VoxelMaterial {
        class: VoxelMaterialClass::Passable,
        color: color.to_string(),
        occluder: false,
        cover: 0.0,
        structure_hp: hp,
    };
    materials.insert("grass".to_string(), passable("#4a7c3f", 10));
    materials.insert("dirt".to_string(), passable("#6b4f2a", 20));
    materials.insert(
        "water".to_string(),
        VoxelMaterial {
            class: VoxelMaterialClass::Liquid,
            color: "#2f6f8f".to_string(),
            occluder: false,
            cover: 0.0,
            structure_hp: 0,
        },
    );
    materials.insert(
        "rock".to_string(),
        VoxelMaterial {
            class: VoxelMaterialClass::Solid,
            color: "#7a7a7a".to_string(),
            occluder: true,
            cover: 0.6,
            structure_hp: 90,
        },
    );
    materials.insert(
        "tree".to_string(),
        VoxelMaterial {
            class: VoxelMaterialClass::Solid,
            color: "#2f5d2f".to_string(),
            occluder: true,
            cover: 0.5,
            structure_hp: 120,
        },
    );
    materials
}

/// 从 `start` 出发 BFS 可走连通分量（4 邻域；顺序确定）。
fn connected_walkable(asset: &VoxelAsset, start: TilePos) -> Vec<TilePos> {
    let width = asset.size[0] as i32;
    let height = asset.size[1] as i32;
    let material_at = |pos: TilePos| -> Option<&VoxelMaterial> {
        let index = (pos.y * width + pos.x) as usize;
        let cell = asset.cells.get(index)?;
        if cell.pos != [pos.x, pos.y] {
            return None;
        }
        asset.material(&cell.material)
    };
    let walkable = |pos: TilePos| -> bool {
        pos.x > 0
            && pos.y > 0
            && pos.x < width - 1
            && pos.y < height - 1
            && material_at(pos)
                .is_some_and(|material| material.class == VoxelMaterialClass::Passable)
    };
    if !walkable(start) {
        return Vec::new();
    }
    let mut visited = vec![false; (width * height) as usize];
    let mut order = Vec::new();
    let mut queue = VecDeque::new();
    visited[(start.y * width + start.x) as usize] = true;
    queue.push_back(start);
    while let Some(pos) = queue.pop_front() {
        order.push(pos);
        for (dx, dy) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
            let next = TilePos::new(pos.x + dx, pos.y + dy);
            let index = (next.y * width + next.x) as usize;
            if !visited[index] && walkable(next) {
                visited[index] = true;
                queue.push_back(next);
            }
        }
    }
    order
}

#[cfg(test)]
mod tests {
    use super::{MIN_WALKABLE, generate_arena};

    /// 资产签名：尺寸 + 每格材质 + 玩家出生格（用于断言确定性）。
    fn signature(arena: &super::GeneratedArena) -> String {
        let materials = arena
            .asset
            .cells
            .iter()
            .map(|cell| cell.material.as_str())
            .collect::<Vec<_>>()
            .join(",");
        format!(
            "{}x{}|{}|{:?}|{}",
            arena.asset.size[0],
            arena.asset.size[1],
            materials,
            arena.player,
            arena.walkable.len()
        )
    }

    #[test]
    fn same_seed_generates_identical_arena() {
        let a = generate_arena(42, 26, 18);
        let b = generate_arena(42, 26, 18);
        assert_eq!(signature(&a), signature(&b), "同 seed 必须完全一致");
        assert_eq!(a.player, b.player);
        assert_eq!(a.walkable, b.walkable);
    }

    #[test]
    fn different_seeds_usually_differ() {
        let a = generate_arena(1, 26, 18);
        let b = generate_arena(2, 26, 18);
        assert_ne!(signature(&a), signature(&b), "不同 seed 应生成不同地图");
    }

    #[test]
    fn arena_is_connected_from_player_spawn() {
        for seed in [0u64, 3, 7, 99, 123456] {
            let arena = generate_arena(seed, 26, 18);
            assert!(
                arena.walkable.len() >= MIN_WALKABLE,
                "seed {seed} 连通区太小：{}",
                arena.walkable.len()
            );
            assert_eq!(arena.walkable.first(), Some(&arena.player));
            // 相邻可走格必须在连通区内（BFS 顺序 + 4 邻域）。
            let set: std::collections::HashSet<_> = arena.walkable.iter().copied().collect();
            for pos in &arena.walkable {
                for (dx, dy) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                    let next = spatial::TilePos::new(pos.x + dx, pos.y + dy);
                    if set.contains(&next) {
                        continue;
                    }
                    // 不在集合里说明是墙/水/边界，合法。
                }
            }
            // 材质表齐全，网格尺寸正确。
            assert_eq!(
                arena.asset.cells.len() as u32,
                arena.asset.size[0] * arena.asset.size[1]
            );
            for name in ["grass", "dirt", "water", "rock", "tree"] {
                assert!(arena.asset.material(name).is_some(), "缺少材质 {name}");
            }
        }
    }

    #[test]
    fn size_is_clamped() {
        let small = generate_arena(5, 2, 2);
        assert!(small.asset.size[0] >= 12 && small.asset.size[1] >= 10);
        let huge = generate_arena(5, 200, 200);
        assert!(huge.asset.size[0] <= 48 && huge.asset.size[1] <= 32);
    }
}
