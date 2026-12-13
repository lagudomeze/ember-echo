//! 渲染：相机、体素地面、树/水、单位 sprite、阴影、y-sort、telegraph、投射物、命中环。
//!
//! ## 分工（`docs/design/M1-可玩切片-v1.md` §2/§6）
//!
//! - **本 crate 只做表现**：不写 `Health`/`Footprint`/`CastState` 等玩法状态，
//!   只读取它们并把结果画成 sprite/gizmo；本地组件（`UnitVisual`/`SmoothPos`/
//!   `ImpactRing`）**只影响显示**。
//! - 层排序（等距）：`z = -world_y * 0.001`，`world_y = -(x+y)*16`，即 `x+y` 越大越靠前；
//!   地面固定 `GROUND_Z`；树冠/道具/单位用 `layer_z`；投射物/命中环/飘字用高 z。
//!   正交地面改为 `GROUND_Z + y*0.0005`（**只按 `y`**，不再用 `x+y`）。
//! - 坐标：默认等距 `world = ((x-y)*32, -(x+y)*16)`（`app_core::tile_to_world`）；
//!   正交迁移走 `app_core::tile_to_world_in(_, Projection::Ortho)` = `(x*64, -y*64)`，
//!   由 `app_core::Projection` 资源切换（`--projection iso|ortho`，默认 iso）。
//! - 相机：`Camera2d` + `OrthographicProjection`，按地图等距包围盒取景；
//!   `CameraBase` 保存基准中心，screen shake 在它上面加偏移。
//!
//! ## 体素 → 精灵（外部素材优先，程序化兜底）
//!
//! 森林空地资产由**渲染层自己** `AssetServer::load(voxel/forest_clearing.voxel.scn.json)`
//! （资产服务器按路径去重，和 `scene.rs` 的 `VoxelSource` 是同一个资产）：
//! 1. `cells[]` 每格一个地面 sprite（材质色来自 `materials[].color`，噪点变体由格 hash 选）；
//! 2. `volumes[]` 展开成格子：`tree`/`rock` **优先用 `data/visuals/props/*.png` 真素材**
//!    （native 像素 1:1、底边中点锚在格中心、z 按 y-sort），素材 2s 内没到就回退程序化；
//! 3. 水材质画蓝色波纹纹理（材质名映射，不 match 体素领域私有 enum）。
//!
//! ## 单位
//!
//! `RenderUnit` + `Footprint` 就绪后挂 body + 阴影，素材**三级回退**：
//! 待机动画（`data/visuals/animations/<unit>/sheet.png` + `TextureAtlasLayout`）
//! → 静态立绘（`data/visuals/units/*.png`）→ 程序化 token。
//! 任意一级未就绪都先画低一级，由 `upgrade_unit_art` 在素材到达后原地升级（不重建实体）；
//! `animate_idle_units` 按本地累计时间循环推进图集帧（移动/施法时继续播放）。
//! 身体始终 `Anchor::BOTTOM_CENTER` 锚脚底、native 像素 1:1；每帧把 sprite 从
//! `SmoothPos.current` 平滑插值到 `Footprint.origin` 对应世界坐标（表现层本地状态）。
//! 敌人施法（`CastState` 前摇 + `Faction::Hostile`）用 `Gizmos` 在脚下画黄→红进度圆环。
//!
//! ## 特效
//!
//! 火球（`data/visuals/fx/fireball.png`，等比缩到约 30×21、随飞行方向镜像）与命中环
//! （`fx/impact_ring.png`，约 72×60、0.25s 淡出）在真素材未就绪时回退程序化纹理。
//!
//! ## 模块
//!
//! `camera`（相机/层 z/椭圆）、`terrain`（体素 → 地形渲染，等距/正交双轨）、
//! `terrain_kind`（材质分类与 4 邻域岸线，投影无关）、`terrain_ortho`（正交方格计划）、
//! `walls_ortho`（正交立面墙与遮挡淡出，P3）、`units`（单位 sprite 与动画）、
//! `unit_fx`（残影/词缀光环/审判/陷阱/魔宠）、
//! `projectiles`（火球与命中环）、`telegraphs`（施法预警）；其余 `*_fx` 子模块各自独立。

use bevy::prelude::*;

use app_visuals::VisualAssets;

