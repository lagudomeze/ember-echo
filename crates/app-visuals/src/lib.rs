//! 程序化占位美术 + PixelForge 真素材句柄：纹理生成与调色板（零二进制依赖的兜底）。
//!
//! **素材优先级（M1.1 / M1.2）**：
//! 1. `data/characters/3wizard/*.png` 的 **HD 8 方向角色**（Idle / Walk / CastSpell，
//!    128px 帧、15×8；目前玩家用：待机/行走/施法三态 + 八方向；占位图集来自合并的
//!    `test-iso-map` 分支）；
//! 2. `data/visuals/animations/<unit>/sheet.png` 的**待机动画**（4 个单位，sprite sheet
//!    + `TextureAtlasLayout` 逐帧播放；数据表见 [`IdleAnim`] / [`UnitLook::idle_anim`]）；
//! 2. `data/visuals/**/*.png` 的静态真素材（PixelForge 生成，`manifest.json` 记录参数）；
//! 3. 真素材缺失/未加载时，回退本文件**程序化生成**的 16×16 像素纹理（零外部依赖，保证能跑）。
//!
//! - [`VisualAssets`]：`Resource`，同时持有待机动画 sheet/图集、真素材句柄（`art_*`）与程序化兜底句柄；
//! - 纹理生成是**纯函数**（[`unit_image`] / [`material_image`] / …），可在无窗口单测里断言；
//! - 地面材质纹理的颜色来自 `VoxelAsset.materials[].color`（hex 字符串），
//!   噪点/抖动由格坐标 hash 决定（**确定性**，同格永远同纹理，禁止真随机）；
//! - 换真素材时只改本文件 + `render.rs`/`hud.rs` 的映射（`UnitLook`/`MaterialLook` → 纹理），
//!   不碰 content 与玩法。
//!
//! ## 与美术规则的对应（`docs/design/M1-可玩切片-v1.md` §2）
//!
//! | 素材 | 生成规则 |
//! |---|---|
//! | 地面 | 基色 + 确定性噪点；草/干草 + 草叶短竖线；水 + 两条浅色波纹 |
//! | 树 | 树干短矩形 + 2 层深绿圆冠（灰阶纹理 + Sprite 颜色 tint） |
//! | 岩石 | 灰色不规则椭圆（灰阶纹理 + tint） |
//! | 单位 | 16×16 剪影，玩家金/蓝、狼灰、哥布林绿、盾卫铁灰、木桩棕/稻草 |
//! | 投射物 | 8×8 感觉的橙黄火球（16×16 画布内画 8×8 圆 + 火星） |
//! | 命中 | 短暂扩散圆环（白色环 + tint/alpha 动画由 render 驱动） |
//!
//! 中文显示风险：Bevy 0.20 默认字体是 `FiraMono-subset.ttf`（ASCII 子集），
//! 数据里的中文技能名/日志在窗口里可能显示为空白/方块（不会 panic）。HUD 因此
//! 优先显示 ASCII id（见 `hud.rs` 的 `safe_label`）。

use std::collections::HashMap;

use bevy::asset::RenderAssetUsages;
use bevy::image::Image;
use bevy::prelude::*;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};

/// 程序化纹理性状：16×16 RGBA。
pub const TEX: u32 = 16;

// ---------------------------------------------------------------------------
// 语义映射（app 本地；M2 换 visual 领域 loader 时只换这一层）
// ---------------------------------------------------------------------------

/// 单位外观种类（app 本地；由玩法在 spawn 时挂上，渲染层据此选纹理）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum UnitLook {
    Player,
    Wolf,
    GoblinArcher,
    ShieldGuard,
    TrainingDummy,
    /// 骑士外观：HD 8 方向角色（smallscaleint 角色包的骑士子集）。
    PlayerKnight,
    /// Spell of Mastery 的石魔像（Boss 立绘/待机动画）。
    SpellGolem,
    /// Spell of Mastery 的炎魔（Boss 立绘/待机动画）。
    SpellIfrit,
    /// Spell of Mastery 的怨灵（Boss 立绘/待机动画）。
    SpellWraith,
}

impl UnitLook {
    /// 外观总数（`VisualAssets` 的定长数组用它，新增变体时只改这里）。
    pub const COUNT: usize = 9;

    /// 全部外观（生成纹理/单测用）。
    pub const ALL: [UnitLook; Self::COUNT] = [
        UnitLook::Player,
        UnitLook::Wolf,
        UnitLook::GoblinArcher,
        UnitLook::ShieldGuard,
        UnitLook::TrainingDummy,
        UnitLook::PlayerKnight,
        UnitLook::SpellGolem,
        UnitLook::SpellIfrit,
        UnitLook::SpellWraith,
    ];

    /// 数组下标。
    pub const fn index(self) -> usize {
        match self {
            UnitLook::Player => 0,
            UnitLook::Wolf => 1,
            UnitLook::GoblinArcher => 2,
            UnitLook::ShieldGuard => 3,
            UnitLook::TrainingDummy => 4,
            UnitLook::PlayerKnight => 5,
            UnitLook::SpellGolem => 6,
            UnitLook::SpellIfrit => 7,
            UnitLook::SpellWraith => 8,
        }
    }
}

/// 标记组件：告诉渲染层"这个实体该画成什么"。
#[derive(Component, Debug, Clone, Copy)]
pub struct RenderUnit(pub UnitLook);

// ---------------------------------------------------------------------------
// 外部像素素材（PixelForge）路径
//
// AssetPlugin 的资产根 = 仓库 `data/`，所以加载路径 = `visuals/...`。
// 素材清单/生成参数见 `data/visuals/manifest.json`（只读，app 不解析）。
// 任何素材缺失/加载失败都回退本文件的程序化纹理（见 render/hud 的 `images.get` 判断）。
// ---------------------------------------------------------------------------

/// 单位立绘路径（按 [`UnitLook::index`] 索引）。
pub const UNIT_ART_PATHS: [&str; UnitLook::COUNT] = [
    "visuals/units/player_pyromancer.png",
    "visuals/units/wolf.png",
    "visuals/units/goblin_archer.png",
    "visuals/units/shield_guard.png",
    "visuals/units/training_dummy.png",
    // 骑士/Spell 怪物没有 PixelForge 立绘：由素材首帧裁切得到（见 data/ASSETS.md）。
    "visuals/units/player_knight.png",
    "visuals/units/spell_golem.png",
    "visuals/units/spell_ifrit.png",
    "visuals/units/spell_wraith.png",
];

/// 正交地形图集的美术单元：32×32 正方形（2× 整数放大 = 64 世界像素）。
///
/// P2 先用程序化占位，P5 换 0x72/Kenney CC0。
pub const ORTHO_TILE_ART: UVec2 = UVec2::new(32, 32);
pub const ORTHO_COLUMNS: u32 = 8;
pub const ORTHO_ROWS: u32 = 4;
/// 正交图集图块总数（8×4）。
pub const ORTHO_TILE_COUNT: u32 = ORTHO_COLUMNS * ORTHO_ROWS;

/// 1 美术像素 = 几世界像素（正交下统一 2×，D34 §5；墙高换算也用它）。
pub const PIXELS_PER_ART: f32 = 2.0;

/// 墙顶面美术高度（8 美术像素 = 16 世界像素）。
///
/// 墙贴图 = 顶面（本常量）+ 立面/墙身；总美术高度 = `墙高(格) × 32`，
/// 因此 1 格墙 = 32 美术 = 64 世界像素，2 格墙 = 64 美术 = 128 世界像素。
pub const WALL_CAP_ART: u32 = 8;

/// 正交图集图块 id（图集下标）。
///
/// 规划层（`app-render::terrain_ortho::plan_terrain`）只做"材质名 → 这里的 id"，
/// 具体画法归本 crate；不在规划层 `match` 体素领域 enum。
pub mod ortho_tiles {
    /// 泥土/石地：4 个确定性变体。
    pub const DIRT: [u32; 4] = [0, 1, 2, 3];
    /// 草地：4 个变体。
    pub const GRASS: [u32; 4] = [4, 5, 6, 7];
    /// 干草：4 个变体。
    pub const DRY_GRASS: [u32; 4] = [8, 9, 10, 11];
    /// 浅水/平面水：4 个变体。
    pub const WATER_SHALLOW: [u32; 4] = [12, 13, 14, 15];
    /// 深水：4 个变体。
    pub const WATER_DEEP: [u32; 4] = [16, 17, 18, 19];
    /// 定向岸线：陆地分别在 N / E / S / W / NW / ES / SW / EN。
    pub const SHORE_N: u32 = 20;
    pub const SHORE_E: u32 = 21;
    pub const SHORE_S: u32 = 22;
    pub const SHORE_W: u32 = 23;
    pub const SHORE_NW: u32 = 24;
    pub const SHORE_ES: u32 = 25;
    pub const SHORE_SW: u32 = 26;
    pub const SHORE_EN: u32 = 27;
    /// 四面都是陆地（水坑）。
    pub const SHORE_RING: u32 = 28;
    /// 岩石（真素材缺失时的兜底）。
    pub const ROCK: u32 = 29;
    /// 未知固体/装饰：中性色块。
    pub const BLOCK: u32 = 30;
    /// 备用槽（保持 8×4 网格完整，不参与映射）。
    pub const SPARE: u32 = 31;
}

/// 装饰物：树。
pub const TREE_ART_PATH: &str = "visuals/props/tree.png";
/// 装饰物：岩石。
pub const ROCK_ART_PATH: &str = "visuals/props/rock.png";
/// 特效：火球。
pub const FIREBALL_ART_PATH: &str = "visuals/fx/fireball.png";
/// 特效：命中环。
pub const IMPACT_RING_ART_PATH: &str = "visuals/fx/impact_ring.png";

/// 技能图标路径（按 [`VisualAssets::icon_for_talent`] 的槽位索引）。
pub const ICON_ART_PATHS: [&str; 4] = [
    "visuals/icons/spark.png",
    "visuals/icons/fireball.png",
    "visuals/icons/ignite.png",
    "visuals/icons/intercept.png",
];

/// 技能 id → 图标槽位（与 [`ICON_ART_PATHS`] 同序）。
pub const ICON_TALENT_IDS: [&str; 4] = ["spark", "fireball", "ignite", "intercept"];

// ---------------------------------------------------------------------------
// 待机动画（PixelForge sprite sheet，规则网格）
//
// sheet 是 Aseprite 导出的规则网格：8 列，行数 = ceil(frame_count / 8)。
// `TextureAtlasLayout::from_grid(cell, columns, rows, None, None)` 的行优先索引
// 与 sheet.json 的 frames[] 顺序一致（已核对），所以帧号 = 图集下标。
// 训练木桩没有待机动画（`idle_anim()` 返回 None，保持静态立绘）。
// ---------------------------------------------------------------------------

// ---------------------------------------------------------------------------
// HD 8 方向角色（`data/characters/3wizard`，源自 test-iso-map 分支合并的素材）
//
// 图集：15 列 × 8 行、帧 128×128；行序顺时针 0=E / 1=SE / 2=S / 3=SW / 4=W / 5=NW / 6=N / 7=NE。
// 一个角色三张 sheet：Idle / Walk / CastSpell；帧序一致，按方向选行、按时间选列。
// ---------------------------------------------------------------------------

/// HD 角色单帧边长（美术像素，**入库/渲染尺寸**）。
///
/// P4 起统一到 64 美术帧：源素材是 128px 帧的购买包，加载时按 2×2 盒式重采样
/// 到 64（见 [`prepare_hd_sheets`]），保证"1 美术像素 = 2 世界像素"。
pub const HD_FRAME: u32 = 64;
/// HD 源素材单帧边长（购买包原始分辨率）。
pub const HD_SOURCE_FRAME: u32 = 128;
/// HD 角色图集列数（= 每个动作的帧数）。
pub const HD_COLUMNS: u32 = 15;
/// HD 角色图集行数（= 8 个方向）。
pub const HD_ROWS: u32 = 8;
/// HD 帧在世界里的显示边长：64 美术 × [`PIXELS_PER_ART`] = 128 世界像素。
///
/// 删除旧的 `HD_SCALE = 1.35`（128 帧 × 1.35 ≈ 173 世界像素，角色比格子还高）。
pub const HD_FRAME_WORLD: f32 = HD_FRAME as f32 * PIXELS_PER_ART;

/// HD 角色的动作种类（对应三张 sheet）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HdAnimKind {
    Idle,
    Walk,
    Cast,
}

impl HdAnimKind {
    /// 每帧时长（毫秒）：待机舒缓、行走利落、施法更快。
    pub fn frame_ms(self) -> u32 {
        match self {
            HdAnimKind::Idle => 120,
            HdAnimKind::Walk => 75,
            HdAnimKind::Cast => 60,
        }
    }
}

/// 一个单位的 HD 8 方向角色数据（三张 sheet 路径）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HdCharacter {
    pub idle: &'static str,
    pub walk: &'static str,
    pub cast: &'static str,
}

impl HdCharacter {
    /// 动作 → sheet 路径（AssetPlugin 资产根 = `data/`）。
    pub fn sheet_path(self, kind: HdAnimKind) -> &'static str {
        match kind {
            HdAnimKind::Idle => self.idle,
            HdAnimKind::Walk => self.walk,
            HdAnimKind::Cast => self.cast,
        }
    }

    /// 动作在 [`VisualAssets`] 里的索引（0=Idle / 1=Walk / 2=Cast）。
    pub fn kind_index(kind: HdAnimKind) -> usize {
        match kind {
            HdAnimKind::Idle => 0,
            HdAnimKind::Walk => 1,
            HdAnimKind::Cast => 2,
        }
    }
}

/// 网格方向 → 图集行号（纯函数）：行序顺时针 0=E / 1=SE / 2=S / 3=SW / 4=W / 5=NW / 6=N / 7=NE。
///
/// 输入是**格子坐标**方向：`+x` 东、`+y` 南（屏幕向下），与 `Facing::towards` 一致。
pub fn direction_row(dx: i32, dy: i32) -> usize {
    match (dx.signum(), dy.signum()) {
        (1, 0) => 0,
        (1, 1) => 1,
        (0, 1) => 2,
        (-1, 1) => 3,
        (-1, 0) => 4,
        (-1, -1) => 5,
        (0, -1) => 6,
        (1, -1) => 7,
        // 原地（0,0）：默认朝南；调用方一般会先用上一帧方向兜底。
        _ => 2,
    }
}

/// `(行, 列)` → 图集下标（行优先，15 列；`TextureAtlas::index` 是 `usize`）。
pub fn hd_frame_index(row: usize, column: u32) -> usize {
    ((row as u32 % HD_ROWS) * HD_COLUMNS + column % HD_COLUMNS) as usize
}

/// 循环动画（Idle/Walk）在 `elapsed` 秒时的列号（纯函数）。
pub fn hd_loop_column(elapsed_secs: f32, kind: HdAnimKind) -> u32 {
    if !elapsed_secs.is_finite() || elapsed_secs <= 0.0 {
        return 0;
    }
    let elapsed = elapsed_secs as f64 * 1000.0;
    let frame_ms = kind.frame_ms().max(1) as f64;
    (elapsed / frame_ms).floor().rem_euclid(HD_COLUMNS as f64) as u32
}

/// 一次性动画（Cast）在 `elapsed` 秒时的列号：播到最后一帧停住，不循环。
pub fn hd_once_column(elapsed_secs: f32, kind: HdAnimKind) -> u32 {
    if !elapsed_secs.is_finite() || elapsed_secs <= 0.0 {
        return 0;
    }
    let elapsed = elapsed_secs as f64 * 1000.0;
    let frame_ms = kind.frame_ms().max(1) as f64;
    ((elapsed / frame_ms).floor() as u32).min(HD_COLUMNS - 1)
}

// ---------------------------------------------------------------------------
// 关键动作缓动曲线（纯函数；`app-render` 只调用这里，不散落魔法数）
//
// 四类动作各有一条明确曲线：
// | 动作 | 曲线 | 表现 |
// |---|---|---|
// | 移动 | 帧率无关的指数 ease-out + 行走弹跳混合 | 起步/落点不突跳，走路有踏步感 |
// | 攻击 | ease-out-back 前冲 → ease-in-out 回位 | 冲出时略过冲，收招平滑 |
// | 受击 | ease-out 后仰衰减 | 被打得一晃，迅速归位 |
// | 死亡 | ease-in 淡出/下沉 + ease-out 缩小 | 不是瞬间消失，而是瘫下去 |
//
// 所有函数都对 `NaN`/越界输入做保护（错误是值：返回端点的安全值，不 panic）。
// ---------------------------------------------------------------------------

/// 移动平滑速率（每秒）：指数趋近目标位置，越大越"跟脚"。
pub const MOVE_SMOOTH_RATE: f32 = 16.0;
/// 判定"正在行走"的剩余距离（世界像素）：表现位置与逻辑格中心距离大于它才算移动。
pub const WALK_MOVE_EPSILON_PX: f32 = 2.0;

