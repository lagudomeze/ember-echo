//! 单位 sprite：素材三级回退、生成/原地升级、待机与 HD 动画、平滑跟随与清理。
//!
//! 负责什么：为单位实体挂 body + 阴影表现实体，按素材就绪程度升级，
//! 每帧平滑插值位置并做 y-sort。
//! 不负责什么：不写玩法状态；死亡残影/词缀光环/审判特效等纯特效在 `unit_fx`。
//!
//! ## 关键动作的过渡（曲线在 `app_visuals`，本文件只消费）
//!
//! - 移动：`SmoothPos` 用帧率无关的指数 ease-out 追 `Footprint.origin`，
//!   并混入待机呼吸 / 行走弹跳（[`app_visuals::locomotion_bob`]）；
//! - 攻击：施法开始给 body 挂 [`AttackLunge`]，沿朝向 ease-out-back 前冲再收回；
//! - 受击：`feedback` 的 [`crate::feedback::HitRecoil`] 提供后仰位移，本文件叠加；
//! - 死亡：玩法实体消失后不立刻 despawn，而是挂 [`DeathFade`] 淡出/下沉/缩小，
//!   播完 [`app_visuals::DEATH_FADE_SECS`] 再回收（`unit_fx` 的残影照旧叠加）。

use std::collections::HashMap;

use bevy::prelude::*;
use bevy::sprite::Anchor;

use combat_rules::action::ActionOf;
use combat_rules::combat::cast::CastState;
use combat_rules::components::Facing;
use spatial::{Footprint, TilePos};

use app_core::{Projection, TILE, tile_to_world_in};
use app_visuals::{
    self, ATTACK_LUNGE_DISTANCE_PX, ATTACK_LUNGE_SECS, DEATH_FADE_SECS, HD_FRAME_WORLD,
    HIT_RECOIL_DISTANCE_PX, HdAnimKind, IdleAnim, RenderUnit, UnitLook, VisualAssets,
    WALK_MOVE_EPSILON_PX, attack_lunge_amount, death_fade_alpha, death_scale, death_sink_offset,
    direction_row, hd_frame_index, hd_loop_column, hd_once_column, hit_recoil_amount,
    locomotion_bob, move_ease_alpha, walk_blend,
};

use crate::camera::layer_z;
use crate::feedback::HitRecoil;

/// 挂在单位实体上：这个单位的表现实体已经生成。
#[derive(Component, Debug, Clone, Copy)]
pub(super) struct UnitVisualized;

/// 单位表现素材等级（升级只允许 低→高，避免来回抖动）。
///
/// 顺序即回退顺序：`Procedural`（程序化 token）→ `Static`（`visuals/units/*.png`）
/// → `Animated`（`visuals/animations/*/sheet.png` + `TextureAtlasLayout`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum UnitArtLevel {
    Procedural,
    Static,
    Animated,
    /// HD 8 方向角色（三张 sheet；当前只有玩家有素材）。
    Hd,
}

/// 某个单位当前**可用**的最好素材（每帧按 `Assets` 现查；纯函数，便于推理/测试）。
#[derive(Debug, Clone)]
enum UnitArtTarget {
    /// 三级回退：程序化 16×16 token（32×32 显示）。
    Procedural,
    /// 二级：静态立绘 `visuals/units/*.png`（native 1:1）。
    Static { image: Handle<Image>, size: Vec2 },
    /// 一级：待机动画 sheet + 图集（native 1:1 单帧）。
    Animated {
        sheet: Handle<Image>,
        layout: Handle<TextureAtlasLayout>,
        anim: IdleAnim,
    },
    /// 特级：HD 8 方向角色（三张 sheet：Idle / Walk / Cast）。
    Hd {
        sheets: [Handle<Image>; 3],
        layout: Handle<TextureAtlasLayout>,
    },
}

impl UnitArtTarget {
    fn level(&self) -> UnitArtLevel {
        match self {
            UnitArtTarget::Procedural => UnitArtLevel::Procedural,
            UnitArtTarget::Static { .. } => UnitArtLevel::Static,
            UnitArtTarget::Animated { .. } => UnitArtLevel::Animated,
            UnitArtTarget::Hd { .. } => UnitArtLevel::Hd,
        }
    }

