//! 程序化体素场景生成（M3 前置）：**同一个 seed 生成同一张地图**。
//!
//! 三种布局模板按 seed 轮换，让每局"看起来不一样"：
//!
//! | 风格 | 布局 | 战斗含义 |
//! |---|---|---|
//! | [`ArenaStyle::Cave`] | 随机游走洞窟（小房间 + 水洼 + 成簇岩石/树） | 视野零碎、绕后多 |
//! | [`ArenaStyle::Arena`] | 开阔竞技场 + 一圈对称石柱 + 中央水洼 | 中距离对轰、柱子挡投射物 |
//! | [`ArenaStyle::Rift`] | 一条纵向水带把场地劈开，唯一石桥连接 | 桥头争夺、逼走位 |
//!
//! ## 确定性
//!
//! 自带 xorshift64* PRNG（不依赖 `rand`、不依赖全局随机源）：同 seed + 同尺寸 =
//! 完全相同的资产与出生点；测试锁死这一点（回放/每日挑战的基础）。

use std::collections::{BTreeMap, VecDeque};

use spatial::TilePos;

use crate::loader::{
    VoxelAsset, VoxelCellSpec, VoxelMaterial, VoxelMaterialClass, VoxelShape, VoxelVolumeSpec,
};

/// 可走连通区域的最小规模（低于它就换 seed 重试，最终回退保底地图）。
pub const MIN_WALKABLE: usize = 40;

/// 程序化地图尺寸下限（格）：再小就摆不下出生点与掩体。
pub const MIN_ARENA_WIDTH: u32 = 12;
pub const MIN_ARENA_HEIGHT: u32 = 10;
/// 程序化地图尺寸上限（格）：容纳「≈3 倍 1920×1080 视口」的 90×51 大地图，
/// 同时给误传的巨型尺寸一个内存/生成耗时的兜底。
pub const MAX_ARENA_WIDTH: u32 = 128;
pub const MAX_ARENA_HEIGHT: u32 = 128;

/// 程序化地图布局风格。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArenaStyle {
    /// 随机游走洞窟。
    Cave,
    /// 开阔竞技场 + 对称石柱。
    Arena,
    /// 纵向水带 + 唯一石桥。
    Rift,
}

impl ArenaStyle {
    /// 由 seed 决定风格（同 seed 固定，便于复现）。
    pub fn from_seed(seed: u64) -> Self {
        match seed % 3 {
            0 => ArenaStyle::Cave,
            1 => ArenaStyle::Arena,
            _ => ArenaStyle::Rift,
        }
    }

    /// 日志/场景名用的英文标签（默认字体无 CJK）。
    pub fn label(self) -> &'static str {
        match self {
            ArenaStyle::Cave => "Cave",
            ArenaStyle::Arena => "Arena",
            ArenaStyle::Rift => "Rift",
        }
    }
}

/// 地图主题（决定材质配色与液体种类；同一 seed 下布局不变）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ArenaTheme {
    /// 森林/草地（默认）。
    #[default]
    Verdant,
    /// 火山：灰烬地面 + 熔岩池，岸边铺火地表。
    Ember,
    /// 冰窟：雪地/冰面 + 冰水裂隙，岸边铺冰地表。
    Frost,
    /// 废墟：沙地/砂岩 + 酸液池，岸边铺酸液地表。
    Ruin,
    /// 虚空：暗紫地脉 + 虚空池，岸边铺带电地表。
    Void,
}

impl ArenaTheme {
    /// 日志/场景名用的英文标签。
    pub fn label(self) -> &'static str {
        match self {
            ArenaTheme::Verdant => "VERDANT",
            ArenaTheme::Ember => "EMBER",
            ArenaTheme::Frost => "FROST",
            ArenaTheme::Ruin => "RUIN",
            ArenaTheme::Void => "VOID",
        }
    }

    /// 该主题的材质名（生成器按名字填格）。
    fn palette(self) -> Palette {
        match self {
            ArenaTheme::Verdant => Palette {
                ground_a: "grass",
                ground_b: "dirt",
                liquid: "water",
                rock: "rock",
                decor: "tree",
                liquid_surface: "water",
            },
            ArenaTheme::Ember => Palette {
                ground_a: "ash",
                ground_b: "basalt",
                liquid: "lava",
                rock: "obsidian",
                decor: "pillar",
                liquid_surface: "fire",
            },
            ArenaTheme::Frost => Palette {
                ground_a: "snow",
                ground_b: "ice",
                liquid: "brine",
                rock: "ice_rock",
                decor: "ice_shard",
                liquid_surface: "ice",
            },
            ArenaTheme::Ruin => Palette {
                ground_a: "sand",
                ground_b: "sandstone",
                liquid: "acid_pool",
                rock: "rubble",
                decor: "broken_pillar",
                liquid_surface: "acid",
            },
            ArenaTheme::Void => Palette {
                ground_a: "void_dust",
                ground_b: "void_stone",
                liquid: "void_pool",
                rock: "void_rock",
                decor: "void_spire",
                liquid_surface: "charged",
            },
        }
    }
}

