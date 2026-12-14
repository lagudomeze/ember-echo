//! 体素地图 → 正交方格图块的渲染入口。
//!
//! 负责什么：体素资产就绪后交给 `terrain_ortho` 生成地面/墙/树/岩石 sprite，
//! 重算地图包围盒并取景，设置主题色罩与背景色。
//! 不负责什么：不写玩法状态；换幕/重开的触发由装配层放进 `VoxelSource`。
//!
//! P6 起只保留正交路径：等距 `iso_terrain` 渲染分支已删除，`--projection iso`
//! 仅作调试开关，不再保证画面正确。

use std::collections::HashMap;

use bevy::prelude::*;

use content_asset::voxel_path;
use content_data::loaders::scenario_loader::{ScenarioAsset, scenario_path};
use voxel::loader::VoxelAsset;
use voxel::systems::VoxelSource;

use app_visuals::{FALLBACK_GRAY, VisualAssets};

use crate::camera::{CameraBase, MapFraming, UNDERLAY_Z};
use crate::terrain_ortho;

/// 地形渲染状态：当前体素资产 + 是否需要重建。
#[derive(Resource, Default)]
pub(super) struct TerrainState {
    /// 场景配置句柄（没有装配层时的兜底加载）。
    scenario: Option<Handle<ScenarioAsset>>,
    /// 当前体素资产；换幕/重开时会换成新 handle。
    handle: Option<Handle<VoxelAsset>>,
    /// 已经渲染过至少一次。
    rendered: bool,
    /// handle 变了，需要清掉旧地形并重建。
    rebuild: bool,
}

/// 地形实体标记：换幕/重建时按标记整体清理。
#[derive(Component)]
pub(super) struct TerrainEntity;

/// 记录最近一次成功 install 的体素 handle（`VoxelSource::installed`）。
///
/// `VoxelSource.handles` 是 one-shot 队列，install 后会被清空；表现层改读
/// `installed`，避免依赖系统注册顺序。
pub(super) fn capture_terrain_handle(
    voxel_source: Option<Res<VoxelSource>>,
    mut state: ResMut<TerrainState>,
) {
    let Some(source) = voxel_source else {
        return;
    };
    let Some(handle) = source.installed.last() else {
        return;
    };
    if state.handle.as_ref() != Some(handle) {
        state.handle = Some(handle.clone());
        state.rebuild = true;
    }
}

/// 体素资产加载完成后，把地图画成正交图块（换幕/重开时重建）。
#[expect(
    clippy::too_many_arguments,
    reason = "地形渲染一次性要读资产/图像/相机，参数显式展开便于核对初始化顺序"
)]
pub(super) fn render_terrain(
    mut commands: Commands,
    asset_server: Res<AssetServer>,
    mut images: ResMut<Assets<Image>>,
    voxel_assets: Res<Assets<VoxelAsset>>,
    voxel_source: Option<Res<VoxelSource>>,
    mut visuals: ResMut<VisualAssets>,
    mut state: ResMut<TerrainState>,
    choice: Res<app_core::MapChoice>,
    scenarios: Res<Assets<ScenarioAsset>>,
    mut cameras: Query<(&mut Transform, &mut Projection, &Camera), With<Camera2d>>,
    mut camera_base: ResMut<CameraBase>,
    mut framing: ResMut<MapFraming>,
    terrain_entities: Query<Entity, With<TerrainEntity>>,
    mut clear: ResMut<ClearColor>,
) {
    if state.rendered && !state.rebuild {
        return;
    }
    // 0) 装配层（app-sim）已经把本局体素 handle 放进 `VoxelSource`：数据场景与程序化
    //    场景都走这条；直接用，避免渲染层自己再猜路径（程序化地图没有文件）。
    if state.handle.is_none()
        && let Some(source) = voxel_source.as_deref()
        && let Some(handle) = source.handles.last().or_else(|| source.installed.last())
    {
        state.handle = Some(handle.clone());
    }
    // 1) 兜底（没有装配层，例如渲染 smoke 测试）：按场景配置加载体素地图。
    //    程序化地图没有数据场景文件，等装配层放进 `installed` 即可，不要尝试 load 不存在的路径。
    if state.handle.is_none() {
        if choice.id() == "gen" || choice.id().starts_with("gen:") {
            return;
        }
        let scenario_handle = match &state.scenario {
            Some(handle) => handle.clone(),
            None => {
                let handle: Handle<ScenarioAsset> = asset_server.load(scenario_path(choice.id()));
                state.scenario = Some(handle.clone());
                handle
            }
        };
        let Some(scenario) = scenarios.get(&scenario_handle) else {
            return;
        };
        let handle = asset_server.load::<VoxelAsset>(voxel_path(&scenario.voxel));
        state.handle = Some(handle);
        state.rebuild = true;
    }

    let Some(handle) = state.handle.clone() else {
        return;
    };
    let Some(asset) = voxel_assets.get(&handle) else {
        // 资产还没加载完 / 加载失败：下一帧再试，不 panic。
        return;
    };

    // 清掉上一张地图的地形实体。
    for entity in &terrain_entities {
        commands.entity(entity).despawn();
    }

    let (ground_tiles, decorations, facades, tops) = terrain_ortho::render_terrain_ortho(
        &mut commands,
        &mut images,
        asset,
        &mut visuals,
        &mut cameras,
        &mut camera_base,
        &mut framing,
        &mut clear,
    );
    state.rendered = true;
    state.rebuild = false;
    info!(
        "render: 正交地形已渲染（{ground_tiles} 地面格 + {decorations} 装饰格 + {facades} 立面墙 + {tops} 顶面块，scale 1.00）"
    );
}

