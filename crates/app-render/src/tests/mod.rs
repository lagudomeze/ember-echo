//! `app-render` 的无窗口测试：坐标/层排序/地形规划/特效曲线，
//! 以及把 `RenderPlugin` + `HudPlugin` 挂到最小 App 上的整链冒烟。

use std::collections::BTreeMap;

use bevy::prelude::*;

use combat_rules::combat::projectile::{Projectile, ProjectileImpact};
use combat_rules::combat::systems::DamageApplied;
use combat_rules::combat::talent_instance::spawn_talent_instance;
use spatial::{Footprint, TilePos};
use talent::{TalentId, TalentName};
use voxel::loader::{
    VoxelAsset, VoxelCellSpec, VoxelMaterial, VoxelMaterialClass, VoxelShape, VoxelVolumeSpec,
};

use app_core::{Projection, TILE, tile_to_world_in};
use app_visuals::{self, HD_FRAME_WORLD, HdAnimKind, RenderUnit, UnitLook, VisualAssets, WallFace};

use crate::RenderPlugin;
use crate::camera::{
    CameraBase, CameraSet, MapFraming, clamp_camera_center, follow_player_camera, layer_z,
};
use crate::projectiles::{ImpactRing, ProjectileVisual};
use crate::terrain_kind::TerrainKind;
use crate::terrain_ortho::{self, map_bounds, map_world_size};
use crate::unit_fx::{
    APOTHEOSIS_FLASH_LIFETIME, APOTHEOSIS_RING_LIFETIME, APOTHEOSIS_RING_MAX_RADIUS,
    GHOST_LIFETIME, GHOST_START_ALPHA, apotheosis_flash_alpha, apotheosis_ring_alpha,
    apotheosis_ring_radius, familiar_offset, ghost_alpha,
};
use crate::units::{
    HD_DEFAULT_ROW, HdVisualState, SmoothPos, UnitArtLevel, UnitVisual, UnitVisualKind,
    select_hd_kind,
};
use crate::walls_ortho::{
    OCCLUDED_WALL_ALPHA, OrthoWall, OrthoWallTop, WALL_Z_OFFSET, north_overhang, occluded_alpha,
    plan_walls, rects_overlap, spawn_wall, sprite_rect, wall_sprite_rect, wall_sprite_z,
};

#[test]
fn familiar_orb_orbits_below_player() {
    // 光点绕玩家脚底下方 20px 左右画扁椭圆，保证不遮挡角色本体。
    for step in 0..12 {
        let offset = familiar_offset(step as f32 * 0.37, Projection::Iso);
        assert!(offset.x.abs() <= 16.0, "水平半径受限: {offset:?}");
        assert!(
            offset.y <= -12.0 && offset.y >= -28.0,
            "始终在脚下方: {offset:?}"
        );
    }
    let a = familiar_offset(0.0, Projection::Iso);
    let b = familiar_offset(std::f32::consts::PI / 2.1, Projection::Iso);
    assert!((a - b).length() > 4.0, "随时间移动，形成环绕感");
    // 正交下不再压扁：y 振幅恰好是等距的两倍（正圆 vs 2:1 椭圆）。
    let ortho_a = familiar_offset(0.0, Projection::Ortho);
    let ortho_b = familiar_offset(std::f32::consts::PI / 2.1, Projection::Ortho);
    let iso_rise = (b.y - a.y).abs();
    let ortho_rise = (ortho_b.y - ortho_a.y).abs();
    assert!(
        (ortho_rise - iso_rise * 2.0).abs() < 0.01,
        "正交轨道 y 振幅应为等距的 2 倍：等距 {iso_rise} / 正交 {ortho_rise}"
    );
}

#[test]
fn death_ghost_fades_out_within_lifetime() {
    assert!((ghost_alpha(0.0) - GHOST_START_ALPHA).abs() < 1e-6);
    assert!(ghost_alpha(0.2) < ghost_alpha(0.0));
    assert_eq!(ghost_alpha(GHOST_LIFETIME), 0.0, "寿命末尾完全透明");
    assert_eq!(ghost_alpha(GHOST_LIFETIME + 1.0), 0.0, "超时后保持 0");
}
fn material(class: VoxelMaterialClass, color: &str) -> VoxelMaterial {
    VoxelMaterial {
        class,
        color: color.to_string(),
        occluder: matches!(class, VoxelMaterialClass::Solid),
        cover: 0.0,
        structure_hp: 10,
        height: None,
    }
}

/// 显式给高度的材质（P3 立面墙用；`None` = 按 class 推导）。
fn material_with_height(class: VoxelMaterialClass, color: &str, height: f32) -> VoxelMaterial {
    VoxelMaterial {
        height: Some(height),
        ..material(class, color)
    }
}

/// 合成一个 4×3 的小 chunk（原点 (1,2)）：3 个显式格 + 树/岩石体积各一块。
fn probe_asset() -> VoxelAsset {
    let mut materials = BTreeMap::new();
    materials.insert(
        "grass".to_string(),
        material(VoxelMaterialClass::Passable, "#4a7c3f"),
    );
    materials.insert(
        "water".to_string(),
        material(VoxelMaterialClass::Liquid, "#2f6f8f"),
    );
    materials.insert(
        "tree".to_string(),
        material(VoxelMaterialClass::Solid, "#2f5d2f"),
    );
    materials.insert(
        "rock".to_string(),
        material(VoxelMaterialClass::Solid, "#7a7a7a"),
    );
    materials.insert(
        "mystery".to_string(),
        material(VoxelMaterialClass::Solid, "#123456"),
    );
    VoxelAsset {
        id: "probe".into(),
        shape: VoxelShape::Chunk,
        origin: [1, 2],
        size: [4, 3],
        materials,
        cells: vec![
            VoxelCellSpec {
                pos: [0, 0],
                material: "grass".into(),
            },
            VoxelCellSpec {
                pos: [1, 0],
                material: "water".into(),
            },
            VoxelCellSpec {
                pos: [2, 1],
                material: "grass".into(),
            },
        ],
        volumes: vec![
            VoxelVolumeSpec {
                origin: [0, 1],
                size: [2, 1],
                material: "tree".into(),
                destructible: None,
            },
            VoxelVolumeSpec {
                origin: [3, 2],
                size: [1, 1],
                material: "rock".into(),
                destructible: None,
            },
            VoxelVolumeSpec {
                origin: [2, 2],
                size: [1, 1],
                material: "mystery".into(),
                destructible: None,
            },
        ],
    }
}

#[test]
fn apotheosis_fx_curves_decay_to_zero() {
    assert!(apotheosis_ring_radius(0.0) <= 12.0);
    assert!(apotheosis_ring_radius(APOTHEOSIS_RING_LIFETIME) >= APOTHEOSIS_RING_MAX_RADIUS - 1.0);
    assert!((apotheosis_ring_alpha(0.0) - 0.85).abs() < 1e-6);
    assert_eq!(apotheosis_ring_alpha(APOTHEOSIS_RING_LIFETIME), 0.0);
    assert!(apotheosis_flash_alpha(0.0) > 0.0);
    assert_eq!(apotheosis_flash_alpha(APOTHEOSIS_FLASH_LIFETIME), 0.0);
    // 半径单调递增、透明度单调递减。
    assert!(apotheosis_ring_radius(0.2) < apotheosis_ring_radius(0.6));
    assert!(apotheosis_ring_alpha(0.2) > apotheosis_ring_alpha(0.6));
}

#[test]
fn tile_to_world_is_ortho_square() {
    assert_eq!(
        tile_to_world_in(TilePos::new(0, 0), Projection::Ortho),
        Vec2::ZERO
    );
    assert_eq!(
        tile_to_world_in(TilePos::new(1, 0), Projection::Ortho),
        Vec2::new(64.0, 0.0)
    );
    assert_eq!(
        tile_to_world_in(TilePos::new(0, 1), Projection::Ortho),
        Vec2::new(0.0, -64.0)
    );
    assert_eq!(
        tile_to_world_in(TilePos::new(3, 4), Projection::Ortho),
        Vec2::new(192.0, -256.0)
    );
}

/// `layer_z` 只认屏幕 y：两套投影下，越靠南（世界 y 越小）的格 z 越大。
#[test]
fn painter_order_follows_projection_depth() {
    use app_core::{Projection, tile_to_world_in};

    assert!(layer_z(-640.0) > layer_z(0.0), "世界 y 越小 z 越大");
    assert!(layer_z(0.0) > layer_z(640.0));

    for projection in [Projection::Iso, Projection::Ortho] {
        let north = tile_to_world_in(TilePos::new(3, 1), projection).y;
        let south = tile_to_world_in(TilePos::new(3, 2), projection).y;
        assert!(
            layer_z(south) > layer_z(north),
            "{projection:?}: 南侧格应盖住北侧格（north y={north}, south y={south}）"
        );
    }
}

/// 初始取景按投影取包围盒中心；默认占位场景 24×16。
#[test]
fn camera_center_matches_projection_bounds() {
    use app_core::Projection;

    // 等距菱形包围盒中心（与改造前完全一致，保证 --projection iso 画面零变化）。
    assert_eq!(
        crate::camera::camera_center(Projection::Iso),
        Vec2::new(128.0, -304.0)
    );
    // 正交方格包围盒中心：(24-1)*64/2, -(16-1)*64/2。
    assert_eq!(
        crate::camera::camera_center(Projection::Ortho),
        Vec2::new(736.0, -480.0)
    );
}

// ---------------------------------------------------------------------------
// 正交地形计划（P2）
// ---------------------------------------------------------------------------

/// 正交计划把 `cells[]` 与 `volumes[]` 展开成世界格：3 显式格 + 2 树 + 1 岩石 + 1 色块 = 7。
#[test]
fn plan_terrain_expands_cells_and_volumes_to_world_tiles() {
    let plan = terrain_ortho::plan_terrain(&probe_asset());

    assert_eq!(plan.len(), 7);
    let count = |kind: TerrainKind| plan.iter().filter(|piece| piece.kind == kind).count();
    assert_eq!(count(TerrainKind::Grass), 2);
    assert_eq!(count(TerrainKind::Water), 1);
    assert_eq!(count(TerrainKind::Tree), 2);
    assert_eq!(count(TerrainKind::Rock), 1);
    assert_eq!(
        count(TerrainKind::Block),
        1,
        "不认识的 solid 材质要退化成色块而不是消失"
    );
}

/// 展开时叠加资产原点：显式格/体积按 `origin` 平移到世界格。
#[test]
fn plan_terrain_applies_asset_origin() {
    let plan = terrain_ortho::plan_terrain(&probe_asset());
    assert!(
        plan.iter()
            .any(|p| p.kind == TerrainKind::Grass && p.tile == TilePos::new(1, 2))
    );
    assert!(
        plan.iter()
            .any(|p| p.kind == TerrainKind::Water && p.tile == TilePos::new(2, 2))
    );
    assert!(
        plan.iter()
            .any(|p| p.kind == TerrainKind::Tree && p.tile == TilePos::new(1, 3))
    );
    assert!(
        plan.iter()
            .any(|p| p.kind == TerrainKind::Tree && p.tile == TilePos::new(2, 3))
    );
    assert!(
        plan.iter()
            .any(|p| p.kind == TerrainKind::Rock && p.tile == TilePos::new(4, 4))
    );
    assert!(
        plan.iter()
            .any(|p| p.kind == TerrainKind::Block && p.tile == TilePos::new(3, 4))
    );
}