/// 待机呼吸浮动：幅度（像素）与角速度（弧度/秒）。
pub const IDLE_BOB_AMPLITUDE: f32 = 1.2;
pub const IDLE_BOB_RATE: f32 = 2.4;
/// 行走弹跳：幅度（像素）与角速度（弧度/秒）。
pub const WALK_BOB_AMPLITUDE: f32 = 2.0;
pub const WALK_BOB_RATE: f32 = 9.0;
/// 浮动相位随世界 x 错相（避免所有单位同频呼吸）。
pub const BOB_PHASE_X_SCALE: f32 = 0.05;
/// 行走弹跳完全接管呼吸浮动所需的剩余距离（像素）。
pub const WALK_BOB_FULL_SPEED_PX: f32 = 12.0;

/// 攻击前冲：时长（秒）、距离（像素）与"冲出去"所占的进度比例。
pub const ATTACK_LUNGE_SECS: f32 = 0.18;
pub const ATTACK_LUNGE_DISTANCE_PX: f32 = 6.0;
pub const ATTACK_LUNGE_STRIKE_PORTION: f32 = 0.38;
/// 攻击前冲的过冲系数（ease-out-back：略超过目标再收回）。
const ATTACK_LUNGE_OVERSHOOT: f32 = 1.4;

/// 受击后仰：时长（秒）与最大位移（像素）。
pub const HIT_RECOIL_SECS: f32 = 0.14;
pub const HIT_RECOIL_DISTANCE_PX: f32 = 4.0;

/// 死亡过渡：时长（秒）、下沉距离（像素）与最终缩放。
pub const DEATH_FADE_SECS: f32 = 0.45;
pub const DEATH_SINK_PX: f32 = 10.0;
pub const DEATH_SCALE_TO: f32 = 0.78;

/// 进度归一化：非有限值按 0 处理，其余夹到 `0..=1`。
fn clamp01(t: f32) -> f32 {
    if t.is_finite() {
        t.clamp(0.0, 1.0)
    } else {
        0.0
    }
}

/// 三次 ease-out：起步快、收尾慢（0→1）。
pub fn ease_out_cubic(t: f32) -> f32 {
    let t = clamp01(t);
    1.0 - (1.0 - t).powi(3)
}

/// 三次 ease-in：起步慢、收尾快（0→1）。
pub fn ease_in_cubic(t: f32) -> f32 {
    let t = clamp01(t);
    t * t * t
}

/// 三次 ease-in-out：两端慢、中间快（0→1）。
pub fn ease_in_out_cubic(t: f32) -> f32 {
    let t = clamp01(t);
    if t < 0.5 {
        4.0 * t * t * t
    } else {
        1.0 - (-2.0 * t + 2.0).powi(3) / 2.0
    }
}

/// 三次 ease-out-back：冲过 1 再落回（用于攻击前冲的"顿挫"）。
pub fn ease_out_back(t: f32) -> f32 {
    let t = clamp01(t);
    let c3 = ATTACK_LUNGE_OVERSHOOT + 1.0;
    1.0 + c3 * (t - 1.0).powi(3) + ATTACK_LUNGE_OVERSHOOT * (t - 1.0).powi(2)
}

/// 帧率无关的指数平滑系数：`dt` 秒内追到目标的比例（0→1）。
///
/// 大 dt 也不会突跳（永远 ≤ 1），负/非有限值返回 0（本帧不动）。
pub fn smooth_alpha(dt: f32, rate: f32) -> f32 {
    if !dt.is_finite() || !rate.is_finite() || dt <= 0.0 || rate <= 0.0 {
        return 0.0;
    }
    (1.0 - (-dt * rate).exp()).clamp(0.0, 1.0)
}

/// 移动缓动权重：指数 ease-out（与帧率无关，60fps / 144fps 手感一致）。
pub fn move_ease_alpha(dt: f32) -> f32 {
    smooth_alpha(dt, MOVE_SMOOTH_RATE)
}

/// 行走弹跳的混合权重：剩余距离越大，行走弹跳越盖过待机呼吸（0→1）。
pub fn walk_blend(distance_px: f32) -> f32 {
    if !distance_px.is_finite() || distance_px <= 0.0 {
        return 0.0;
    }
    ease_out_cubic(distance_px / WALK_BOB_FULL_SPEED_PX)
}

/// 上下浮动量（像素，向上为正）：待机呼吸与行走弹跳按 `walk` 混合。
///
/// - `phase_x` 用世界 x 错相，避免整屏单位同频呼吸；
/// - `walk == 0` 时是舒缓呼吸，`walk == 1` 时是行走踏步。
pub fn locomotion_bob(elapsed_secs: f32, phase_x: f32, walk: f32) -> f32 {
    if !elapsed_secs.is_finite() || !phase_x.is_finite() {
        return 0.0;
    }
    let phase = phase_x * BOB_PHASE_X_SCALE;
    let idle = (elapsed_secs * IDLE_BOB_RATE + phase).sin() * IDLE_BOB_AMPLITUDE;
    // 行走用 `|sin|`：只往上弹，像脚步落地。
    let walk_bob = (elapsed_secs * WALK_BOB_RATE + phase).sin().abs() * WALK_BOB_AMPLITUDE;
    let walk = clamp01(walk);
    idle * (1.0 - walk) + walk_bob * walk
}

/// 攻击前冲量（0→1→0）：先 ease-out-back 冲出（略过冲），再 ease-in-out 收回。
///
/// 调用方乘上朝向与 [`ATTACK_LUNGE_DISTANCE_PX`] 得到位移。
pub fn attack_lunge_amount(t: f32) -> f32 {
    let t = clamp01(t);
    let strike = ATTACK_LUNGE_STRIKE_PORTION;
    if t <= strike {
        ease_out_back(t / strike)
    } else {
        1.0 - ease_in_out_cubic((t - strike) / (1.0 - strike))
    }
}

/// 受击后仰量（1→0）：ease-out 衰减，被打得一晃就归位。
pub fn hit_recoil_amount(t: f32) -> f32 {
    1.0 - ease_out_cubic(t)
}

/// 死亡淡出透明度（1→0，ease-in：先挺住再快速消隐）。
pub fn death_fade_alpha(t: f32) -> f32 {
    1.0 - ease_in_cubic(t)
}

/// 死亡下沉距离（像素，向下为正，ease-in：越倒越快）。
pub fn death_sink_offset(t: f32) -> f32 {
    DEATH_SINK_PX * ease_in_cubic(t)
}

/// 死亡缩放（1→[`DEATH_SCALE_TO`]，ease-out）。
pub fn death_scale(t: f32) -> f32 {
    1.0 + (DEATH_SCALE_TO - 1.0) * ease_out_cubic(t)
}

/// 一个单位的待机动画数据（`data/visuals/animations/<dir>/sheet.png`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IdleAnim {
    /// 资产相对路径（AssetPlugin 资产根 = `data/`）。
    pub sheet_path: &'static str,
    /// 单帧像素尺寸。
    pub cell: UVec2,
    /// 网格列数。
    pub columns: u32,
    /// 网格行数。
    pub rows: u32,
    /// 实际帧数（可能小于 `columns * rows`）。
    pub frames: u32,
    /// 每帧时长（毫秒）。
    pub frame_ms: u32,
}

impl IdleAnim {
    /// 动画总时长（秒）；<=0 保护为极小值避免除零。
    pub fn duration_secs(&self) -> f32 {
        (self.frames.max(1) as f32 * self.frame_ms.max(1) as f32) / 1000.0
    }

    /// `elapsed` 秒时该显示第几帧（循环）。
    pub fn frame_at(&self, elapsed_secs: f32) -> usize {
        idle_frame(elapsed_secs, self.frames, self.frame_ms)
    }
}

impl UnitLook {
    /// 这个单位的 HD 8 方向角色（法师/骑士；素材按 15 列 × 8 行、128px 帧导出）。
    pub fn hd_character(self) -> Option<HdCharacter> {
        match self {
            UnitLook::Player => Some(HdCharacter {
                idle: "characters/3wizard/Idle.png",
                walk: "characters/3wizard/Walk.png",
                cast: "characters/3wizard/CastSpell.png",
            }),
            UnitLook::PlayerKnight => Some(HdCharacter {
                idle: "characters/knight/Idle.png",
                walk: "characters/knight/Walk.png",
                cast: "characters/knight/CastSpell.png",
            }),
            _ => None,
        }
    }

    /// 这个单位的待机动画（没有动画返回 `None`，渲染层保持静态图）。
    pub fn idle_anim(self) -> Option<IdleAnim> {
        match self {
            UnitLook::Player => Some(IdleAnim {
                sheet_path: "visuals/animations/player_pyromancer/sheet.png",
                cell: UVec2::new(43, 66),
                columns: 8,
                rows: 2,
                frames: 14,
                frame_ms: 143,
            }),
            // 狼继续用 PixelForge 俯视待机帧；critters 素材暂存，主游戏当前不渲染。
            UnitLook::Wolf => Some(IdleAnim {
                sheet_path: "visuals/animations/wolf/sheet.png",
                cell: UVec2::new(66, 66),
                columns: 8,
                rows: 2,
                frames: 14,
                frame_ms: 143,
            }),
            UnitLook::GoblinArcher => Some(IdleAnim {
                sheet_path: "visuals/animations/goblin_archer/sheet.png",
                cell: UVec2::new(56, 66),
                columns: 8,
                rows: 3,
                frames: 17,
                frame_ms: 118,
            }),
            UnitLook::ShieldGuard => Some(IdleAnim {
                sheet_path: "visuals/animations/shield_guard/sheet.png",
                cell: UVec2::new(59, 66),
                columns: 8,
                rows: 2,
                frames: 16,
                frame_ms: 125,
            }),
            // Spell of Mastery 怪物：128px 网格，第一行前 6 帧作为待机。
            // 这些 sheet 是 10 列 × 5~8 行，其余行是攻击/受击动作；没有随包 manifest，
            // 所以只取第一行，避免跨越动作段。
            UnitLook::SpellGolem => Some(IdleAnim {
                sheet_path: "spell_of_mastery/monsters/golem.png",
                cell: UVec2::new(128, 128),
                columns: 10,
                rows: 5,
                frames: 6,
                frame_ms: 140,
            }),
            UnitLook::SpellIfrit => Some(IdleAnim {
                sheet_path: "spell_of_mastery/monsters/ifrit.png",
                cell: UVec2::new(128, 128),
                columns: 10,
                rows: 8,
                frames: 6,
                frame_ms: 140,
            }),
            UnitLook::SpellWraith => Some(IdleAnim {
                sheet_path: "spell_of_mastery/monsters/wraith.png",
                cell: UVec2::new(128, 128),
                columns: 10,
                rows: 6,
                frames: 6,
                frame_ms: 140,
            }),
            // 木桩 / 骑士没有待机动画：木桩保持静态立绘，骑士走 HD 8 方向。
            UnitLook::TrainingDummy | UnitLook::PlayerKnight => None,
        }
    }
}

/// 待机动画取帧（纯函数，可单测）：按 `frame_ms` 循环，边界安全。
///
/// - `elapsed_secs <= 0` / `frames == 0` → 0；
/// - `elapsed_secs` 超过一轮 → 取模循环。
pub fn idle_frame(elapsed_secs: f32, frames: u32, frame_ms: u32) -> usize {
    if frames == 0 || !elapsed_secs.is_finite() || elapsed_secs <= 0.0 {
        return 0;
    }
    // 用 f64 算帧号：避免 `0.143f32 / 0.143f32` 这类边界在 f32 下变成 0.999…。
    let elapsed = elapsed_secs as f64;
    let frame_ms = frame_ms.max(1) as f64;
    let index = (elapsed * 1000.0 / frame_ms).floor();
    let index = if !index.is_finite() || index >= u32::MAX as f64 {
        u32::MAX
    } else {
        index as u32
    };
    (index % frames) as usize
}

/// 地面材质的**表现**分类（由材质名映射；不看 `VoxelMaterialClass` 私有 enum）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MaterialLook {
    /// 可行走地面（草/泥/干草/未知材质）：基色 + 噪点。
    Ground,
    /// 液体：蓝色波纹。
    Water,
    /// 树：地面垫层 + 树干 + 树冠（由 render 组合）。
    Tree,
    /// 岩石：地面垫层 + 灰岩（由 render 组合）。
    Rock,
}

/// 材质名 → 表现分类（美术映射，app 本地硬编码）。
///
/// 规则只依赖**材质名字符串**，不 `match` 体素领域的私有 enum（契约 §5）：
/// 名字不认识的一律当普通地面（用数据里的颜色画），不会 panic。
pub fn material_look(name: &str) -> MaterialLook {
    let lower = name.to_ascii_lowercase();
    if lower.contains("water") || lower.contains("liquid") || lower.contains("river") {
        MaterialLook::Water
    } else if lower.contains("tree") || lower.contains("wood") || lower.contains("forest") {
        MaterialLook::Tree
    } else if lower.contains("rock") || lower.contains("stone") || lower.contains("boulder") {
        MaterialLook::Rock
    } else {
        MaterialLook::Ground
    }
}

// ---------------------------------------------------------------------------
// 资源
// ---------------------------------------------------------------------------

/// 程序化美术资源句柄集合（`Startup` 时由 [`setup_visuals`] 填充）。
///
/// **外部素材优先、程序化兜底**：
/// - `art_*` 是 PixelForge 真素材的 `Handle<Image>`，`setup_visuals` 里
///   `AssetServer::load` 一次性发起；调用方用 `Assets<Image>::get(handle).is_some()`
///   判断是否真的加载完成，没完成就退回 `units`/`canopy`/`rock`/… 程序化纹理；
/// - 程序化地面材质是**延迟生成**的：颜色来自数据资产，第一次画某个材质时才生成 4 个变体。
#[derive(Resource, Default)]
pub struct VisualAssets {
    // --- 程序化兜底 ---
    /// 单位 token，按 [`UnitLook::index`] 索引。
    units: [Handle<Image>; UnitLook::COUNT],
    /// 单位脚下椭圆阴影（程序化；真素材无地台阴影，始终用它）。
    pub shadow: Handle<Image>,
    /// 火球投射物（程序化兜底）。
    pub fireball: Handle<Image>,
    /// 命中扩散环（白色，render 用 Sprite color/alpha 上色；程序化兜底）。
    pub impact_ring: Handle<Image>,
    /// 树冠（灰阶，Sprite color tint 成材质色；程序化兜底）。
    pub canopy: Handle<Image>,
    /// 岩石（灰阶，Sprite color tint；程序化兜底）。
    pub rock: Handle<Image>,
    /// 纯白 16×16（色块用）。
    pub white: Handle<Image>,
    /// 红色叉（16×16 程序化；不可达目标提示）。
    pub cross: Handle<Image>,
    /// 正交地形图集（程序化 8×4、32px 正方形图块）。
    pub ortho_sheet: Handle<Image>,
    /// 正交图集布局（8×4、32px 格）。
    pub ortho_layout: Handle<TextureAtlasLayout>,
    /// 材质名 → 4 个确定性变体纹理。
    materials: HashMap<String, [Handle<Image>; 4]>,
    /// 墙贴图缓存：`(材质色, 美术高度, 画法, 北缘画法, 变体)` → 句柄（P3）。
    wall_textures: HashMap<(String, u32, WallFace, WallRim, u32), Handle<Image>>,

    // --- PixelForge 真素材（可能永远加载不出来 → 上层回退） ---
    /// 单位立绘，按 [`UnitLook::index`] 索引（路径见 [`UNIT_ART_PATHS`]）。
    art_units: [Handle<Image>; UnitLook::COUNT],
    /// 树。
    pub art_tree: Handle<Image>,
    /// 岩石。
    pub art_rock: Handle<Image>,
    /// 火球特效。
    pub art_fireball: Handle<Image>,
    /// 命中环特效。
    pub art_impact_ring: Handle<Image>,
    /// 技能图标（槽位见 [`ICON_ART_PATHS`]）。
    art_icons: [Handle<Image>; 4],
    /// 没有真素材的技能 → 程序化图标（id → 句柄；启动时生成，永远就绪）。
    procedural_icons: HashMap<&'static str, Handle<Image>>,

    // --- PixelForge 待机动画（sprite sheet + 图集布局；未就绪 → 回退静态立绘） ---
    /// 待机动画 sheet，按 [`UnitLook::index`] 索引（木桩没有动画，句柄为默认值）。
    idle_sheets: [Handle<Image>; UnitLook::COUNT],
    /// 待机动画图集布局，按 [`UnitLook::index`] 索引。
    idle_layouts: [Handle<TextureAtlasLayout>; UnitLook::COUNT],

