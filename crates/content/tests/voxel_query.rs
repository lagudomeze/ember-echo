//! 体素领域集成测试。
//!
//! 覆盖四块：
//! 1. 无头 App + `AssetPlugin { file_path: <仓库根 data 绝对路径> }` 加载两个**真实数据文件**
//!    `data/voxel/{forest_floor,forest_wall_volume}.voxel.scn.json` 并断言解析后的字段；
//! 2. 手工构造 `VoxelWorld`（直接 `install` 一份内联测试资产）测
//!    `line_of_sight`（被墙挡/不挡、起点终点不参与）、`cover_at`、`voxel_at`、`damage_voxel`；
//! 3. `install` 幂等 + `clear` 清空；
//! 4. `VoxelSource` → 系统一次性装入 `VoxelWorld`，以及 `VoxelDamageRequest` →
//!    `VoxelDamaged`/`VoxelDestroyed` 观测消息。
//!
//! 所有等待都是**限时 10s 的 `app.update()` 循环**，没有死循环、没有固定 sleep 断言。
//!
//! 运行：`cargo test --offline -p content --test voxel_query`

use std::path::Path;
use std::time::{Duration, Instant};

use bevy::app::TaskPoolPlugin;
use bevy::asset::AssetApp;
use bevy::asset::{AssetPlugin, AssetServer, Assets};
use bevy::prelude::*;
use content::voxel::loader::{VoxelAsset, VoxelLoader, VoxelMaterialClass, VoxelShape};
use content::voxel::query::VoxelWorld;
use content::voxel::systems::{
    VoxelDamageRequest, VoxelDamaged, VoxelDestroyed, VoxelSource, register_voxel_systems,
};
use prototype::spatial::TilePos;

// =============================================================================
// 0. 测试基础设施
// =============================================================================

/// 仓库根 `data/` 的绝对路径（`crates/content` 往上两级）。
///
/// `FileAssetReader::new` 做 `get_base_path().join(file_path)`，`join` 遇到绝对路径会整体替换，
/// 所以这里给绝对路径即可（bsn-probe §4.3）。
fn data_dir() -> String {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("data")
        .to_string_lossy()
        .into_owned()
}

/// 带超时的 `app.update()` 循环（上限 10s，约几千帧）：资产加载是异步的，测试必须
/// "推进到条件成立"，而不是死等或固定 sleep。
fn drive(app: &mut App, what: &str, mut done: impl FnMut(&App) -> bool) {
    const TIMEOUT: Duration = Duration::from_secs(10);
    let start = Instant::now();
    loop {
        app.update();
        if done(app) {
            return;
        }
        assert!(start.elapsed() < TIMEOUT, "等待超时（{TIMEOUT:?}）：{what}");
        // 让 IoTaskPool 的读盘线程有机会推进。
        std::thread::sleep(Duration::from_millis(2));
    }
}

/// 无头 App：`TaskPoolPlugin`（异步 IO / 任务池）+ `AssetPlugin`（资产根 = 仓库根 data/），
/// 注册体素 loader + 体素运行时资源/消息/系统。不需要 `ScenePlugin`（体素是数据型领域）。
fn voxel_app() -> App {
    build_voxel_app(|_| {})
}

/// 允许调用方在 `finish()` 之前补测试专用系统/资源。
fn build_voxel_app(extra: impl FnOnce(&mut App)) -> App {
    let mut app = App::new();
    app.add_plugins((
        TaskPoolPlugin::default(),
        AssetPlugin {
            file_path: data_dir(),
            ..default()
        },
    ));
    app.init_asset::<VoxelAsset>()
        .register_asset_loader(VoxelLoader);
    register_voxel_systems(&mut app);
    extra(&mut app);
    app.finish();
    app.cleanup();
    app
}

// =============================================================================
// 1. 真实数据文件：加载 + 字段断言
// =============================================================================