    /// 身体/阴影共用的基准尺寸（程序化没有真素材尺寸）。
    fn base_size(&self) -> Option<Vec2> {
        match self {
            UnitArtTarget::Procedural => None,
            UnitArtTarget::Static { size, .. } => Some(*size),
            UnitArtTarget::Animated { anim, .. } => Some(anim.cell.as_vec2()),
            UnitArtTarget::Hd { .. } => Some(Vec2::splat(HD_FRAME_WORLD)),
        }
    }
}

/// 当前可用素材：动画 > 静态立绘 > 程序化 token（三级回退，不 panic）。
fn resolve_unit_art(
    visuals: &VisualAssets,
    images: &Assets<Image>,
    layouts: &Assets<TextureAtlasLayout>,
    look: UnitLook,
) -> UnitArtTarget {
    // 特级：HD 8 方向角色（三张 sheet + 图集都就绪才算；缺一张不进入，避免动作切换显示错图）。
    if look.hd_character().is_some() {
        let layout = visuals.hd_layout(look);
        if visuals.hd_ready(images, look) && layouts.get(layout.id()).is_some() {
            return UnitArtTarget::Hd {
                sheets: [
                    visuals.hd_sheet(look, HdAnimKind::Idle).clone(),
                    visuals.hd_sheet(look, HdAnimKind::Walk).clone(),
                    visuals.hd_sheet(look, HdAnimKind::Cast).clone(),
                ],
                layout: layout.clone(),
            };
        }
    }
    // 一级：待机动画（sheet 图片 + 图集布局都就绪才算）。
    if let Some(anim) = look.idle_anim() {
        let sheet = visuals.idle_sheet(look);
        let layout = visuals.idle_layout(look);
        if images.get(sheet.id()).is_some() && layouts.get(layout.id()).is_some() {
            return UnitArtTarget::Animated {
                sheet: sheet.clone(),
                layout: layout.clone(),
                anim,
            };
        }
    }
    // 二级：静态立绘。
    let art = visuals.art_unit(look);
    if let Some(size) = app_visuals::loaded_size(images, art) {
        return UnitArtTarget::Static {
            image: art.clone(),
            size,
        };
    }
    // 三级：程序化 token。
    UnitArtTarget::Procedural
}

/// body sprite 的组装结果（spawn 与升级共用）。
struct BodyParts {
    level: UnitArtLevel,
    image: Handle<Image>,
    texture_atlas: Option<TextureAtlas>,
    custom_size: Vec2,
    anim_state: Option<IdleAnimState>,
    /// sprite 锚点：普通单位锚脚底（`BOTTOM_CENTER`），HD 帧锚帧内脚底点。
    anchor: Anchor,
    /// HD 角色动作状态（只有 HD 素材有）。
    hd: Option<HdVisualState>,
}

fn body_parts(target: &UnitArtTarget, procedural: Handle<Image>) -> BodyParts {
    match target {
        UnitArtTarget::Animated {
            sheet,
            layout,
            anim,
        } => BodyParts {
            level: UnitArtLevel::Animated,
            image: sheet.clone(),
            texture_atlas: Some(TextureAtlas {
                layout: layout.clone(),
                index: 0,
            }),
            custom_size: anim.cell.as_vec2(),
            anim_state: Some(IdleAnimState {
                frames: anim.frames,
                frame_ms: anim.frame_ms,
                elapsed: 0.0,
            }),
            anchor: Anchor::BOTTOM_CENTER,
            hd: None,
        },
        UnitArtTarget::Static { image, size } => BodyParts {
            level: UnitArtLevel::Static,
            image: image.clone(),
            texture_atlas: None,
            custom_size: *size,
            anim_state: None,
            anchor: Anchor::BOTTOM_CENTER,
            hd: None,
        },
        UnitArtTarget::Hd { sheets, layout } => BodyParts {
            level: UnitArtLevel::Hd,
            image: sheets[0].clone(),
            texture_atlas: Some(TextureAtlas {
                layout: layout.clone(),
                index: hd_frame_index(HD_DEFAULT_ROW, 0),
            }),
            custom_size: Vec2::splat(HD_FRAME_WORLD),
            anim_state: None,
            anchor: HD_ANCHOR,
            hd: Some(HdVisualState::new()),
        },
        UnitArtTarget::Procedural => BodyParts {
            level: UnitArtLevel::Procedural,
            image: procedural,
            texture_atlas: None,
            custom_size: Vec2::splat(TILE),
            anim_state: None,
            anchor: Anchor::BOTTOM_CENTER,
            hd: None,
        },
    }
}

