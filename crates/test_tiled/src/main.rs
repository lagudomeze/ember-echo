//! Tiled 等距地图加载示例。
//!
//! 管线分两段，本 crate 的资产都在 `assets/tiled/` 下：
//!
//! 1. 编辑期（Tiled 1.12）：在 `maps/demo_concept.tmx` 的 `Concept` 层用 4 种概念图块
//!    画地形，`Map > AutoMap` 按 `rules/rules.txt` 自动生成 `Ground`/`Props` 层，
//!    另存为 `maps/demo.tmx`。
//! 2. 运行期（本文件）：用 `bevy_ecs_tiled` 直接加载 `maps/demo.tmx`。
//!
//! 规则怎么来的见 `tools/tiled_pipeline.py` 与 `docs/design/Tiled等距地图流程-v1.md`。
//!
//! 本文件不负责：地图规则求值、运行时程序化生成。

use bevy::{prelude::*, window::WindowResolution};
use bevy_ecs_tiled::prelude::*;

fn main() {
    App::new()
        .add_plugins(
            DefaultPlugins
                .set(WindowPlugin {
                    primary_window: Some(Window {
                        title: "Ember Echo · Tiled 等距地图".into(),
                        resolution: WindowResolution::new(1280, 720),
                        ..default()
                    }),
                    ..default()
                })
                // 像素画必须最近邻采样
                .set(ImagePlugin::default_nearest()),
        )
        .add_plugins(TiledPlugin::default())
        .add_systems(Startup, setup)
        .run();
}

fn setup(mut commands: Commands, asset_server: Res<AssetServer>) {
    commands.spawn((
        Camera2d,
        Projection::Orthographic(OrthographicProjection {
            scale: 0.5, // 等距 32x16 格子偏小，放大 2 倍看
            ..OrthographicProjection::default_2d()
        }),
    ));

    commands.spawn((
        TiledMap(asset_server.load("tiled/maps/demo.tmx")),
        TilemapAnchor::Center,
    ));
}