#[test]
fn loads_real_voxel_assets_from_repo_data() {
    let mut app = voxel_app();
    let asset_server = app.world().resource::<AssetServer>().clone();

    let floor_handle: Handle<VoxelAsset> = asset_server.load("voxel/forest_floor.voxel.scn.json");
    let wall_handle: Handle<VoxelAsset> =
        asset_server.load("voxel/forest_wall_volume.voxel.scn.json");

    drive(&mut app, "两个真实体素资产加载完成", |app| {
        let assets = app.world().resource::<Assets<VoxelAsset>>();
        assets.get(&floor_handle).is_some() && assets.get(&wall_handle).is_some()
    });

    let assets = app.world().resource::<Assets<VoxelAsset>>();
    let floor = assets.get(&floor_handle).expect("forest_floor 应已加载");
    assert_eq!(floor.id, "forest_floor");
    assert_eq!(floor.shape, VoxelShape::Chunk);
    assert_eq!(floor.origin, [0, 0]);
    assert_eq!(floor.size, [8, 8]);
    assert_eq!(floor.cells.len(), 64, "8×8 chunk 应有 64 个显式格子");
    assert!(floor.volumes.is_empty(), "forest_floor 的墙体在 cells 里");

    // 7 种材质：内容清单 §7.1 的森林层材质表（至少 6 种）。
    for name in [
        "dirt",
        "grass",
        "dry_grass",
        "wood",
        "stone",
        "metal",
        "water",
    ] {
        assert!(
            floor.materials.contains_key(name),
            "forest_floor 缺少材质 {name}"
        );
    }
    assert_eq!(floor.materials["dirt"].class, VoxelMaterialClass::Passable);
    assert_eq!(
        floor.materials["grass"].color, "#5F8F3E",
        "调色板颜色按内容清单 §7.1"
    );
    assert!(!floor.materials["grass"].occluder);
    assert_eq!(floor.materials["grass"].structure_hp, 10);

    let wall_material = &floor.materials["wood"];
    assert_eq!(wall_material.class, VoxelMaterialClass::Solid);
    assert!(wall_material.occluder, "木墙必须挡视线");
    assert_eq!(wall_material.cover, 0.5, "半掩体 = 0.5");
    assert_eq!(wall_material.structure_hp, 30);

    assert!(
        floor.materials["stone"].occluder,
        "石头必须挡视线（含 1 堵墙 occluder）"
    );
    assert_eq!(floor.materials["stone"].cover, 1.0, "全掩体 = 1.0");
    assert_eq!(floor.materials["stone"].structure_hp, 90);

    let water = &floor.materials["water"];
    assert_eq!(water.class, VoxelMaterialClass::Liquid);
    assert_eq!(water.structure_hp, 0, "水不可破坏");
    // 每个 cell 都引用了已定义材质（loader 校验也覆盖，这里做数据自检）。
    for cell in &floor.cells {
        assert!(
            floor.materials.contains_key(&cell.material),
            "cell {:?} 引用了未知材质 {}",
            cell.pos,
            cell.material
        );
    }

    let wall = assets
        .get(&wall_handle)
        .expect("forest_wall_volume 应已加载");
    assert_eq!(wall.id, "forest_wall_volume");
    assert_eq!(wall.shape, VoxelShape::Volume);
    assert_eq!(wall.origin, [10, 0]);
    assert_eq!(wall.size, [1, 4]);
    assert!(wall.cells.is_empty());
    assert_eq!(wall.volumes.len(), 1);
    let volume = &wall.volumes[0];
    assert_eq!(volume.origin, [0, 0]);
    assert_eq!(volume.size, [1, 4]);
    assert_eq!(volume.material, "wood_wall");
    assert_eq!(
        volume.destructible.map(|destructible| destructible.hp),
        Some(60),
        "wall volume 必须是可破坏 hp=60"
    );
    let wood_wall = &wall.materials["wood_wall"];
    assert_eq!(wood_wall.class, VoxelMaterialClass::Solid);
    assert!(wood_wall.occluder);
    assert_eq!(wood_wall.cover, 0.5);
}

// =============================================================================
// 2. 手工构造 VoxelWorld：LOS / cover / voxel / 破坏
// =============================================================================