/// 正交图块 id 必须落在 8×4=32 的正交图集内。
#[test]
fn ortho_plan_uses_only_atlas_ids() {
    for piece in terrain_ortho::plan_terrain(&probe_asset()) {
        assert!(
            (piece.tile_id as usize) < app_visuals::ORTHO_TILE_COUNT as usize,
            "{:?}@{:?} 生成了越界正交图块 {}",
            piece.kind,
            piece.tile,
            piece.tile_id
        );
    }
}

/// 水/岸线在方格网格下按 **4 邻域** 重算：
/// - 相邻陆地按方向选岸线（西 + 南 → 西南岸）；
/// - 四面无陆地 → 深水图块；
/// - 斜角陆地不算岸线。
#[test]
fn ortho_water_shores_use_four_neighbors() {
    use app_visuals::ortho_tiles;

    let plan = terrain_ortho::plan_terrain(&probe_asset());
    // 资产原点 (1,2)：显式水格 [1,0] → 世界格 (2,2)；
    // 西侧 (1,2) 草地、南侧 (2,3) 树，两个方向都是陆地 → 西南岸。
    let shore = plan
        .iter()
        .find(|piece| piece.kind == TerrainKind::Water)
        .expect("probe 资产应有一格水");
    assert_eq!(shore.tile, TilePos::new(2, 2));
    assert_eq!(
        shore.tile_id,
        ortho_tiles::SHORE_SW,
        "4 邻域（西 + 南）决定岸线方向"
    );

    // 孤立水格：四面都没有陆地 → 深水变体。
    let open = synthetic_tile_asset("water", &[]);
    let open_plan = terrain_ortho::plan_terrain(&open);
    assert!(
        ortho_tiles::WATER_DEEP.contains(&open_plan[0].tile_id),
        "四面无陆地应使用深水图块（实际 {}）",
        open_plan[0].tile_id
    );

    // 斜角陆地不计入 4 邻域。
    let diagonal = synthetic_tile_asset("water", &[(-1, -1)]);
    let diagonal_plan = terrain_ortho::plan_terrain(&diagonal);
    assert_eq!(
        diagonal_plan[0].tile_id, open_plan[0].tile_id,
        "对角陆地不应改变岸线"
    );
}

/// 地面 z **按 `y`** 排序：`y` 越大越靠前；与 `x` 无关（不能再用 `(x+y)`）。
#[test]
fn ortho_ground_sort_follows_y_only() {
    use crate::camera::GROUND_Z;
    use crate::terrain_ortho::tile_ground_z;

    assert!(
        tile_ground_z(GROUND_Z, TilePos::new(0, 2)) > tile_ground_z(GROUND_Z, TilePos::new(0, 1))
    );
    assert!(
        tile_ground_z(GROUND_Z, TilePos::new(0, 1)) > tile_ground_z(GROUND_Z, TilePos::new(0, 0))
    );
    assert!(tile_ground_z(GROUND_Z, TilePos::new(0, 0)) >= GROUND_Z);

    // 同 y、不同 x 的格共享同一 z（等距下 `(x+y)` 会让它们不同）。
    assert_eq!(
        tile_ground_z(GROUND_Z, TilePos::new(0, 3)),
        tile_ground_z(GROUND_Z, TilePos::new(9, 3))
    );
}

/// 正交包围盒是轴对齐矩形：尺寸恰好 = 格数 × 64，不是四角菱形包围盒。
#[test]
fn ortho_map_bounds_are_axis_aligned() {
    let asset = probe_asset(); // 原点 (1,2)，4×3
    let (min, max) = map_bounds(&asset);
    let size = map_world_size(&asset);
    assert_eq!(size, Vec2::new(4.0 * 64.0, 3.0 * 64.0));
    assert_eq!((min + max) * 0.5, Vec2::new(160.0, -192.0));
    assert_eq!(max - min, size);
}

/// 造一个只含指定格/材质的资产，用于岸线邻域测试。
fn synthetic_tile_asset(center: &str, land: &[(i32, i32)]) -> VoxelAsset {
    let mut materials = BTreeMap::new();
    for name in ["water", "grass"] {
        materials.insert(
            name.to_string(),
            material(VoxelMaterialClass::Passable, "#4a7c3f"),
        );
    }
    let mut cells = vec![VoxelCellSpec {
        pos: [0, 0],
        material: center.into(),
    }];
    for &(x, y) in land {
        cells.push(VoxelCellSpec {
            pos: [x, y],
            material: "grass".into(),
        });
    }
    VoxelAsset {
        id: "synthetic".into(),
        shape: VoxelShape::Chunk,
        origin: [0, 0],
        size: [3, 3],
        materials,
        cells,
        volumes: Vec::new(),
    }
}

/// 取某个单位表现实体（body / 阴影）。
fn visual_entity(app: &mut App, kind: UnitVisualKind) -> Entity {
    let world = app.world_mut();
    let mut visuals = world.query::<(Entity, &UnitVisual)>();
    visuals
        .iter(world)
        .find(|(_, visual)| visual.kind == kind)
        .map(|(entity, _)| entity)
        .expect("应有对应表现实体")
}

/// 取 body 的当前世界坐标（含前冲/后仰/浮动偏移）。
fn body_xy(app: &mut App, body: Entity) -> Vec2 {
    app.world()
        .get::<Transform>(body)
        .expect("body 应有 Transform")
        .translation
        .truncate()
}

#[test]
fn hd_animation_follows_gameplay_state() {
    assert_eq!(select_hd_kind(false, false), HdAnimKind::Idle);
    assert_eq!(select_hd_kind(false, true), HdAnimKind::Walk);
    assert_eq!(select_hd_kind(true, false), HdAnimKind::Cast);
    assert_eq!(
        select_hd_kind(true, true),
        HdAnimKind::Cast,
        "施法优先于行走"
    );
}

/// 构造一次施法状态（action 实体上的 `CastState`）。
fn cast_state(
    windup_ms: u64,
    active_ms: u64,
    recovery_ms: u64,
) -> combat_rules::combat::cast::CastState {
    use std::time::Duration;

    use combat_rules::combat::cast::CastPhase;
    use talent::InterruptClass;

    let windup = Duration::from_millis(windup_ms);
    let active = Duration::from_millis(active_ms);
    let recovery = Duration::from_millis(recovery_ms);
    combat_rules::combat::cast::CastState {
        phase: CastPhase::Windup,
        talent: None,
        target: None,
        target_pos: None,
        started_at: Duration::ZERO,
        hit_at: windup + active,
        ends_at: windup + active + recovery,
        windup,
        interrupt_class: InterruptClass::None,
        interruptible: true,
        variant: None,
    }
}

/// 只挂 `units` 过渡系统的最小 App（不加载素材/相机）。
fn transition_app() -> App {
    use bevy::time::TimePlugin;

    use crate::units::{
        advance_attack_lunge, begin_death_fades, spawn_unit_visuals, trigger_attack_lunge,
        update_death_fades, update_unit_visuals,
    };

    let mut app = App::new();
    app.add_plugins((TaskPoolPlugin::default(), TimePlugin));
    // 不挂 AssetPlugin：表现实体的素材解析在空资产库上会走程序化兜底。
    app.init_resource::<Assets<Image>>();
    app.init_resource::<Assets<TextureAtlasLayout>>();
    app.init_resource::<VisualAssets>();
    app.init_resource::<Projection>();
    app.add_systems(
        Update,
        (
            spawn_unit_visuals,
            trigger_attack_lunge,
            advance_attack_lunge,
            begin_death_fades,
            update_death_fades,
            update_unit_visuals,
        )
            .chain(),
    );
    app
}

/// 关键动作过渡的无窗口冒烟：移动缓动、攻击前冲曲线、死亡淡出。
///
/// 攻击断言固定 `elapsed` / `walk = 0`，按曲线值精确比对位移，
/// 避免被阴影常偏移和浮动掩盖（缓动不生效时必定失败）。
#[test]
fn unit_visual_transitions_smoke() {
    use std::time::Duration;

    use bevy::time::TimeUpdateStrategy;
    use combat_rules::action::ActionOf;
    use combat_rules::components::Facing;

    use crate::units::{AttackLunge, DeathFade};

    let mut app = transition_app();

    let start = TilePos::new(4, 4);
    let unit = app
        .world_mut()
        .spawn((
            RenderUnit(UnitLook::Wolf),
            Footprint::single(start),
            Facing::new(1, 0),
        ))
        .id();
    // 两次 update：生成 body + 阴影，且位置落在起始格。
    app.update();
    app.update();
    let body = visual_entity(&mut app, UnitVisualKind::Body);
    let shadow = visual_entity(&mut app, UnitVisualKind::Shadow);
    assert!(
        app.world()
            .get::<SmoothPos>(body)
            .expect("body 应有 SmoothPos")
            .current
            .distance(tile_to_world_in(start, Projection::Ortho))
            < 1e-3
    );

    // ---- 攻击：一次 update 后位移精确等于前冲曲线值 ----
    // 单位静止（walk = 0），body 的偏移只可能来自 AttackLunge + 呼吸浮动；
    // 用曲线/浮动公式反推期望坐标，前冲完全不生效时这条会直接失败。
    let cast = app
        .world_mut()
        .spawn((ActionOf(unit), cast_state(200, 0, 1800)))
        .id();
    app.insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_secs_f32(
        1.0 / 60.0,
    )));
    app.update();
    let lunge = *app
        .world()
        .get::<AttackLunge>(body)
        .expect("应触发攻击前冲");
    assert_eq!(lunge.cast, cast, "前冲应记住来源施法 action");
    let smooth = app
        .world()
        .get::<SmoothPos>(body)
        .expect("SmoothPos")
        .current;
    let elapsed = app.world().resource::<Time>().elapsed_secs();
    let bob = app_visuals::locomotion_bob(elapsed, smooth.x, 0.0);
    let want = lunge.dir
        * app_visuals::ATTACK_LUNGE_DISTANCE_PX
        * app_visuals::attack_lunge_amount(lunge.elapsed / app_visuals::ATTACK_LUNGE_SECS);
    let body_now = body_xy(&mut app, body);
    assert!(
        (body_now.x - (smooth.x + want.x)).abs() < 1e-3,
        "前冲 x 应等于曲线值：{} vs {}",
        body_now.x,
        smooth.x + want.x
    );
    assert!(
        (body_now.y - (smooth.y + want.y + bob)).abs() < 1e-3,
        "前冲 y 应等于曲线值 + 浮动：{} vs {}",
        body_now.y,
        smooth.y + want.y + bob
    );
    assert!(want.length() > 1.0, "前冲位移应可感知：{want:?}");
    app.world_mut().despawn(cast);
    app.world_mut().entity_mut(body).remove::<AttackLunge>();

    // ---- 移动：位置精确等于指数 ease-out 的一步插值 ----
    {
        let mut footprint = app
            .world_mut()
            .get_mut::<Footprint>(unit)
            .expect("单位有 Footprint");
        footprint.origin = TilePos::new(8, 4);
    }
    let before = app.world().get::<SmoothPos>(body).unwrap().current;
    app.update();
    let after = app.world().get::<SmoothPos>(body).unwrap().current;
    let target = tile_to_world_in(TilePos::new(8, 4), Projection::Ortho);
    let expected = before.lerp(target, app_visuals::move_ease_alpha(1.0 / 60.0));
    assert!(
        (after - expected).length() < 1e-3,
        "移动应严格按 ease-out 曲线插值：{after} vs {expected}"
    );
    assert!(after.distance(target) > 0.5, "一帧不应瞬移到位");

    // ---- 死亡：玩法实体消失后不立刻回收，而是淡出/下沉/缩小 ----
    let y_alive = body_xy(&mut app, body).y;
    app.world_mut().despawn(unit);
    app.update();
    assert!(
        app.world().get::<DeathFade>(body).is_some(),
        "body 应进入死亡过渡"
    );
    assert!(
        app.world().get::<DeathFade>(shadow).is_some(),
        "阴影也应进入死亡过渡"
    );
    // 首帧不能因 bob 归零而突跳（≤2px 的跳变也要消除）。
    let y_death_start = body_xy(&mut app, body).y;
    assert!(
        (y_death_start - y_alive).abs() < 0.5,
        "死亡首帧不应突跳：{y_alive} -> {y_death_start}"
    );
    let shadow_alpha_start = app
        .world()
        .get::<Sprite>(shadow)
        .expect("阴影有 Sprite")
        .color
        .to_srgba()
        .alpha;
    app.insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_secs_f32(
        0.2,
    )));
    app.update();
    let transform = app
        .world()
        .get::<Transform>(body)
        .expect("过渡中 body 仍在");
    let body_sprite = app
        .world()
        .get::<Sprite>(body)
        .expect("过渡中 body 仍有 Sprite");
    let shadow_alpha = app
        .world()
        .get::<Sprite>(shadow)
        .expect("过渡中阴影仍在")
        .color
        .to_srgba()
        .alpha;
    assert!(
        transform.translation.y < y_death_start - 0.1,
        "死亡过渡应下沉"
    );
    assert!(transform.scale.x < 1.0, "死亡过渡应缩小");
    assert!(
        body_sprite.color.to_srgba().alpha < 1.0,
        "body 死亡过渡应变淡"
    );
    assert!(
        shadow_alpha < shadow_alpha_start - 0.1,
        "阴影 alpha 应随死亡过渡下降：{shadow_alpha_start} -> {shadow_alpha}"
    );
    app.insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_secs_f32(
        app_visuals::DEATH_FADE_SECS,
    )));
    app.update();
    {
        let world = app.world_mut();
        let mut visuals = world.query::<&UnitVisual>();
        assert_eq!(visuals.iter(world).count(), 0, "过渡播完后表现实体应被回收");
    }
}