    // --- HD 8 方向角色（`data/characters/3wizard`；未就绪 → 回退待机动画/静态立绘） ---
    /// 源 sheet（128px 帧；只用于重采样，不直接渲染），按 `UnitLook` 索引。
    hd_sources: [[Handle<Image>; 3]; UnitLook::COUNT],
    /// Idle / Walk / CastSpell 三张重采样后的 sheet（64px 帧），按 `UnitLook` 索引。
    hd_sheets: [[Handle<Image>; 3]; UnitLook::COUNT],
    /// HD 角色图集布局（64px 格，15×8），按 `UnitLook` 索引。
    hd_layouts: [Handle<TextureAtlasLayout>; UnitLook::COUNT],
    /// 该单位的 HD 源 sheet 是否已重采样（每张只处理一次）。
    hd_prepared: [bool; UnitLook::COUNT],
}

impl VisualAssets {
    /// 单位 token 纹理（程序化兜底）。
    pub fn unit(&self, look: UnitLook) -> &Handle<Image> {
        &self.units[look.index()]
    }

    /// 单位立绘（PixelForge）。调用方需自行确认 `Assets<Image>` 里已加载。
    pub fn art_unit(&self, look: UnitLook) -> &Handle<Image> {
        &self.art_units[look.index()]
    }

    /// 待机动画 sheet（PixelForge）。调用方需自行确认 `Assets<Image>` 里已加载。
    pub fn idle_sheet(&self, look: UnitLook) -> &Handle<Image> {
        &self.idle_sheets[look.index()]
    }

    /// 待机动画图集布局。调用方需自行确认 `Assets<TextureAtlasLayout>` 里已存在。
    pub fn idle_layout(&self, look: UnitLook) -> &Handle<TextureAtlasLayout> {
        &self.idle_layouts[look.index()]
    }

    /// HD 角色某动作的 sheet。调用方需自行确认 `Assets<Image>` 里已加载。
    pub fn hd_sheet(&self, look: UnitLook, kind: HdAnimKind) -> &Handle<Image> {
        &self.hd_sheets[look.index()][HdCharacter::kind_index(kind)]
    }

    /// 三张 HD sheet 是否全部就绪（缺一张就不进 HD 模式，避免切动作时显示错图）。
    ///
    /// 必须等 [`prepare_hd_sheets`] 真正重采样完成：未准备时槽位是默认句柄，
    /// 而默认句柄在 `Assets<Image>` 里会解析成 1×1 占位图，单看 `images.get` 会误判为就绪。
    pub fn hd_ready(&self, images: &Assets<Image>, look: UnitLook) -> bool {
        let index = look.index();
        self.hd_prepared[index]
            && self.hd_sheets[index]
                .iter()
                .all(|handle| images.get(handle.id()).is_some())
    }

    /// HD 角色图集布局。调用方需自行确认 `Assets<TextureAtlasLayout>` 里已存在。
    pub fn hd_layout(&self, look: UnitLook) -> &Handle<TextureAtlasLayout> {
        &self.hd_layouts[look.index()]
    }

    /// 技能 id → 图标句柄（没有对应图标返回 `None`，调用方回退文字）。
    /// 技能 id → 图标句柄：真素材优先，缺失时回退到启动时生成的程序化图标。
    pub fn icon_for_talent(&self, talent_id: &str) -> Option<&Handle<Image>> {
        if let Some(index) = ICON_TALENT_IDS.iter().position(|id| *id == talent_id) {
            return Some(&self.art_icons[index]);
        }
        self.procedural_icons.get(talent_id)
    }

    /// 取（或延迟生成）某材质的地面纹理。
    ///
    /// `variant` 一般传 `hash2(tile.x, tile.y) % 4`，保证同格永远同纹理、邻格有细微差异。
    /// `look` 是 `Tree`/`Rock` 时也返回地面垫层纹理（装饰由 render 另外组合）。
    pub fn material_texture(
        &mut self,
        images: &mut Assets<Image>,
        name: &str,
        color: Color,
        look: MaterialLook,
        variant: usize,
    ) -> Handle<Image> {
        if let Some(variants) = self.materials.get(name) {
            return variants[variant % 4].clone();
        }
        let variants = [0u32, 1, 2, 3].map(|v| images.add(material_image(color, look, v)));
        let chosen = variants[variant % 4].clone();
        self.materials.insert(name.to_string(), variants);
        chosen
    }

    /// 取（或首次生成）某格墙的贴图。
    ///
    /// 缓存键 = `(材质色, 美术高度, 画法, 北缘画法, 变体)`，同一 key 永远复用同一句柄；
    /// 换幕/换主题时新材质色自然生成新句柄（旧句柄随缓存一起丢弃，由资产系统回收）。
    ///
    /// - **立面**（[`WallFace::Facade`]）：同材质色 + 同墙高的所有南缘格共享一张，
    ///   变体仍按 `(材质色长度, 美术高度)` 派生，P3 基线像素保持不变；
    ///   `rim` 对无意义（立面恒画顶面 cap），统一归 [`WallRim::Interior`]，
    ///   避免同一张图缓存两份。
    /// - **顶面**（[`WallFace::Top`]）：恒 1 格 32×32，`variant` 由调用方按格位取
    ///   （`hash2(tile.x, tile.y) % 4`），让相邻顶面格花纹不同，铺一片时不出重复网格。
    pub fn wall_texture(
        &mut self,
        images: &mut Assets<Image>,
        color_hex: &str,
        height_cells: f32,
        face: WallFace,
        rim: WallRim,
        variant: usize,
    ) -> Handle<Image> {
        let art_height = match face {
            WallFace::Facade => wall_art_height(height_cells),
            WallFace::Top => ORTHO_TILE_ART.y,
        };
        let variant = match face {
            WallFace::Facade => hash2(color_hex.len() as i32, art_height as i32),
            WallFace::Top => variant as u32,
        } % 4;
        let rim = if face == WallFace::Top {
            rim
        } else {
            WallRim::Interior
        };
        let key = (color_hex.to_string(), art_height, face, rim, variant);
        if let Some(handle) = self.wall_textures.get(&key) {
            return handle.clone();
        }
        let image = wall_image(hex_color(color_hex), art_height, face, variant, rim);
        let handle = images.add(image);
        self.wall_textures.insert(key, handle.clone());
        handle
    }
}

/// `Startup`：生成全部固定纹理 + 发起外部素材/待机动画加载，写进 [`VisualAssets`]。
pub fn setup_visuals(
    mut commands: Commands,
    mut images: ResMut<Assets<Image>>,
    mut atlas_layouts: ResMut<Assets<TextureAtlasLayout>>,
    asset_server: Res<AssetServer>,
) {
    let mut visuals = VisualAssets::default();
    for look in UnitLook::ALL {
        visuals.units[look.index()] = images.add(unit_image(look));
    }
    visuals.shadow = images.add(shadow_image());
    visuals.fireball = images.add(fireball_image());
    visuals.impact_ring = images.add(impact_ring_image());
    visuals.canopy = images.add(canopy_image());
    visuals.rock = images.add(rock_image());
    visuals.white = images.add(white_image());
    visuals.cross = images.add(cross_image());
    // 正交地形图集：程序化方框图块（满格不透明），布局与图片同尺寸。
    visuals.ortho_sheet = images.add(ortho_tileset_image());
    visuals.ortho_layout = atlas_layouts.add(TextureAtlasLayout::from_grid(
        ORTHO_TILE_ART,
        ORTHO_COLUMNS,
        ORTHO_ROWS,
        None,
        None,
    ));

    // 外部素材：只发起加载，不阻塞；加载失败的句柄永远不会 ready，
    // 渲染层用 `Assets<Image>::get` 判断后回退程序化纹理。
    for (index, path) in UNIT_ART_PATHS.iter().enumerate() {
        visuals.art_units[index] = asset_server.load(*path);
    }
    visuals.art_tree = asset_server.load(TREE_ART_PATH);
    visuals.art_rock = asset_server.load(ROCK_ART_PATH);
    visuals.art_fireball = asset_server.load(FIREBALL_ART_PATH);
    visuals.art_impact_ring = asset_server.load(IMPACT_RING_ART_PATH);
    for (index, path) in ICON_ART_PATHS.iter().enumerate() {
        visuals.art_icons[index] = asset_server.load(*path);
    }

    // 程序化技能图标：新技能（战吼/冲锋/猛踹/造水/电击）没有 PixelForge 图标时的统一牌面。
    for id in PROCEDURAL_ICON_IDS {
        visuals
            .procedural_icons
            .insert(id, images.add(skill_icon_image(id)));
    }

    // 待机动画：sheet 只发起加载；图集布局不依赖图片内容，直接按格子尺寸建好。
    // （行优先索引与 sheet.json 的 frames[] 顺序一致，帧号 = 图集下标。）
    for look in UnitLook::ALL {
        let Some(anim) = look.idle_anim() else {
            continue;
        };
        visuals.idle_sheets[look.index()] = asset_server.load(anim.sheet_path);
        let layout = TextureAtlasLayout::from_grid(anim.cell, anim.columns, anim.rows, None, None);
        visuals.idle_layouts[look.index()] = atlas_layouts.add(layout);
    }

    // HD 8 方向角色：三张源 sheet 只发起加载；重采样与图集装配在 `prepare_hd_sheets`。
    for look in UnitLook::ALL {
        let Some(character) = look.hd_character() else {
            continue;
        };
        for kind in [HdAnimKind::Idle, HdAnimKind::Walk, HdAnimKind::Cast] {
            visuals.hd_sources[look.index()][HdCharacter::kind_index(kind)] =
                asset_server.load(character.sheet_path(kind));
        }
        let layout = TextureAtlasLayout::from_grid(
            UVec2::new(HD_FRAME, HD_FRAME),
            HD_COLUMNS,
            HD_ROWS,
            None,
            None,
        );
        visuals.hd_layouts[look.index()] = atlas_layouts.add(layout);
    }

    // `init_resource` 已插入默认值；这里整体覆盖成真正生成的句柄。
    commands.insert_resource(visuals);
}

/// `Update`：把 HD 源 sheet（128px 帧）按 2×2 盒式重采样成 64px 帧再交给渲染。
///
/// 为什么运行时做而不是入库 64px 文件：
/// - 源素材是购买包，仓库只保留一份原件，避免同时维护两套二进制；
/// - 只在每张 sheet 首次加载完成时处理一次，代价可忽略；
/// - 重采样后密度统一为"1 美术像素 = 2 世界像素"（[`PIXELS_PER_ART`]），
///   HD 角色与 64px 格子/32px 图块处在同一像素密度上。P5 的正式 64 原生素材
///   到位后，把路径换掉即可，渲染侧不用再动。
///
/// 源格式不是 RGBA8 或尺寸为奇数时**保持未就绪**（渲染回退待机动画），不 panic。
pub fn prepare_hd_sheets(mut visuals: ResMut<VisualAssets>, mut images: ResMut<Assets<Image>>) {
    for look in UnitLook::ALL {
        let index = look.index();
        if visuals.hd_prepared[index] || look.hd_character().is_none() {
            continue;
        }
        if !visuals.hd_sources[index]
            .iter()
            .all(|handle| images.get(handle.id()).is_some())
        {
            continue;
        }
        let mut prepared = Vec::with_capacity(3);
        for handle in &visuals.hd_sources[index] {
            let Some(source) = images.get(handle.id()) else {
                break;
            };
            let Some(image) = downsample_half(source) else {
                break;
            };
            prepared.push(image);
        }
        if prepared.len() != visuals.hd_sheets[index].len() {
            continue;
        }
        for (slot, image) in visuals.hd_sheets[index].iter_mut().zip(prepared) {
            *slot = images.add(image);
        }
        visuals.hd_prepared[index] = true;
    }
}

/// 2×2 盒式重采样：整张 sheet 长宽减半（alpha 加权，避免透明边缘发黑）。
///
/// 只在源格式是 RGBA8、长宽均为偶数且数据长度足够时返回 `Some`。
fn downsample_half(image: &Image) -> Option<Image> {
    let size = image.size();
    if size.x == 0 || size.y == 0 || !size.x.is_multiple_of(2) || !size.y.is_multiple_of(2) {
        return None;
    }
    let format = image.texture_descriptor.format;
    if format != TextureFormat::Rgba8UnormSrgb && format != TextureFormat::Rgba8Unorm {
        return None;
    }
    let data = image.data.as_ref()?;
    let width = size.x as usize;
    let height = size.y as usize;
    let expected = width.checked_mul(height)?.checked_mul(4)?;
    if data.len() < expected {
        return None;
    }
    let out_width = width / 2;
    let out_height = height / 2;
    let mut pixels = vec![0u8; out_width * out_height * 4];
    for y in 0..out_height {
        for x in 0..out_width {
            let mut weight = 0u32;
            let mut channels = [0u32; 3];
            let mut alpha = 0u32;
            for dy in 0..2 {
                for dx in 0..2 {
                    let offset = ((y * 2 + dy) * width + (x * 2 + dx)) * 4;
                    let a = u32::from(data[offset + 3]);
                    alpha += a;
                    weight += a;
                    for (channel, acc) in channels.iter_mut().enumerate() {
                        *acc += u32::from(data[offset + channel]) * a;
                    }
                }
            }
            let offset = (y * out_width + x) * 4;
            for (channel, acc) in channels.iter().enumerate() {
                // 四舍五入；权重为 0（2×2 全透明）时归零，不触发除法。
                pixels[offset + channel] = acc
                    .checked_add(weight / 2)
                    .and_then(|sum| sum.checked_div(weight))
                    .map_or(0, |value| value as u8);
            }
            pixels[offset + 3] = ((alpha + 2) / 4) as u8;
        }
    }
    Some(Image::new(
        Extent3d {
            width: out_width as u32,
            height: out_height as u32,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        pixels,
        TextureFormat::Rgba8UnormSrgb,
        RenderAssetUsages::default(),
    ))
}

/// 外部图片已加载时返回它的像素尺寸（world 单位 = 像素 1:1 时可直接当 `custom_size`）。
///
/// 返回 `None` 表示素材没加载出来（文件缺失/仍在加载）→ 调用方回退程序化纹理。
pub fn loaded_size(images: &Assets<Image>, handle: &Handle<Image>) -> Option<Vec2> {
    images.get(handle.id()).map(|image| image.size().as_vec2())
}

// ---------------------------------------------------------------------------
// 纹理生成（纯函数；无窗口可测）
// ---------------------------------------------------------------------------

/// 16×16 剪影纹理。
pub fn unit_image(look: UnitLook) -> Image {
    let mut canvas = Canvas::new(TEX, TEX);
    match look {
        UnitLook::Player => draw_player(&mut canvas),
        UnitLook::Wolf => draw_wolf(&mut canvas),
        UnitLook::GoblinArcher => draw_goblin_archer(&mut canvas),
        UnitLook::ShieldGuard => draw_shield_guard(&mut canvas),
        UnitLook::TrainingDummy => draw_training_dummy(&mut canvas),
        // 新素材没有程序化造型：复用现有剪影作为"素材未加载"兜底。
        UnitLook::PlayerKnight => draw_player(&mut canvas),
        UnitLook::SpellGolem => draw_shield_guard(&mut canvas),
        UnitLook::SpellIfrit => draw_player(&mut canvas),
        UnitLook::SpellWraith => draw_goblin_archer(&mut canvas),
    }
    canvas.into_image()
}

/// 地面/液体材质纹理（`variant` 只影响确定性噪点，不改变基色）。
pub fn material_image(base: Color, look: MaterialLook, variant: u32) -> Image {
    let mut canvas = Canvas::new(TEX, TEX);
    match look {
        MaterialLook::Water => draw_water(&mut canvas, base, variant),
        // 树/岩石的材质纹理也按地面垫层画（装饰 sprite 由 render 叠加）。
        MaterialLook::Ground | MaterialLook::Tree | MaterialLook::Rock => {
            draw_ground(&mut canvas, base, variant)
        }
    }
    canvas.into_image()
}

// ---------------------------------------------------------------------------
// 正交立面墙贴图（P3；`app-render::walls_ortho` 按材质色/墙高缓存句柄）
// ---------------------------------------------------------------------------

/// 墙贴图的画法（只影响画法，不参与规则）。
///
/// 方案文档 `docs/design/正交俯视迁移实施方案-v1.md` §三.3 规则 2：
/// `solid 且 height > 0` 时画墙 = 顶面 + **仅当南邻格可通行时**画朝南立面。
/// 正交 3/4 看不到东/西侧面，所以没有"侧墙墙身"这一档：实心区内部一律画顶面。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum WallFace {
    /// 南缘格：南邻可通行（或没有南邻）→ 2 格高朝南立面（顶面 cap + 砖缝 + 接地阴影）。
    Facade,
    /// 实心内部格：南邻仍是墙 → 1 格 64×64 顶面平铺块（与立面 cap 同一提亮基调）。
    Top,
}