/// 内联测试资产：8×8 chunk，`cells` 是稀疏的，外加一个 2×2 volume（覆盖血量 20）。
///
/// 布局（世界坐标）：
/// - 墙：`(4,0)`/`(4,1)` + volume 覆盖 `(1,4)..=(2,5)`，occluder，hp 30（volume 覆盖成 20）；
/// - 半掩体 crate：`(2,2)`，class=cover，cover 0.5，不挡视线；
/// - 水：`(6,6)`，class=liquid，不可破坏；
/// - 地面：`(0,0)`，class=passable。
///
/// 注意用 `r##"…"##`：内容里含 `"#RRGGBB` 颜色字面量，`r#"…"#` 会被 `"#` 提前截断。
const TEST_WORLD_JSON: &str = r##"
{
  "id": "test_room",
  "shape": "chunk",
  "origin": [0, 0],
  "size": [8, 8],
  "materials": {
    "floor": { "class": "passable", "color": "#5F8F3E", "occluder": false, "cover": 0.0, "structure_hp": 10 },
    "wall": { "class": "solid", "color": "#8A8A86", "occluder": true, "cover": 1.0, "structure_hp": 30 },
    "crate": { "class": "cover", "color": "#A8892F", "occluder": false, "cover": 0.5, "structure_hp": 10 },
    "water": { "class": "liquid", "color": "#2F6F9F", "occluder": false, "cover": 0.0, "structure_hp": 0 }
  },
  "cells": [
    { "pos": [0, 0], "material": "floor" },
    { "pos": [4, 0], "material": "wall" },
    { "pos": [4, 1], "material": "wall" },
    { "pos": [2, 2], "material": "crate" },
    { "pos": [6, 6], "material": "water" }
  ],
  "volumes": [
    { "origin": [1, 4], "size": [2, 2], "material": "wall", "destructible": { "hp": 20 } }
  ]
}
"##;

fn hand_built_asset() -> VoxelAsset {
    serde_json::from_str(TEST_WORLD_JSON).expect("测试体素 JSON 必须能按契约 schema 解析")
}

/// 5 个 cell + 2×2 volume = 9 个格子。
fn hand_built_world() -> VoxelWorld {
    let mut world = VoxelWorld::new();
    assert_eq!(
        world.install(&hand_built_asset()),
        9,
        "5 个 cell + 2×2 volume"
    );
    world
}