/// 回归：单次长施法只前冲一次（旧实现每 0.18s 重挂，2s 施法会抽 ~11 次）。
///
/// 前冲计时在整段 `CastState` 存活期间只增不减；只有下一次施法
/// （新的 action 实体）才重新触发。
#[test]
fn long_cast_triggers_attack_lunge_once() {
    use std::time::Duration;

    use bevy::time::TimeUpdateStrategy;
    use combat_rules::action::ActionOf;
    use combat_rules::components::Facing;

    use crate::units::AttackLunge;

    let mut app = transition_app();
    let unit = app
        .world_mut()
        .spawn((
            RenderUnit(UnitLook::Wolf),
            Footprint::single(TilePos::new(4, 4)),
            Facing::new(1, 0),
        ))
        .id();
    app.update();
    app.update();
    let body = visual_entity(&mut app, UnitVisualKind::Body);

    // absolute_zero 量级：2.0s 的 CastState（1.4 前摇 + 0.2 生效 + 0.4 后摇）。
    let cast = app
        .world_mut()
        .spawn((ActionOf(unit), cast_state(1400, 200, 400)))
        .id();
    app.insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_secs_f32(
        1.0 / 60.0,
    )));
    app.update();
    let first = *app
        .world()
        .get::<AttackLunge>(body)
        .expect("应触发攻击前冲");
    assert_eq!(first.cast, cast);

    // 1.5s（90 帧）：仍在这同一次施法内，前冲不得重挂（elapsed 只增不减）。
    let mut previous = first.elapsed;
    for frame in 0..90 {
        app.update();
        let current = *app
            .world()
            .get::<AttackLunge>(body)
            .expect("前冲组件应保留");
        assert_eq!(current.cast, cast, "第 {frame} 帧来源施法不应变化");
        assert!(
            current.elapsed >= previous,
            "第 {frame} 帧同一次施法里前冲被重新触发：{} -> {}",
            previous,
            current.elapsed
        );
        previous = current.elapsed;
    }
    assert!(
        (previous - app_visuals::ATTACK_LUNGE_SECS).abs() < 1e-4,
        "前冲应停在曲线结尾，实际 {previous}"
    );

    // 下一次施法（新 action 实体）应重新触发。
    app.world_mut().despawn(cast);
    let next_cast = app
        .world_mut()
        .spawn((ActionOf(unit), cast_state(200, 0, 1800)))
        .id();
    app.update();
    let second = *app
        .world()
        .get::<AttackLunge>(body)
        .expect("新施法应重新前冲");
    assert_eq!(second.cast, next_cast, "新施法应覆写来源 action");
    assert!(
        second.elapsed < app_visuals::ATTACK_LUNGE_SECS,
        "新施法的前冲应从头开始，实际 {}",
        second.elapsed
    );
}

/// `DamageApplied` → `feed_hit_flash` → `HitRecoil` 的接线与方向。
///
/// 不走直接 `insert`：发一条真实的伤害消息，验证 FeedbackPlugin 挂上后仰，
/// 且方向是"攻击者 → 目标"（这里 +x 东向），body 也真的被推离原位。
#[test]
fn damage_applied_wires_hit_recoil_away_from_source() {
    use std::time::Duration;

    use bevy::time::{TimePlugin, TimeUpdateStrategy};
    use combat_rules::combat::lethal_save::LethalSaved;
    use combat_rules::combat::systems::DamageApplied;
    use value::Milli;

    use crate::CameraBase;
    use crate::feedback::{FeedbackPlugin, HitRecoil};
    use crate::units::{spawn_unit_visuals, update_unit_visuals};

    let mut app = App::new();
    app.add_plugins((TaskPoolPlugin::default(), TimePlugin));
    app.init_resource::<Assets<Image>>();
    app.init_resource::<Assets<TextureAtlasLayout>>();
    app.init_resource::<VisualAssets>();
    app.init_resource::<Projection>();
    // `update_camera_shake` 要基准中心；无相机时只写资源。
    app.insert_resource(CameraBase(Vec2::ZERO));
    app.add_message::<DamageApplied>();
    app.add_message::<LethalSaved>();
    app.add_plugins(FeedbackPlugin);
    app.add_systems(Update, (spawn_unit_visuals, update_unit_visuals).chain());

    let attacker_pos = TilePos::new(2, 4);
    let target_pos = TilePos::new(6, 4);
    let attacker = app
        .world_mut()
        .spawn((RenderUnit(UnitLook::Wolf), Footprint::single(attacker_pos)))
        .id();
    let target = app
        .world_mut()
        .spawn((RenderUnit(UnitLook::Wolf), Footprint::single(target_pos)))
        .id();
    app.update();
    app.update();
    let target_body = {
        let world = app.world_mut();
        let mut visuals = world.query::<(Entity, &UnitVisual)>();
        visuals
            .iter(world)
            .find(|(_, visual)| visual.unit == target && visual.kind == UnitVisualKind::Body)
            .map(|(entity, _)| entity)
            .expect("目标应有 body")
    };
    let before = body_xy(&mut app, target_body);

    app.world_mut().write_message(DamageApplied {
        source: Some(attacker),
        damage_type: None,
        target,
        amount: Milli::from_int(5),
        hit: true,
        crit: false,
        direct: true,
    });
    app.insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_secs_f32(
        0.005,
    )));
    app.update();
    app.update();
    let recoil = *app
        .world()
        .get::<HitRecoil>(target_body)
        .expect("命中应挂上 HitRecoil");
    let expected_dir = (tile_to_world_in(target_pos, Projection::Ortho)
        - tile_to_world_in(attacker_pos, Projection::Ortho))
    .normalize();
    assert!(
        (recoil.dir - expected_dir).length() < 1e-3,
        "后仰方向应是攻击者 → 目标：{:?} vs {expected_dir:?}",
        recoil.dir
    );
    let after = body_xy(&mut app, target_body);
    let projected = (after - before).dot(expected_dir);
    assert!(
        projected > 2.5,
        "body 应沿背离攻击者方向后仰，实际投影 {projected}"
    );
    // 未被攻击的单位不应有后仰。
    let attacker_body = {
        let world = app.world_mut();
        let mut visuals = world.query::<(Entity, &UnitVisual)>();
        visuals
            .iter(world)
            .find(|(_, visual)| visual.unit == attacker && visual.kind == UnitVisualKind::Body)
            .map(|(entity, _)| entity)
            .expect("攻击者应有 body")
    };
    assert!(
        app.world().get::<HitRecoil>(attacker_body).is_none(),
        "只有被命中的目标才后仰"
    );
}

/// 死亡过渡期间待机动画冻结（与 HD 路径一致），不再继续循环帧。
#[test]
fn idle_animation_freezes_during_death_fade() {
    use std::time::Duration;

    use bevy::time::{TimePlugin, TimeUpdateStrategy};

    use crate::units::{DeathFade, IdleAnimState, animate_idle_units};

    let mut app = App::new();
    app.add_plugins((TaskPoolPlugin::default(), TimePlugin));
    app.add_systems(Update, animate_idle_units);

    let sprite = || Sprite {
        texture_atlas: Some(TextureAtlas {
            layout: Handle::default(),
            index: 0,
        }),
        ..default()
    };
    // 10ms 一帧：0.1s 后控制组应跳到第 2 帧。
    let control = app
        .world_mut()
        .spawn((
            IdleAnimState {
                frames: 8,
                frame_ms: 10,
                elapsed: 0.0,
            },
            sprite(),
        ))
        .id();
    let dying = app
        .world_mut()
        .spawn((
            IdleAnimState {
                frames: 8,
                frame_ms: 10,
                elapsed: 0.0,
            },
            sprite(),
            DeathFade { elapsed: 0.0 },
        ))
        .id();
    // 首帧 `Time<Real>` 只初始化时间戳（delta = 0），先空跑一帧再切固定步长。
    app.update();
    app.insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_secs_f32(
        0.1,
    )));
    app.update();
    let index_of = |app: &App, entity: Entity| {
        app.world()
            .get::<Sprite>(entity)
            .and_then(|sprite| sprite.texture_atlas.as_ref())
            .map_or(0, |atlas| atlas.index)
    };
    assert_eq!(index_of(&app, control), 2, "存活单位应继续播待机动画");
    assert_eq!(index_of(&app, dying), 0, "死亡过渡中的动画应冻结");
}

