//! 路径预览：把"鼠标指向哪一格、能不能走过去"或"已提交路径还剩几格"算成一组格子，
//! 供渲染层画白色点。
//!
//! 负责什么：在 `AppSet::Input` 之后只读输入 / 位置 / 地图，写 [`PathPreview`]。
//! 不负责：点击提交、路径执行、HUD 文案、渲染。
//!
//! 两种数据源，优先级从高到低：
//! 1. **执行中的剩余路径**：玩家带 [`PathFollow`] 时画 `path[next..]`，与光标无关，
//!    每走一格自然少一格；到达/取消（组件被移除）后自动回落到光标预览。
//! 2. **光标预览**：光标格的可走路径；不可达时保留 `target` 供渲染层画红叉。
//!
//! 清空条件（宁可少画，不要画错）：瞄准态（左键要确认施法）、任一面板激活
//! （键盘/鼠标已被面板接管，模态优先）、指针在 HUD 上（UI-06）、玩家缺失/死亡、
//! 光标不在格上（无头 / 鼠标移出窗口）。不可达时仍保留 `target`：渲染层要在光标格
//! 画红叉，而不是什么都不画。

use bevy::prelude::*;
use spatial::path::find_path_4;
use spatial::{Footprint, TilePos};
use voxel::query::VoxelWorld;

use crate::aim::AimState;
use crate::gameplay::{ArenaBounds, Dead};
use crate::input::{CursorTile, PointerState};
use crate::path_follow::PathFollow;
use app_core::{EventOffer, MetaShopOffer, PathPreview, Player, RewardOffer, ShopOffer};

/// 预览最多画几步（与寻路上限一致）；超过按不可达处理，不画半截路径。
const MAX_PREVIEW_STEPS: u32 = 64;

/// 清空预览：既没有可画路径，也没有可画红叉的目标格。
fn clear_preview(preview: &mut PathPreview) {
    preview.tiles.clear();
    preview.target = None;
    preview.reachable = false;
}

/// 每帧更新 [`PathPreview`]：执行中画剩余路径，否则按光标格重算；任何"不该走"的状态写空。
///
/// 公开（非 `pub(crate)`）只为让截图工具把"演示光标回写"排在本系统之前——
/// 指针系统每帧用真实鼠标覆盖 [`CursorTile`]，回写晚一帧预览就被清空。
/// 本系统只读输入，无副作用，公开不改变任何运行时行为。
pub fn update_path_preview(
    aim: Res<AimState>,
    cursor: Res<CursorTile>,
    pointer: Res<PointerState>,
    players: Query<(Entity, &Footprint, Option<&PathFollow>), (With<Player>, Without<Dead>)>,
    units: Query<(Entity, &Footprint)>,
    world: Option<Res<VoxelWorld>>,
    bounds: Option<Res<ArenaBounds>>,
    reward: Res<RewardOffer>,
    shop: Res<ShopOffer>,
    meta_shop: Res<MetaShopOffer>,
    event: Res<EventOffer>,
    mut preview: ResMut<PathPreview>,
) {
    let Ok((actor, footprint, follow)) = players.single() else {
        clear_preview(&mut preview);
        return;
    };
    let modal = aim.0.is_some()
        || reward.is_active()
        || shop.is_active()
        || meta_shop.is_active()
        || event.is_active();
    if modal {
        clear_preview(&mut preview);
        return;
    }

    // 执行中的剩余路径优先：与光标/UI 无关，到达或取消（组件被移除）后自然回落到光标预览。
    if let Some(follow) = follow
        && !follow.remaining_from(footprint.origin).is_empty()
    {
        preview.tiles.clear();
        preview
            .tiles
            .extend_from_slice(follow.remaining_from(footprint.origin));
        // 剩余路径不需要红叉；不可达判断只在光标预览里做，两者不叠加。
        preview.target = None;
        preview.reachable = false;
        return;
    }

    // 指针在 HUD 上：世界侧不画路径（CursorTile 已被清空，这里显式兜底）。
    if pointer.over_ui {
        clear_preview(&mut preview);
        return;
    }
    let Some(goal) = cursor.0 else {
        clear_preview(&mut preview);
        return;
    };

    let start = footprint.origin;
    // 占用格只扫一次；本系统不移动任何单位，也不要求排除玩家自己以外的实时状态。
    let occupied: Vec<TilePos> = units
        .iter()
        .filter(|(entity, _)| *entity != actor)
        .map(|(_, footprint)| footprint.origin)
        .collect();
    let can_enter = |pos: TilePos| {
        bounds.as_deref().is_none_or(|bounds| bounds.contains(pos))
            && world.as_deref().is_none_or(|world| world.is_walkable(pos))
            && !occupied.contains(&pos)
    };
    // 区分「没有路」（None → 红叉）与「原地不动」（Some(空) → 合法，不画红叉）。
    preview.target = Some(goal);
    match find_path_4(start, goal, MAX_PREVIEW_STEPS, can_enter) {
        Some(path) => {
            preview.tiles = path;
            preview.reachable = true;
        }
        None => {
            preview.tiles.clear();
            preview.reachable = false;
        }
    }
}