#[test]
fn line_of_sight_cover_and_voxel_queries() {
    let mut world = hand_built_world();
    assert_eq!(world.len(), 9);

    // --- voxel_at：实体/掩体/液体/地面/空格 ---
    let wall = world.voxel_at(TilePos::new(4, 0)).expect("墙应存在");
    assert_eq!(
        wall,
        content::voxel::VoxelCollider {
            solid: true,
            occluder: true,
            cover: 1.0,
        }
    );
    let crate_cell = world.voxel_at(TilePos::new(2, 2)).expect("半掩体应存在");
    assert!(!crate_cell.solid, "class=cover 不是实体整格");
    assert!(!crate_cell.occluder);
    assert_eq!(crate_cell.cover, 0.5);
    let water = world.voxel_at(TilePos::new(6, 6)).expect("水应存在");
    assert!(!water.solid, "class=liquid 不是实体整格");
    assert!(!water.occluder);
    let ground = world.voxel_at(TilePos::new(0, 0)).expect("地面应存在");
    assert!(!ground.solid, "class=passable 不是实体整格");
    assert_eq!(world.voxel_at(TilePos::new(7, 7)), None, "空格 = None");

    // --- cover_at：半掩体 0.5 / 墙 1.0 / 空格 0.0 ---
    assert_eq!(world.cover_at(TilePos::new(2, 2)), 0.5);
    assert_eq!(world.cover_at(TilePos::new(4, 0)), 1.0);
    assert_eq!(world.cover_at(TilePos::new(7, 7)), 0.0);

    // --- line_of_sight ---
    // 中间有墙：挡住。
    assert!(!world.line_of_sight(TilePos::new(0, 0), TilePos::new(7, 0)));
    // 起点/终点不参与遮挡：终点就是那面墙，仍然"看得见"；起点是墙也不挡自己。
    assert!(world.line_of_sight(TilePos::new(0, 0), TilePos::new(4, 0)));
    assert!(world.line_of_sight(TilePos::new(4, 0), TilePos::new(0, 0)));
    // 同一行没有墙的另一侧：通视。
    assert!(world.line_of_sight(TilePos::new(0, 6), TilePos::new(7, 6)));
    // 半掩体 crate 不 occlude：对角线从它旁边/上面过，不挡。
    assert!(world.line_of_sight(TilePos::new(0, 0), TilePos::new(7, 7)));
    // volume 填出来的墙（1,4..2,5）会挡。
    assert!(!world.line_of_sight(TilePos::new(0, 4), TilePos::new(7, 4)));

    // --- damage_voxel：分次扣血，归零破坏 ---
    // volume 的 destructible.hp=20 覆盖了材质的 30。
    assert!(!world.damage_voxel(TilePos::new(1, 4), 10), "还活着");
    assert_eq!(
        world.cell(TilePos::new(1, 4)).unwrap().structure_hp,
        10,
        "volume 覆盖后的结构值应为 20，扣 10 剩 10"
    );
    // 空格/未知位置不会被打碎。
    assert!(!world.damage_voxel(TilePos::new(7, 7), 999));
    // 不可破坏材质（水 hp=0）不响应。
    assert!(!world.damage_voxel(TilePos::new(6, 6), 999));
    assert!(world.voxel_at(TilePos::new(6, 6)).is_some());

    assert!(world.damage_voxel(TilePos::new(1, 4), 10), "扣满 20 应破坏");
    assert_eq!(world.cell(TilePos::new(1, 4)).unwrap().structure_hp, 0);
    assert!(world.cell(TilePos::new(1, 4)).unwrap().destroyed);
    assert_eq!(
        world.voxel_at(TilePos::new(1, 4)),
        None,
        "破坏后查询视为空气"
    );
    assert_eq!(world.cover_at(TilePos::new(1, 4)), 0.0);
    // volume 的另一格 (2,4) 还是墙，仍挡视线；把 y=0 那面墙也打掉后整行通视。
    assert!(!world.line_of_sight(TilePos::new(0, 4), TilePos::new(7, 4)));
    assert!(world.damage_voxel(TilePos::new(4, 0), 30), "墙 hp=30");
    assert!(
        world.line_of_sight(TilePos::new(0, 0), TilePos::new(7, 0)),
        "墙破坏后视线打开"
    );
    // 破坏不移除格子（保留 destroyed 标记）。
    assert_eq!(world.len(), 9);
}

// =============================================================================
// 3. install 幂等 / clear
// =============================================================================

#[test]
fn install_is_idempotent_and_clear_empties_world() {
    let asset = hand_built_asset();

    let mut world = VoxelWorld::new();
    assert_eq!(world.install(&asset), 9);
    assert_eq!(world.len(), 9);
    let cover_before = world.cover_at(TilePos::new(2, 2));
    let collider_before = world.voxel_at(TilePos::new(4, 0));

    // 同一资产重复 install：坐标/值完全一致，len 不翻倍。
    assert_eq!(world.install(&asset), 9);
    assert_eq!(world.len(), 9);
    assert_eq!(world.cover_at(TilePos::new(2, 2)), cover_before);
    assert_eq!(world.voxel_at(TilePos::new(4, 0)), collider_before);

    // 破坏后 len 不变（destroyed 标记，不删表项），clear 才真正清空。
    assert!(world.damage_voxel(TilePos::new(4, 0), 30));
    assert_eq!(world.len(), 9);
    world.clear();
    assert!(world.is_empty());
    assert_eq!(world.len(), 0);
    assert_eq!(world.voxel_at(TilePos::new(4, 0)), None);
    assert_eq!(world.cover_at(TilePos::new(2, 2)), 0.0);
    assert!(
        world.line_of_sight(TilePos::new(0, 0), TilePos::new(7, 0)),
        "空世界无所遮挡"
    );

    // 清空后可重新装载。
    assert_eq!(world.install(&asset), 9);
    assert_eq!(world.len(), 9);
    assert!(world.voxel_at(TilePos::new(4, 0)).unwrap().occluder);
}