#[test]
fn plan_terrain_keeps_material_names() {
    let plan = terrain_ortho::plan_terrain(&probe_asset());
    assert!(plan.iter().any(|piece| piece.material == "water"));
    assert!(plan.iter().any(|piece| piece.material == "tree"));
    assert!(plan.iter().any(|piece| piece.material == "rock"));
    assert!(plan.iter().any(|piece| piece.material == "mystery"));
}

/// 无窗口冒烟：把 RenderPlugin + HudPlugin 挂到最小 App 上跑几帧，
/// 验证系统参数/查询不冲突、Startup 不 panic（窗口版无法在本环境人工验收）。
#[test]
fn render_and_hud_plugins_run_headless_without_panicking() {
    use bevy::asset::AssetApp;
    use bevy::gizmos::config::{DefaultGizmoConfigGroup, GizmoConfig, GizmoConfigStore};

    let mut app = App::new();
    app.add_plugins((
        TaskPoolPlugin::default(),
        bevy::time::TimePlugin,
        AssetPlugin {
            file_path: app_core::data_dir_string(),
            ..default()
        },
        // PixelForge 真素材是 PNG，需要 ImageLoader（窗口版由 DefaultPlugins 的
        // `ImagePlugin::default_nearest()` 提供；headless 测试自己挂一个）。
        ImagePlugin::default_nearest(),
        // 天赋定义实体靠 `ScenePlugin` 应用 resolved 场景；headless 也要挂，
        // 否则 HUD 读不到 `TalentName`，技能栏只会显示占位符。
        bevy::scene::ScenePlugin,
        content_bootstrap::ContentPlugin,
    ));
    // 窗口版真正的 `ImageLoader` 由 bevy_render 的 `RenderPlugin::finish` 注册；
    // headless 测试没有渲染后端，这里手动补上（否则 PNG 会永远停在 Loading）。
    app.register_asset_loader(bevy::image::ImageLoader::new(
        bevy::image::CompressedImageFormats::NONE,
    ));
    // `Assets<TextureAtlasLayout>` 在窗口版由 bevy_sprite/SpritePlugin 的 TextureAtlasPlugin
    // 初始化；headless 测试手动初始化，供待机动画图集使用。
    app.init_asset::<TextureAtlasLayout>();
    // `Gizmos` 系统参数只要求 `GizmoConfigStore` 里有默认组（窗口版由 GizmoPlugin 注册）。
    // 这里不挂完整 GizmoPlugin：它的 skinned-mesh 调试系统需要渲染侧资源，headless 不适用。
    app.init_resource::<GizmoConfigStore>();
    app.world_mut()
        .resource_mut::<GizmoConfigStore>()
        .insert::<DefaultGizmoConfigGroup>(GizmoConfig::default(), DefaultGizmoConfigGroup);
    app.add_plugins((RenderPlugin, app_hud::HudPlugin));
    app.finish();
    app.cleanup();

    // 单位在真素材加载前就 spawn：应先得到程序化 token，素材到达后由
    // `upgrade_unit_art` 原地升级成真素材（这里同时覆盖"先兜底后升级"路径）。
    let unit = app
        .world_mut()
        .spawn((
            RenderUnit(UnitLook::Player),
            Footprint::single(TilePos::new(3, 12)),
        ))
        .id();
    app.update();
    {
        let world = app.world_mut();
        let mut cameras = world.query::<&Camera2d>();
        assert_eq!(cameras.iter(world).count(), 1, "相机应该只建一次");
        let mut visuals = world.query::<&UnitVisual>();
        assert_eq!(
            visuals.iter(world).count(),
            2,
            "单位应先得到程序化 body/阴影兜底"
        );
    }

    // 等森林空地 + 外部树/岩素材都加载并渲染（限时，不死循环）。
    // 真素材是异步 PNG 解码：每帧睡 1ms 让 IO/解码线程有机会完成，再 poll 结果。
    // 地形 sprite 数量先到齐时，单位待机 sheet 可能仍在解码，所以两者都就绪才退出。
    let started = std::time::Instant::now();
    let mut rendered = false;
    while started.elapsed() < std::time::Duration::from_secs(15) {
        app.update();
        let sprite_count = {
            let world = app.world_mut();
            let mut sprites = world.query::<&Sprite>();
            sprites.iter(world).count()
        };
        let idle_sheets_ready = {
            let visuals = app.world().resource::<VisualAssets>();
            let images = app.world().resource::<Assets<Image>>();
            [
                UnitLook::Player,
                UnitLook::Wolf,
                UnitLook::GoblinArcher,
                UnitLook::ShieldGuard,
            ]
            .into_iter()
            .all(|look| app_visuals::loaded_size(images, visuals.idle_sheet(look)).is_some())
        };
        // 玩家要升到 HD 角色：等三张 3wizard sheet 全部就绪再断言（异步加载顺序不保证）。
        let hd_ready = {
            let visuals = app.world().resource::<VisualAssets>();
            let images = app.world().resource::<Assets<Image>>();
            visuals.hd_ready(images, UnitLook::Player)
        };
        if sprite_count >= 384 && idle_sheets_ready && hd_ready {
            rendered = true;
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    assert!(
        rendered,
        "森林空地应渲染出 >=384 个 sprite（含 PixelForge 树/岩素材）"
    );

    // HD 素材就绪后玩家表现实体应原地升级为 Hd 级（不是停在兜底 token）。
    {
        let world = app.world_mut();
        let mut visuals = world.query::<&UnitVisual>();
        let levels: Vec<UnitArtLevel> = visuals
            .iter(world)
            .filter(|visual| visual.kind == UnitVisualKind::Body)
            .map(|visual| visual.level)
            .collect();
        assert_eq!(
            levels,
            vec![UnitArtLevel::Hd],
            "玩家 body 应升级为 HD 角色（实际 {levels:?}）"
        );
    }

    // ---- PixelForge 真素材全部加载，尺寸与 manifest 一致 ----
    {
        let visuals = app.world().resource::<VisualAssets>();
        let images = app.world().resource::<Assets<Image>>();
        let expect = |handle: &Handle<Image>, size: Vec2, name: &str| {
            assert_eq!(
                app_visuals::loaded_size(images, handle),
                Some(size),
                "{name} 真素材尺寸不对"
            );
        };
        expect(&visuals.art_tree, Vec2::new(97.0, 114.0), "tree");
        expect(&visuals.art_rock, Vec2::new(58.0, 66.0), "rock");
        expect(&visuals.art_fireball, Vec2::new(94.0, 66.0), "fireball");
        expect(
            &visuals.art_impact_ring,
            Vec2::new(79.0, 66.0),
            "impact_ring",
        );
        expect(
            visuals.art_unit(UnitLook::Wolf),
            Vec2::new(62.0, 66.0),
            "wolf",
        );
        for id in app_visuals::ICON_TALENT_IDS {
            let icon = visuals.icon_for_talent(id).expect("图标槽位");
            assert!(
                app_visuals::loaded_size(images, icon).is_some(),
                "技能图标 {id} 应加载"
            );
        }
    }

    // ---- 待机动画 sheet + 图集布局（4 个单位） ----
    {
        let visuals = app.world().resource::<VisualAssets>();
        let images = app.world().resource::<Assets<Image>>();
        let layouts = app.world().resource::<Assets<TextureAtlasLayout>>();
        let expected = [
            (UnitLook::Player, (344, 132)),
            (UnitLook::Wolf, (528, 132)),
            (UnitLook::GoblinArcher, (448, 198)),
            (UnitLook::ShieldGuard, (472, 132)),
        ];
        for (look, (width, height)) in expected {
            let anim = look.idle_anim().expect("应有待机动画");
            assert_eq!(
                app_visuals::loaded_size(images, visuals.idle_sheet(look)),
                Some(Vec2::new(width as f32, height as f32)),
                "{look:?} 动画 sheet 尺寸"
            );
            let layout = layouts
                .get(visuals.idle_layout(look).id())
                .expect("图集布局应已创建");
            assert_eq!(
                layout.len(),
                (anim.columns * anim.rows) as usize,
                "{look:?} 图集格子数"
            );
            assert!(
                layout.len() >= anim.frames as usize,
                "{look:?} 图集格子应覆盖全部帧"
            );
            assert_eq!(layout.textures[0].size(), anim.cell);
        }
        // 木桩没有动画：sheet/布局都是默认句柄，不参与图集。
        assert!(UnitLook::TrainingDummy.idle_anim().is_none());
    }

    // 地形应使用正交方格图集（P6 起唯一渲染路径）。
    let ortho_handle = app.world().resource::<VisualAssets>().ortho_sheet.clone();
    let ortho_sprites = {
        let world = app.world_mut();
        let mut sprites = world.query::<&Sprite>();
        sprites
            .iter(world)
            .filter(|sprite| sprite.image == ortho_handle)
            .count()
    };
    assert!(
        ortho_sprites >= 384,
        "地形应使用正交图块（>=384），实际 {ortho_sprites}"
    );

    // HUD 文本节点应已生成（HP/MP/技能栏/日志/提示）。
    {
        let world = app.world_mut();
        let mut texts = world.query::<&Text>();
        assert!(texts.iter(world).count() >= 15, "HUD 文本节点应已生成");
    }

    // ---- 单位表现：占位 token → 待机动画 → HD 8 方向角色（玩家） ----
    // 先推一帧：`prepare_hd_sheets` 把 128 源帧重采样成 64 帧后才算最终句柄。
    app.update();
    let player_sheet = app
        .world()
        .resource::<VisualAssets>()
        .hd_sheet(UnitLook::Player, HdAnimKind::Idle)
        .clone();
    let expected_feet = tile_to_world_in(TilePos::new(3, 12), Projection::Ortho);
    {
        let world = app.world_mut();
        let mut visuals = world.query::<&UnitVisual>();
        assert_eq!(
            visuals.iter(world).count(),
            2,
            "单位应该生成身体 + 阴影两个表现实体"
        );
        let mut bodies = world.query::<(&UnitVisual, &Sprite)>();
        let (image, size, atlas, level) = bodies
            .iter(world)
            .find(|(visual, _)| visual.unit == unit && visual.kind == UnitVisualKind::Body)
            .map(|(visual, sprite)| {
                (
                    sprite.image.clone(),
                    sprite.custom_size,
                    sprite.texture_atlas.clone(),
                    visual.level,
                )
            })
            .expect("单位应有 body sprite");
        assert_eq!(image, player_sheet, "玩家 body 应升级为 HD 待机 sheet");
        assert_eq!(
            size,
            Some(Vec2::splat(HD_FRAME_WORLD)),
            "HD 帧 64 美术像素 × 2 = 128 世界像素（HD_SCALE 已删除）"
        );
        let atlas = atlas.expect("HD body 应带 TextureAtlas");
        let expected_layout = world
            .resource::<VisualAssets>()
            .hd_layout(UnitLook::Player)
            .clone();
        assert_eq!(atlas.layout, expected_layout, "图集布局应是 HD 角色布局");
        assert_eq!(level, UnitArtLevel::Hd, "素材等级应升到 Hd");
        let mut transforms = world.query::<&Transform>();
        let near = transforms
            .iter(world)
            .filter(|transform| (transform.translation.x - expected_feet.x).abs() < 1.0)
            .count();
        assert!(near >= 2, "表现实体应落在单位格的世界坐标附近");
    }

    // ---- HD 动画推进：图集下标 = 方向行 × 15 + 动作列；施法中切 Cast sheet ----
    let body_entity = {
        let world = app.world_mut();
        let mut q = world.query::<(Entity, &UnitVisual)>();
        q.iter(world)
            .find(|(_, visual)| visual.unit == unit && visual.kind == UnitVisualKind::Body)
            .map(|(entity, _)| entity)
            .expect("应有 body 实体")
    };
    {
        let state = app
            .world()
            .get::<HdVisualState>(body_entity)
            .expect("HD body 应有 HdVisualState");
        assert_eq!(state.row, HD_DEFAULT_ROW, "默认朝南（第 2 行）");
        let sprite = app.world().get::<Sprite>(body_entity).expect("应带 Sprite");
        let index = sprite.texture_atlas.as_ref().map_or(0, |atlas| atlas.index);
        assert_eq!(index / 15, HD_DEFAULT_ROW, "图集下标行优先（15 列）");
    }
    // 有攻击/施法 action 时切到 Cast（这里只验证"列号落在 0..15 内"）。
    app.update();
    {
        let sprite = app.world().get::<Sprite>(body_entity).expect("应带 Sprite");
        let atlas = sprite.texture_atlas.as_ref().expect("HD body 应有图集");
        assert!(atlas.index < 15 * 8, "图集下标不能越出 15×8");
    }

    // ---- 飘字：DamageApplied → Text2d ----
    app.world_mut().write_message(DamageApplied {
        source: Some(unit),
        damage_type: None,
        target: unit,
        amount: value::Milli::from_int(7),
        hit: true,
        crit: false,
        direct: true,
    });
    app.update();
    {
        let world = app.world_mut();
        let mut floating = world.query::<&Text2d>();
        let labels: Vec<String> = floating.iter(world).map(|text| text.0.clone()).collect();
        assert!(
            labels.iter().any(|label| label == "-7"),
            "命中飘字应为 -7，实际 {labels:?}"
        );
    }

    // ---- 命中环：ProjectileImpact 消息 → 真素材扩散环 ----
    let ring_art = app
        .world()
        .resource::<VisualAssets>()
        .art_impact_ring
        .clone();
    app.world_mut().write_message(ProjectileImpact {
        source: unit,
        pos: TilePos::new(5, 5),
        radius: 1,
        damage_type: None,
    });
    app.update();
    {
        let world = app.world_mut();
        let mut rings = world.query::<(&ImpactRing, &Sprite)>();
        let ring = rings.iter(world).next().expect("应生成命中环");
        assert!(ring.0.external, "命中环应使用真素材");
        assert_eq!(ring.1.image, ring_art, "命中环应使用 fx/impact_ring.png");
    }

    // ---- 投射物：Added<Projectile> 挂火球 sprite，progress 插值 ----
    // 玩法系统会按帧时间推进 progress；固定为零步长，避免首次 update 的真实帧间隔
    // 把 progress 推过 0.5（CI 慢帧会复现成 193 vs 192 的抖动）。
    app.insert_resource(bevy::time::TimeUpdateStrategy::ManualDuration(
        std::time::Duration::ZERO,
    ));
    // 投射物表现只读运动数据；`talent` 是天赋实例实体，这里给一个最小占位。
    let talent = app.world_mut().spawn(TalentId("spark".to_string())).id();
    let projectile = app
        .world_mut()
        .spawn(Projectile {
            variant: None,
            source: unit,
            target: Some(unit),
            from: TilePos::new(1, 1),
            to: TilePos::new(5, 1),
            progress: 0.5,
            duration: 4.0,
            talent,
            caster_level: 1,
        })
        .id();
    app.update();
    {
        let world = app.world_mut();
        let fireball_art = world.resource::<VisualAssets>().art_fireball.clone();
        let sprite = world
            .get::<Sprite>(projectile)
            .expect("投射物实体应被挂上火球 sprite");
        assert_eq!(sprite.image, fireball_art, "火球应使用 fx/fireball.png");
        assert!(
            sprite.flip_x,
            "向右飞的火球应镜像（素材默认尾巴朝右 = 向左飞）"
        );
        let base = world
            .get::<ProjectileVisual>(projectile)
            .expect("应有火球表现组件")
            .base_size;
        assert!(
            (base.x - 29.9).abs() < 1.5 && (base.y - 21.0).abs() < 1.0,
            "真素材火球应等比缩到约 30×21，实际 {base:?}"
        );
        let from = tile_to_world_in(TilePos::new(1, 1), Projection::Ortho);
        let to = tile_to_world_in(TilePos::new(5, 1), Projection::Ortho);
        let mid = from.lerp(to, 0.5);
        let transform = world
            .get::<Transform>(projectile)
            .expect("投射物应有 Transform");
        // progress=0.5 → x 走到中点；y 叠加抛物线弧度（sin(pi/2)*10）。
        assert!(
            (transform.translation.x - mid.x).abs() < 1.0,
            "投射物 x 应插值到一半：{} vs {}",
            transform.translation.x,
            mid.x
        );
        assert!(
            transform.translation.y > mid.y + 5.0,
            "投射物应带抛物线弧度"
        );
    }

    // ---- 单位 despawn → 先播死亡过渡（淡出/下沉/缩小），播完再回收 ----
    app.world_mut().despawn(unit);
    app.update();
    let body_entity = {
        let world = app.world_mut();
        let mut visuals = world.query::<(Entity, &UnitVisual)>();
        let bodies: Vec<Entity> = visuals
            .iter(world)
            .filter(|(_, visual)| visual.kind == UnitVisualKind::Body)
            .map(|(entity, _)| entity)
            .collect();
        assert_eq!(bodies.len(), 1, "body 表现实体还在（死亡过渡中）");
        let mut fades = world.query::<&crate::units::DeathFade>();
        assert_eq!(
            fades.iter(world).count(),
            2,
            "body + 阴影都应进入死亡过渡（不是瞬间消失）"
        );
        bodies[0]
    };
    let (y_start, scale_start) = {
        let transform = app
            .world()
            .get::<Transform>(body_entity)
            .expect("死亡过渡中 body 仍在");
        (transform.translation.y, transform.scale.x)
    };
    // 用固定时间步推进 0.2s：应可见"下沉 + 缩小 + 变淡"，且还没被回收。
    app.insert_resource(bevy::time::TimeUpdateStrategy::ManualDuration(
        std::time::Duration::from_secs_f32(0.2),
    ));
    app.update();
    {
        let world = app.world_mut();
        let mut orphans = world.query::<&UnitVisual>();
        assert_eq!(
            orphans.iter(world).count(),
            2,
            "过渡未结束前不应回收表现实体"
        );
    }
    let transform = app
        .world()
        .get::<Transform>(body_entity)
        .expect("body 仍在");
    let sprite = app
        .world()
        .get::<Sprite>(body_entity)
        .expect("body 仍有 Sprite");
    assert!(
        transform.translation.y < y_start - 0.1,
        "死亡过渡应下沉：{} vs {y_start}",
        transform.translation.y
    );
    assert!(
        transform.scale.x < scale_start - 1e-3,
        "死亡过渡应缩小：{} vs {scale_start}",
        transform.scale.x
    );
    assert!(
        sprite.color.to_srgba().alpha < 1.0,
        "死亡过渡应变淡：alpha = {}",
        sprite.color.to_srgba().alpha
    );
    // 再推进过完整个寿命 → 表现实体回收。
    app.insert_resource(bevy::time::TimeUpdateStrategy::ManualDuration(
        std::time::Duration::from_secs_f32(app_visuals::DEATH_FADE_SECS),
    ));
    app.update();
    let world = app.world_mut();
    let mut orphans = world.query::<&UnitVisual>();
    assert_eq!(orphans.iter(world).count(), 0, "过渡播完后表现实体应被回收");
    // 后续断言依赖真实时间步，恢复自动推进。
    app.insert_resource(bevy::time::TimeUpdateStrategy::Automatic);

    // ---- 假玩家：HUD 的"有玩家"分支（HP/MP + 真技能图标）也应正常跑 ----
    let player = app
        .world_mut()
        .spawn((
            app_core::Player,
            combat_rules::vitals::pool_with(30, 60),
            combat_rules::vitals::fixed_mana(44),
        ))
        .id();
    // HUD 按 `ActiveSkills` 投影取槽位，实例参数用同步组件直接给（不依赖资产加载）。
    let spark = spawn_talent_instance(
        app.world_mut(),
        player,
        "spark",
        (TalentName("spark".to_string()),),
    );
    let mut slots = [None; app_core::MAX_ACTIVE_SKILLS];
    slots[0] = Some(spark);
    app.world_mut()
        .entity_mut(player)
        .insert(app_core::ActiveSkills::new(slots));
    app.update();
    {
        let world = app.world_mut();
        let mut texts = world.query::<&Text>();
        let all: Vec<String> = texts.iter(world).map(|text| text.0.clone()).collect();
        assert!(
            all.iter().any(|line| line.contains("HP 30/60")),
            "HP 文本应随玩家状态更新：{all:?}"
        );
        assert!(
            all.iter().any(|line| line == "spark"),
            "技能栏应把中文技能名回退成 ASCII id：{all:?}"
        );
        // 技能栏图标：第一个技能（spark）应使用 PixelForge 图标。
        let spark_icon = world
            .resource::<VisualAssets>()
            .icon_for_talent("spark")
            .expect("spark 图标槽位")
            .clone();
        let mut image_nodes = world.query::<&ImageNode>();
        assert!(
            image_nodes.iter(world).any(|node| node.image == spark_icon),
            "技能栏应显示 PixelForge 真图标"
        );
    }

    // ---- 目标行：Tab 选中敌人 → 名字（中文内容名走 ASCII 映射）；清空 → NO TARGET ----
    let target = app
        .world_mut()
        .spawn((Name::new("余烬侍僧"), Footprint::single(TilePos::new(9, 9))))
        .id();
    app.world_mut()
        .resource_mut::<app_core::Selection>()
        .selected = Some(target);
    app.update();
    {
        let world = app.world_mut();
        let mut texts = world.query::<&Text>();
        let all: Vec<String> = texts.iter(world).map(|text| text.0.clone()).collect();
        assert!(
            all.iter()
                .any(|line| line.starts_with("TARGET: EMBER ACOLYTE")),
            "选中敌人后目标行应显示 ASCII 敌名：{all:?}"
        );
    }
    app.world_mut()
        .resource_mut::<app_core::Selection>()
        .selected = None;
    app.update();
    {
        let world = app.world_mut();
        let mut texts = world.query::<&Text>();
        assert!(
            texts.iter(world).any(|text| text.0 == "NO TARGET"),
            "取消选中后目标行应回到 NO TARGET"
        );
    }

    // ---- 回退阶梯：动画缺失 → 静态立绘；静态也缺失 → 程序化 token（不 panic） ----
    let wolf_anim_sheet = app
        .world()
        .resource::<VisualAssets>()
        .idle_sheet(UnitLook::Wolf)
        .clone();
    let wolf_art = app
        .world()
        .resource::<VisualAssets>()
        .art_unit(UnitLook::Wolf)
        .clone();
    let wolf_token = app
        .world()
        .resource::<VisualAssets>()
        .unit(UnitLook::Wolf)
        .clone();
    let body_of = |app: &mut App, unit: Entity| -> (Handle<Image>, Option<Vec2>, bool) {
        let world = app.world_mut();
        let mut bodies = world.query::<(&UnitVisual, &Sprite)>();
        bodies
            .iter(world)
            .find(|(visual, _)| visual.unit == unit && visual.kind == UnitVisualKind::Body)
            .map(|(_, sprite)| {
                (
                    sprite.image.clone(),
                    sprite.custom_size,
                    sprite.texture_atlas.is_some(),
                )
            })
            .expect("单位应有 body sprite")
    };

    // 1) 动画 sheet 缺失 → 回退静态立绘（`visuals/units/wolf.png`）。
    app.world_mut()
        .resource_mut::<Assets<Image>>()
        .remove(wolf_anim_sheet.id());
    let wolf_static = app
        .world_mut()
        .spawn((
            RenderUnit(UnitLook::Wolf),
            Footprint::single(TilePos::new(21, 8)),
        ))
        .id();
    for _ in 0..3 {
        app.update();
    }
    let (image, size, has_atlas) = body_of(&mut app, wolf_static);
    assert_eq!(image, wolf_art, "动画缺失时应回退静态立绘");
    assert_eq!(size, Some(Vec2::new(62.0, 66.0)));
    assert!(!has_atlas, "静态立绘不应带图集");

    // 2) 静态立绘也缺失 → 程序化 token（32×32）。
    app.world_mut()
        .resource_mut::<Assets<Image>>()
        .remove(wolf_art.id());
    let wolf_token_unit = app
        .world_mut()
        .spawn((
            RenderUnit(UnitLook::Wolf),
            Footprint::single(TilePos::new(20, 8)),
        ))
        .id();
    for _ in 0..3 {
        app.update();
    }
    let (image, size, has_atlas) = body_of(&mut app, wolf_token_unit);
    assert_eq!(image, wolf_token, "素材全缺时应回退程序化 token");
    assert_eq!(size, Some(Vec2::splat(TILE)), "回退 token 仍是 32×32");
    assert!(!has_atlas);

    // 3) 训练木桩没有待机动画：始终走静态立绘（不回退、不 panic）。
    let dummy = app
        .world_mut()
        .spawn((
            RenderUnit(UnitLook::TrainingDummy),
            Footprint::single(TilePos::new(12, 5)),
        ))
        .id();
    app.update();
    let dummy_art = app
        .world()
        .resource::<VisualAssets>()
        .art_unit(UnitLook::TrainingDummy)
        .clone();
    let (image, size, has_atlas) = body_of(&mut app, dummy);
    assert_eq!(image, dummy_art, "木桩应保持静态立绘");
    assert_eq!(size, Some(Vec2::new(46.0, 66.0)));
    assert!(!has_atlas, "木桩不应有动画图集");
}

/// 非投射物技能的 `CastActivated` 在生效格出命中环；投射物交给 `ProjectileImpact`。
#[test]
fn cast_activated_spawns_impact_ring_for_non_projectile_only() {
    use combat_rules::combat::cast::CastActivated;
    use talent::{
        DistanceMetric, ProjectileBehavior, ProjectileSpec, TalentProjectile, TalentTargeting,
        TargetShape, Targeting, TargetingSpec,
    };

    let mut app = App::new();
    // 只验证组件生成，不需要 AssetServer：直接初始化空 `Assets<Image>`。
    app.init_resource::<Assets<Image>>();
    app.init_resource::<VisualAssets>();
    app.init_resource::<Projection>();
    app.add_message::<CastActivated>();
    app.add_systems(Update, crate::projectiles::spawn_cast_impact_rings);

    let actor = app
        .world_mut()
        .spawn(Footprint::single(TilePos::new(1, 1)))
        .id();
    let target = app
        .world_mut()
        .spawn(Footprint::single(TilePos::new(5, 5)))
        .id();
    let talent = app
        .world_mut()
        .spawn((
            TalentId("blast".to_string()),
            TalentTargeting(TargetingSpec {
                mode: Targeting::Ground,
                shape: TargetShape::Circle { radius: 2 },
                range: 10,
                metric: DistanceMetric::Chebyshev,
            }),
        ))
        .id();
    app.world_mut().write_message(CastActivated {
        actor,
        talent,
        target: Some(target),
        target_pos: None,
        variant: None,
    });
    app.update();
    {
        let world = app.world_mut();
        let mut rings = world.query::<(&ImpactRing, &Transform)>();
        let rings: Vec<_> = rings.iter(world).collect();
        assert_eq!(rings.len(), 1, "非投射物激活应只生成 1 个命中环");
        let want = tile_to_world_in(TilePos::new(5, 5), Projection::Ortho);
        assert_eq!(
            rings[0].1.translation.truncate(),
            want,
            "命中环应落在目标格"
        );
    }

    // 加了 `TalentProjectile` 后由落地消息负责出环，这里不应再新增。
    app.world_mut()
        .entity_mut(talent)
        .insert(TalentProjectile(ProjectileSpec {
            behavior: ProjectileBehavior::Locked,
            speed: 120.0,
        }));
    app.world_mut().write_message(CastActivated {
        actor,
        talent,
        target: Some(target),
        target_pos: None,
        variant: None,
    });
    app.update();
    {
        let world = app.world_mut();
        let mut rings = world.query::<&ImpactRing>();
        assert_eq!(
            rings.iter(world).count(),
            1,
            "投射物不应由 CastActivated 出环"
        );
    }
}

// ---------------------------------------------------------------------------
// 正交立面墙与遮挡（P3）
// ---------------------------------------------------------------------------

/// 造一个 4×4 的墙测试资产：`cells` 给出每格材质名，材质表统一内联。
///
/// - `rock`：solid，显式 `height: 2.0`（标定高度的立面墙）；
/// - `plain_wall`：solid，未写 `height` → 按 class 缺省 1.0；
/// - `tree`：solid，显式 `height: 0.0` → 保留 P2 的 prop 美术，不进墙计划；
/// - `cover`：半高掩体，`height: 0.5` 但 `is_solid()` 是 false → 不是墙；
/// - `grass`：可通行。
fn wall_asset(cells: &[(i32, i32, &str)]) -> VoxelAsset {
    let mut materials = BTreeMap::new();
    materials.insert(
        "grass".to_string(),
        material(VoxelMaterialClass::Passable, "#4a7c3f"),
    );
    materials.insert(
        "rock".to_string(),
        material_with_height(VoxelMaterialClass::Solid, "#7a7a7a", 2.0),
    );
    materials.insert(
        "plain_wall".to_string(),
        material(VoxelMaterialClass::Solid, "#9a9a9a"),
    );
    materials.insert(
        "tree".to_string(),
        material_with_height(VoxelMaterialClass::Solid, "#2f5d2f", 0.0),
    );
    materials.insert(
        "cover".to_string(),
        material_with_height(VoxelMaterialClass::Cover, "#8a7a4a", 0.5),
    );
    VoxelAsset {
        id: "wall_probe".into(),
        shape: VoxelShape::Chunk,
        origin: [0, 0],
        size: [4, 4],
        materials,
        cells: cells
            .iter()
            .map(|&(x, y, name)| VoxelCellSpec {
                pos: [x, y],
                material: name.into(),
            })
            .collect(),
        volumes: Vec::new(),
    }
}

/// 墙计划只收 `solid && height > 0`：树（0）、掩体（非 solid）、草地都不算。
#[test]
fn wall_plan_requires_solid_material_with_positive_height() {
    let asset = wall_asset(&[
        (0, 0, "rock"),
        (1, 0, "plain_wall"),
        (2, 0, "tree"),
        (3, 0, "cover"),
        (0, 1, "grass"),
    ]);
    let walls = plan_walls(&asset);

    assert_eq!(walls.len(), 2, "只有 rock / plain_wall 是墙：{walls:?}");
    let rock = walls.get(&(0, 0)).expect("rock 应是墙");
    assert_eq!(rock.height, 2.0);
    assert_eq!(rock.art_height(), 64, "2 格 = 64 美术像素");
    assert_eq!(
        rock.world_size(),
        Vec2::new(64.0, 128.0),
        "整数 2× 世界像素"
    );
    assert_eq!(rock.material, "rock");

    let plain = walls.get(&(1, 0)).expect("未写 height 的 solid 也是墙");
    assert_eq!(plain.height, 1.0, "solid 缺省墙高 1 格");
    assert_eq!(plain.world_size(), Vec2::new(64.0, 64.0));

    assert!(!walls.contains_key(&(2, 0)), "height 0 的树不进墙计划");
    assert!(!walls.contains_key(&(3, 0)), "半高掩体不是整格墙");
}

/// 南邻也是墙 → 画顶面；南邻可通行/是树/越界 → 画朝南立面。
#[test]
fn wall_facade_only_when_south_neighbour_is_open() {
    let asset = wall_asset(&[
        (1, 1, "rock"),
        (2, 1, "rock"),
        (1, 2, "rock"),
        (2, 2, "tree"),
    ]);
    let walls = plan_walls(&asset);

    assert!(!walls[&(1, 1)].facade, "南邻 (1,2) 也是墙 → 实心内部");
    assert_eq!(walls[&(1, 1)].face(), WallFace::Top);
    assert!(walls[&(1, 2)].facade, "南侧越界 → 朝南立面可见");
    assert_eq!(walls[&(1, 2)].face(), WallFace::Facade);
    assert!(
        walls[&(2, 1)].facade,
        "南邻是树（不走墙计划）→ 立面仍然可见"
    );
}

/// ≥3 格厚的实心区：只有南缘格画立面，内部格铺 1 格顶面块，被立面盖住的格跳过。
#[test]
fn wall_thick_solid_run_draws_top_inside_and_facade_only_on_south_edge() {
    // 一列 3 格厚（y=0 最北，y=2 南缘越界）。
    let asset = wall_asset(&[(1, 0, "rock"), (1, 1, "rock"), (1, 2, "rock")]);
    let walls = plan_walls(&asset);

    assert_eq!(
        walls.values().filter(|wall| wall.facade).count(),
        1,
        "一整块厚岩体只有南缘 1 格画立面：{walls:?}"
    );
    assert!(walls[&(1, 2)].facade);
    assert_eq!(walls[&(1, 2)].face(), WallFace::Facade);
    assert_eq!(
        walls[&(1, 2)].world_size(),
        Vec2::new(64.0, 128.0),
        "立面仍是 2 格高 billboard"
    );

    assert_eq!(walls[&(1, 1)].face(), WallFace::Top, "南邻是墙 → 顶面");
    assert_eq!(walls[&(1, 0)].face(), WallFace::Top, "南邻是墙 → 顶面");
    assert_eq!(
        walls[&(1, 0)].world_size(),
        Vec2::splat(64.0),
        "顶面块正好 1 格"
    );
    assert_eq!(walls[&(1, 1)].world_size(), Vec2::splat(64.0));

    // 北缘：北邻越界 → 顶面块压暗北侧一圈；内部格不用。
    assert!(walls[&(1, 0)].capped, "北邻越界 → 台地外沿");
    assert!(!walls[&(1, 1)].capped);
    assert!(!walls[&(1, 2)].capped);

    // (1,1) 被 (1,2) 的 2 格高立面整格盖住 → 不画；(1,0) 与 (1,2) 照画。
    assert!(walls[&(1, 1)].covered, "被南邻 2 格高立面盖住");
    assert!(!walls[&(1, 0)].covered, "南邻不是南缘格 → 没被盖住");
    assert!(!walls[&(1, 2)].covered, "南邻不是墙 → 自己就是立面");
}

/// 1 格高的墙只盖住自己那一格：北邻仍要画顶面（不能按"2 格立面"一刀切跳过）。
#[test]
fn wall_low_facade_does_not_cover_north_neighbour() {
    let asset = wall_asset(&[(1, 0, "plain_wall"), (1, 1, "plain_wall")]);
    let walls = plan_walls(&asset);

    assert!(walls[&(1, 1)].facade, "南侧越界 → 南缘立面");
    assert_eq!(walls[&(1, 1)].world_size(), Vec2::new(64.0, 64.0));
    assert!(
        !walls[&(1, 0)].covered,
        "1 格高立面只有 64 世界像素，盖不住北邻格"
    );
    assert_eq!(walls[&(1, 0)].face(), WallFace::Top);
}

/// 冒烟用的体素资产资源（`VoxelAsset` 本身是 Asset，不是 Resource）。
#[derive(Resource)]
struct WallProbeAsset(VoxelAsset);

/// 冒烟系统：与 `render_terrain_ortho` 同一入口把墙计划画出来（跳过被盖住的格）。
///
/// 与真实路径一样只画一次（`render_terrain` 用 `state.rendered` 守门），
/// 这样 `app.update()` 两次验证的是"不会重复 spawn"，不是"数量翻倍"。
fn spawn_probe_walls(
    mut commands: Commands,
    mut images: ResMut<Assets<Image>>,
    mut visuals: ResMut<VisualAssets>,
    asset: Res<WallProbeAsset>,
    mut spawned: Local<bool>,
) {
    if *spawned {
        return;
    }
    *spawned = true;
    for wall in plan_walls(&asset.0).values() {
        if wall.covered {
            continue;
        }
        spawn_wall(
            &mut commands,
            &mut images,
            &mut visuals,
            &asset.0,
            wall,
            None,
        );
    }
}

/// 插件冒烟（`app.update()` 两次）：3 格厚实心区出 1 张 2 格高立面 + 1 张 1 格顶面块，
/// 且顶面块不挂 `OrthoWall`（遮挡淡出只该动立面）。
#[test]
fn wall_spawn_emits_facade_billboard_and_one_cell_top() {
    let asset = wall_asset(&[(1, 0, "rock"), (1, 1, "rock"), (1, 2, "rock")]);
    let mut app = App::new();
    app.init_resource::<Assets<Image>>();
    app.init_resource::<VisualAssets>();
    app.insert_resource(WallProbeAsset(asset));
    app.add_systems(Update, spawn_probe_walls);
    app.update();
    app.update();

    let mut facade_query = app.world_mut().query_filtered::<&Sprite, With<OrthoWall>>();
    let facades: Vec<_> = facade_query
        .iter(app.world())
        .map(|sprite| sprite.custom_size)
        .collect();
    assert_eq!(
        facades,
        vec![Some(Vec2::new(64.0, 128.0))],
        "只有南缘一格画立面"
    );

    let mut top_query = app
        .world_mut()
        .query_filtered::<&Sprite, With<OrthoWallTop>>();
    let tops: Vec<_> = top_query
        .iter(app.world())
        .map(|sprite| sprite.custom_size)
        .collect();
    assert_eq!(
        tops,
        vec![Some(Vec2::splat(64.0))],
        "内部 1 格画顶面、被立面盖住的 1 格跳过"
    );

    // 顶面块不参与遮挡淡出：它不该带 `OrthoWall`。
    let mut faded = app
        .world_mut()
        .query_filtered::<Entity, (With<OrthoWallTop>, With<OrthoWall>)>();
    assert_eq!(faded.iter(app.world()).count(), 0, "顶面块不进淡出系统");
}

/// 墙 z 夹在"本格"和"南邻格"之间：压住北侧单位，又被南侧单位压住。
///
/// 回归点：`WALL_Z_OFFSET` 必须小于一格的正交 z 步长（0.064）。方案文档的 `+0.1`
/// 会跨过 1.5 格，把站在墙南边的角色压到墙后面。
#[test]
fn wall_z_sits_between_own_cell_and_south_neighbour() {
    use app_core::{Projection, tile_to_world_in};

    let tile = TilePos::new(3, 5);
    let own = layer_z(tile_to_world_in(tile, Projection::Ortho).y);
    let north = layer_z(tile_to_world_in(TilePos::new(3, 4), Projection::Ortho).y);
    let south = layer_z(tile_to_world_in(TilePos::new(3, 6), Projection::Ortho).y);
    let z = wall_sprite_z(tile);
    assert!(z > north, "墙应压住北侧单位：{z} vs {north}");
    assert!(z > own, "墙应压住本格地面：{z} vs {own}");
    assert!(z < south, "南侧单位应压住墙：{z} vs {south}");
    assert!(
        WALL_Z_OFFSET > 0.0 && WALL_Z_OFFSET < (south - own),
        "偏移必须在半开区间 (0, 一格步长) 内：{WALL_Z_OFFSET} vs {}",
        south - own
    );
}

/// 墙 sprite 底边贴格南边：正好盖住北侧一格单位的脚部，不盖南侧单位。
#[test]
fn wall_rect_covers_north_cell_feet() {
    use app_core::{Projection, tile_to_world_in};

    let tile = TilePos::new(4, 6);
    let rect = wall_sprite_rect(tile, 2.0);
    let north = tile_to_world_in(TilePos::new(4, 5), Projection::Ortho);
    let south = tile_to_world_in(TilePos::new(4, 7), Projection::Ortho);
    assert!(
        rect.contains(north),
        "北侧单位脚部应在墙 sprite 内：{rect:?}"
    );
    assert!(!rect.contains(south), "南侧单位不应被墙盖住：{rect:?}");
    assert_eq!(rect.width(), 64.0);
    assert_eq!(rect.height(), 128.0, "2 格墙 = 128 世界像素高");
}

/// 屏幕矩形与 Bevy 的锚点数学一致（`BOTTOM_CENTER` = 底边中点）。
#[test]
fn sprite_rect_matches_anchor_math() {
    use bevy::sprite::Anchor;

    let bottom = sprite_rect(
        Vec2::new(100.0, -50.0),
        Vec2::new(64.0, 128.0),
        Anchor::BOTTOM_CENTER,
    );
    assert_eq!(bottom.min, Vec2::new(68.0, -50.0));
    assert_eq!(bottom.max, Vec2::new(132.0, 78.0));

    let centered = sprite_rect(Vec2::ZERO, Vec2::splat(32.0), Anchor::CENTER);
    assert_eq!(centered.min, Vec2::splat(-16.0));
    assert_eq!(centered.max, Vec2::splat(16.0));
}

/// 遮挡淡出：只有"墙在单位前面且屏幕矩形相交"才淡到 0.66（验收要求 0.55~0.7）。
#[test]
fn occlusion_alpha_fades_overlapping_walls_only() {
    use bevy::sprite::Anchor;

    assert!(
        (0.55..=0.7).contains(&OCCLUDED_WALL_ALPHA),
        "验收区间 0.55~0.7，实际 {OCCLUDED_WALL_ALPHA}"
    );
    assert_eq!(occluded_alpha(true), OCCLUDED_WALL_ALPHA);
    assert_eq!(occluded_alpha(false), 1.0);

    let wall = sprite_rect(
        Vec2::new(0.0, 0.0),
        Vec2::new(64.0, 128.0),
        Anchor::BOTTOM_CENTER,
    );
    // 站在墙北侧一格的单位：脚部在墙内 → 相交。
    let behind = sprite_rect(
        Vec2::new(0.0, 64.0),
        Vec2::new(48.0, 64.0),
        Anchor::BOTTOM_CENTER,
    );
    assert!(rects_overlap(wall, behind), "北侧单位应与墙相交");
    // 站在墙南侧一格的单位：完全在墙下方 → 不相交。
    let in_front = sprite_rect(
        Vec2::new(0.0, -64.0),
        Vec2::new(48.0, 64.0),
        Anchor::BOTTOM_CENTER,
    );
    assert!(!rects_overlap(wall, in_front), "南侧单位不应触发淡出");
    // 边缘相接不算相交（避免贴边闪烁）。
    let touching = Rect::from_corners(Vec2::new(32.0, 0.0), Vec2::new(96.0, 64.0));
    assert!(!rects_overlap(wall, touching), "仅边缘相接不淡出");
}

/// 北缘没有高墙时，地图中部的 2 格高墙不把取景上界推出地图（YT-42）。
#[test]
fn north_overhang_ignores_tall_walls_inside_map() {
    let asset = wall_asset(&[(1, 2, "rock"), (3, 3, "plain_wall")]);
    let walls = plan_walls(&asset);
    let (_, max) = map_bounds(&asset);
    assert_eq!(max.y, 32.0, "4×4 地图北边界 y = 32");
    assert_eq!(
        north_overhang(&walls, max.y),
        0.0,
        "中部高墙不该额外外扩取景"
    );
    let framing_max_y = max.y + north_overhang(&walls, max.y);
    assert_eq!(framing_max_y, max.y, "framing.max.y == 地图北边界");
}

/// 北缘确实有 2 格高墙时保留 64px 让位，北墙顶不被裁。
#[test]
fn north_overhang_keeps_room_for_wall_on_north_edge() {
    let asset = wall_asset(&[(1, 0, "rock")]);
    let walls = plan_walls(&asset);
    let (_, max) = map_bounds(&asset);
    let wall_top = wall_sprite_rect(TilePos::new(1, 0), 2.0).max.y;
    assert_eq!(wall_top, 96.0, "北缘 2 格立面顶边 = 0 − 32 + 128");
    let framing_max_y = max.y + north_overhang(&walls, max.y);
    assert_eq!(framing_max_y - max.y, 64.0, "北缘 2 格墙让出 64px");
    assert!(
        framing_max_y >= wall_top,
        "取景上界不得低于北墙顶：{framing_max_y} < {wall_top}"
    );
}

/// 被南邻立面整格盖住、不生成的墙格，不该把取景往外撑。
#[test]
fn north_overhang_ignores_covered_walls() {
    // (1,1) 是 2 格高南缘立面，(1,0) 被它整格盖住、不画。
    let asset = wall_asset(&[(1, 0, "rock"), (1, 1, "rock")]);
    let walls = plan_walls(&asset);
    assert!(walls[&(1, 0)].covered, "北格被南邻 2 格立面盖住");
    let (_, max) = map_bounds(&asset);
    assert_eq!(
        north_overhang(&walls, max.y),
        0.0,
        "(1,1) 立面顶边正好贴住地图北边界，被盖住的高格不算"
    );
}

/// 90×51 地图、玩家走到 `(14,5)`：夹取后的视口顶部贴住真实地图北边界，不露 void。
#[test]
fn big_map_north_edge_player_does_not_expose_void() {
    let mut asset = wall_asset(&[(14, 6, "rock")]);
    asset.size = [90, 51];
    let walls = plan_walls(&asset);
    let (min, max) = map_bounds(&asset);
    let framing = MapFraming {
        min: Vec2::new(min.x, min.y),
        max: Vec2::new(max.x, max.y + north_overhang(&walls, max.y)),
    };
    assert_eq!(framing.max.y, max.y, "中部岩石不撑大取景");
    assert_eq!(max.y, 32.0, "90×51 地图北边界 y = 32");

    let viewport = Vec2::new(1920.0, 1080.0);
    let focus = tile_to_world_in(TilePos::new(14, 5), Projection::Ortho);
    let center = clamp_camera_center(focus, framing.min, framing.max, viewport, 1.0);
    let viewport_top = center.y + viewport.y * 0.5;
    assert!(
        viewport_top <= max.y + 1e-3,
        "视口顶部越过地图北边界 {:.3}px",
        viewport_top - max.y
    );
    assert!(
        (viewport_top - max.y).abs() < 1e-3,
        "玩家靠近北缘时应贴边夹取，实际顶部 {viewport_top}，地图北边界 {}",
        max.y
    );
}

/// 淡出系统：只淡"挡在单位 body 前面"的墙，不碰阴影、不碰身后的墙。
#[test]
fn wall_fade_system_only_fades_walls_in_front_of_units() {
    use bevy::sprite::Anchor;

    let mut app = App::new();
    app.add_systems(Update, crate::walls_ortho::fade_occluding_walls);

    let placeholder = Entity::PLACEHOLDER;
    let body = |x: f32, z: f32, kind: UnitVisualKind| {
        (
            Transform::from_xyz(x, 0.0, z),
            Sprite {
                custom_size: Some(Vec2::new(48.0, 64.0)),
                ..default()
            },
            Anchor::BOTTOM_CENTER,
            UnitVisual {
                unit: placeholder,
                kind,
                level: UnitArtLevel::Hd,
            },
        )
    };
    app.world_mut().spawn(body(0.0, 0.2, UnitVisualKind::Body));
    // 阴影与 body 同格同 trait 但不是 Body：即便墙在它前面也不该淡。
    app.world_mut()
        .spawn(body(400.0, 0.2, UnitVisualKind::Shadow));

    let wall = |x: f32, z: f32| {
        (
            Transform::from_xyz(x, 0.0, z),
            Sprite {
                custom_size: Some(Vec2::new(64.0, 128.0)),
                ..default()
            },
            Anchor::BOTTOM_CENTER,
            OrthoWall,
        )
    };
    // 在单位前面（z 更大）且相交 → 淡出。
    let front = app.world_mut().spawn(wall(0.0, 0.5)).id();
    // 在单位身后（z 更小）即使相交也不淡。
    let behind = app.world_mut().spawn(wall(0.0, 0.1)).id();
    // 与任何单位都不相交 → 不淡。
    let far = app.world_mut().spawn(wall(800.0, 0.5)).id();
    // 只与阴影相交 → 不淡。
    let shadow_only = app.world_mut().spawn(wall(400.0, 0.5)).id();

    app.update();

    let alpha = |app: &App, entity: Entity| {
        app.world()
            .get::<Sprite>(entity)
            .expect("墙有 Sprite")
            .color
            .to_srgba()
            .alpha
    };
    assert_eq!(
        alpha(&app, front),
        OCCLUDED_WALL_ALPHA,
        "挡在单位前的墙应淡出"
    );
    assert_eq!(alpha(&app, behind), 1.0, "单位身后的墙保持不透明");
    assert_eq!(alpha(&app, far), 1.0, "没挡住任何东西的墙保持不透明");
    assert_eq!(
        alpha(&app, shadow_only),
        1.0,
        "阴影不触发遮挡淡出（只有 body 算）"
    );
}

// ---------------------------------------------------------------------------
// 相机跟随 + 夹取（YT-35）：大地图四角不露界外空区，小地图仍居中。
// ---------------------------------------------------------------------------

/// 90×51 格（5760×3264 世界像素）——与 `install_generated_scene` 的默认场地一致。
fn big_map_framing() -> MapFraming {
    MapFraming {
        min: Vec2::ZERO,
        max: Vec2::new(90.0 * 64.0, 51.0 * 64.0),
    }
}

#[test]
fn camera_clamps_to_all_four_corners_without_exposing_void() {
    let framing = big_map_framing();
    let size = framing.max - framing.min;
    let viewport = Vec2::new(1920.0, 1080.0);
    let half = viewport * 0.5;

    // 玩家走到四角外：相机中心被夹在「半视口」处，视口矩形恰好贴住地图边。
    let corners = [
        (Vec2::new(-9_000.0, -9_000.0), Vec2::new(half.x, half.y)),
        (
            Vec2::new(9_000.0, -9_000.0),
            Vec2::new(size.x - half.x, half.y),
        ),
        (
            Vec2::new(-9_000.0, 9_000.0),
            Vec2::new(half.x, size.y - half.y),
        ),
        (
            Vec2::new(9_000.0, 9_000.0),
            Vec2::new(size.x - half.x, size.y - half.y),
        ),
    ];
    for (index, (focus, expected)) in corners.into_iter().enumerate() {
        let expected = expected + framing.min;
        let center = clamp_camera_center(focus, framing.min, framing.max, viewport, 1.0);
        assert!(
            (center - expected).length() < 1e-3,
            "第 {index} 个角应夹到 {expected:?}，实际 {center:?}"
        );
        assert!(
            center.x - half.x >= framing.min.x - 1e-3 && center.x + half.x <= framing.max.x + 1e-3,
            "第 {index} 个角视口横向越界：{center:?}"
        );
        assert!(
            center.y - half.y >= framing.min.y - 1e-3 && center.y + half.y <= framing.max.y + 1e-3,
            "第 {index} 个角视口纵向越界：{center:?}"
        );
    }

    // 地图内部的跟随点不应被夹取（相机确实跟着玩家走）。
    let inside = Vec2::new(2_500.0, 1_600.0);
    let followed = clamp_camera_center(inside, framing.min, framing.max, viewport, 1.0);
    assert!((followed - inside).length() < 1e-3, "地图内部应直接跟随");
}

#[test]
fn camera_centers_axis_when_map_is_smaller_than_viewport() {
    // 24×16 手写图在 1920 视口下两轴都小于视口：维持整图居中（旧行为）。
    let min = Vec2::new(-768.0, -512.0);
    let max = Vec2::new(768.0, 512.0);
    let viewport = Vec2::new(1920.0, 1080.0);
    let center = clamp_camera_center(Vec2::new(700.0, -500.0), min, max, viewport, 1.0);
    assert!(center.length() < 1e-3, "小地图应整图居中，实际 {center:?}");

    // 混合轴：宽度小于视口、高度大于视口 → x 居中、y 跟随并夹到底边。
    let tall_min = Vec2::new(-768.0, -1_632.0);
    let tall_max = Vec2::new(768.0, 1_632.0);
    let mixed = clamp_camera_center(Vec2::new(700.0, 9_999.0), tall_min, tall_max, viewport, 1.0);
    assert!(mixed.x.abs() < 1e-3, "窄轴应居中，实际 {mixed:?}");
    assert!(
        (mixed.y - (tall_max.y - 540.0)).abs() < 1e-3,
        "高轴应夹在底边，实际 {mixed:?}"
    );
}

/// 插件冒烟（`app.update()` 两次）：跟随读插值位置写 `CameraBase`，
/// 震动在它之上加偏移，两者不互相覆盖。
#[test]
fn follow_camera_writes_base_and_shake_adds_on_top() {
    use std::time::Duration;

    use bevy::prelude::OrthographicProjection;
    use bevy::prelude::Projection as BevyProjection;
    use bevy::time::{TimePlugin, TimeUpdateStrategy};

    let mut app = App::new();
    app.add_plugins((TaskPoolPlugin::default(), TimePlugin));
    app.init_resource::<CameraBase>();
    app.insert_resource(big_map_framing());
    // FeedbackPlugin 的若干系统要读投影资源；与现有测试同样的最小装配。
    app.init_resource::<Projection>();
    app.init_resource::<Assets<Image>>();
    app.init_resource::<Assets<TextureAtlasLayout>>();
    app.init_resource::<VisualAssets>();
    app.add_message::<DamageApplied>();
    app.add_message::<combat_rules::combat::lethal_save::LethalSaved>();
    app.configure_sets(Update, (CameraSet::Follow, CameraSet::Apply).chain());
    app.add_plugins(crate::feedback::FeedbackPlugin);
    app.add_systems(Update, follow_player_camera.in_set(CameraSet::Follow));

    let player = app.world_mut().spawn(app_core::Player).id();
    app.world_mut().spawn((
        UnitVisual {
            unit: player,
            kind: UnitVisualKind::Body,
            level: UnitArtLevel::Procedural,
        },
        SmoothPos {
            current: Vec2::new(100.0, 200.0),
        },
    ));
    let camera = app
        .world_mut()
        .spawn((
            Camera2d,
            BevyProjection::Orthographic(OrthographicProjection {
                scale: 1.0,
                ..OrthographicProjection::default_2d()
            }),
        ))
        .id();

    app.update();
    // 测试无窗口，视口回退 1280×720 → 半视口 (640, 360)；玩家在左上角外。
    let base = app.world().resource::<CameraBase>().0;
    assert!(
        (base - Vec2::new(640.0, 360.0)).length() < 1e-3,
        "相机应夹在地图左上角内，实际 {base:?}"
    );

    // 插值位置变化后跟随应跟上（地图内部不夹取）。
    let moved = Vec2::new(2_000.0, 1_500.0);
    {
        let world = app.world_mut();
        let mut visuals = world.query::<(&UnitVisual, &mut SmoothPos)>();
        let (_, mut smooth) = visuals
            .iter_mut(world)
            .find(|(visual, _)| visual.unit == player)
            .expect("玩家应有身体表现实体");
        smooth.current = moved;
    }
    app.update();
    let followed = app.world().resource::<CameraBase>().0;
    assert!(
        (followed - moved).length() < 1e-3,
        "地图内部应跟随插值位置，实际 {followed:?}"
    );

    // 加一次震动：基准中心不变，相机 = 基准 + 震动偏移。
    app.world_mut()
        .resource_mut::<crate::feedback::ScreenShake>()
        .add(1.0);
    app.insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_secs_f32(
        0.016,
    )));
    app.update();
    let base_after = app.world().resource::<CameraBase>().0;
    assert_eq!(base_after, moved, "震动不应改写跟随基准");
    let shake = *app.world().resource::<crate::feedback::ScreenShake>();
    let offset = crate::feedback::shake_offset(shake.clock, shake.strength);
    assert!(offset.length() > 0.0, "震动应产生非零偏移");
    let actual = app
        .world()
        .get::<Transform>(camera)
        .expect("相机有 Transform")
        .translation;
    let actual = Vec2::new(actual.x, actual.y);
    assert!(
        (actual - (base_after + offset)).length() < 1e-3,
        "相机应是基准 + 震动偏移：{:?} vs {:?}",
        actual,
        base_after + offset
    );
}