/// 顶面块的北缘画法（只影响 [`WallFace::Top`]，立面恒画顶面 cap 不看它）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum WallRim {
    /// 北邻仍是墙：岩体内部的顶面，直接平铺。
    Interior,
    /// 北邻可通行：岩体台地的外沿，压暗北侧 16 世界像素，别让顶面直接怼到地板。
    NorthEdge,
}

/// 墙高（格）→ 贴图美术高度（像素）：`1 格 = 32 美术像素 = 64 世界像素`。
///
/// 非法输入（`NaN`/负数）按 0 处理，至少保留一行立面，避免 0 高度贴图。
pub fn wall_art_height(height_cells: f32) -> u32 {
    let height = if height_cells.is_finite() {
        height_cells.max(0.0)
    } else {
        0.0
    };
    let art = (height * ORTHO_TILE_ART.y as f32).round() as u32;
    art.max(WALL_CAP_ART + 1)
}

/// 程序化墙贴图：南缘立面（顶面 cap + 砖缝）或实心内部顶面块。
///
/// 颜色来自体素材质 `color`，纹理由材质色 + 高度 + `variant` 确定性生成；
/// 锚点约定（立面底边中点 = 格南边；顶面块居中贴满本格）由
/// `app-render::walls_ortho` 负责。
///
/// `rim` 只对 [`WallFace::Top`] 有意义：北邻可通行时压暗北侧 16px，作为台地外沿。
pub fn wall_image(
    base: Color,
    art_height: u32,
    face: WallFace,
    variant: u32,
    rim: WallRim,
) -> Image {
    if face == WallFace::Top {
        return wall_top_image(base, variant, rim);
    }

    let width = ORTHO_TILE_ART.x;
    let art_height = art_height.max(WALL_CAP_ART + 1);
    // 立面恒带顶面 cap：cap 与"南缘可见立面"等价，不再按"是否最北一格"决定。
    let cap = WALL_CAP_ART.min(art_height - 1);
    let mut canvas = Canvas::new(width, art_height);
    let base = base.to_srgba();

    // 顶面：整体提亮，最后一行压暗作顶面与立面的转折线。
    let cap_base = shade(base, 1.24);
    for y in 0..cap as i32 {
        for x in 0..width as i32 {
            let noise = wall_noise(x, y, variant) * 0.10;
            let color = if y == cap as i32 - 1 {
                shade(cap_base, 0.80)
            } else {
                shade(cap_base, 1.0 + noise)
            };
            canvas.set(x, y, color.into());
        }
    }

    draw_wall_facade(&mut canvas, base, cap, art_height, variant);
    canvas.into_image()
}

/// 岩石顶面：1 格 32×32 美术像素（64×64 世界），贴满本格 footprint。
///
/// 与立面顶面 cap 用同一提亮基调（`shade(base, 1.24)`），衔接处不会出亮线；
/// 2D 噪点 + 稀疏斑点读出岩面，`variant`（一般取 `hash2(tile.x, tile.y) % 4`）
/// 让相邻格花纹不同，铺满一片厚岩体时不会看到重复网格。
///
/// `rim` = [`WallRim::NorthEdge`]（岩体台地外沿）：压暗北侧 16 世界像素并画一条深色
/// 轮廓线，避免顶面直接怼到地板上、读不出"台地"的高低差。
fn wall_top_image(base: Color, variant: u32, rim: WallRim) -> Image {
    /// 北缘压暗带宽（美术像素）：16 世界像素。
    const RIM_ART: i32 = (16.0 / PIXELS_PER_ART) as i32;
    let width = ORTHO_TILE_ART.x as i32;
    let top_base = shade(base.to_srgba(), 1.24);
    let mut canvas = Canvas::new(ORTHO_TILE_ART.x, ORTHO_TILE_ART.y);
    for y in 0..ORTHO_TILE_ART.y as i32 {
        for x in 0..width {
            let mut factor = 1.0 + wall_noise(x, y, variant) * 0.08;
            // 稀疏斑点/裂纹：同 variant 永远同图案。
            let speck = hash2(x + variant as i32 * 37, y + variant as i32 * 71);
            match speck % 113 {
                0 => factor *= 0.84,
                1 => factor *= 1.08,
                _ => {}
            }
            if rim == WallRim::NorthEdge && y < RIM_ART {
                factor *= 0.90;
                // 最北一行再压一档：台地北沿的轮廓线。
                if y == 0 {
                    factor *= 0.78;
                }
            }
            canvas.set(x, y, shade(top_base, factor).into());
        }
    }
    canvas.into_image()
}

/// 按亮度缩放材质色，结果仍是 `Srgba`（墙贴图要逐像素连续缩放，不能退回 `Color`）。
fn shade(base: Srgba, factor: f32) -> Srgba {
    scale_srgb(base, factor).to_srgba()
}

/// 朝南立面：16×8 美术像素的砖块 + 2 像素砖缝，底部 3 行压暗做接地阴影。
fn draw_wall_facade(canvas: &mut Canvas, base: Srgba, cap: u32, art_height: u32, variant: u32) {
    /// 砖块宽/高（美术像素）：32 宽的墙 = 2 块砖。
    const BRICK_W: i32 = 16;
    const BRICK_H: i32 = 8;
    let face_base = shade(base, 0.94);
    let width = ORTHO_TILE_ART.x as i32;
    let face_top = cap as i32;
    let bottom = art_height as i32;
    for y in face_top..bottom {
        let row = (y - face_top) / BRICK_H;
        let offset = if row % 2 == 0 { 0 } else { BRICK_W / 2 };
        for x in 0..width {
            let brick_x = (x + offset).rem_euclid(BRICK_W);
            let mortar = (y - face_top) % BRICK_H == 0 || brick_x == 0;
            let noise = wall_noise(x, y, variant) * 0.10;
            let mut color = shade(face_base, 1.0 + noise);
            if mortar {
                color = shade(face_base, 0.72);
            }
            if y >= bottom - 3 {
                color = shade(face_base, 0.62);
            }
            canvas.set(x, y, color.into());
        }
    }
}

/// 墙贴图噪声：±1 的确定性抖动（按 `variant` 错相，同参数永远同图）。
fn wall_noise(x: i32, y: i32, variant: u32) -> f32 {
    let h = hash2(x + (variant as i32) * 131, y + (variant as i32) * 71);
    (h % 2001) as f32 / 1000.0 - 1.0
}

/// 椭圆阴影（RGBA 直接给 alpha，不 tint）。
pub fn shadow_image() -> Image {
    let mut canvas = Canvas::new(TEX, TEX);
    let (cx, cy) = (8.0f32, 8.0f32);
    let (rx, ry) = (7.0f32, 3.4f32);
    for y in 0..TEX as i32 {
        for x in 0..TEX as i32 {
            let nx = (x as f32 + 0.5 - cx) / rx;
            let ny = (y as f32 + 0.5 - cy) / ry;
            let d = nx * nx + ny * ny;
            if d >= 1.0 {
                continue;
            }
            // 中心浓、边缘淡
            let alpha = (1.0 - d).powf(0.7) * 0.45;
            canvas.set(x, y, Color::srgba(0.0, 0.0, 0.0, alpha));
        }
    }
    canvas.into_image()
}

/// 火球（中心亮、边缘橙、四角火星；透明底）。
pub fn fireball_image() -> Image {
    let mut canvas = Canvas::new(TEX, TEX);
    let (cx, cy) = (8.0f32, 8.0f32);
    for y in 0..TEX as i32 {
        for x in 0..TEX as i32 {
            let dx = x as f32 + 0.5 - cx;
            let dy = y as f32 + 0.5 - cy;
            let d = (dx * dx + dy * dy).sqrt();
            if d > 6.2 {
                continue;
            }
            let color = if d < 2.4 {
                Color::srgba(1.0, 0.98, 0.72, 1.0) // 白热核心
            } else if d < 4.2 {
                Color::srgba(1.0, 0.78, 0.22, 1.0) // 亮黄
            } else if d < 5.5 {
                Color::srgba(1.0, 0.48, 0.10, 0.95) // 橙
            } else {
                Color::srgba(0.75, 0.20, 0.05, 0.55) // 外焰
            };
            canvas.set(x, y, color);
        }
    }
    // 火星
    for (x, y) in [(1i32, 3i32), (14, 2), (13, 13), (2, 12), (15, 8)] {
        canvas.set(x, y, Color::srgba(1.0, 0.72, 0.2, 0.85));
    }
    canvas.into_image()
}

/// 正交地形图集（8×4 个 32×32 方格）。
///
/// 所有图块都是**满格不透明**（alpha = 255）的正方形：非等距菱形，格与格拼接时
/// 不会露出背景，也就没有菱形接缝。地面/水/岸线用亮度绘制，spawn 时乘材质色
/// （与等距路径的 tint 规则一致）；岸线把"陆地一侧"画成更亮的泡沫带，方向由 4 邻域决定。
///
/// 这是 P2 的程序化占位；P5 换 0x72/Kenney CC0 时只替换本函数，图块 id 不变。
pub fn ortho_tileset_image() -> Image {
    let cell = ORTHO_TILE_ART.x;
    let mut canvas = Canvas::new(cell * ORTHO_COLUMNS, cell * ORTHO_ROWS);

    const GROUND_VARIANTS: u32 = 4;
    for variant in 0..GROUND_VARIANTS {
        draw_ortho_cell(
            &mut canvas,
            ortho_tiles::DIRT[variant as usize],
            OrthoArt::Dirt,
            variant,
        );
        draw_ortho_cell(
            &mut canvas,
            ortho_tiles::GRASS[variant as usize],
            OrthoArt::Grass,
            variant,
        );
        draw_ortho_cell(
            &mut canvas,
            ortho_tiles::DRY_GRASS[variant as usize],
            OrthoArt::DryGrass,
            variant,
        );
        draw_ortho_cell(
            &mut canvas,
            ortho_tiles::WATER_SHALLOW[variant as usize],
            OrthoArt::Shallow,
            variant,
        );
        draw_ortho_cell(
            &mut canvas,
            ortho_tiles::WATER_DEEP[variant as usize],
            OrthoArt::Deep,
            variant,
        );
    }
    let shores = [
        (ortho_tiles::SHORE_N, OrthoArt::ShoreN),
        (ortho_tiles::SHORE_E, OrthoArt::ShoreE),
        (ortho_tiles::SHORE_S, OrthoArt::ShoreS),
        (ortho_tiles::SHORE_W, OrthoArt::ShoreW),
        (ortho_tiles::SHORE_NW, OrthoArt::ShoreNW),
        (ortho_tiles::SHORE_ES, OrthoArt::ShoreES),
        (ortho_tiles::SHORE_SW, OrthoArt::ShoreSW),
        (ortho_tiles::SHORE_EN, OrthoArt::ShoreEN),
        (ortho_tiles::SHORE_RING, OrthoArt::ShoreRing),
    ];
    for (index, art) in shores {
        draw_ortho_cell(&mut canvas, index, art, 0);
    }
    draw_ortho_cell(&mut canvas, ortho_tiles::ROCK, OrthoArt::Rock, 0);
    draw_ortho_cell(&mut canvas, ortho_tiles::BLOCK, OrthoArt::Block, 0);
    draw_ortho_cell(&mut canvas, ortho_tiles::SPARE, OrthoArt::Dirt, 0);
    canvas.into_image()
}

/// 正交图块的画法（只决定形状/明暗，不决定色相）。
#[derive(Clone, Copy)]
enum OrthoArt {
    Dirt,
    Grass,
    DryGrass,
    Shallow,
    Deep,
    ShoreN,
    ShoreE,
    ShoreS,
    ShoreW,
    ShoreNW,
    ShoreES,
    ShoreSW,
    ShoreEN,
    ShoreRing,
    Rock,
    Block,
}

/// 把一块 32×32 图块画到图集的 `index` 槽位。
fn draw_ortho_cell(canvas: &mut Canvas, index: u32, art: OrthoArt, variant: u32) {
    let cell = ORTHO_TILE_ART.x as i32;
    let ox = (index % ORTHO_COLUMNS) as i32 * cell;
    let oy = (index / ORTHO_COLUMNS) as i32 * cell;
    for y in 0..cell {
        for x in 0..cell {
            let shade = ortho_pixel(art, x, y, cell, variant);
            canvas.set(ox + x, oy + y, Color::srgb(shade, shade, shade));
        }
    }
}

/// 单个图块像素的亮度（0..1）；实际颜色 = 亮度 × 材质色（Sprite tint）。
fn ortho_pixel(art: OrthoArt, x: i32, y: i32, cell: i32, variant: u32) -> f32 {
    let noise = ortho_noise(x, y, variant);
    match art {
        OrthoArt::Dirt => {
            let mut shade = 0.93 + noise;
            // 细格边：让每格在正交视图下可读（但只有 1 美术像素 = 2 世界像素）。
            if x == 0 || y == 0 {
                shade -= 0.08;
            }
            if x == cell - 1 || y == cell - 1 {
                shade += 0.04;
            }
            if ortho_hash(x, y, variant, 53).is_multiple_of(61) {
                shade += 0.08;
            }
            shade
        }
        OrthoArt::Grass | OrthoArt::DryGrass => {
            let base = if matches!(art, OrthoArt::Grass) {
                0.90
            } else {
                0.97
            };
            let mut shade = base + noise;
            if x == 0 || y == 0 {
                shade -= 0.05;
            }
            // 草叶：按列确定性放置 2px 短竖线，避免逐格噪点。
            let blade = ortho_hash(x, 0, variant, 11);
            if blade.is_multiple_of(9) {
                let top = 3 + ((blade >> 8) % (cell as u32 - 8)) as i32;
                if y == top || y == top + 1 {
                    shade -= 0.26;
                } else if y == top - 1 {
                    shade += 0.07;
                }
            }
            shade
        }
        OrthoArt::Shallow => {
            let mut shade = 0.74 + noise;
            // 横向波纹：两三条 1px 亮线。
            if (y + (variant as i32) * 2) % 7 <= 1 {
                shade += 0.16;
            }
            if y == cell - 1 {
                shade -= 0.08;
            }
            shade
        }
        OrthoArt::Deep => {
            let shade = 0.50 + noise;
            if ortho_hash(x, y, variant, 29).is_multiple_of(89) {
                shade + 0.12
            } else {
                shade
            }
        }
        OrthoArt::Rock => {
            let mut shade = 0.82 + noise * 1.6;
            // 斜向裂纹 + 底边接地阴影。
            if (x + y) % 11 == 0 {
                shade -= 0.22;
            }
            if y >= cell - 3 {
                shade -= 0.16;
            }
            shade
        }
        OrthoArt::Block => {
            let mut shade = 0.66 + noise;
            if x == 0 || y == 0 || x == cell - 1 || y == cell - 1 {
                shade -= 0.12;
            }
            shade
        }
        shore => {
            // 水面亮度 + 陆地一侧的泡沫带（越靠边越亮），内侧一圈压暗做岸线。
            let water = 0.74 + noise;
            let sides = shore_sides(shore);
            let mut nearest = cell;
            if sides.0 {
                nearest = nearest.min(y);
            }
            if sides.1 {
                nearest = nearest.min(cell - 1 - x);
            }
            if sides.2 {
                nearest = nearest.min(cell - 1 - y);
            }
            if sides.3 {
                nearest = nearest.min(x);
            }
            if nearest < 3 {
                1.0 - nearest as f32 * 0.05
            } else if nearest < 5 {
                0.60
            } else {
                water
            }
        }
    }
    .clamp(0.0, 1.0)
}

/// 岸线方向位：`(north, east, south, west)` 哪几侧是陆地。
fn shore_sides(art: OrthoArt) -> (bool, bool, bool, bool) {
    match art {
        OrthoArt::ShoreN => (true, false, false, false),
        OrthoArt::ShoreE => (false, true, false, false),
        OrthoArt::ShoreS => (false, false, true, false),
        OrthoArt::ShoreW => (false, false, false, true),
        OrthoArt::ShoreNW => (true, false, false, true),
        OrthoArt::ShoreES => (false, true, true, false),
        OrthoArt::ShoreSW => (false, false, true, true),
        OrthoArt::ShoreEN => (true, true, false, false),
        OrthoArt::ShoreRing => (true, true, true, true),
        // 非岸线图块走不到这里；返回全 false 让调用方退化为平面水。
        _ => (false, false, false, false),
    }
}

/// 确定性噪声：±4% 明度抖动（同 variant 每次出图一致）。
fn ortho_noise(x: i32, y: i32, variant: u32) -> f32 {
    let h = hash2(x + (variant as i32) * 131, y + (variant as i32) * 71);
    ((h % 21) as f32 / 20.0 - 0.5) * 0.08
}

/// 带 salt 的确定性 hash（图块装饰点/草叶用）。
fn ortho_hash(x: i32, y: i32, variant: u32, salt: u32) -> u32 {
    hash2(
        x.wrapping_add((variant as i32) * 7919)
            .wrapping_add(salt as i32),
        y.wrapping_add((salt as i32) * 104729),
    )
}