#[cfg(test)]
mod tests {
    use core::time::Duration;

    use bevy::prelude::*;
    use spatial::{Footprint, TilePos};

    use super::update_path_preview;
    use crate::aim::{Aim, AimState};
    use crate::gameplay::{ArenaBounds, Dead};
    use crate::input::{CursorTile, PointerState};
    use crate::path_follow::PathFollow;
    use app_core::{EventOffer, MetaShopOffer, PathPreview, Player, RewardOffer, ShopOffer};

    fn p(x: i32, y: i32) -> TilePos {
        TilePos::new(x, y)
    }

    fn test_app() -> App {
        let mut app = App::new();
        app.init_resource::<AimState>()
            .init_resource::<CursorTile>()
            .init_resource::<PointerState>()
            .init_resource::<PathPreview>()
            .init_resource::<RewardOffer>()
            .init_resource::<ShopOffer>()
            .init_resource::<MetaShopOffer>()
            .init_resource::<EventOffer>()
            .add_systems(Update, update_path_preview);
        app
    }

    fn spawn_player(app: &mut App, at: TilePos) -> Entity {
        app.world_mut().spawn((Player, Footprint::single(at))).id()
    }

    fn set_cursor(app: &mut App, at: Option<TilePos>) {
        app.world_mut().resource_mut::<CursorTile>().0 = at;
    }

    fn preview(app: &App) -> Vec<TilePos> {
        app.world().resource::<PathPreview>().tiles.clone()
    }

    fn target(app: &App) -> Option<TilePos> {
        app.world().resource::<PathPreview>().target
    }

    fn reachable(app: &App) -> bool {
        app.world().resource::<PathPreview>().reachable
    }

    #[test]
    fn reachable_goal_lists_path_ending_on_cursor() {
        let mut app = test_app();
        spawn_player(&mut app, p(0, 0));
        set_cursor(&mut app, Some(p(3, 0)));
        app.update();

        let tiles = preview(&app);
        assert!(!tiles.is_empty(), "可达时应有路径，实际 {tiles:?}");
        assert_eq!(
            tiles.last(),
            Some(&p(3, 0)),
            "路径末格应是光标格，实际 {tiles:?}"
        );
        assert_eq!(target(&app), Some(p(3, 0)), "可达时目标格记录光标格");
        assert!(reachable(&app), "有路径时 reachable 应为 true");
    }

    #[test]
    fn cursor_on_player_tile_is_reachable_without_path() {
        let mut app = test_app();
        spawn_player(&mut app, p(2, 2));
        set_cursor(&mut app, Some(p(2, 2)));
        app.update();

        let tiles = preview(&app);
        assert!(tiles.is_empty(), "原地不动不应有路径，实际 {tiles:?}");
        assert_eq!(target(&app), Some(p(2, 2)), "目标格仍记录光标格");
        assert!(reachable(&app), "原地不动是合法目标，不应显示红叉");
    }

