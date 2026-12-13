//! 路径预览：只读 `PathPreview`，变化时整批铺菱形点；不可达目标在光标格画红叉。
//!
//! 只负责表现：不判定可走、不改玩法状态；路径由 `app-sim` 的 `update_path_preview` 算。
//! `tiles` 既可能是光标预览，也可能是执行中的剩余路径——两种情况都只是"要画的白点"，
//! 每走一格白点少一个，整批重建即可。
//! z 取 `DANGER_Z + 0.5`：在危险格之上、单位之下。

use bevy::prelude::*;

use app_core::PathPreview;
use app_visuals::VisualAssets;
use spatial::TilePos;

use crate::danger::DANGER_Z;
use crate::ground_shape_image;
use app_core::{Projection, tile_screen_step, tile_to_world_in, tile_world_size};

/// 路径点尺寸占一格的比例（等距是菱形高，正交是正方形边长）。
const PATH_DOT_SCALE: f32 = 0.35;
/// 路径点透明度：半透明白，压在单位/树上也不刺眼。
const PATH_DOT_ALPHA: f32 = 0.6;
/// 路径点 z：危险格之上、单位之下。
const PATH_DOT_Z: f32 = DANGER_Z + 0.5;
/// 不可达红叉边长（格比例）：比单个路径点大，读作"这格不行"。
const PATH_INVALID_SCALE: f32 = 0.5;
/// 红叉 z：比白点略高，两者万一同格时红叉在上（正常逻辑互斥，留作保险）。
const PATH_INVALID_Z: f32 = PATH_DOT_Z + 0.01;

/// 一个路径预览点（纯表现实体，`PathPreview.tiles` 变化时整批重建）。
#[derive(Component, Debug, Clone, Copy)]
pub struct PathPreviewDot;

/// 不可达目标的红叉（纯表现实体，`PathPreview.target` 变化时重建）。
#[derive(Component, Debug, Clone, Copy)]
pub struct PathTargetInvalid;

/// 每帧对比 `PathPreview`：路径变了就回收旧点、按新路径铺点；
/// `target` 变了就同步红叉（只在不可达时存在）。
pub fn sync_path_preview(
    mut commands: Commands,
    preview: Res<PathPreview>,
    visuals: Res<VisualAssets>,
    projection: Res<Projection>,
    mut last: Local<Vec<TilePos>>,
    mut last_invalid: Local<Option<TilePos>>,
    dots: Query<Entity, With<PathPreviewDot>>,
    invalid: Query<Entity, With<PathTargetInvalid>>,
) {
    if last.as_slice() != preview.tiles.as_slice() {
        for entity in &dots {
            commands.entity(entity).despawn();
        }
        // 白点按投影取形状：等距菱形（宽=2×高）/ 正交正方形，比例一致。
        let dot_size = tile_world_size(*projection) * PATH_DOT_SCALE;
        for &pos in &preview.tiles {
            let world = tile_to_world_in(pos, *projection);
            commands.spawn((
                PathPreviewDot,
                Sprite {
                    image: ground_shape_image(&visuals, *projection),
                    color: Color::srgba(1.0, 1.0, 1.0, PATH_DOT_ALPHA),
                    custom_size: Some(dot_size),
                    ..default()
                },
                Transform::from_xyz(world.x, world.y, PATH_DOT_Z),
                Name::new("path_preview_dot"),
            ));
        }
        last.clone_from(&preview.tiles);
    }

    // 有路径时目标格已经有白点，再叠红叉会自相矛盾；只有"有光标却没路"才画叉。
    let invalid_target = if preview.reachable {
        None
    } else {
        preview.target
    };
    if *last_invalid != invalid_target {
        for entity in &invalid {
            commands.entity(entity).despawn();
        }
        if let Some(pos) = invalid_target {
            let world = tile_to_world_in(pos, *projection);
            commands.spawn((
                PathTargetInvalid,
                Sprite {
                    image: visuals.cross.clone(),
                    color: Color::WHITE,
                    custom_size: Some(Vec2::splat(
                        tile_screen_step(*projection) * PATH_INVALID_SCALE,
                    )),
                    ..default()
                },
                Transform::from_xyz(world.x, world.y, PATH_INVALID_Z),
                Name::new("path_target_invalid"),
            ));
        }
        *last_invalid = invalid_target;
    }
}

#[cfg(test)]
mod tests {
    use app_core::PathPreview;
    use app_visuals::VisualAssets;
    use bevy::prelude::*;
    use spatial::TilePos;

    use super::{PathPreviewDot, PathTargetInvalid, sync_path_preview};
    use crate::tile_to_world;

    fn test_app(tiles: Vec<TilePos>) -> App {
        let mut app = App::new();
        app.init_resource::<VisualAssets>()
            .init_resource::<app_core::Projection>()
            .insert_resource(PathPreview { tiles, ..default() })
            .add_systems(Update, sync_path_preview);
        app
    }

    fn dot_count(app: &mut App) -> usize {
        let world = app.world_mut();
        let mut dots = world.query::<&PathPreviewDot>();
        dots.iter(world).count()
    }

    /// 红叉数量与位置（`(实体数, 所有 Transform 的 xy)`）。
    fn invalid_markers(app: &mut App) -> Vec<Vec2> {
        let world = app.world_mut();
        let mut markers = world.query::<(&PathTargetInvalid, &Transform)>();
        markers
            .iter(world)
            .map(|(_, transform)| transform.translation.truncate())
            .collect()
    }

    #[test]
    fn tiles_spawn_one_dot_each_and_empty_resource_removes_them() {
        let mut app = test_app(vec![TilePos::new(1, 2), TilePos::new(2, 2)]);
        app.update();
        assert_eq!(dot_count(&mut app), 2, "两格路径应生成两个点");

        app.world_mut().resource_mut::<PathPreview>().tiles.clear();
        app.update();
        assert_eq!(dot_count(&mut app), 0, "资源清空后点应全部回收");
    }

    #[test]
    fn invalid_target_spawns_one_marker_at_cursor() {
        let target = TilePos::new(3, -1);
        let mut app = test_app(Vec::new());
        {
            let mut preview = app.world_mut().resource_mut::<PathPreview>();
            preview.target = Some(target);
            preview.reachable = false;
        }
        app.update();

        let markers = invalid_markers(&mut app);
        assert_eq!(markers.len(), 1, "不可达目标应恰好画一个红叉：{markers:?}");
        assert_eq!(
            markers[0],
            tile_to_world(target),
            "红叉应落在光标格，目标 {target:?}"
        );
    }

    #[test]
    fn reachable_target_does_not_draw_marker() {
        let mut app = test_app(vec![TilePos::new(1, 0)]);
        {
            let mut preview = app.world_mut().resource_mut::<PathPreview>();
            preview.target = Some(TilePos::new(1, 0));
            preview.reachable = true;
        }
        app.update();

        assert_eq!(
            invalid_markers(&mut app).len(),
            0,
            "可达时只画白点，不应画红叉"
        );
    }

    #[test]
    fn clearing_target_removes_marker() {
        let mut app = test_app(Vec::new());
        {
            let mut preview = app.world_mut().resource_mut::<PathPreview>();
            preview.target = Some(TilePos::new(2, 2));
            preview.reachable = false;
        }
        app.update();
        assert_eq!(invalid_markers(&mut app).len(), 1, "先确认红叉已生成");

        app.world_mut().resource_mut::<PathPreview>().target = None;
        app.update();
        assert_eq!(invalid_markers(&mut app).len(), 0, "清空目标后红叉应回收");
    }
}