/// 阴影尺寸：程序化兜底固定小椭圆；真素材按宽度缩放；动画用单帧 cell 尺寸。
fn shadow_size_for(target: &UnitArtTarget) -> Vec2 {
    target
        .base_size()
        .map_or(SHADOW_FALLBACK_SIZE, unit_shadow_size)
}

/// 表现实体（不是玩法实体）：跟随哪个单位、是身体还是阴影、当前素材等级。
#[derive(Component, Debug, Clone, Copy)]
pub(crate) struct UnitVisual {
    pub(crate) unit: Entity,
    pub(crate) kind: UnitVisualKind,
    /// 当前已用上的素材等级（升级只升不降）。
    pub(crate) level: UnitArtLevel,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum UnitVisualKind {
    Body,
    Shadow,
}

/// 表现层平滑位置（**只影响显示**，不写回玩法的 `Footprint`）。
#[derive(Component, Debug, Clone, Copy)]
pub struct SmoothPos {
    pub current: Vec2,
}

/// 阴影相对脚底的 y 偏移（世界像素；贴地而不是贴脚踝）。
const SHADOW_Y_OFFSET: f32 = 1.0;
/// 阴影 z 比身体低一点，避免同格 z-fighting。
const SHADOW_Z_OFFSET: f32 = 0.002;
/// 程序化单位（没有真素材尺寸）的兜底阴影尺寸。
const SHADOW_FALLBACK_SIZE: Vec2 = Vec2::new(24.0, 11.0);
/// 真素材阴影：按立绘宽度/高度等比缩放，并夹在可读范围内。
const SHADOW_WIDTH_RATIO: f32 = 0.62;
const SHADOW_WIDTH_RANGE: (f32, f32) = (20.0, 44.0);
const SHADOW_HEIGHT_RATIO: f32 = 0.16;
const SHADOW_HEIGHT_RANGE: (f32, f32) = (9.0, 12.0);

/// 攻击前冲（表现层本地状态，挂在 body 上）：沿朝向冲出一小段再收回。
///
/// `cast` 记录来源 action 实体（每次施法新建、`finish_cast` 时销毁）：
/// 同一次施法里无论 `CastState` 存活多久都只冲一次；下一次施法拿到新的
/// action 实体才重新触发。
#[derive(Component, Debug, Clone, Copy)]
pub(crate) struct AttackLunge {
    /// 来源施法 action 实体（`ActionOf + CastState` 的那个实体）。
    pub(crate) cast: Entity,
    pub(crate) elapsed: f32,
    /// 世界单位方向（由 `Facing` 投影到等距世界）。
    pub(crate) dir: Vec2,
}

impl AttackLunge {
    fn progress(self) -> f32 {
        (self.elapsed / ATTACK_LUNGE_SECS).clamp(0.0, 1.0)
    }
}

/// 上一帧的上下浮动量（像素）：死亡首帧从这里平滑归零，避免 ≤2px 的突跳。
#[derive(Component, Debug, Clone, Copy, Default)]
pub(crate) struct BobPhase {
    pub(crate) current: f32,
}

/// 死亡过渡（表现层本地状态）：body/阴影在玩法实体消失后继续淡出、下沉、缩小。
///
/// 由 [`begin_death_fades`] 挂上，[`update_death_fades`] 计时，播完再 despawn。
#[derive(Component, Debug, Clone, Copy)]
pub(crate) struct DeathFade {
    pub(crate) elapsed: f32,
}

impl DeathFade {
    fn progress(self) -> f32 {
        (self.elapsed / DEATH_FADE_SECS).clamp(0.0, 1.0)
    }
}

/// HD 帧内脚底点：64 美术帧里的 `(32, 54)`（原 128 帧实测脚底均值 ≈104，折半 52；
/// 南向行是 108 → 54，取 54 与默认朝向行完全对齐）。
///
/// 帧中心在 `(32, 32)`，脚底在中心下方 22 美术像素（= 44 世界像素），
/// 帧世界边长 [`HD_FRAME_WORLD`] = 128，故归一化 `-44 / 128 = -0.34375`。
/// 旧值 `-0.125`（128 帧的 `(64, 80)`）是按 1.35 倍缩放估的，P4 一并校正。
const HD_ANCHOR: Anchor = Anchor(Vec2::new(0.0, -0.34375));
/// HD 默认朝向：图集第 2 行 = 南。
pub(crate) const HD_DEFAULT_ROW: usize = 2;

/// HD 角色当前动作（挂在 body 表现实体上，只影响显示）。
#[derive(Component, Debug, Clone, Copy)]
pub(crate) struct HdVisualState {
    kind: HdAnimKind,
    elapsed: f32,
    /// 图集行（8 方向，0=东 / 2=南 / 4=西 / 6=北）。
    pub(crate) row: usize,
}

impl HdVisualState {
    fn new() -> Self {
        Self {
            kind: HdAnimKind::Idle,
            elapsed: 0.0,
            row: HD_DEFAULT_ROW,
        }
    }
}

/// 动作选择（纯函数）：施法 > 行走 > 待机（施法期间不播走路）。
pub(crate) fn select_hd_kind(casting: bool, moving: bool) -> HdAnimKind {
    if casting {
        HdAnimKind::Cast
    } else if moving {
        HdAnimKind::Walk
    } else {
        HdAnimKind::Idle
    }
}

/// 待机动画播放状态（挂在 body 表现实体上，只影响显示）。
#[derive(Component, Debug, Clone, Copy)]
pub(crate) struct IdleAnimState {
    pub(crate) frames: u32,
    pub(crate) frame_ms: u32,
    pub(crate) elapsed: f32,
}

/// 外部单位立绘的阴影尺寸（按立绘宽度缩放；真素材没有地台阴影，需要补一个）。
fn unit_shadow_size(art_size: Vec2) -> Vec2 {
    Vec2::new(
        (art_size.x * SHADOW_WIDTH_RATIO).clamp(SHADOW_WIDTH_RANGE.0, SHADOW_WIDTH_RANGE.1),
        (art_size.y * SHADOW_HEIGHT_RATIO).clamp(SHADOW_HEIGHT_RANGE.0, SHADOW_HEIGHT_RANGE.1),
    )
}

/// 为每个"有 RenderUnit + Footprint 但还没表现实体"的单位生成 body + 阴影。
///
/// 优先待机动画；动画未就绪 → 静态立绘；再没有 → 程序化 token。
/// 之后素材到达由 [`upgrade_unit_art`] 原地升级（无需重生成实体）。
pub(super) fn spawn_unit_visuals(
    mut commands: Commands,
    units: Query<(Entity, &RenderUnit, &Footprint), Without<UnitVisualized>>,
    visuals: Res<VisualAssets>,
    images: Res<Assets<Image>>,
    layouts: Res<Assets<TextureAtlasLayout>>,
    projection: Res<Projection>,
) {
    for (unit, look, footprint) in &units {
        let world = tile_to_world_in(footprint.origin, *projection);
        // 格中心就是角色脚底；HD 帧的脚底锚点/普通 sprite 的底边都对齐这里。
        let feet = world;
        let z = layer_z(feet.y);
        let target = resolve_unit_art(&visuals, &images, &layouts, look.0);

        // 阴影（贴地）
        commands.spawn((
            UnitVisual {
                unit,
                kind: UnitVisualKind::Shadow,
                level: target.level(),
            },
            SmoothPos { current: feet },
            Sprite {
                image: visuals.shadow.clone(),
                custom_size: Some(shadow_size_for(&target)),
                ..default()
            },
            Transform::from_xyz(feet.x, feet.y - SHADOW_Y_OFFSET, z - SHADOW_Z_OFFSET),
            Name::new("unit_shadow"),
        ));
        // 身体（脚底对齐；动画/静态都 native 1:1，兜底 token 32×32）
        let parts = body_parts(&target, visuals.unit(look.0).clone());
        let mut body = commands.spawn((
            UnitVisual {
                unit,
                kind: UnitVisualKind::Body,
                level: parts.level,
            },
            SmoothPos { current: feet },
            Sprite {
                image: parts.image,
                texture_atlas: parts.texture_atlas,
                custom_size: Some(parts.custom_size),
                ..default()
            },
            parts.anchor,
            Transform::from_xyz(feet.x, feet.y, z),
            BobPhase::default(),
            Name::new("unit_body"),
        ));
        if let Some(state) = parts.anim_state {
            body.insert(state);
        }
        if let Some(state) = parts.hd {
            body.insert(state);
        }
        commands.entity(unit).insert(UnitVisualized);
    }
}

/// 素材到达后把表现实体原地升级（token → 静态立绘 → 待机动画），尺寸/图集同步换。
pub(super) fn upgrade_unit_art(
    mut commands: Commands,
    units: Query<&RenderUnit>,
    images: Res<Assets<Image>>,
    layouts: Res<Assets<TextureAtlasLayout>>,
    visuals: Res<VisualAssets>,
    mut visuals_q: Query<(Entity, &mut UnitVisual, &mut Sprite)>,
) {
    for (entity, mut visual, mut sprite) in &mut visuals_q {
        let Ok(look) = units.get(visual.unit) else {
            continue;
        };
        let target = resolve_unit_art(&visuals, &images, &layouts, look.0);
        if target.level() <= visual.level {
            continue;
        }
        match visual.kind {
            UnitVisualKind::Body => {
                let parts = body_parts(&target, visuals.unit(look.0).clone());
                sprite.image = parts.image;
                sprite.texture_atlas = parts.texture_atlas;
                sprite.custom_size = Some(parts.custom_size);
                // 锚点随素材等级切换（HD 帧要锚帧内脚底点，普通素材锚 sprite 底边）。
                commands.entity(entity).insert(parts.anchor);
                if let Some(state) = parts.anim_state {
                    commands.entity(entity).insert(state);
                }
                if let Some(state) = parts.hd {
                    // HD 用自己的动画状态机；旧的待机动画状态要移除，否则两套系统抢图集下标。
                    commands.entity(entity).remove::<IdleAnimState>();
                    commands.entity(entity).insert(state);
                }
            }
            UnitVisualKind::Shadow => {
                sprite.custom_size = Some(shadow_size_for(&target));
            }
        }
        visual.level = target.level();
    }
}

/// 推进待机动画：按本地累计时间循环取帧，只改图集下标（位置/尺寸/z-sort 不变）。
///
/// 用 `Time`（虚拟时间）：游戏暂停（反应窗口）时动画也暂停，M1 够用。
/// 死亡过渡中的实体冻结动画（与 HD 路径一致），否则尸体会在淡出时继续踏步。
pub(super) fn animate_idle_units(
    time: Res<Time>,
    mut query: Query<(&mut IdleAnimState, &mut Sprite), Without<DeathFade>>,
) {
    let dt = time.delta_secs().max(0.0);
    for (mut state, mut sprite) in &mut query {
        state.elapsed += dt;
        let index = app_visuals::idle_frame(state.elapsed, state.frames, state.frame_ms);
        if let Some(atlas) = sprite.texture_atlas.as_mut()
            && atlas.index != index
        {
            atlas.index = index;
        }
    }
}

/// 推进 HD 角色动画：按玩法状态选 Idle/Walk/Cast，按朝向选 8 方向行。
///
/// - 施法：该单位有 `CastState` 的 action；
/// - 行走：表现位置还没追上逻辑格（`SmoothPos` 与目标格中心有距离）；
/// - 待机：其余。
pub(super) fn animate_hd_units(
    time: Res<Time>,
    visuals: Res<VisualAssets>,
    projection: Res<Projection>,
    mut bodies: Query<(
        &UnitVisual,
        &mut HdVisualState,
        &mut Sprite,
        Option<&SmoothPos>,
    )>,
    units: Query<(&RenderUnit, Option<&Facing>, &Footprint)>,
    casting: Query<&ActionOf, With<CastState>>,
) {
    let dt = time.delta_secs().max(0.0);
    for (visual, mut state, mut sprite, smooth) in &mut bodies {
        let Ok((look, facing, footprint)) = units.get(visual.unit) else {
            continue;
        };
        // 只有配了 HD 素材的单位才走这套动画（目前是玩家）。
        if look.0.hd_character().is_none() {
            continue;
        }
        let is_casting = casting.iter().any(|action| action.0 == visual.unit);
        let target = tile_to_world_in(footprint.origin, *projection);
        let moving = smooth.is_some_and(|smooth| {
            smooth.current.distance_squared(target) > WALK_MOVE_EPSILON_PX * WALK_MOVE_EPSILON_PX
        });
        if let Some(facing) = facing {
            // 逻辑朝向是 tile-space；先投影到当前投影的屏幕方向，再选 8 方向图集行。
            let heading = tile_to_world_in(TilePos::new(facing.dx, facing.dy), *projection);
            state.row = direction_row(heading.x.signum() as i32, (-heading.y).signum() as i32);
        }
        let want = select_hd_kind(is_casting, moving);
        if want != state.kind {
            state.kind = want;
            state.elapsed = 0.0;
            sprite.image = visuals.hd_sheet(look.0, want).clone();
        }
        state.elapsed += dt;
        let column = match state.kind {
            HdAnimKind::Cast => hd_once_column(state.elapsed, state.kind),
            other => hd_loop_column(state.elapsed, other),
        };
        if let Some(atlas) = sprite.texture_atlas.as_mut() {
            let index = hd_frame_index(state.row, column);
            if atlas.index != index {
                atlas.index = index;
            }
        }
    }
}

/// 每次施法只触发一次攻击前冲：按 body 上记录的来源 action 实体去重。
///
/// 每次施法都会新建一个 `ActionOf + CastState` 实体（`finish_cast` 时销毁），
/// 所以"来源 action 实体相同"就等于"同一次施法"，与 windup+active+recovery
/// 持续多久无关；下一次施法拿到新实体才重新冲。
///
/// 先建 `actor → cast` 索引（施法数很少），再扫一遍表现实体，避免双重循环。
pub(super) fn trigger_attack_lunge(
    mut commands: Commands,
    projection: Res<Projection>,
    casting: Query<(Entity, &ActionOf), With<CastState>>,
    units: Query<&Facing>,
    bodies: Query<(Entity, &UnitVisual, Option<&AttackLunge>)>,
) {
    let by_actor: HashMap<Entity, Entity> = casting
        .iter()
        .map(|(cast, action)| (action.0, cast))
        .collect();
    if by_actor.is_empty() {
        return;
    }
    for (entity, visual, lunge) in &bodies {
        if visual.kind != UnitVisualKind::Body {
            continue;
        }
        let Some(&cast) = by_actor.get(&visual.unit) else {
            continue;
        };
        // 同一次施法已经冲过（无论前冲动画是否播完）→ 不重复挂。
        if lunge.is_some_and(|lunge| lunge.cast == cast) {
            continue;
        }
        let dir = lunge_direction(units.get(visual.unit).ok(), *projection);
        commands.entity(entity).try_insert(AttackLunge {
            cast,
            elapsed: 0.0,
            dir,
        });
    }
}

/// 朝向（格子空间）→ 当前投影下的世界单位方向；没有朝向/原地时朝南冲。
fn lunge_direction(facing: Option<&Facing>, projection: Projection) -> Vec2 {
    const FALLBACK: TilePos = TilePos::new(0, 1);
    let heading = facing.map_or_else(
        || tile_to_world_in(FALLBACK, projection),
        |facing| tile_to_world_in(TilePos::new(facing.dx, facing.dy), projection),
    );
    if heading.length_squared() > f32::EPSILON {
        heading.normalize()
    } else {
        tile_to_world_in(FALLBACK, projection).normalize()
    }
}

/// 推进攻击前冲计时；到 `ATTACK_LUNGE_SECS` 停在结尾（`attack_lunge_amount(1.0) == 0`）。
///
/// 组件保留在 body 上：它同时是"本次施法已冲过"的去重标记，
/// 下一次施法由 [`trigger_attack_lunge`] 覆写来源 action 实体。
pub(super) fn advance_attack_lunge(time: Res<Time>, mut lunges: Query<&mut AttackLunge>) {
    let dt = time.delta_secs().max(0.0);
    for mut lunge in &mut lunges {
        lunge.elapsed = (lunge.elapsed + dt).min(ATTACK_LUNGE_SECS);
    }
}

/// 玩法实体消失后，给它的表现实体挂死亡过渡（不立刻 despawn）。
///
/// `Without<DeathFade>` 保证只挂一次；顺带移除残留的 `HitFlash`，
/// 免得闪白色盖住淡出。
pub(super) fn begin_death_fades(
    mut commands: Commands,
    visuals: Query<(Entity, &UnitVisual), Without<DeathFade>>,
    units: Query<&Footprint>,
) {
    for (entity, visual) in &visuals {
        if units.get(visual.unit).is_err() {
            commands
                .entity(entity)
                .try_insert(DeathFade { elapsed: 0.0 });
            commands
                .entity(entity)
                .try_remove::<crate::feedback::HitFlash>();
        }
    }
}

/// 推进死亡过渡；播完 `DEATH_FADE_SECS` 后回收表现实体。
pub(super) fn update_death_fades(
    mut commands: Commands,
    time: Res<Time>,
    mut fades: Query<(Entity, &mut DeathFade)>,
) {
    let dt = time.delta_secs().max(0.0);
    for (entity, mut fade) in &mut fades {
        fade.elapsed += dt;
        if fade.elapsed >= DEATH_FADE_SECS {
            commands.entity(entity).try_despawn();
        }
    }
}

/// 每帧：表现位置向 `Footprint` 平滑插值，z 按 y 重算（画家排序），朝向翻转身体 sprite；
/// 再叠加攻击前冲 / 受击后仰 / 死亡淡出下沉缩小（全部只改显示）。
pub(super) fn update_unit_visuals(
    time: Res<Time>,
    projection: Res<Projection>,
    units: Query<(&Footprint, Option<&Facing>)>,
    mut visuals: Query<(
        &UnitVisual,
        &mut SmoothPos,
        &mut Transform,
        &mut Sprite,
        Option<&HdVisualState>,
        Option<&AttackLunge>,
        Option<&HitRecoil>,
        Option<&DeathFade>,
        Option<&mut BobPhase>,
    )>,
) {
    let dt = time.delta_secs();
    let alpha = move_ease_alpha(dt);
    let elapsed = time.elapsed_secs();
    for (visual, mut smooth, mut transform, mut sprite, hd, lunge, recoil, death, bob_phase) in
        &mut visuals
    {
        // 玩法实体还在才追目标；已消失则由死亡过渡接管（位置停在最后一帧）。
        let alive = units.get(visual.unit).ok();
        let mut walk = 0.0;
        if let Some((footprint, _)) = alive {
            let target = tile_to_world_in(footprint.origin, *projection);
            // 先按本帧剩余距离决定行走混合，再插值（速度感更跟手）。
            walk = walk_blend(smooth.current.distance(target));
            smooth.current = smooth.current.lerp(target, alpha);
        }
        let z = layer_z(smooth.current.y);
        // 死亡曲线：进度越接近 1，越透明、越低、越小。
        let death_progress = death.map(|fade| fade.progress());
        let fade_alpha = death_progress.map_or(1.0, death_fade_alpha);
        match visual.kind {
            UnitVisualKind::Body => {
                let mut offset = Vec2::ZERO;
                if let Some(lunge) = lunge {
                    offset += lunge.dir
                        * ATTACK_LUNGE_DISTANCE_PX
                        * attack_lunge_amount(lunge.progress());
                }
                if let Some(recoil) = recoil {
                    offset +=
                        recoil.dir * HIT_RECOIL_DISTANCE_PX * hit_recoil_amount(recoil.progress());
                }
                // 待机呼吸/行走弹跳：活着时正常算；死亡首帧从上一次的 bob 连续衰减，
                // 避免"非零 → 0"的 ≤2px 突跳（与下沉曲线一起收束）。
                let bob = if alive.is_some() {
                    let bob = locomotion_bob(elapsed, smooth.current.x, walk);
                    if let Some(mut state) = bob_phase {
                        state.current = bob;
                    }
                    bob
                } else {
                    bob_phase.as_deref().map_or(0.0, |state| state.current) * fade_alpha
                };
                let (sink, scale) = death_progress.map_or((0.0, 1.0), |progress| {
                    (death_sink_offset(progress), death_scale(progress))
                });
                transform.translation = Vec3::new(
                    smooth.current.x + offset.x,
                    smooth.current.y + offset.y + bob - sink,
                    z,
                );
                transform.scale = Vec3::splat(scale);
                // HD 角色按 8 方向行切换，不再做左右翻转（否则西向会被翻成东向）。
                if let Some((_, Some(facing))) = alive
                    && hd.is_none()
                    && facing.dx != 0
                {
                    sprite.flip_x = facing.dx < 0;
                }
                if death.is_some() {
                    // 绝对赋值（不是乘算），否则逐帧衰减会迅速归零。
                    sprite.color.set_alpha(fade_alpha);
                }
            }
            UnitVisualKind::Shadow => {
                transform.translation = Vec3::new(
                    smooth.current.x,
                    smooth.current.y - SHADOW_Y_OFFSET,
                    z - SHADOW_Z_OFFSET,
                );
                if death.is_some() {
                    sprite.color.set_alpha(fade_alpha);
                }
            }
        }
    }
}
