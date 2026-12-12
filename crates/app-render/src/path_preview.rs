//! 点击移动的白色点路径预览：只读 `PathPreview`，变化时整批铺菱形点。
//!
//! 只负责表现：不判定可走、不改玩法状态；路径由 `app-sim` 的 `update_path_preview` 算。
//! z 取 `DANGER_Z + 0.5`：在危险格之上、单位之下。

use bevy::prelude::*;

use app_core::PathPreview;
use app_visuals::VisualAssets;
use spatial::TilePos;

use crate::danger::DANGER_Z;
use crate::{TILE, tile_to_world};

/// 路径点边长（格比例，菱形高；宽是它的两倍）。
const PATH_DOT_SCALE: f32 = 0.35;
/// 路径点透明度：半透明白，压在单位/树上也不刺眼。
const PATH_DOT_ALPHA: f32 = 0.6;
/// 路径点 z：危险格之上、单位之下。
const PATH_DOT_Z: f32 = DANGER_Z + 0.5;

/// 一个路径预览点（纯表现实体，`PathPreview.tiles` 变化时整批重建）。
#[derive(Component, Debug, Clone, Copy)]
pub struct PathPreviewDot;

/// 每帧对比 `PathPreview.tiles`：变了就回收旧点、按新路径铺点；空路径 = 已走过/不可达。
pub fn sync_path_preview(
    mut commands: Commands,
    preview: Res<PathPreview>,
    visuals: Res<VisualAssets>,
    mut last: Local<Vec<TilePos>>,
    dots: Query<Entity, With<PathPreviewDot>>,
) {
    if last.as_slice() == preview.tiles.as_slice() {
        return;
    }
    for entity in &dots {
        commands.entity(entity).despawn();
    }
    let side = TILE * PATH_DOT_SCALE;
    for &pos in &preview.tiles {
        let world = tile_to_world(pos);
        commands.spawn((
            PathPreviewDot,
            Sprite {
                image: visuals.diamond.clone(),
                color: Color::srgba(1.0, 1.0, 1.0, PATH_DOT_ALPHA),
                custom_size: Some(Vec2::new(side * 2.0, side)),
                ..default()
            },
            Transform::from_xyz(world.x, world.y, PATH_DOT_Z),
            Name::new("path_preview_dot"),
        ));
    }
    last.clone_from(&preview.tiles);
}

#[cfg(test)]
mod tests {
    use app_core::PathPreview;
    use app_visuals::VisualAssets;
    use bevy::prelude::*;
    use spatial::TilePos;

    use super::{PathPreviewDot, sync_path_preview};

    fn test_app(tiles: Vec<TilePos>) -> App {
        let mut app = App::new();
        app.init_resource::<VisualAssets>()
            .insert_resource(PathPreview { tiles })
            .add_systems(Update, sync_path_preview);
        app
    }

    fn dot_count(app: &mut App) -> usize {
        let world = app.world_mut();
        let mut dots = world.query::<&PathPreviewDot>();
        dots.iter(world).count()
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
}