/// 红叉（16×16 透明底；两条红色对角笔画交叉，不可达目标提示用）。
///
/// 笔画止于距中心 `CROSS_ARM` 像素处：四角保持透明，sprite 拉伸后不会被裁成方块。
pub fn cross_image() -> Image {
    /// 半臂长（像素）：X 宽 10 px，左右各留 3 px 边距。
    const CROSS_ARM: f32 = 5.0;
    /// 笔画半宽（像素，到对角线的法向距离）：约 2–3 px 粗。
    const CROSS_HALF_STROKE: f32 = 1.0;
    let mut canvas = Canvas::new(TEX, TEX);
    let (cx, cy) = (8.0f32, 8.0f32);
    for y in 0..TEX as i32 {
        for x in 0..TEX as i32 {
            let dx = x as f32 + 0.5 - cx;
            let dy = y as f32 + 0.5 - cy;
            if dx.abs() > CROSS_ARM || dy.abs() > CROSS_ARM {
                continue;
            }
            // 到两条对角线 `dy = ±dx` 的法向距离取小者。
            let normal = (dx - dy).abs().min((dx + dy).abs()) * std::f32::consts::FRAC_1_SQRT_2;
            if normal <= CROSS_HALF_STROKE {
                canvas.set(x, y, Color::srgb(0.92, 0.20, 0.18));
            }
        }
    }
    canvas.into_image()
}

/// 命中扩散环（白色环；render 用 Sprite color 上色、custom_size 扩散、alpha 衰减）。
pub fn impact_ring_image() -> Image {
    let mut canvas = Canvas::new(TEX, TEX);
    let (cx, cy) = (8.0f32, 8.0f32);
    for y in 0..TEX as i32 {
        for x in 0..TEX as i32 {
            let dx = x as f32 + 0.5 - cx;
            let dy = y as f32 + 0.5 - cy;
            let d = (dx * dx + dy * dy).sqrt();
            if (5.2..=7.4).contains(&d) {
                let alpha = 1.0 - ((d - 5.2) / 2.2).abs();
                canvas.set(x, y, Color::srgba(1.0, 1.0, 1.0, alpha.clamp(0.0, 1.0)));
            }
        }
    }
    canvas.into_image()
}

/// 树冠（灰阶圆形 + 明暗；Sprite color 乘上材质色 = 深绿冠）。
pub fn canopy_image() -> Image {
    let mut canvas = Canvas::new(TEX, TEX);
    let (cx, cy) = (8.0f32, 8.0f32);
    for y in 0..TEX as i32 {
        for x in 0..TEX as i32 {
            let dx = x as f32 + 0.5 - cx;
            let dy = y as f32 + 0.5 - cy;
            let d = (dx * dx + dy * dy).sqrt();
            if d > 7.4 {
                continue;
            }
            // 中心亮、边缘暗；再叠确定性"叶簇"噪点
            let shade = (1.0 - d / 8.0).clamp(0.35, 1.0);
            let noise = ((hash2(x, y) % 40) as f32 / 40.0 - 0.5) * 0.18;
            let v = (shade + noise).clamp(0.0, 1.0);
            canvas.set(x, y, Color::srgba(v, v, v, 1.0));
        }
    }
    canvas.into_image()
}

/// 岩石（灰阶不规则椭圆 + 明暗；Sprite color tint）。
pub fn rock_image() -> Image {
    let mut canvas = Canvas::new(TEX, TEX);
    let (cx, cy) = (8.0f32, 9.5f32);
    for y in 0..TEX as i32 {
        for x in 0..TEX as i32 {
            let nx = (x as f32 + 0.5 - cx) / 7.6;
            let ny = (y as f32 + 0.5 - cy) / 5.6;
            // 用 hash 把边缘打碎，做出不规则轮廓
            let edge = 0.82 + (hash2(x, y) % 30) as f32 / 100.0;
            if nx * nx + ny * ny > edge {
                continue;
            }
            let shade = (0.95 - ny * 0.30).clamp(0.4, 1.0);
            let noise = ((hash2(x + 7, y + 3) % 36) as f32 / 36.0 - 0.5) * 0.22;
            let v = (shade + noise).clamp(0.0, 1.0);
            canvas.set(x, y, Color::srgba(v, v, v, 1.0));
        }
    }
    canvas.into_image()
}

// ---------------------------------------------------------------------------
// 程序化技能图标（没有 PixelForge 真素材的技能 → 统一像素牌面）
// ---------------------------------------------------------------------------

/// 走程序化图标的技能 id（真素材只有前 4 个技能的 PixelForge 图标）。
pub const PROCEDURAL_ICON_IDS: [&str; 13] = [
    "warcry",
    "charge",
    "trample",
    "water_jet",
    "shock",
    "detonate",
    "scorch",
    "fire_seed",
    "conflagration",
    "fire_wall",
    "meteor",
    "execution_ember",
    "magma_step",
];

/// 生成技能图标（16×16 透明底）：新技能不再只有文字名，HUD 有统一视觉语言。
pub fn skill_icon_image(id: &str) -> Image {
    let mut canvas = Canvas::new(TEX, TEX);
    match id {
        "warcry" => draw_icon_warcry(&mut canvas),
        "charge" => draw_icon_charge(&mut canvas),
        "trample" => draw_icon_trample(&mut canvas),
        "water_jet" => draw_icon_water_jet(&mut canvas),
        "shock" => draw_icon_shock(&mut canvas),
        "detonate" => draw_icon_detonate(&mut canvas),
        "scorch" => draw_icon_scorch(&mut canvas),
        "fire_seed" => draw_icon_fire_seed(&mut canvas),
        "conflagration" => draw_icon_conflagration(&mut canvas),
        "fire_wall" => draw_icon_fire_wall(&mut canvas),
        "meteor" => draw_icon_meteor(&mut canvas),
        "execution_ember" => draw_icon_execution_ember(&mut canvas),
        "magma_step" => draw_icon_magma_step(&mut canvas),
        // 未知 id：画一个问号占位（不 panic；调用方一般只传上面的 id）。
        _ => draw_icon_unknown(&mut canvas),
    }
    canvas.into_image()
}

/// 战吼：金色声波弧 + 号角口。
fn draw_icon_warcry(canvas: &mut Canvas) {
    let gold = Color::srgb(0.98, 0.78, 0.30);
    let pale = Color::srgb(1.0, 0.92, 0.62);
    canvas.circle(3, 8, 2, gold);
    for radius in [5i32, 8, 11] {
        for step in -18..=18 {
            let angle = step as f32 / 20.0; // -0.9..0.9 弧度
            let x = 3 + (angle.cos() * radius as f32) as i32;
            let y = 8 + (angle.sin() * radius as f32) as i32;
            canvas.set(x, y, if radius >= 8 { pale } else { gold });
        }
    }
}

/// 冲锋：向右箭头 + 速度线。
fn draw_icon_charge(canvas: &mut Canvas) {
    let gold = Color::srgb(0.98, 0.82, 0.36);
    let white = Color::srgb(0.95, 0.95, 0.90);
    // 速度线
    for (y, len) in [(3i32, 4i32), (6, 3), (11, 4)] {
        canvas.rect(1, y, len, 1, white);
    }
    // 箭杆
    canvas.rect(3, 7, 8, 2, gold);
    // 箭头（越远越窄）
    for step in 0..5 {
        let half = 4 - step;
        for dy in -half..=half {
            canvas.set(11 + step, 8 + dy, gold);
        }
    }
}

/// 猛踹：靴子 + 冲击线。
fn draw_icon_trample(canvas: &mut Canvas) {
    let leather = Color::srgb(0.72, 0.45, 0.24);
    let sole = Color::srgb(0.28, 0.22, 0.16);
    let impact = Color::srgb(1.0, 0.86, 0.45);
    // 小腿
    canvas.rect(8, 2, 4, 8, leather);
    // 脚掌（向左）
    canvas.rect(3, 9, 9, 3, leather);
    canvas.rect(3, 12, 9, 1, sole);
    // 冲击线（左侧）
    for (x, y) in [(1i32, 6i32), (0, 9), (1, 12)] {
        canvas.rect(x, y, 2, 1, impact);
    }
}

/// 造水术：水滴。
fn draw_icon_water_jet(canvas: &mut Canvas) {
    let water = Color::srgb(0.35, 0.72, 0.98);
    let foam = Color::srgb(0.80, 0.94, 1.0);
    // 水滴主体：上尖下圆
    for y in 2..=6 {
        let half = (y - 1) / 2;
        for dx in -half..=half {
            canvas.set(8 + dx, y, water);
        }
    }
    canvas.circle(8, 10, 4, water);
    canvas.circle(6, 9, 1, foam);
    canvas.set(7, 7, foam);
}

/// 电击：闪电折线。
fn draw_icon_shock(canvas: &mut Canvas) {
    let bolt = Color::srgb(1.0, 0.92, 0.30);
    let glow = Color::srgb(0.85, 0.75, 1.0);
    let pixels = [
        (9, 1),
        (9, 2),
        (10, 3),
        (9, 4),
        (8, 5),
        (9, 6),
        (10, 7),
        (9, 8),
        (8, 9),
        (8, 10),
        (7, 11),
        (6, 12),
        (6, 13),
    ];
    for (x, y) in pixels {
        canvas.set(x, y, bolt);
        canvas.set(x + 1, y, glow);
    }
    // 两个小电弧
    for (x, y) in [(4i32, 5i32), (12, 8), (5, 12)] {
        canvas.set(x, y, glow);
    }
}

/// 引爆：爆炸星（中心亮黄 + 四向尖刺）。
fn draw_icon_detonate(canvas: &mut Canvas) {
    let core = Color::srgb(1.0, 0.94, 0.55);
    let ember = Color::srgb(1.0, 0.55, 0.20);
    canvas.circle(8, 8, 3, ember);
    canvas.circle(8, 8, 2, core);
    for (dx, dy) in [(0i32, -1i32), (0, 1), (-1, 0), (1, 0)] {
        for step in 4..=6 {
            canvas.set(8 + dx * step, 8 + dy * step, ember);
            if step <= 5 {
                canvas.set(8 + dx * step + dy, 8 + dy * step + dx, ember);
                canvas.set(8 + dx * step - dy, 8 + dy * step - dx, ember);
            }
        }
    }
}

/// 灼烧：火焰扇形（宽范围 AoE 的语义）。
fn draw_icon_scorch(canvas: &mut Canvas) {
    let deep = Color::srgb(0.92, 0.32, 0.12);
    let hot = Color::srgb(1.0, 0.72, 0.22);
    let pale = Color::srgb(1.0, 0.94, 0.62);
    // 三条向上收拢的火舌
    for (cx, height) in [(4i32, 9i32), (8, 12), (12, 9)] {
        for y in (16 - height)..16 {
            let half = ((y - (16 - height)) / 3).max(0);
            for dx in -half..=half {
                canvas.set(cx + dx, y, if y > 11 { pale } else { hot });
            }
        }
        canvas.set(cx, 16 - height, deep);
    }
    canvas.rect(3, 14, 11, 1, deep);
}

/// 火种：种子 + 火星（延时爆炸的引信感）。
fn draw_icon_fire_seed(canvas: &mut Canvas) {
    let seed = Color::srgb(0.72, 0.42, 0.20);
    let spark = Color::srgb(1.0, 0.78, 0.25);
    canvas.circle(6, 10, 3, seed);
    canvas.circle(6, 8, 1, spark);
    // 引信火星
    for (x, y) in [(10i32, 6i32), (12, 4), (14, 2), (11, 3), (13, 1)] {
        canvas.set(x, y, spark);
    }
    canvas.set(9, 8, spark);
}
/// 焚城：大范围火环 + 中心火焰（AoE 语义）。
fn draw_icon_conflagration(canvas: &mut Canvas) {
    let ring = Color::srgb(0.92, 0.35, 0.14);
    let hot = Color::srgb(1.0, 0.72, 0.24);
    let pale = Color::srgb(1.0, 0.95, 0.66);
    for step in 0..28 {
        let angle = step as f32 / 28.0 * std::f32::consts::TAU;
        let x = 8 + (angle.cos() * 6.0) as i32;
        let y = 8 + (angle.sin() * 6.0) as i32;
        canvas.set(x, y, ring);
    }
    // 中心火焰
    canvas.circle(8, 9, 3, hot);
    for y in 3..=8 {
        let half = (9 - y) / 3;
        for dx in -half..=half {
            canvas.set(8 + dx, y, pale);
        }
    }
    canvas.set(6, 10, pale);
    canvas.set(10, 10, pale);
}

/// 火墙：三根火舌连成一堵墙。
fn draw_icon_fire_wall(canvas: &mut Canvas) {
    let deep = Color::srgb(0.88, 0.28, 0.10);
    let hot = Color::srgb(1.0, 0.66, 0.20);
    let pale = Color::srgb(1.0, 0.94, 0.60);
    for cx in [4i32, 8, 12] {
        let height = if cx == 8 { 13 } else { 10 };
        for y in (16 - height)..15 {
            let half = ((y - (16 - height)) / 3).max(0);
            for dx in -half..=half {
                canvas.set(cx + dx, y, if y > 12 { pale } else { hot });
            }
        }
        canvas.set(cx, 16 - height, deep);
    }
    canvas.rect(2, 15, 13, 1, deep);
}
/// 陨石：斜落的火石 + 尾焰。
fn draw_icon_meteor(canvas: &mut Canvas) {
    let rock = Color::srgb(0.55, 0.42, 0.34);
    let deep = Color::srgb(0.92, 0.34, 0.12);
    let hot = Color::srgb(1.0, 0.78, 0.30);
    let pale = Color::srgb(1.0, 0.95, 0.66);
    // 尾焰（从右上到左下）
    for step in 0..8i32 {
        let x = 13 - step;
        let y = 2 + step;
        canvas.set(x, y, if step < 3 { pale } else { hot });
        canvas.set(x + 1, y, deep);
    }
    // 火石
    canvas.circle(6, 11, 3, rock);
    canvas.circle(5, 10, 2, deep);
    canvas.set(7, 12, hot);
    canvas.set(4, 12, hot);
}
/// 处决·烬：向下的重斩 + 飞散余烬。
fn draw_icon_execution_ember(canvas: &mut Canvas) {
    let steel = Color::srgb(0.86, 0.88, 0.94);
    let hot = Color::srgb(1.0, 0.55, 0.18);
    let pale = Color::srgb(1.0, 0.90, 0.55);
    // 斜劈的刀身（右上 → 左下）
    for step in 0..10i32 {
        canvas.set(3 + step, 12 - step, steel);
        canvas.set(4 + step, 12 - step, steel);
    }
    // 刀刃高光
    canvas.set(4, 12, pale);
    canvas.set(12, 3, pale);
    // 余烬飞散
    for (x, y) in [(3i32, 3i32), (5, 2), (2, 6), (6, 4), (2, 9), (5, 8)] {
        canvas.set(x, y, hot);
    }
    canvas.set(3, 4, pale);
}
/// 熔岩步：脚印 + 岩浆裂纹。
fn draw_icon_magma_step(canvas: &mut Canvas) {
    let lava = Color::srgb(1.0, 0.45, 0.12);
    let hot = Color::srgb(1.0, 0.85, 0.35);
    let dark = Color::srgb(0.24, 0.10, 0.06);
    // 脚掌
    canvas.circle(8, 5, 3, dark);
    canvas.rect(5, 8, 7, 6, dark);
    canvas.set(8, 3, lava);
    // 岩浆裂纹
    for (x, y) in [
        (3i32, 13i32),
        (4, 12),
        (5, 14),
        (10, 13),
        (11, 12),
        (12, 14),
    ] {
        canvas.set(x, y, lava);
    }
    canvas.set(7, 9, hot);
    canvas.set(9, 11, hot);
}
/// 未知技能：问号占位。
fn draw_icon_unknown(canvas: &mut Canvas) {
    let dim = Color::srgb(0.62, 0.62, 0.58);
    canvas.circle(8, 6, 3, dim);
    canvas.rect(7, 9, 2, 2, dim);
    canvas.rect(7, 13, 2, 1, dim);
}
/// 纯白（色块 sprite 用）。
pub fn white_image() -> Image {
    let mut canvas = Canvas::new(TEX, TEX);
    canvas.fill(Color::WHITE);
    canvas.into_image()
}

// --- 地面/液体 --------------------------------------------------------------