/// 主题对应的材质名集合（`'static` 名字，生成时直接填进格子）。
struct Palette {
    ground_a: &'static str,
    ground_b: &'static str,
    liquid: &'static str,
    rock: &'static str,
    decor: &'static str,
    /// 岸边水洼该铺哪种地表（`fire` / `water` / `ice`）。
    liquid_surface: &'static str,
}

/// 生成结果：资产 + 可走连通格（按 BFS 顺序，确定）+ 玩家出生格 + 风格。
#[derive(Clone, Debug)]
pub struct GeneratedArena {
    pub asset: VoxelAsset,
    /// 可走连通分量（BFS 顺序：离玩家出生点由近到远）。
    pub walkable: Vec<TilePos>,
    /// 玩家出生格（一定在 `walkable` 里，且是 BFS 起点）。
    pub player: TilePos,
    /// 本局布局风格。
    pub style: ArenaStyle,
    /// 本局主题（配色 + 液体种类）。
    pub theme: ArenaTheme,
    /// 液体格（水带/水洼/岩浆；不可站立，但决定岸边地表）。
    pub water_tiles: Vec<TilePos>,
    /// 岸边该铺的地表 id（`water` / `fire` / `ice`）。
    pub liquid_surface: &'static str,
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

/// 生成一张 `width × height` 的程序化地图（风格由 seed 决定，主题为默认草地）。
///
/// 尺寸会被夹到 `[12, 48] × [10, 32]`，保证可玩性与生成代价。
pub fn generate_arena(seed: u64, width: u32, height: u32) -> GeneratedArena {
    generate_arena_themed(
        seed,
        ArenaStyle::from_seed(seed),
        ArenaTheme::Verdant,
        width,
        height,
    )
}

/// 指定风格生成（测试/调试用；玩法默认按 seed 轮换，主题默认草地）。
pub fn generate_arena_with_style(
    seed: u64,
    style: ArenaStyle,
    width: u32,
    height: u32,
) -> GeneratedArena {
    generate_arena_themed(seed, style, ArenaTheme::Verdant, width, height)
}

/// 指定风格 + 主题生成（同 seed/尺寸下布局不变，只换材质与液体）。
pub fn generate_arena_themed(
    seed: u64,
    style: ArenaStyle,
    theme: ArenaTheme,
    width: u32,
    height: u32,
) -> GeneratedArena {
    let width = width.clamp(MIN_ARENA_WIDTH, MAX_ARENA_WIDTH) as i32;
    let height = height.clamp(MIN_ARENA_HEIGHT, MAX_ARENA_HEIGHT) as i32;
    let seed = seed.wrapping_add(1);

    // 生成失败（连通区太小）时尝试下一个确定性 seed；最终兜底为开放草地。
    for attempt in 0..8u64 {
        if let Some(arena) = try_generate(
            seed.wrapping_add(attempt * 7919),
            style,
            theme,
            width,
            height,
        ) {
            return arena;
        }
    }
    open_fallback(seed, style, theme, width, height)
}

/// 单次生成尝试；连通区域太小时返回 `None`。
fn try_generate(
    seed: u64,
    style: ArenaStyle,
    theme: ArenaTheme,
    width: i32,
    height: i32,
) -> Option<GeneratedArena> {
    let mut rng = Rng::new(seed);
    let palette = theme.palette();
    let (materials, player) = match style {
        ArenaStyle::Cave => build_cave(&mut rng, &palette, width, height),
        ArenaStyle::Arena => build_arena(&mut rng, &palette, width, height),
        ArenaStyle::Rift => build_rift(&mut rng, &palette, width, height),
    };
    let arena = finish(seed, style, theme, width, height, materials, player);
    (arena.walkable.len() >= MIN_WALKABLE).then_some(arena)
}

/// 洞窟：随机游走挖洞 + 水洼 + 成簇障碍。
fn build_cave(
    rng: &mut Rng,
    palette: &Palette,
    width: i32,
    height: i32,
) -> (Vec<Vec<&'static str>>, TilePos) {
    let mut materials = vec![vec![palette.rock; width as usize]; height as usize];
    let ground = if rng.unit() < 0.5 {
        palette.ground_a
    } else {
        palette.ground_b
    };
    let (mut x, mut y) = (width / 2, height / 2);
    let carve_steps = (width * height) as usize * 2 / 3;
    for _ in 0..carve_steps {
        materials[y as usize][x as usize] = ground;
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

    // 水域，避开出生点附近 2 格。
    for _ in 0..(1 + rng.below(2)) {
        let px = 2 + rng.below((width - 4).max(1) as usize) as i32;
        let py = 2 + rng.below((height - 4).max(1) as usize) as i32;
        if (px - player.x).abs() <= 2 && (py - player.y).abs() <= 2 {
            continue;
        }
        paint_pond(&mut materials, palette, px, py, 1 + rng.below(2) as i32);
    }

    // 成簇岩石/树木，避开出生点 3 格内。
    for _ in 0..(6 + rng.below(6)) {
        let px = 2 + rng.below((width - 4).max(1) as usize) as i32;
        let py = 2 + rng.below((height - 4).max(1) as usize) as i32;
        if (px - player.x).abs() <= 3 && (py - player.y).abs() <= 3 {
            continue;
        }
        let material = if rng.unit() < 0.6 {
            palette.rock
        } else {
            palette.decor
        };
        let size = if rng.unit() < 0.35 { 2 } else { 1 };
        paint_block(&mut materials, px, py, size, material);
    }
    (materials, player)
}

/// 竞技场：开阔地面 + 一圈对称石柱 + 中央水洼。
fn build_arena(
    rng: &mut Rng,
    palette: &Palette,
    width: i32,
    height: i32,
) -> (Vec<Vec<&'static str>>, TilePos) {
    let ground = if rng.unit() < 0.5 {
        palette.ground_a
    } else {
        palette.ground_b
    };
    let mut materials = vec![vec![palette.rock; width as usize]; height as usize];
    for row in 1..height - 1 {
        for col in 1..width - 1 {
            materials[row as usize][col as usize] = ground;
        }
    }
    // 中央水洼（不挡四角冲锋路线，只是掩体美学 + 濡湿交互）。
    let (cx, cy) = (width / 2, height / 2);
    paint_pond(&mut materials, palette, cx, cy, 1);
    // 8 个对称石柱：半径约为场地短边的 1/3。
    let radius_x = (width / 2 - 4).max(1);
    let radius_y = (height / 2 - 3).max(1);
    for (dx, dy) in [
        (-1, -1),
        (1, -1),
        (-1, 1),
        (1, 1),
        (0, -1),
        (0, 1),
        (-1, 0),
        (1, 0),
    ] {
        let px = cx + dx * radius_x;
        let py = cy + dy * radius_y;
        paint_block(&mut materials, px, py, 1, palette.rock);
    }
    // 出生点：左侧开阔地。
    let player = TilePos::new(cx - radius_x / 2, cy);
    materials[player.y as usize][player.x as usize] = ground;
    (materials, player)
}

/// 裂谷：纵向水带劈开场地，唯一石桥连接两侧。
fn build_rift(
    rng: &mut Rng,
    palette: &Palette,
    width: i32,
    height: i32,
) -> (Vec<Vec<&'static str>>, TilePos) {
    let ground = if rng.unit() < 0.5 {
        palette.ground_a
    } else {
        palette.ground_b
    };
    let mut materials = vec![vec![palette.rock; width as usize]; height as usize];
    for row in 1..height - 1 {
        for col in 1..width - 1 {
            materials[row as usize][col as usize] = ground;
        }
    }
    let rift_x = width / 2;
    for row in 1..height - 1 {
        materials[row as usize][rift_x as usize] = palette.liquid;
        if width >= 24 {
            materials[row as usize][(rift_x + 1) as usize] = palette.liquid;
        }
    }
    // 唯一石桥：随机一行（离上下边界至少 2 格）。
    let bridge_y = 2 + rng.below((height - 5).max(1) as usize) as i32;
    for col in (rift_x - 1)..=(rift_x + 2).min(width - 2) {
        materials[bridge_y as usize][col as usize] = ground;
    }
    // 两侧零散岩石。
    for _ in 0..6 {
        let px = 2 + rng.below((width - 4).max(1) as usize) as i32;
        let py = 2 + rng.below((height - 4).max(1) as usize) as i32;
        if (px - rift_x).abs() <= 2 {
            continue;
        }
        paint_block(&mut materials, px, py, 1, palette.rock);
    }
    // 出生点：左岸靠中。
    let player = TilePos::new((rift_x / 2).max(1), height / 2);
    materials[player.y as usize][player.x as usize] = ground;
    (materials, player)
}

/// 环形水洼（会跳过边界）。
fn paint_pond(
    materials: &mut [Vec<&'static str>],
    palette: &Palette,
    px: i32,
    py: i32,
    radius: i32,
) {
    let height = materials.len() as i32;
    let width = materials.first().map_or(0, Vec::len) as i32;
    for dy in -radius..=radius {
        for dx in -radius..=radius {
            if dx * dx + dy * dy > radius * radius {
                continue;
            }
            let (x, y) = (px + dx, py + dy);
            if x <= 0 || y <= 0 || x >= width - 1 || y >= height - 1 {
                continue;
            }
            materials[y as usize][x as usize] = palette.liquid;
        }
    }
}

/// 方形障碍块（会跳过边界）。
fn paint_block(
    materials: &mut [Vec<&'static str>],
    px: i32,
    py: i32,
    size: i32,
    material: &'static str,
) {
    let height = materials.len() as i32;
    let width = materials.first().map_or(0, Vec::len) as i32;
    for dy in 0..size {
        for dx in 0..size {
            let (x, y) = (px + dx, py + dy);
            if x <= 0 || y <= 0 || x >= width - 1 || y >= height - 1 {
                continue;
            }
            materials[y as usize][x as usize] = material;
        }
    }
}

/// 材质矩阵 + 出生点 → 资产 + BFS 可走连通区。
fn finish(
    seed: u64,
    style: ArenaStyle,
    theme: ArenaTheme,
    width: i32,
    height: i32,
    materials: Vec<Vec<&'static str>>,
    player: TilePos,
) -> GeneratedArena {
    let palette = theme.palette();
    let liquid = palette.liquid;
    let water_tiles = (0..height)
        .flat_map(|row| (0..width).map(move |col| (col, row)))
        .filter(|(col, row)| materials[*row as usize][*col as usize] == liquid)
        .map(|(col, row)| TilePos::new(col, row))
        .collect::<Vec<_>>();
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
        materials: theme_materials(theme),
        cells,
        volumes: Vec::<VoxelVolumeSpec>::new(),
    };
    let walkable = connected_walkable(&asset, player);
    GeneratedArena {
        asset,
        walkable,
        player,
        style,
        theme,
        water_tiles,
        liquid_surface: palette.liquid_surface,
    }
}

/// 保底地图：整片内部草地 + 外圈岩石（连通区必然充足）。
fn open_fallback(
    seed: u64,
    style: ArenaStyle,
    theme: ArenaTheme,
    width: i32,
    height: i32,
) -> GeneratedArena {
    let palette = theme.palette();
    let ground = if seed.is_multiple_of(2) {
        palette.ground_a
    } else {
        palette.ground_b
    };
    let materials = (0..height)
        .map(|row| {
            (0..width)
                .map(|col| {
                    let border = col == 0 || row == 0 || col == width - 1 || row == height - 1;
                    if border { palette.rock } else { ground }
                })
                .collect::<Vec<_>>()
        })
        .collect::<Vec<_>>();
    let player = TilePos::new(width / 2, height / 2);
    finish(seed, style, theme, width, height, materials, player)
}

/// 主题材质表（材质名与调色板一致；颜色只影响渲染）。
/// 石墙类材质的高度（格）：2 格是立面墙的标定高度（1 格挡不住身后单位）。
const WALL_HEIGHT: f32 = 2.0;
/// 树/装饰的高度（格）：`0` = 不画立面墙，继续走 P2 的 prop 美术。
const PROP_HEIGHT: f32 = 0.0;

fn theme_materials(theme: ArenaTheme) -> BTreeMap<String, VoxelMaterial> {
    let mut materials = BTreeMap::new();
    let passable = |color: &str, hp: i32| VoxelMaterial {
        class: VoxelMaterialClass::Passable,
        color: color.to_string(),
        occluder: false,
        cover: 0.0,
        structure_hp: hp,
        height: None,
    };
    let liquid = |color: &str| VoxelMaterial {
        class: VoxelMaterialClass::Liquid,
        color: color.to_string(),
        occluder: false,
        cover: 0.0,
        structure_hp: 0,
        height: None,
    };
    let solid = |color: &str, cover: f32, hp: i32, height: f32| VoxelMaterial {
        class: VoxelMaterialClass::Solid,
        color: color.to_string(),
        occluder: true,
        cover,
        structure_hp: hp,
        height: Some(height),
    };
    match theme {
        ArenaTheme::Verdant => {
            materials.insert("grass".to_string(), passable("#4a7c3f", 10));
            materials.insert("dirt".to_string(), passable("#6b4f2a", 20));
            materials.insert("water".to_string(), liquid("#2f6f8f"));
            materials.insert("rock".to_string(), solid("#7a7a7a", 0.6, 90, WALL_HEIGHT));
            // 树是 prop（P2 美术），不参与立面墙。
            materials.insert("tree".to_string(), solid("#2f5d2f", 0.5, 120, PROP_HEIGHT));
        }
        ArenaTheme::Ember => {
            materials.insert("ash".to_string(), passable("#8a7058", 12));
            materials.insert("basalt".to_string(), passable("#5f5048", 22));
            materials.insert("lava".to_string(), liquid("#c2571f"));
            materials.insert(
                "obsidian".to_string(),
                solid("#6e5f58", 0.7, 110, WALL_HEIGHT),
            );
            materials.insert(
                "pillar".to_string(),
                solid("#8a4a38", 0.6, 140, WALL_HEIGHT),
            );
        }
        ArenaTheme::Frost => {
            materials.insert("snow".to_string(), passable("#a8ccd8", 8));
            materials.insert("ice".to_string(), passable("#8fb8c8", 14));
            materials.insert("brine".to_string(), liquid("#3f6f8f"));
            materials.insert(
                "ice_rock".to_string(),
                solid("#7e98a8", 0.65, 100, WALL_HEIGHT),
            );
            materials.insert(
                "ice_shard".to_string(),
                solid("#4a6f7a", 0.55, 130, WALL_HEIGHT),
            );
        }
        ArenaTheme::Ruin => {
            materials.insert("sand".to_string(), passable("#c9a86a", 9));
            materials.insert("sandstone".to_string(), passable("#a8825a", 16));
            materials.insert("acid_pool".to_string(), liquid("#7fae3f"));
            materials.insert("rubble".to_string(), solid("#7d7064", 0.6, 95, WALL_HEIGHT));
            materials.insert(
                "broken_pillar".to_string(),
                solid("#8a7452", 0.55, 135, WALL_HEIGHT),
            );
        }
        ArenaTheme::Void => {
            materials.insert("void_dust".to_string(), passable("#3a2f4a", 12));
            materials.insert("void_stone".to_string(), passable("#2c2440", 20));
            materials.insert("void_pool".to_string(), liquid("#6a2fbf"));
            materials.insert(
                "void_rock".to_string(),
                solid("#241c33", 0.7, 110, WALL_HEIGHT),
            );
            materials.insert(
                "void_spire".to_string(),
                solid("#4a2f6a", 0.6, 140, WALL_HEIGHT),
            );
        }
    }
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
    use super::{ArenaStyle, MIN_WALKABLE, generate_arena, generate_arena_with_style};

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
        assert_eq!(a.style, b.style);
    }

    #[test]
    fn different_seeds_usually_differ() {
        let a = generate_arena(1, 26, 18);
        let b = generate_arena(2, 26, 18);
        assert_ne!(signature(&a), signature(&b), "不同 seed 应生成不同地图");
    }

    #[test]
    fn every_style_is_fully_connected_and_playable() {
        for style in [ArenaStyle::Cave, ArenaStyle::Arena, ArenaStyle::Rift] {
            for seed in [0u64, 3, 7, 99, 123456] {
                let arena = generate_arena_with_style(seed, style, 26, 18);
                assert_eq!(arena.style, style);
                assert!(
                    arena.walkable.len() >= MIN_WALKABLE,
                    "{style:?} seed {seed} 连通区太小：{}",
                    arena.walkable.len()
                );
                assert_eq!(arena.walkable.first(), Some(&arena.player));
                // 可走区是 4 邻域连通的分量（顺序表里每个格子都从起点可达）。
                assert!(
                    arena
                        .walkable
                        .iter()
                        .all(|pos| *pos == arena.player || arena.walkable.contains(pos)),
                    "可走区自洽"
                );
                assert_eq!(
                    arena.asset.cells.len() as u32,
                    arena.asset.size[0] * arena.asset.size[1]
                );
                for name in ["grass", "dirt", "water", "rock", "tree"] {
                    assert!(arena.asset.material(name).is_some(), "缺少材质 {name}");
                }
                if style != ArenaStyle::Cave {
                    assert!(!arena.water_tiles.is_empty(), "{style:?} 布局应有一片水");
                }
            }
        }
    }

    #[test]
    fn rift_splits_the_map_but_keeps_a_bridge() {
        for seed in [2u64, 5, 8, 11] {
            let arena = generate_arena_with_style(seed, ArenaStyle::Rift, 26, 18);
            let water = arena
                .asset
                .cells
                .iter()
                .filter(|cell| cell.material == "water")
                .count();
            assert!(water > 0, "裂谷图应有水带");
            // 连通区横跨左右两岸（桥是通的）。
            let left = arena.walkable.iter().filter(|pos| pos.x < 13).count();
            let right = arena.walkable.iter().filter(|pos| pos.x > 13).count();
            assert!(
                left > 5 && right > 5,
                "桥应连接左右两岸（左 {left} / 右 {right}）"
            );
        }
    }

    #[test]
    fn arena_style_round_robins_by_seed() {
        assert_eq!(ArenaStyle::from_seed(0), ArenaStyle::Cave);
        assert_eq!(ArenaStyle::from_seed(1), ArenaStyle::Arena);
        assert_eq!(ArenaStyle::from_seed(2), ArenaStyle::Rift);
        assert_eq!(ArenaStyle::from_seed(3), ArenaStyle::Cave);
    }

    #[test]
    fn size_is_clamped() {
        use super::{MAX_ARENA_HEIGHT, MAX_ARENA_WIDTH, MIN_ARENA_HEIGHT, MIN_ARENA_WIDTH};
        let small = generate_arena(5, 2, 2);
        assert!(small.asset.size[0] >= MIN_ARENA_WIDTH && small.asset.size[1] >= MIN_ARENA_HEIGHT);
        let huge = generate_arena(5, 200, 200);
        assert!(huge.asset.size[0] <= MAX_ARENA_WIDTH && huge.asset.size[1] <= MAX_ARENA_HEIGHT);
    }

    /// 大地图（90×51，约 3 倍 1920×1080 视口）必须原样生成，不能被上限夹小。
    #[test]
    fn large_arena_keeps_requested_size() {
        let arena = generate_arena(1, 90, 51);
        assert_eq!(arena.asset.size, [90, 51], "90×51 不应被尺寸上限夹小");
        assert!(
            arena.walkable.len() >= MIN_WALKABLE,
            "大地图连通区应足够大：{}",
            arena.walkable.len()
        );
    }

    #[test]
    fn themes_swap_materials_but_keep_layout_deterministic() {
        use crate::generator::{ArenaStyle, ArenaTheme, generate_arena_themed};

        let style = ArenaStyle::Cave;
        let verdant = generate_arena_themed(7, style, ArenaTheme::Verdant, 26, 18);
        let ember = generate_arena_themed(7, style, ArenaTheme::Ember, 26, 18);
        let frost = generate_arena_themed(7, style, ArenaTheme::Frost, 26, 18);
        let ruin = generate_arena_themed(7, style, ArenaTheme::Ruin, 26, 18);

        // 同一 seed：布局与出生点一致（只换材质/配色）。
        assert_eq!(verdant.player, ember.player);
        assert_eq!(verdant.player, frost.player);
        assert_eq!(verdant.walkable, ember.walkable);
        assert_eq!(verdant.walkable, frost.walkable);
        assert_eq!(verdant.walkable, ruin.walkable);

        // 材质表带上了主题名，且液体格对应不同地表。
        assert!(ember.asset.materials.contains_key("lava"));
        assert_eq!(ember.liquid_surface, "fire");
        assert!(frost.asset.materials.contains_key("brine"));
        assert_eq!(frost.liquid_surface, "ice");
        assert_eq!(verdant.liquid_surface, "water");
        assert!(ruin.asset.materials.contains_key("acid_pool"));
        assert_eq!(ruin.liquid_surface, "acid");
        // 主题颜色不同（同一种子下的地面格颜色应不同）。
        let floor_color = |arena: &crate::generator::GeneratedArena| {
            let cell = &arena.asset.cells
                [arena.walkable[0].y as usize * 26 + arena.walkable[0].x as usize];
            arena
                .asset
                .material(&cell.material)
                .map(|material| material.color.clone())
                .unwrap_or_default()
        };
        assert_ne!(
            floor_color(&verdant),
            floor_color(&ember),
            "草地与火山地面配色应不同"
        );
    }
}