use camera::setup_camera;
use projectiles::{
    attach_projectile_visuals, spawn_cast_impact_rings, spawn_impact_rings, update_impact_rings,
    update_projectiles,
};
use telegraphs::draw_cast_telegraphs;
use terrain::{TerrainState, capture_terrain_handle, render_terrain};
use unit_fx::{
    spawn_apotheosis_fx, spawn_death_ghosts, spawn_elite_affix_auras, sync_snare_trap_glyphs,
    update_apotheosis_fx, update_death_ghosts, update_elite_affix_auras, update_familiar_orbs,
};
use units::{
    advance_attack_lunge, animate_hd_units, animate_idle_units, begin_death_fades,
    spawn_unit_visuals, trigger_attack_lunge, update_death_fades, update_unit_visuals,
    upgrade_unit_art,
};

pub use app_core::{LIFT_UNIT, TILE, tile_to_world};
pub use camera::layer_z;
pub use projectiles::ImpactRing;
pub use units::SmoothPos;

pub(crate) use camera::{CameraBase, IMPACT_Z, ellipse_2d};
pub(crate) use units::{UnitVisual, UnitVisualKind};

/// 地面形状贴图：等距用 2:1 菱形，正交用正方形白块（P4）。
///
/// 危险格 / 路径白点 / 地表覆盖层共用这条规则——"覆盖一格"的语义不变，
/// 只把画法从菱形换成轴对齐方块。
pub(crate) fn ground_shape_image(
    visuals: &VisualAssets,
    projection: app_core::Projection,
) -> Handle<Image> {
    match projection {
        app_core::Projection::Iso => visuals.diamond.clone(),
        app_core::Projection::Ortho => visuals.white.clone(),
    }
}

mod camera;
mod projectiles;
mod telegraphs;
mod terrain;
mod unit_fx;
mod units;

pub mod ambient_fx;
pub mod cast_fx;
pub mod danger;
pub mod feedback;
mod iso_terrain;
pub mod path_preview;
pub mod skill_fx;
pub mod status_glyphs;
pub mod surface_fx;
pub mod targeting;
mod terrain_kind;
mod terrain_ortho;
mod walls_ortho;
pub mod windup;

/// 渲染插件（只挂窗口版 App；headless 不加载）。
pub struct RenderPlugin;

impl Plugin for RenderPlugin {
    fn build(&self, app: &mut App) {
        app.insert_resource(ClearColor(Color::srgb(0.035, 0.075, 0.045)))
            .add_plugins((
                ambient_fx::AmbientFxPlugin,
                feedback::FeedbackPlugin,
                skill_fx::SkillFxPlugin,
                status_glyphs::StatusGlyphsPlugin,
                surface_fx::SurfaceFxPlugin,
            ))
            .add_message::<app_core::TriadApotheosis>()
            .init_resource::<VisualAssets>()
            .init_resource::<app_core::Selection>()
            .init_resource::<app_core::PathPreview>()
            .init_resource::<TerrainState>()
            .init_resource::<app_core::MapChoice>()
            // 双轨投影开关：默认 Iso；`--projection ortho` 在 `app` 里覆盖。
            .init_resource::<app_core::Projection>()
            .add_systems(Startup, (setup_camera, app_visuals::setup_visuals).chain())
            .add_systems(
                Update,
                (
                    (capture_terrain_handle, render_terrain).chain(),
                    (
                        // HD 源 sheet 的 128→64 重采样必须在选素材之前完成（P4）。
                        app_visuals::prepare_hd_sheets,
                        spawn_unit_visuals,
                        upgrade_unit_art,
                        trigger_attack_lunge,
                        advance_attack_lunge,
                        begin_death_fades,
                        update_death_fades,
                        update_unit_visuals,
                        animate_idle_units,
                        animate_hd_units,
                        spawn_death_ghosts,
                    )
                        .chain(),
                    // 墙的遮挡淡出（P3）必须在单位摆位之后，读的是本帧最终 sprite 矩形。
                    walls_ortho::fade_occluding_walls,
                    (attach_projectile_visuals, update_projectiles).chain(),
                    spawn_impact_rings,
                    spawn_cast_impact_rings,
                    update_impact_rings,
                    update_death_ghosts,
                    update_familiar_orbs,
                    sync_snare_trap_glyphs,
                    spawn_elite_affix_auras,
                    update_elite_affix_auras,
                    spawn_apotheosis_fx,
                    update_apotheosis_fx,
                    draw_cast_telegraphs,
                    cast_fx::draw_player_cast_charge,
                    danger::sync_danger_tiles,
                    path_preview::sync_path_preview,
                    targeting::draw_target_ring,
                    windup::sync_cast_countdowns,
                ),
            );
    }
}

#[cfg(test)]
mod tests;