fn draw_ground(canvas: &mut Canvas, base: Color, variant: u32) {
    let srgb = base.to_srgba();
    for y in 0..TEX as i32 {
        for x in 0..TEX as i32 {
            let h = hash2(
                x ^ ((variant as i32) * 7919),
                y ^ ((variant as i32) * 104729),
            );
            let r = (h % 1000) as f32 / 1000.0;
            // ±8% 明度抖动 + 少量深色斑点
            let shade = if r > 0.93 {
                0.80
            } else if r < 0.06 {
                1.14
            } else {
                0.93 + r * 0.14
            };
            canvas.set(x, y, scale_srgb(srgb, shade));
        }
    }
    // 草叶短竖线：绿色系（或偏黄干草）看起来更像草地
    let greenish = srgb.green >= srgb.red * 0.9 && srgb.green > srgb.blue;
    if greenish {
        for i in 0..7u32 {
            let h = hash2(i as i32 + 31, variant as i32 * 17 + 5);
            let x = (h % TEX) as i32;
            let y = ((h >> 8) % TEX) as i32;
            let dark = scale_srgb(srgb, 0.62);
            let light = scale_srgb(srgb, 1.25);
            canvas.set_exact(x, y, dark);
            canvas.set_exact(x, y - 1, light);
        }
    }
}

fn draw_water(canvas: &mut Canvas, base: Color, variant: u32) {
    let srgb = base.to_srgba();
    for y in 0..TEX as i32 {
        for x in 0..TEX as i32 {
            let h = hash2(x ^ ((variant as i32) * 3571), y + 13);
            let r = (h % 1000) as f32 / 1000.0;
            let shade = 0.90 + r * 0.12;
            canvas.set(x, y, scale_srgb(srgb, shade));
        }
    }
    // 两条浅色波纹（横向 + 轻微起伏）
    let light = scale_srgb(srgb, 1.45);
    for (row, phase) in [(4i32, 0i32), (10, 3)] {
        for x in 0..TEX as i32 {
            let y = row + (((x + phase) / 4) % 2);
            canvas.set_exact(x, y, light);
            canvas.set_exact(x, y + 1, scale_srgb(srgb, 1.18));
        }
    }
    // 深色底边（水池的边）
    for x in 0..TEX as i32 {
        canvas.set_exact(x, TEX as i32 - 1, scale_srgb(srgb, 0.72));
    }
}

// --- 单位 token -------------------------------------------------------------

fn draw_player(canvas: &mut Canvas) {
    let ink = Color::srgb(0.09, 0.09, 0.15);
    let robe = Color::srgb(0.20, 0.33, 0.78);
    let robe_dark = Color::srgb(0.13, 0.22, 0.55);
    let gold = Color::srgb(0.95, 0.76, 0.28);
    let gold_dark = Color::srgb(0.72, 0.53, 0.16);
    let skin = Color::srgb(0.90, 0.76, 0.62);
    let staff = Color::srgb(0.44, 0.28, 0.13);
    let ember = Color::srgb(1.00, 0.55, 0.16);

    // 法杖（先画在身后：右侧）
    canvas.rect(13, 2, 2, 12, ink);
    canvas.rect(13, 3, 1, 10, staff);
    canvas.circle(13, 2, 2, ember);
    canvas.set(13, 1, Color::srgb(1.0, 0.94, 0.6));

    // 长袍
    canvas.rect(4, 6, 9, 9, ink);
    canvas.rect(5, 7, 7, 7, robe);
    canvas.rect(5, 12, 7, 2, robe_dark);
    canvas.rect(5, 13, 7, 1, gold_dark);
    // 肩甲金边
    canvas.rect(4, 6, 2, 2, gold_dark);
    canvas.rect(11, 6, 2, 2, gold_dark);
    // 胸口余烬纹章
    canvas.set(8, 9, gold);
    canvas.set(7, 10, ember);
    canvas.set(9, 10, ember);

    // 头
    canvas.rect(5, 2, 7, 5, ink);
    canvas.rect(6, 3, 5, 3, skin);
    // 尖帽
    canvas.rect(5, 0, 7, 3, gold);
    canvas.rect(6, 0, 5, 1, gold_dark);
    canvas.set(8, 0, ink);
    canvas.rect(5, 2, 7, 1, gold_dark);
    // 眼睛
    canvas.set(7, 4, ink);
    canvas.set(9, 4, ink);
}

fn draw_wolf(canvas: &mut Canvas) {
    let ink = Color::srgb(0.13, 0.13, 0.16);
    let fur = Color::srgb(0.55, 0.56, 0.60);
    let fur_dark = Color::srgb(0.36, 0.37, 0.41);
    let belly = Color::srgb(0.72, 0.73, 0.76);
    let eye = Color::srgb(0.85, 0.25, 0.18);

    // 躯干
    canvas.rect(1, 7, 12, 6, ink);
    canvas.rect(2, 8, 11, 4, fur);
    canvas.rect(2, 11, 10, 1, belly);
    // 腿（4 条）
    for x in [2, 5, 9, 12] {
        canvas.rect(x, 12, 2, 4, ink);
        canvas.rect(x, 12, 1, 3, fur_dark);
    }
    // 尾巴
    canvas.rect(0, 6, 3, 2, ink);
    canvas.rect(0, 6, 2, 1, fur_dark);
    // 头
    canvas.rect(9, 4, 7, 6, ink);
    canvas.rect(10, 5, 5, 4, fur);
    // 耳朵
    canvas.set(10, 3, ink);
    canvas.set(10, 4, fur);
    canvas.set(13, 3, ink);
    canvas.set(13, 4, fur);
    // 口鼻 + 眼
    canvas.rect(13, 7, 3, 2, fur_dark);
    canvas.set(14, 8, ink);
    canvas.set(12, 6, eye);
}

fn draw_goblin_archer(canvas: &mut Canvas) {
    let ink = Color::srgb(0.10, 0.14, 0.08);
    let skin = Color::srgb(0.50, 0.68, 0.29);
    let skin_light = Color::srgb(0.62, 0.78, 0.36);
    let leather = Color::srgb(0.42, 0.29, 0.18);
    let bow = Color::srgb(0.54, 0.35, 0.16);
    let string = Color::srgb(0.88, 0.88, 0.84);
    let eye = Color::srgb(0.98, 0.84, 0.24);

    // 弓（右侧竖向弧 + 弦）
    for y in 2..14 {
        let bend = ((y as f32 - 8.0) / 6.0).powi(2) * 1.6;
        let x = 13.6 + bend;
        canvas.set(x as i32, y, bow);
        canvas.set(x as i32 + 1, y, bow);
    }
    for y in 3..13 {
        canvas.set(15, y, string);
    }

    // 身体
    canvas.rect(4, 6, 8, 9, ink);
    canvas.rect(5, 7, 6, 7, skin);
    // 腰带
    canvas.rect(5, 11, 6, 1, leather);
    // 头
    canvas.rect(4, 2, 8, 5, ink);
    canvas.rect(5, 3, 6, 3, skin_light);
    // 尖耳
    canvas.rect(1, 3, 3, 2, ink);
    canvas.rect(2, 3, 2, 1, skin);
    canvas.rect(12, 3, 2, 2, ink);
    canvas.rect(12, 3, 1, 1, skin);
    // 眼
    canvas.set(6, 4, eye);
    canvas.set(9, 4, eye);
    // 箭头
    canvas.rect(13, 7, 2, 1, Color::srgb(0.85, 0.86, 0.9));
}

fn draw_shield_guard(canvas: &mut Canvas) {
    let ink = Color::srgb(0.10, 0.10, 0.13);
    let armor = Color::srgb(0.42, 0.45, 0.51);
    let armor_light = Color::srgb(0.60, 0.64, 0.70);
    let helm = Color::srgb(0.58, 0.62, 0.69);
    let shield = Color::srgb(0.66, 0.70, 0.76);
    let rim = Color::srgb(0.86, 0.68, 0.24);
    let sword = Color::srgb(0.80, 0.83, 0.88);

    // 剑（左侧）
    canvas.rect(1, 2, 2, 10, ink);
    canvas.rect(1, 3, 1, 8, sword);
    canvas.rect(0, 5, 4, 1, rim);
    // 盾（右侧）
    canvas.rect(11, 4, 5, 10, ink);
    canvas.rect(12, 5, 3, 8, shield);
    canvas.rect(13, 6, 1, 6, rim);
    // 身体
    canvas.rect(3, 5, 9, 10, ink);
    canvas.rect(4, 6, 7, 9, armor);
    canvas.rect(4, 8, 7, 1, armor_light);
    canvas.rect(4, 12, 7, 1, ink);
    // 头盔
    canvas.rect(3, 1, 9, 5, ink);
    canvas.rect(4, 2, 7, 3, helm);
    canvas.rect(5, 4, 5, 1, ink);
    // 盔缨
    canvas.rect(7, 0, 2, 1, Color::srgb(0.75, 0.20, 0.18));
}

fn draw_training_dummy(canvas: &mut Canvas) {
    let ink = Color::srgb(0.16, 0.11, 0.07);
    let post = Color::srgb(0.52, 0.35, 0.19);
    let post_light = Color::srgb(0.66, 0.47, 0.26);
    let straw = Color::srgb(0.84, 0.74, 0.42);
    let sack = Color::srgb(0.75, 0.62, 0.34);
    let target = Color::srgb(0.72, 0.22, 0.18);

    // 立桩
    canvas.rect(6, 2, 4, 14, ink);
    canvas.rect(7, 2, 2, 13, post);
    canvas.rect(7, 2, 1, 13, post_light);
    // 横臂
    canvas.rect(2, 6, 12, 3, ink);
    canvas.rect(3, 6, 10, 2, post);
    canvas.rect(3, 6, 10, 1, post_light);
    // 稻草手
    canvas.circle(3, 7, 2, straw);
    canvas.circle(13, 7, 2, straw);
    // 草垛头
    canvas.rect(4, 1, 8, 5, ink);
    canvas.rect(5, 2, 6, 3, sack);
    for x in [5i32, 7, 9] {
        canvas.set(x, 1, straw);
    }
    // 靶心
    canvas.circle(8, 8, 2, target);
    canvas.set(8, 8, Color::WHITE);
}

// ---------------------------------------------------------------------------
// 颜色/画布工具
// ---------------------------------------------------------------------------

/// `#RRGGBB` → Color；格式不对返回中性灰（数据错了也只影响观感，不 panic）。
pub fn hex_color(hex: &str) -> Color {
    let bytes = hex.as_bytes();
    if bytes.len() != 7 || bytes[0] != b'#' {
        return FALLBACK_GRAY;
    }
    let parse = |index: usize| -> Option<u8> {
        let hi = (bytes[index] as char).to_digit(16)?;
        let lo = (bytes[index + 1] as char).to_digit(16)?;
        Some((hi * 16 + lo) as u8)
    };
    match (parse(1), parse(3), parse(5)) {
        (Some(r), Some(g), Some(b)) => {
            Color::srgb(r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0)
        }
        _ => FALLBACK_GRAY,
    }
}

/// 未知材质的兜底色。
pub const FALLBACK_GRAY: Color = Color::srgb(0.48, 0.48, 0.48);

/// 确定性 2D hash（同格永远同值；纹理噪点/变体选择都用它）。
pub fn hash2(x: i32, y: i32) -> u32 {
    let mut h = (x as u32).wrapping_mul(0x9E37_79B9) ^ (y as u32).wrapping_mul(0x85EB_CA6B);
    h ^= h >> 15;
    h = h.wrapping_mul(0x2C1B_3C6D);
    h ^= h >> 12;
    h
}

/// sRGB 明度缩放（保持 alpha）。
fn scale_srgb(color: Srgba, factor: f32) -> Color {
    Color::srgba(
        (color.red * factor).clamp(0.0, 1.0),
        (color.green * factor).clamp(0.0, 1.0),
        (color.blue * factor).clamp(0.0, 1.0),
        color.alpha,
    )
}

/// 一小块 RGBA 画布（左上原点，y 向下），生成 [`Image`]。
struct Canvas {
    width: u32,
    height: u32,
    pixels: Vec<u8>,
}

impl Canvas {
    fn new(width: u32, height: u32) -> Self {
        Self {
            width,
            height,
            pixels: vec![0; (width * height * 4) as usize],
        }
    }

    fn offset(&self, x: u32, y: u32) -> usize {
        ((y * self.width + x) * 4) as usize
    }

    /// 越界自动忽略（贴图代码写得随意也不会 panic）。
    fn set(&mut self, x: i32, y: i32, color: Color) {
        self.set_exact(x, y, color);
    }

    /// 越界自动忽略（负坐标同样安全）。
    fn set_exact(&mut self, x: i32, y: i32, color: Color) {
        if x < 0 || y < 0 || x >= self.width as i32 || y >= self.height as i32 {
            return;
        }
        let index = self.offset(x as u32, y as u32);
        let srgb = color.to_srgba();
        self.pixels[index] = to_u8(srgb.red);
        self.pixels[index + 1] = to_u8(srgb.green);
        self.pixels[index + 2] = to_u8(srgb.blue);
        self.pixels[index + 3] = to_u8(srgb.alpha);
    }

    fn fill(&mut self, color: Color) {
        for y in 0..self.height as i32 {
            for x in 0..self.width as i32 {
                self.set_exact(x, y, color);
            }
        }
    }

    fn rect(&mut self, x: i32, y: i32, width: i32, height: i32, color: Color) {
        for dy in 0..height {
            for dx in 0..width {
                self.set(x + dx, y + dy, color);
            }
        }
    }

    fn circle(&mut self, cx: i32, cy: i32, radius: i32, color: Color) {
        let r2 = radius * radius;
        for dy in -radius..=radius {
            for dx in -radius..=radius {
                if dx * dx + dy * dy <= r2 {
                    self.set(cx + dx, cy + dy, color);
                }
            }
        }
    }

    fn into_image(self) -> Image {
        Image::new(
            Extent3d {
                width: self.width,
                height: self.height,
                depth_or_array_layers: 1,
            },
            TextureDimension::D2,
            self.pixels,
            TextureFormat::Rgba8UnormSrgb,
            RenderAssetUsages::default(),
        )
    }
}

fn to_u8(value: f32) -> u8 {
    (value.clamp(0.0, 1.0) * 255.0).round() as u8
}

