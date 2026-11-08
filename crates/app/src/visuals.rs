//! 程序化占位美术：启动时用代码生成 16×16 RGBA 像素纹理（零二进制素材）。
//!
//! 本文件只产出 **纹理/调色板**，不碰任何玩法状态：
//!
//! - [`VisualAssets`]：`Resource`，持有单位 token / 阴影 / 火球 / 命中环 / 树冠 / 岩石 /
//!   地面材质纹理的 `Handle<Image>`；
//! - 纹理生成是**纯函数**（[`unit_image`] / [`material_image`] / …），可在无窗口单测里断言；
//! - 地面材质纹理的颜色来自 `VoxelAsset.materials[].color`（hex 字符串），
//!   噪点/抖动由格坐标 hash 决定（**确定性**，同格永远同纹理，禁止真随机）；
//! - 换真素材时只改本文件 + `render.rs` 的映射（`UnitLook`/`MaterialLook` → 纹理），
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
}

impl UnitLook {
    /// 全部外观（生成纹理/单测用）。
    pub const ALL: [UnitLook; 5] = [
        UnitLook::Player,
        UnitLook::Wolf,
        UnitLook::GoblinArcher,
        UnitLook::ShieldGuard,
        UnitLook::TrainingDummy,
    ];

    /// 数组下标。
    pub const fn index(self) -> usize {
        match self {
            UnitLook::Player => 0,
            UnitLook::Wolf => 1,
            UnitLook::GoblinArcher => 2,
            UnitLook::ShieldGuard => 3,
            UnitLook::TrainingDummy => 4,
        }
    }
}

/// 标记组件：告诉渲染层"这个实体该画成什么"。
#[derive(Component, Debug, Clone, Copy)]
pub struct RenderUnit(pub UnitLook);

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
/// 地面材质纹理是**延迟生成**的：颜色来自数据资产，所以第一次画某个材质时
/// 才调 [`VisualAssets::material_texture`] 生成 4 个确定性变体并缓存。
#[derive(Resource, Default)]
pub struct VisualAssets {
    /// 单位 token，按 [`UnitLook::index`] 索引。
    units: [Handle<Image>; 5],
    /// 单位脚下椭圆阴影。
    pub shadow: Handle<Image>,
    /// 火球投射物。
    pub fireball: Handle<Image>,
    /// 命中扩散环（白色，render 用 Sprite color/alpha 上色）。
    pub impact_ring: Handle<Image>,
    /// 树冠（灰阶，Sprite color tint 成材质色）。
    pub canopy: Handle<Image>,
    /// 岩石（灰阶，Sprite color tint）。
    pub rock: Handle<Image>,
    /// 纯白 16×16（树干/色块用）。
    pub white: Handle<Image>,
    /// 材质名 → 4 个确定性变体纹理。
    materials: HashMap<String, [Handle<Image>; 4]>,
}

impl VisualAssets {
    /// 单位 token 纹理。
    pub fn unit(&self, look: UnitLook) -> &Handle<Image> {
        &self.units[look.index()]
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
}

/// `Startup`：生成全部固定纹理并写进 [`VisualAssets`]。
pub fn setup_visuals(mut commands: Commands, mut images: ResMut<Assets<Image>>) {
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

    // `init_resource` 已插入默认值；这里整体覆盖成真正生成的句柄。
    commands.insert_resource(visuals);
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
            let noise = ((hash2(x as i32, y as i32) % 40) as f32 / 40.0 - 0.5) * 0.18;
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
            let edge = 0.82 + (hash2(x as i32, y as i32) % 30) as f32 / 100.0;
            if nx * nx + ny * ny > edge {
                continue;
            }
            let shade = (0.95 - ny * 0.30).clamp(0.4, 1.0);
            let noise = ((hash2(x as i32 + 7, y as i32 + 3) % 36) as f32 / 36.0 - 0.5) * 0.22;
            let v = (shade + noise).clamp(0.0, 1.0);
            canvas.set(x, y, Color::srgba(v, v, v, 1.0));
        }
    }
    canvas.into_image()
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
                x as i32 ^ (variant as i32) * 7919,
                y as i32 ^ (variant as i32) * 104729,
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
            let h = hash2(x as i32 ^ (variant as i32) * 3571, y as i32 + 13);
            let r = (h % 1000) as f32 / 1000.0;
            let shade = 0.90 + r * 0.12;
            canvas.set(x, y, scale_srgb(srgb, shade));
        }
    }
    // 两条浅色波纹（横向 + 轻微起伏）
    let light = scale_srgb(srgb, 1.45);
    for (row, phase) in [(4i32, 0i32), (10, 3)] {
        for x in 0..TEX as i32 {
            let y = row + (((x + phase) / 4) % 2) as i32;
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
fn scale_srgb(color: bevy::color::Srgba, factor: f32) -> Color {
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
            .chunks_exact(4)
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
                data.chunks_exact(4)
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
            for px in data.chunks_exact(4) {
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
}