    #[test]
    fn aiming_clears_preview() {
        let mut app = test_app();
        spawn_player(&mut app, p(0, 0));
        set_cursor(&mut app, Some(p(3, 0)));
        app.update();
        assert!(!preview(&app).is_empty(), "先确认瞄准前有路径");

        app.world_mut().resource_mut::<AimState>().0 = Some(Aim { slot: 0 });
        app.update();
        assert_eq!(preview(&app), Vec::new(), "瞄准态不应画移动路径");
        assert_eq!(target(&app), None, "瞄准态不应留红叉目标格");
        assert!(!reachable(&app), "瞄准态 reachable 应为 false");
    }

    #[test]
    fn unreachable_goal_keeps_cursor_as_invalid_target() {
        let mut app = test_app();
        spawn_player(&mut app, p(0, 0));
        // 单行边界 + 中间被占：任何绕行都不在边界内，必无路。
        app.insert_resource(ArenaBounds {
            min: p(0, 0),
            max: p(2, 0),
        });
        app.world_mut().spawn(Footprint::single(p(1, 0)));
        set_cursor(&mut app, Some(p(2, 0)));
        app.update();

        assert_eq!(preview(&app), Vec::new(), "不可达时不应画路径");
        assert_eq!(
            target(&app),
            Some(p(2, 0)),
            "不可达时应保留光标格供渲染层画红叉"
        );
        assert!(!reachable(&app), "不可达时 reachable 应为 false");
    }

    #[test]
    fn missing_cursor_clears_preview() {
        let mut app = test_app();
        spawn_player(&mut app, p(0, 0));
        set_cursor(&mut app, Some(p(2, 0)));
        app.update();
        assert!(!preview(&app).is_empty(), "有光标时应先画出路径");

        set_cursor(&mut app, None);
        app.update();
        assert_eq!(preview(&app), Vec::new(), "光标不在格上时不应画路径");
        assert_eq!(target(&app), None, "无光标时不应留红叉目标格");
        assert!(!reachable(&app), "无光标时 reachable 应为 false");
    }

    #[test]
    fn dead_player_clears_preview() {
        let mut app = test_app();
        let player = spawn_player(&mut app, p(0, 0));
        set_cursor(&mut app, Some(p(2, 0)));
        app.update();
        assert!(!preview(&app).is_empty(), "死亡前应先有路径");

        app.world_mut().entity_mut(player).insert(Dead);
        app.update();
        assert_eq!(preview(&app), Vec::new(), "玩家死亡后不应画路径");
        assert_eq!(target(&app), None, "玩家死亡后不应留红叉目标格");
        assert!(!reachable(&app), "玩家死亡后 reachable 应为 false");
    }

    /// 给玩家挂一条已提交路径（`next` = 已确认走完的格数）。
    fn follow(app: &mut App, player: Entity, path: Vec<TilePos>, next: usize) {
        let mut follow = PathFollow::new(path, Duration::ZERO);
        follow.next = next;
        app.world_mut().entity_mut(player).insert(follow);
    }