// ---------------------------------------------------------------------------
// 测试（无窗口）：纹理尺寸/内容/确定性/颜色解析
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    fn pixel(image: &Image, x: u32, y: u32) -> [u8; 4] {
        let data = image.data.as_ref().expect("程序化纹理必须带 CPU 数据");
        let index = ((y * TEX + x) * 4) as usize;
        [
            data[index],
            data[index + 1],
            data[index + 2],
            data[index + 3],
        ]
    }

    fn alpha_sum(image: &Image) -> u64 {
        image
            .data
            .as_ref()
            .expect("data")
            .as_chunks::<4>()
            .0
            .iter()
            .map(|px| px[3] as u64)
            .sum()
    }

    #[test]
    fn unit_textures_are_16x16_rgba_and_not_empty() {
        for look in UnitLook::ALL {
            let image = unit_image(look);
            assert_eq!(image.size(), UVec2::splat(TEX), "{look:?} 尺寸不对");
            assert_eq!(
                image.data.as_ref().unwrap().len(),
                (TEX * TEX * 4) as usize,
                "{look:?} 数据长度不对"
            );
            assert!(alpha_sum(&image) > 200, "{look:?} 几乎是透明图");
        }
    }

    #[test]
    fn unit_looks_are_distinguishable() {
        let player = unit_image(UnitLook::Player);
        let wolf = unit_image(UnitLook::Wolf);
        assert_ne!(
            player.data.as_ref().unwrap(),
            wolf.data.as_ref().unwrap(),
            "不同单位外观不能生成同一张纹理"
        );
    }

    #[test]
    fn unit_texture_index_matches_look() {
        for (expected, look) in UnitLook::ALL.into_iter().enumerate() {
            assert_eq!(look.index(), expected);
        }
    }

    #[test]
    fn material_textures_are_deterministic_and_variant_sensitive() {
        let base = hex_color("#4a7c3f");
        let a = material_image(base, MaterialLook::Ground, 0);
        let b = material_image(base, MaterialLook::Ground, 0);
        assert_eq!(
            a.data.as_ref().unwrap(),
            b.data.as_ref().unwrap(),
            "同 variant 必须完全一致"
        );
        let c = material_image(base, MaterialLook::Ground, 2);
        assert_ne!(
            a.data.as_ref().unwrap(),
            c.data.as_ref().unwrap(),
            "不同 variant 应有噪点差异"
        );
        // 所有像素都不透明（地面没有透明像素）
        assert_eq!(alpha_sum(&a), (TEX * TEX * 255) as u64);
    }

    #[test]
    fn water_texture_keeps_blue_base() {
        let base = hex_color("#2f6f8f");
        let image = material_image(base, MaterialLook::Water, 1);
        let px = pixel(&image, 0, 0);
        // 蓝色分量应大于红色分量（蓝色水面）
        assert!(px[2] > px[0], "水面纹理蓝色分量应高于红色：{px:?}");
    }

    /// 读正交图集某个槽位的像素（图集宽度不是 `TEX`，单独算下标）。
    fn atlas_pixel(image: &Image, index: u32, x: u32, y: u32) -> [u8; 4] {
        let cell = ORTHO_TILE_ART.x;
        let width = cell * ORTHO_COLUMNS;
        let ox = (index % ORTHO_COLUMNS) * cell;
        let oy = (index / ORTHO_COLUMNS) * cell;
        let data = image.data.as_ref().expect("程序化图集必须带 CPU 数据");
        let at = ((oy + y) * width + ox + x) as usize * 4;
        [data[at], data[at + 1], data[at + 2], data[at + 3]]
    }

    #[test]
    fn ortho_tileset_is_opaque_squares_on_the_declared_grid() {
        let image = ortho_tileset_image();
        assert_eq!(
            image.size(),
            UVec2::new(
                ORTHO_TILE_ART.x * ORTHO_COLUMNS,
                ORTHO_TILE_ART.y * ORTHO_ROWS
            ),
            "图集尺寸必须与图集布局一致"
        );
        // 每个槽位的四角都必须不透明：正交方格不能像等距菱形那样留透明角，
        // 否则相邻格拼接处会重新出现菱形接缝。
        for index in 0..ORTHO_TILE_COUNT {
            for (x, y) in [(0, 0), (ORTHO_TILE_ART.x - 1, 0), (0, ORTHO_TILE_ART.y - 1)] {
                let px = atlas_pixel(&image, index, x, y);
                assert_eq!(px[3], 255, "图块 {index} 的角 ({x},{y}) 必须不透明：{px:?}");
            }
        }
    }

    #[test]
    fn ortho_tileset_variants_and_shores_are_distinct() {
        let image = ortho_tileset_image();
        // 同一材质的 4 个变体不是同一张图（否则地面没有细节）。
        let dirt = atlas_pixel(&image, ortho_tiles::DIRT[0], 0, 0);
        let dirt_1 = atlas_pixel(&image, ortho_tiles::DIRT[1], 0, 0);
        assert_ne!(dirt, dirt_1, "地面变体应不同");

        // 北岸：北边是泡沫（亮），南边是水（暗）；四面岸（Ring）四边都亮。
        let north_edge = atlas_pixel(&image, ortho_tiles::SHORE_N, 8, 0)[0];
        let south_edge = atlas_pixel(&image, ortho_tiles::SHORE_N, 8, ORTHO_TILE_ART.y - 1)[0];
        assert!(
            north_edge > south_edge,
            "北岸的北边应比南边亮：{north_edge} vs {south_edge}"
        );
        for (x, y) in [(0, 0), (ORTHO_TILE_ART.x - 1, 0), (0, ORTHO_TILE_ART.y - 1)] {
            assert_eq!(
                atlas_pixel(&image, ortho_tiles::SHORE_RING, x, y)[3],
                255,
                "整圈岸线也必须满格不透明"
            );
        }
        // 深水比浅水暗。
        let deep = atlas_pixel(&image, ortho_tiles::WATER_DEEP[0], 8, 16)[0];
        let shallow = atlas_pixel(&image, ortho_tiles::WATER_SHALLOW[0], 8, 16)[0];
        assert!(deep < shallow, "深水应比浅水暗：{deep} vs {shallow}");
    }

    /// 任意尺寸贴图的像素读取（墙贴图高度不是 `TEX`）。
    fn image_pixel(image: &Image, x: u32, y: u32) -> [u8; 4] {
        let width = image.size().x;
        let data = image.data.as_ref().expect("程序化纹理必须带 CPU 数据");
        let at = ((y * width + x) * 4) as usize;
        [data[at], data[at + 1], data[at + 2], data[at + 3]]
    }

    fn luma(px: [u8; 4]) -> u32 {
        px[0] as u32 + px[1] as u32 + px[2] as u32
    }

    #[test]
    fn wall_art_height_follows_cell_density() {
        // 1 美术像素 = 2 世界像素：1 格墙 32 美术 = 64 世界，2 格墙 64 美术 = 128 世界。
        assert_eq!(wall_art_height(1.0), 32);
        assert_eq!(wall_art_height(2.0), 64);
        assert_eq!(wall_art_height(0.5), 16);
        // 非法/零高度也留出顶面 + 一行立面，绝不生成 0 高度贴图。
        assert!(wall_art_height(0.0) > WALL_CAP_ART);
        assert_eq!(wall_art_height(f32::NAN), wall_art_height(0.0));
        assert_eq!(wall_art_height(-3.0), wall_art_height(0.0));
    }

    #[test]
    fn wall_textures_are_opaque_with_lighter_cap_and_distinct_faces() {
        let base = hex_color("#7a7a7a");
        let height = wall_art_height(2.0);
        let facade = wall_image(base, height, WallFace::Facade, 0, WallRim::Interior);
        let top = wall_image(base, height, WallFace::Top, 0, WallRim::Interior);

        assert_eq!(facade.size(), UVec2::new(ORTHO_TILE_ART.x, height));
        assert_eq!(top.size(), ORTHO_TILE_ART, "顶面块恒为 1 格 32×32 美术像素");
        // 墙格必须满格不透明：半透明墙会让地面透出来，看着像 z-fighting。
        assert_eq!(alpha_sum(&facade), (ORTHO_TILE_ART.x * height * 255) as u64);
        assert_eq!(
            alpha_sum(&top),
            (ORTHO_TILE_ART.x * ORTHO_TILE_ART.y * 255) as u64
        );

        // 立面的顶面 cap（第 2 行）比立面（第 20 行）亮。
        let cap = luma(image_pixel(&facade, 16, 2));
        let face = luma(image_pixel(&facade, 16, 20));
        assert!(cap > face, "顶面应比立面亮：{cap} vs {face}");

        // 顶面块与立面 cap 同一提亮基调：两者亮度接近，衔接处不出亮线。
        let top_center = luma(image_pixel(&top, 16, 16));
        let ratio = top_center as f32 / cap as f32;
        assert!(
            (0.85..=1.15).contains(&ratio),
            "顶面块应与立面 cap 同基调：{top_center} vs {cap}"
        );

        assert_ne!(
            facade.data.as_ref(),
            top.data.as_ref(),
            "朝南立面与顶面块不能是同一张贴图"
        );
    }

    #[test]
    fn wall_top_rim_darkens_north_edge_only() {
        let base = hex_color("#7a7a7a");
        let rimmed = wall_image(base, ORTHO_TILE_ART.y, WallFace::Top, 0, WallRim::NorthEdge);
        let flat = wall_image(base, ORTHO_TILE_ART.y, WallFace::Top, 0, WallRim::Interior);

        // 北缘（图像首行 = 世界北侧）明显压暗，形成台地轮廓线。
        let rim_north = luma(image_pixel(&rimmed, 16, 0));
        let flat_north = luma(image_pixel(&flat, 16, 0));
        assert!(
            rim_north < flat_north,
            "北缘应压暗：{rim_north} vs {flat_north}"
        );
        // 南侧（贴立面 cap 的一边）两版一致，接缝亮度不受北缘处理影响。
        assert_eq!(
            luma(image_pixel(&rimmed, 16, 30)),
            luma(image_pixel(&flat, 16, 30)),
            "北缘压暗不能波及南侧接缝"
        );
        assert_ne!(rimmed.data.as_ref(), flat.data.as_ref());
    }

    #[test]
    fn wall_top_variants_break_tiling_repetition() {
        let base = hex_color("#7a7a7a");
        let images: Vec<_> = (0..4)
            .map(|v| wall_image(base, ORTHO_TILE_ART.y, WallFace::Top, v, WallRim::Interior))
            .collect();
        for (i, image) in images.iter().enumerate() {
            assert_eq!(image.size(), ORTHO_TILE_ART, "第 {i} 个变体应是 1 格");
            assert_eq!(images[i].data.as_ref(), image.data.as_ref(), "同变体确定");
            for other in images.iter().skip(i + 1) {
                assert_ne!(
                    image.data.as_ref(),
                    other.data.as_ref(),
                    "不同变体必须不同，否则铺一片会看到重复网格"
                );
            }
        }
    }

    #[test]
    fn wall_textures_are_deterministic_and_height_sensitive() {
        let base = hex_color("#7a7a7a");
        let a = wall_image(base, 64, WallFace::Facade, 1, WallRim::Interior);
        let b = wall_image(base, 64, WallFace::Facade, 1, WallRim::Interior);
        assert_eq!(a.data.as_ref(), b.data.as_ref(), "同参数必须完全一致");
        let taller = wall_image(
            base,
            wall_art_height(3.0),
            WallFace::Facade,
            1,
            WallRim::Interior,
        );
        assert_eq!(taller.size().y, wall_art_height(3.0));
        assert_ne!(a.size(), taller.size(), "墙高必须体现在贴图高度上");
    }

    #[test]
    fn wall_texture_cache_reuses_handle_per_key() {
        let mut visuals = VisualAssets::default();
        let mut images = Assets::<Image>::default();
        let facade = visuals.wall_texture(
            &mut images,
            "#7a7a7a",
            2.0,
            WallFace::Facade,
            WallRim::Interior,
            0,
        );
        let again = visuals.wall_texture(
            &mut images,
            "#7a7a7a",
            2.0,
            WallFace::Facade,
            WallRim::Interior,
            3,
        );
        let top = visuals.wall_texture(
            &mut images,
            "#7a7a7a",
            2.0,
            WallFace::Top,
            WallRim::Interior,
            0,
        );
        let top_again = visuals.wall_texture(
            &mut images,
            "#7a7a7a",
            2.0,
            WallFace::Top,
            WallRim::Interior,
            0,
        );
        let top_other_variant = visuals.wall_texture(
            &mut images,
            "#7a7a7a",
            2.0,
            WallFace::Top,
            WallRim::Interior,
            1,
        );
        let top_rimmed = visuals.wall_texture(
            &mut images,
            "#7a7a7a",
            2.0,
            WallFace::Top,
            WallRim::NorthEdge,
            0,
        );
        let other_color = visuals.wall_texture(
            &mut images,
            "#333333",
            2.0,
            WallFace::Facade,
            WallRim::Interior,
            0,
        );

        assert_eq!(
            facade.id(),
            again.id(),
            "立面按材质色 + 墙高共享，格位变体不影响"
        );
        assert_ne!(facade.id(), top.id(), "立面与顶面各一张");
        assert_eq!(top.id(), top_again.id(), "同材质同变体的顶面复用");
        assert_ne!(top.id(), top_other_variant.id(), "顶面按格位变体分图");
        assert_ne!(top.id(), top_rimmed.id(), "压暗北缘是另一张图");
        assert_ne!(facade.id(), other_color.id(), "不同材质色各一张");
        assert_eq!(images.len(), 5, "两次同 key 只生成一张图");
        assert!(images.get(&facade).is_some());
    }

    #[test]
    fn cross_is_red_stroke_with_transparent_corners() {
        let image = cross_image();
        let center = pixel(&image, 8, 8);
        assert!(center[3] > 0, "叉中心应有像素：{center:?}");
        assert!(
            center[0] > center[1] && center[0] > center[2],
            "叉应为红色：{center:?}"
        );
        assert!(pixel(&image, 3, 3)[3] > 0, "左上对角线笔画应有像素");
        assert!(pixel(&image, 12, 3)[3] > 0, "右上对角线笔画应有像素");
        assert_eq!(pixel(&image, 4, 8)[3], 0, "笔画之外应透明");
        for (x, y) in [(0, 0), (15, 0), (0, 15), (15, 15)] {
            assert_eq!(pixel(&image, x, y)[3], 0, "叉四角 ({x},{y}) 应透明");
        }
    }

    #[test]
    fn shadow_is_translucent_ellipse() {
        let image = shadow_image();
        let center = pixel(&image, 8, 8);
        let corner = pixel(&image, 0, 0);
        assert!(center[3] > 0, "阴影中心应有 alpha");
        assert_eq!(corner[3], 0, "阴影四角应透明");
    }

    #[test]
    fn fireball_has_bright_core() {
        let image = fireball_image();
        let core = pixel(&image, 8, 8);
        assert!(core[0] > 200 && core[1] > 150, "火球核心应偏亮黄：{core:?}");
        assert!(core[3] > 200);
        assert_eq!(pixel(&image, 0, 0)[3], 0, "火球四角应透明");
    }

    #[test]
    fn impact_ring_has_empty_center() {
        let image = impact_ring_image();
        assert_eq!(pixel(&image, 8, 8)[3], 0, "命中环中心应为空");
        assert!(pixel(&image, 8, 1)[3] > 0, "命中环上部应有像素");
    }

    #[test]
    fn canopy_and_rock_are_grayscale_tintable() {
        for image in [canopy_image(), rock_image()] {
            let data = image.data.as_ref().unwrap();
            // 灰阶：RGB 相等（tint 由 Sprite color 提供）
            assert!(
                data.as_chunks::<4>()
                    .0
                    .iter()
                    .all(|px| px[0] == px[1] && px[1] == px[2])
            );
            assert!(alpha_sum(&image) > 0);
        }
        assert_eq!(pixel(&white_image(), 3, 3), [255, 255, 255, 255]);
    }

    #[test]
    fn hex_colors_parse_and_fall_back() {
        let color = hex_color("#2f6f8f").to_srgba();
        assert!((color.red - 47.0 / 255.0).abs() < 1e-3);
        assert!((color.green - 111.0 / 255.0).abs() < 1e-3);
        assert!((color.blue - 143.0 / 255.0).abs() < 1e-3);
        // 非法输入 → 灰
        assert_eq!(hex_color("oops"), FALLBACK_GRAY);
        assert_eq!(hex_color("#12345"), FALLBACK_GRAY);
    }

    #[test]
    fn material_names_map_to_presentation_looks() {
        assert_eq!(material_look("grass"), MaterialLook::Ground);
        assert_eq!(material_look("dry_grass"), MaterialLook::Ground);
        assert_eq!(material_look("dirt"), MaterialLook::Ground);
        assert_eq!(material_look("water"), MaterialLook::Water);
        assert_eq!(material_look("tree"), MaterialLook::Tree);
        assert_eq!(material_look("rock"), MaterialLook::Rock);
        assert_eq!(material_look("unknown_thing"), MaterialLook::Ground);
    }

    #[test]
    fn hash_is_deterministic_and_varies_by_cell() {
        assert_eq!(hash2(3, 12), hash2(3, 12));
        assert_ne!(hash2(3, 12), hash2(12, 3));
        assert_ne!(hash2(0, 0), hash2(0, 1));
    }

    #[test]
    fn icon_lookup_covers_player_talents_and_rejects_unknown() {
        let visuals = VisualAssets::default();
        for id in ["spark", "fireball", "ignite", "intercept"] {
            assert!(visuals.icon_for_talent(id).is_some(), "{id} 应该有图标槽位");
        }
        assert!(visuals.icon_for_talent("meteor").is_none());
    }

    #[test]
    fn art_paths_are_domain_relative_to_data_root() {
        // AssetPlugin 根 = data/，所以路径必须以 `visuals/` 开头且是 png。
        for path in UNIT_ART_PATHS
            .iter()
            .copied()
            .chain([
                TREE_ART_PATH,
                ROCK_ART_PATH,
                FIREBALL_ART_PATH,
                IMPACT_RING_ART_PATH,
            ])
            .chain(ICON_ART_PATHS.iter().copied())
        {
            assert!(path.starts_with("visuals/"), "{path} 应在 data/visuals 下");
            assert!(path.ends_with(".png"), "{path} 应是 png");
        }
        assert_eq!(UNIT_ART_PATHS.len(), UnitLook::ALL.len());
        assert_eq!(ICON_ART_PATHS.len(), ICON_TALENT_IDS.len());
    }

    #[test]
    fn idle_frame_advances_and_loops() {
        // 143ms/帧：0.142s 仍是第 0 帧，越过 143ms 进第 1 帧。
        // （f32 在毫秒边界会有舍入，所以跨界断言都留 1ms 余量。）
        assert_eq!(idle_frame(0.0, 14, 143), 0);
        assert_eq!(idle_frame(0.142, 14, 143), 0);
        assert_eq!(idle_frame(0.143 + 0.001, 14, 143), 1);
        assert_eq!(idle_frame(0.286 + 0.001, 14, 143), 2);
        let cycle = 14.0 * 0.143;
        assert_eq!(
            idle_frame(cycle + 0.001, 14, 143),
            0,
            "一圈后应循环回第 0 帧"
        );
        assert_eq!(idle_frame(cycle + 0.143 + 0.001, 14, 143), 1);
        assert_eq!(idle_frame(cycle * 3.0 + 0.143 * 5.0 + 0.01, 14, 143), 5);
        // 边界/异常输入都安全。
        assert_eq!(idle_frame(-1.0, 14, 143), 0);
        assert_eq!(idle_frame(f32::NAN, 14, 143), 0);
        assert_eq!(idle_frame(f32::INFINITY, 14, 143), 0);
        assert_eq!(idle_frame(1.0, 0, 143), 0, "0 帧不能除零");
        assert_eq!(
            idle_frame(1.0, 14, 0),
            idle_frame(1.0, 14, 1),
            "frame_ms=0 按 1ms 保护"
        );
        assert!(idle_frame(60.0 * 60.0 * 24.0, 14, 143) < 14);
    }

    #[test]
    fn idle_anim_table_matches_exported_sheets() {
        for look in UnitLook::ALL {
            let Some(anim) = look.idle_anim() else {
                assert!(
                    matches!(look, UnitLook::TrainingDummy | UnitLook::PlayerKnight),
                    "{look:?} 应该有待机动画（木桩/骑士除外）"
                );
                continue;
            };
            assert!(
                ["visuals/", "critters/", "spell_of_mastery/"]
                    .iter()
                    .any(|prefix| anim.sheet_path.starts_with(prefix)),
                "{look:?} sheet 路径应在 data/ 素材目录下：{}",
                anim.sheet_path
            );
            assert!(anim.sheet_path.ends_with(".png"), "{look:?} 应是 png");
            // 部分素材 sheet 额外包含方向/攻击行，所以只要求“至少能容纳帧数”。
            assert!(
                anim.columns * anim.rows >= anim.frames,
                "{look:?} 图集放不下 {} 帧",
                anim.frames
            );
            assert!(
                anim.rows >= anim.frames.div_ceil(anim.columns),
                "{look:?} 行数不足以容纳前 {} 帧",
                anim.frames
            );
            assert!(anim.cell.x > 0 && anim.cell.y > 0, "{look:?} 帧尺寸异常");
            assert!(anim.frames > 0 && anim.frame_ms > 0);
            assert_eq!(anim.frame_at(0.0), 0);
            assert!(
                anim.frame_at(anim.duration_secs()) < anim.frames as usize,
                "{look:?} 总时长处应循环回合法帧"
            );
        }
        let animated = UnitLook::ALL
            .iter()
            .filter(|look| look.idle_anim().is_some())
            .count();
        assert_eq!(animated, 7, "应有 7 个单位有待机动画");
    }

    #[test]
    fn knight_and_spell_looks_point_at_data_assets() {
        let knight = UnitLook::PlayerKnight
            .hd_character()
            .expect("骑士应有 HD 图集");
        assert!(knight.idle.starts_with("characters/knight/"));
        assert!(knight.walk.starts_with("characters/knight/"));
        assert!(knight.cast.starts_with("characters/knight/"));

        for look in [
            UnitLook::SpellGolem,
            UnitLook::SpellIfrit,
            UnitLook::SpellWraith,
        ] {
            let anim = look.idle_anim().expect("Spell 怪物应有待机动画");
            assert_eq!(anim.cell, UVec2::new(128, 128), "{look:?} 应是 128px 网格");
            assert!(
                anim.sheet_path.starts_with("spell_of_mastery/monsters/"),
                "{look:?} 路径不对：{}",
                anim.sheet_path
            );
        }
    }

    #[test]
    fn atlas_grid_covers_all_frames_in_row_major_order() {
        for look in UnitLook::ALL {
            let Some(anim) = look.idle_anim() else {
                continue;
            };
            let layout =
                TextureAtlasLayout::from_grid(anim.cell, anim.columns, anim.rows, None, None);
            assert_eq!(
                layout.len(),
                (anim.columns * anim.rows) as usize,
                "{look:?} 图集格子数"
            );
            assert!(
                layout.len() >= anim.frames as usize,
                "{look:?} 图集格子不足以覆盖 {frames} 帧",
                frames = anim.frames
            );
            // 行优先：第 0 帧左上角，第 8 帧在第二行第一列（与 sheet.json frames[] 顺序一致）。
            assert_eq!(layout.textures[0].min, UVec2::ZERO);
            assert_eq!(layout.textures[0].size(), anim.cell);
            assert_eq!(
                layout.textures[anim.columns as usize].min,
                UVec2::new(0, anim.cell.y)
            );
            assert_eq!(layout.textures[anim.columns as usize].size(), anim.cell);
        }
    }

    /// 美术检查用：把全部程序化纹理导成 PPM（`target/visual-preview/`），
    /// 方便无窗口环境肉眼检查（`cargo test -p app --lib -- --ignored dump_textures`）。
    #[test]
    #[ignore = "手工美术检查：导出纹理到 target/visual-preview/*.ppm"]
    fn dump_textures() {
        use std::io::Write;

        let dir =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/visual-preview");
        std::fs::create_dir_all(&dir).expect("创建预览目录");

        let dump = |name: &str, image: Image| {
            let data = image.data.as_ref().expect("纹理数据");
            let mut rgb = Vec::with_capacity(data.len() / 4 * 3);
            for px in data.as_chunks::<4>().0 {
                let alpha = px[3] as f32 / 255.0;
                for channel in &px[..3] {
                    let composited = *channel as f32 * alpha + 24.0 * (1.0 - alpha);
                    rgb.push(composited.min(255.0) as u8);
                }
            }
            let mut file = std::fs::File::create(dir.join(format!("{name}.ppm"))).expect("写 PPM");
            write!(file, "P6\n{TEX} {TEX}\n255\n").expect("写头");
            file.write_all(&rgb).expect("写像素");
        };

        for look in UnitLook::ALL {
            dump(&format!("unit_{look:?}"), unit_image(look));
        }
        dump("shadow", shadow_image());
        dump("fireball", fireball_image());
        dump("impact_ring", impact_ring_image());
        dump("canopy", canopy_image());
        dump("rock", rock_image());
        dump(
            "material_grass",
            material_image(hex_color("#4a7c3f"), MaterialLook::Ground, 0),
        );
        dump(
            "material_dry_grass",
            material_image(hex_color("#8a8a3a"), MaterialLook::Ground, 1),
        );
        dump(
            "material_dirt",
            material_image(hex_color("#6b4f2a"), MaterialLook::Ground, 2),
        );
        dump(
            "material_water",
            material_image(hex_color("#2f6f8f"), MaterialLook::Water, 0),
        );
    }

    #[test]
    fn hd_direction_rows_cover_all_eight_directions() {
        assert_eq!(direction_row(1, 0), 0, "东");
        assert_eq!(direction_row(1, 1), 1, "东南");
        assert_eq!(direction_row(0, 1), 2, "南");
        assert_eq!(direction_row(-1, 1), 3, "西南");
        assert_eq!(direction_row(-1, 0), 4, "西");
        assert_eq!(direction_row(-1, -1), 5, "西北");
        assert_eq!(direction_row(0, -1), 6, "北");
        assert_eq!(direction_row(1, -1), 7, "东北");
        // 8 个非零方向必须恰好映射到 8 个不同行。
        let mut rows = std::collections::BTreeSet::new();
        for dx in -1..=1 {
            for dy in -1..=1 {
                if dx != 0 || dy != 0 {
                    rows.insert(direction_row(dx, dy));
                }
            }
        }
        assert_eq!(rows.len(), 8, "8 方向应一一对应图集行");
    }

    #[test]
    fn hd_frames_are_row_major_and_looped() {
        assert_eq!(hd_frame_index(0, 0), 0);
        assert_eq!(hd_frame_index(2, 3), 2 * 15 + 3);
        assert_eq!(hd_loop_column(0.0, HdAnimKind::Idle), 0);
        // 用非边界值（0.13s = 130ms）避免 f32 精度在 120ms 边界上向 0 取整。
        assert_eq!(hd_loop_column(0.13, HdAnimKind::Idle), 1, "120ms 一帧");
        assert_eq!(
            hd_loop_column(1.9, HdAnimKind::Idle),
            0,
            "一轮 15 帧后循环回第一列"
        );
        assert_eq!(
            hd_once_column(10.0, HdAnimKind::Cast),
            14,
            "施法是一次性动画，播到最后一帧停住"
        );
        assert_eq!(HdAnimKind::Idle.frame_ms(), 120);
        assert_eq!(HdAnimKind::Walk.frame_ms(), 75);
    }

    #[test]
    fn easing_curves_have_expected_endpoints() {
        for curve in [
            ease_out_cubic,
            ease_in_cubic,
            ease_in_out_cubic,
            ease_out_back,
        ] {
            assert!(curve(0.0).abs() < 1e-6);
            assert!((curve(1.0) - 1.0).abs() < 1e-6);
        }
        // ease-out 前段跑在时间前面，ease-in 前段落在时间后面。
        assert!(ease_out_cubic(0.25) > 0.25);
        assert!(ease_in_cubic(0.25) < 0.25);
        assert!(ease_out_cubic(0.75) > ease_in_cubic(0.75));
        // 非有限/越界输入不 panic，按端点夹取。
        assert_eq!(ease_out_cubic(f32::NAN), 0.0);
        assert_eq!(ease_in_cubic(f32::INFINITY), 0.0);
        assert_eq!(ease_out_cubic(2.0), 1.0);
    }

    #[test]
    fn move_ease_alpha_is_frame_rate_independent() {
        // 指数平滑可组合：两个半帧 == 一个整帧。
        let one = move_ease_alpha(1.0 / 30.0);
        let half = move_ease_alpha(1.0 / 60.0);
        let combined = 1.0 - (1.0 - half) * (1.0 - half);
        assert!((one - combined).abs() < 1e-5, "{one} vs {combined}");
        assert_eq!(move_ease_alpha(0.0), 0.0, "0 帧不动");
        assert_eq!(move_ease_alpha(f32::NAN), 0.0, "非法 dt 安全");
        assert!(move_ease_alpha(10.0) <= 1.0, "再大的 dt 也不越过目标");
        assert!(move_ease_alpha(1.0 / 60.0) > 0.2, "60fps 下应明显跟手");
    }

    #[test]
    fn attack_lunge_strikes_forward_then_returns() {
        let strike = ATTACK_LUNGE_STRIKE_PORTION;
        assert!(attack_lunge_amount(0.0).abs() < 1e-6);
        assert!((attack_lunge_amount(strike) - 1.0).abs() < 1e-6, "冲到位");
        assert!(attack_lunge_amount(1.0).abs() < 1e-6, "收招回位");
        // 冲出去的过程里有过冲（ease-out-back），可感知的顿挫。
        let peak = (0..=100)
            .map(|step| attack_lunge_amount(step as f32 / 100.0))
            .fold(0.0_f32, f32::max);
        assert!(peak > 1.0, "前冲应略有过冲，实际峰值 {peak}");
        assert!(attack_lunge_amount(strike * 0.5) > 0.0);
        assert!(attack_lunge_amount(f32::NAN).abs() < 1e-6);
    }

    #[test]
    fn hit_recoil_decays_monotonically_to_zero() {
        assert_eq!(hit_recoil_amount(0.0), 1.0);
        assert_eq!(hit_recoil_amount(1.0), 0.0);
        let mut previous = f32::INFINITY;
        for step in 0..=20 {
            let amount = hit_recoil_amount(step as f32 / 20.0);
            assert!(amount <= previous, "后仰必须单调衰减");
            previous = amount;
        }
        assert_eq!(hit_recoil_amount(f32::NAN), 1.0, "非法进度按起始值");
    }

    #[test]
    fn death_transition_fades_sinks_and_shrinks() {
        assert_eq!(death_fade_alpha(0.0), 1.0);
        assert_eq!(death_fade_alpha(1.0), 0.0);
        assert_eq!(death_sink_offset(0.0), 0.0);
        assert!((death_sink_offset(1.0) - DEATH_SINK_PX).abs() < 1e-6);
        assert_eq!(death_scale(0.0), 1.0);
        assert!((death_scale(1.0) - DEATH_SCALE_TO).abs() < 1e-6);
        // 三条曲线单调：越来越透明、越来越低、越来越小。
        let mut alpha = f32::INFINITY;
        let mut sink = f32::NEG_INFINITY;
        let mut scale = f32::INFINITY;
        for step in 0..=20 {
            let t = step as f32 / 20.0;
            assert!(death_fade_alpha(t) <= alpha);
            assert!(death_sink_offset(t) >= sink);
            assert!(death_scale(t) <= scale);
            alpha = death_fade_alpha(t);
            sink = death_sink_offset(t);
            scale = death_scale(t);
        }
        assert_eq!(death_fade_alpha(f32::NAN), 1.0);
    }

    #[test]
    fn locomotion_bob_blends_idle_breathing_into_walk_step() {
        assert_eq!(walk_blend(0.0), 0.0);
        assert_eq!(walk_blend(WALK_BOB_FULL_SPEED_PX), 1.0);
        assert_eq!(walk_blend(1e6), 1.0, "超过满速也只到 1");
        assert_eq!(walk_blend(f32::NAN), 0.0);
        // 待机幅度不超过呼吸幅度，行走幅度不超过弹跳幅度。
        let idle_peak = (0..400)
            .map(|step| locomotion_bob(step as f32 * 0.01, 0.0, 0.0).abs())
            .fold(0.0_f32, f32::max);
        assert!(idle_peak <= IDLE_BOB_AMPLITUDE + 1e-4);
        let walk_peak = (0..400)
            .map(|step| locomotion_bob(step as f32 * 0.01, 0.0, 1.0).abs())
            .fold(0.0_f32, f32::max);
        assert!(walk_peak <= WALK_BOB_AMPLITUDE + 1e-4);
        assert!(walk_peak > idle_peak, "行走弹跳应比呼吸更明显");
        // x 错相后同刻不同位置的相位不同。
        assert_ne!(
            locomotion_bob(0.3, 0.0, 0.0),
            locomotion_bob(0.3, 40.0, 0.0)
        );
        assert_eq!(locomotion_bob(f32::NAN, 0.0, 0.0), 0.0);
    }

    #[test]
    fn procedural_skill_icons_are_distinct_and_non_empty() {
        let mut seen: Vec<Vec<u8>> = Vec::new();
        for id in PROCEDURAL_ICON_IDS {
            let image = skill_icon_image(id);
            // 16×16 RGBA，肉眼可见像素（alpha > 128）至少 8 个，否则 HUD 上是空白。
            let Some(data) = image.data else {
                panic!("{id} 图标应有像素数据");
            };
            let (pixels, _) = data.as_chunks::<4>();
            let visible = pixels.iter().filter(|px| px[3] > 128).count();
            assert!(visible >= 8, "{id} 图标应可见（实际 {visible} px）");
            assert!(!seen.contains(&data), "{id} 图标不应与其他技能完全相同");
            seen.push(data);
        }
        // 未知 id 有兜底图形，不 panic。
        let unknown = skill_icon_image("unknown_skill");
        assert!(unknown.data.is_some());
    }

    #[test]
    fn downsample_halves_frames_and_keeps_alpha_weighted_colors() {
        // 4×2：左 2×2 不透明红，右 2×2 全透明 → 2×1。
        let image = Image::new(
            Extent3d {
                width: 4,
                height: 2,
                depth_or_array_layers: 1,
            },
            TextureDimension::D2,
            vec![
                // y=0：x0/x1 不透明红，x2/x3 全透明。
                255, 0, 0, 255, 255, 0, 0, 255, 0, 0, 0, 0, 0, 0, 0, 0, //
                // y=1：同上。
                255, 0, 0, 255, 255, 0, 0, 255, 0, 0, 0, 0, 0, 0, 0, 0,
            ],
            TextureFormat::Rgba8UnormSrgb,
            RenderAssetUsages::default(),
        );
        let out = downsample_half(&image).expect("RGBA8 偶数尺寸应可重采样");
        assert_eq!(out.size(), UVec2::new(2, 1), "长宽各减半");
        let data = out.data.as_ref().expect("重采样结果应带 CPU 数据");
        assert_eq!(&data[0..4], &[255, 0, 0, 255], "红块平均后仍是红");
        assert_eq!(&data[4..8], &[0, 0, 0, 0], "全透明块保持透明");

        // 奇数尺寸不猜像素边界，直接放弃（渲染回退待机动画）。
        let odd = Image::new(
            Extent3d {
                width: 3,
                height: 2,
                depth_or_array_layers: 1,
            },
            TextureDimension::D2,
            vec![0; 3 * 2 * 4],
            TextureFormat::Rgba8UnormSrgb,
            RenderAssetUsages::default(),
        );
        assert!(downsample_half(&odd).is_none(), "奇数宽不做重采样");
    }

    #[test]
    fn hd_ready_requires_prepared_sheets_not_default_placeholders() {
        // 默认句柄在真实 App 的 `Assets<Image>` 里会解析成 1×1 占位图；
        // 只看 `images.get` 会把"还没重采样"误判成就绪（P4 回归）。
        let mut images = Assets::<Image>::default();
        images
            .insert(AssetId::<Image>::default(), Image::default())
            .expect("空资产库里先插占位图");
        assert!(
            images.get(Handle::<Image>::default().id()).is_some(),
            "默认句柄应能解析到占位图"
        );
        let visuals = VisualAssets::default();
        assert!(
            !visuals.hd_ready(&images, UnitLook::Player),
            "未重采样的 HD 槽位不算就绪"
        );
    }
}