// =============================================================================
// 4. VoxelSource 系统装载 + 体素受击/破坏消息
// =============================================================================

#[derive(Resource, Default)]
struct VoxelLog {
    damaged: Vec<VoxelDamaged>,
    destroyed: Vec<VoxelDestroyed>,
}

fn collect_voxel_messages(
    mut damaged: MessageReader<VoxelDamaged>,
    mut destroyed: MessageReader<VoxelDestroyed>,
    mut log: ResMut<VoxelLog>,
) {
    log.damaged.extend(damaged.read().copied());
    log.destroyed.extend(destroyed.read().copied());
}

#[test]
fn voxel_source_system_installs_real_data_and_damage_messages_flow() {
    let mut app = build_voxel_app(|app| {
        app.init_resource::<VoxelLog>()
            .add_systems(Update, collect_voxel_messages);
    });
    let asset_server = app.world().resource::<AssetServer>().clone();

    // --- VoxelSource → VoxelWorld：真实数据一次性装载 ---
    let floor_handle: Handle<VoxelAsset> = asset_server.load("voxel/forest_floor.voxel.scn.json");
    let wall_handle: Handle<VoxelAsset> =
        asset_server.load("voxel/forest_wall_volume.voxel.scn.json");
    app.world_mut().resource_mut::<VoxelSource>().handles = vec![floor_handle, wall_handle];

    drive(&mut app, "VoxelSource 一次性装入 VoxelWorld", |app| {
        app.world().resource::<VoxelWorld>().len() == 64 + 4
    });
    assert!(
        app.world().resource::<VoxelSource>().handles.is_empty(),
        "装载完成后必须清空 VoxelSource（one-shot，不会重复 install）"
    );

    {
        let world = app.world().resource::<VoxelWorld>();
        assert_eq!(world.len(), 68);
        // 真实数据：x=5 是墙体（wood/stone/metal），y=7 留了开口。
        assert!(
            !world.line_of_sight(TilePos::new(0, 3), TilePos::new(7, 3)),
            "森林层 x=5 的墙应挡住视线"
        );
        assert!(
            world.line_of_sight(TilePos::new(0, 7), TilePos::new(7, 7)),
            "y=7 的开口应通视"
        );
        assert_eq!(
            world.cover_at(TilePos::new(5, 2)),
            1.0,
            "x=5,y=2 是石头全掩体"
        );
        let volume_wall = world
            .voxel_at(TilePos::new(10, 0))
            .expect("wall volume 的 (10,0) 应已装入");
        assert!(volume_wall.solid && volume_wall.occluder);
        assert_eq!(volume_wall.cover, 0.5);
        assert_eq!(world.cell(TilePos::new(10, 0)).unwrap().structure_hp, 60);
    }

    // --- VoxelDamageRequest：打碎 hp=60 的墙 volume ---
    let _ = app.world_mut().write_message(VoxelDamageRequest {
        pos: TilePos::new(10, 0),
        amount: 60,
    });
    drive(&mut app, "体素破坏消息", |app| {
        app.world().resource::<VoxelLog>().destroyed.len() == 1
    });
    {
        let log = app.world().resource::<VoxelLog>();
        assert_eq!(
            log.damaged,
            vec![VoxelDamaged {
                pos: TilePos::new(10, 0),
                amount: 60,
                remaining_hp: 0,
            }]
        );
        assert_eq!(
            log.destroyed,
            vec![VoxelDestroyed {
                pos: TilePos::new(10, 0),
            }]
        );
        let world = app.world().resource::<VoxelWorld>();
        assert_eq!(world.voxel_at(TilePos::new(10, 0)), None);
    }

    // 已破坏的格子再请求：忽略，不重复发消息。
    let _ = app.world_mut().write_message(VoxelDamageRequest {
        pos: TilePos::new(10, 0),
        amount: 10,
    });
    for _ in 0..5 {
        app.update();
    }
    let log = app.world().resource::<VoxelLog>();
    assert_eq!(log.damaged.len(), 1, "已破坏/空格不应再发 VoxelDamaged");
    assert_eq!(log.destroyed.len(), 1);
}