/// 主题色罩 + 背景色（正交地面与主题色共用同一套颜色规则）。
///
/// 色罩固定在地面之上、岩石/单位之下，不遮挡玩法信息；返回背景色供调用方
/// 写入 `ClearColor`。
pub(super) fn apply_theme(
    commands: &mut Commands,
    asset: &VoxelAsset,
    center: Vec2,
    size: Vec2,
) -> Color {
    let accent = dominant_material_color(asset).to_srgba();
    commands.spawn((
        Sprite::from_color(
            Color::srgba(accent.red, accent.green, accent.blue, 0.18),
            size,
        ),
        Transform::from_xyz(center.x, center.y, UNDERLAY_Z + 0.4),
        TerrainEntity,
        Name::new("terrain_theme_overlay"),
    ));
    lighten(dominant_material_color(asset), 0.45)
}

/// 出现次数最多的材质颜色（背景色用；没有材质时给灰）。
pub(super) fn dominant_material_color(asset: &VoxelAsset) -> Color {
    let mut counts: HashMap<&str, usize> = HashMap::new();
    for cell in &asset.cells {
        *counts.entry(cell.material.as_str()).or_default() += 1;
    }
    for volume in &asset.volumes {
        *counts.entry(volume.material.as_str()).or_default() +=
            (volume.size[0] * volume.size[1]) as usize;
    }
    counts
        .into_iter()
        .max_by_key(|(_, count)| *count)
        .map_or(FALLBACK_GRAY, |(name, _)| material_color(asset, name))
}

/// 主题 tint：材质色混白，既保留图块纹理又染上主题色相。
pub(super) fn theme_tint(asset: &VoxelAsset, name: &str) -> Color {
    material_color(asset, name).mix(&Color::WHITE, 0.10)
}
/// 取材质的调色板颜色（未知材质给灰）。
pub(super) fn material_color(asset: &VoxelAsset, name: &str) -> Color {
    asset.materials.get(name).map_or(FALLBACK_GRAY, |material| {
        app_visuals::hex_color(&material.color)
    })
}

/// sRGB 明度缩放（背景色/通用提亮）。
pub(super) fn lighten(color: Color, factor: f32) -> Color {
    let srgb = color.to_srgba();
    Color::srgba(
        (srgb.red * factor).clamp(0.0, 1.0),
        (srgb.green * factor).clamp(0.0, 1.0),
        (srgb.blue * factor).clamp(0.0, 1.0),
        srgb.alpha,
    )
}