    #[test]
    fn following_shows_remaining_path_and_shrinks_per_step() {
        let mut app = test_app();
        let player = spawn_player(&mut app, p(0, 0));
        // 光标在别处也不影响：执行中只看剩余路径。
        set_cursor(&mut app, Some(p(9, 9)));
        follow(&mut app, player, vec![p(1, 0), p(2, 0), p(3, 0)], 0);
        app.update();
        assert_eq!(
            preview(&app),
            vec![p(1, 0), p(2, 0), p(3, 0)],
            "执行中应画完整剩余路径"
        );
        assert_eq!(target(&app), None, "执行中不画红叉目标");
        assert!(!reachable(&app), "执行中不是光标预览");

        // 每走一格 `next` +1，白点少一个。
        app.world_mut().entity_mut(player).insert(PathFollow::new(
            vec![p(1, 0), p(2, 0), p(3, 0)],
            Duration::ZERO,
        ));
        {
            let mut follow = app.world_mut().get_mut::<PathFollow>(player).unwrap();
            follow.next = 1;
        }
        app.update();
        assert_eq!(
            preview(&app),
            vec![p(2, 0), p(3, 0)],
            "走完一格应少一个白点"
        );

        {
            let mut follow = app.world_mut().get_mut::<PathFollow>(player).unwrap();
            follow.next = 2;
        }
        app.update();
        assert_eq!(preview(&app), vec![p(3, 0)], "走完两格应只剩最后一格");
    }

    #[test]
    fn dot_under_player_disappears_before_next_confirms() {
        let mut app = test_app();
        // 位移已经结算到 (1,0)，但 `next` 还要等下一逻辑帧才 +1：
        // 脚下那格不该再画白点。
        let player = spawn_player(&mut app, p(1, 0));
        follow(&mut app, player, vec![p(1, 0), p(2, 0)], 0);
        app.update();
        assert_eq!(
            preview(&app),
            vec![p(2, 0)],
            "已站上的格子不应残留白点：实际 {:?}",
            preview(&app)
        );
    }

    #[test]
    fn arrival_or_cancel_clears_remaining_dots() {
        let mut app = test_app();
        let player = spawn_player(&mut app, p(0, 0));
        follow(&mut app, player, vec![p(1, 0), p(2, 0)], 1);
        app.update();
        assert_eq!(preview(&app), vec![p(2, 0)], "先确认剩余路径已画出");

        // 到达（`next == path.len()`）或取消（组件移除）都由 PathFollow 生命周期表达；
        // 没有光标时不应留下任何白点。
        app.world_mut().entity_mut(player).remove::<PathFollow>();
        app.update();
        assert_eq!(preview(&app), Vec::new(), "到达/取消后不应有残留白点");
        assert_eq!(target(&app), None, "也不应留下红叉");
    }

    #[test]
    fn following_survives_pointer_over_ui() {
        let mut app = test_app();
        let player = spawn_player(&mut app, p(0, 0));
        follow(&mut app, player, vec![p(1, 0), p(2, 0)], 0);
        app.world_mut().resource_mut::<PointerState>().over_ui = true;
        app.update();
        assert_eq!(
            preview(&app),
            vec![p(1, 0), p(2, 0)],
            "指针在 HUD 上时执行中的剩余路径仍应可见"
        );
    }

    #[test]
    fn pointer_over_ui_clears_cursor_preview() {
        let mut app = test_app();
        spawn_player(&mut app, p(0, 0));
        set_cursor(&mut app, Some(p(3, 0)));
        app.update();
        assert!(!preview(&app).is_empty(), "先确认光标预览有路径");

        app.world_mut().resource_mut::<PointerState>().over_ui = true;
        app.update();
        assert_eq!(preview(&app), Vec::new(), "指针在 HUD 上时不应画世界路径");
        assert_eq!(target(&app), None, "指针在 HUD 上时不应画红叉");
        assert!(!reachable(&app), "UI 预览态 reachable 应为 false");
    }

    #[test]
    fn modal_takes_priority_over_following_path() {
        let mut app = test_app();
        let player = spawn_player(&mut app, p(0, 0));
        follow(&mut app, player, vec![p(1, 0), p(2, 0)], 0);
        // 奖励面板（模态）激活时清空，避免白点压在面板底下。
        app.world_mut()
            .resource_mut::<RewardOffer>()
            .options
            .push(app_core::RewardOption::Heal { amount: 1 });
        app.update();
        assert_eq!(
            preview(&app),
            Vec::new(),
            "模态优先：面板激活时不画剩余路径"
        );
    }
}
