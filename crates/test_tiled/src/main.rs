//! 等距地图 + 8 方向角色（按格移动）的 Bevy 演示。
//!
//! 地图由 Tiled 规则集生成（见 `assets/tiled/` 与 `tools/tiled_pipeline.py`），
//! 角色用 smallscaleint 的 HD 8 方向角色包（`assets/characters/3wizard/`，
//! 每张图集 15 列 × 8 行、帧 128×128）。
//!
//! 结构按 Bevy ECS 拆成多个插件，每个插件只负责一类职责：
//! - [`map::MapPlugin`]：Tiled 地图加载、地图几何缓存（格子 ↔ 世界坐标）；
//! - [`character::CharacterPlugin`]：角色资产、根节点（位移）+ 精灵子实体（帧动画）；
//! - [`movement::MovementPlugin`]：按格移动意图 → 位移 tween → 完成后落格；
//! - [`controller::ControllerPlugin`]：键盘输入 + 自动演示，只产出意图消息；
//! - [`ambient::AmbientPlugin`]：critters / 低多边形道具 / Spell 怪物的环境展示；
//! - [`viewer::ViewerPlugin`] + [`ui::ViewerUiPlugin`]：角色/动作查看器（`V`），
//!   浏览本地角色包里的 9 个角色 × 29~30 个动作 × 8 方向（右侧 UI 面板操作）。
//!
//! 位移和精灵帧动画都由 `bevy_tweening` 驱动：
//! - 位移：`Tween<Transform>` + `TransformPositionLens`（每格 `STEP_SECONDS` 秒）；
//! - 帧动画：自定义 `Lens<Sprite>`，按播放比例取整选帧，循环动画用 `RepeatCount::Infinite`。
//!
//! 操作：
//! - `WASD` / 方向键：**按一下走一格**（8 邻域；按住不放不会连续走）
//! - `空格` / `J`：施法攻击（播放一次 CastSpell，期间不能走）
//! - `K`：切换玩家外观（WIZARD / KNIGHT）
//! - `Tab`：自动演示开 / 关（默认开）
//! - `[` / `]`：角色缩放（默认 1.0 = 原生像素，本体约 1 格高）
//! - `V`：角色/动作查看器（右侧 UI：角色、动作、方向、速度、播放/暂停）
//!
//! 脚底对齐（**结构对齐**，不猜影子像素）：128×128 帧切成 4×4 个 32px 小格，
//! 取中间 4 格里的**下方两格**（帧坐标 x∈[32,96)、y∈[64,96)，共 64×32）作为脚底 footprint——
//! 64×32 正好是一个地图砖块的 bbox。`character::SPRITE_ANCHOR = (64, 80)` 是这个矩形的中心，
//! `sprite_offset` 让该中心对齐当前格中心。按 `H` 可以把 128 帧框、4×4 小格、中间 4 格、
//! 脚底两格和当前砖块菱形都画出来核对。

mod ambient;
mod character;
mod controller;
mod debug_overlay;
mod map;
mod movement;
mod ui;
mod viewer;

use bevy::asset::AssetPlugin;
use bevy::prelude::*;
use bevy::window::WindowResolution;
use bevy_ecs_tiled::prelude::TiledPlugin;
use bevy_tweening::{AnimationSystem, TweeningPlugin};

use ambient::AmbientPlugin;
use character::CharacterPlugin;
use controller::ControllerPlugin;
use debug_overlay::DebugOverlayPlugin;
use map::MapPlugin;
use movement::MovementPlugin;
use ui::ViewerUiPlugin;
use viewer::ViewerPlugin;

/// 各插件共用的系统顺序（同一帧内：读输入 → 起动画 → 动画推进 → 收尾 → 同步渲染）。
#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DemoSet {
    /// 读输入 / 自动演示 / 缓存地图几何。
    Input,
    /// 移动意图 → 位移动画。
    Intent,
    /// 施法意图 → 施法动画（排在移动之后，靠自动 sync point 看到本帧刚插入的 MoveState）。
    CastIntent,
    /// 动画完成后的收尾（落格、结束施法）。
    Completion,
    /// 把逻辑状态同步到渲染（精灵偏移、帧动画 tween）。
    Sync,
}

/// 资产根：和正式 `app` 一致，指向仓库根 `data/`（不是 crate 内 `assets/`）。
///
/// `test_tiled` 用 `DefaultPlugins`，默认资产根是 `crates/test_tiled/assets/`；
/// 这里显式改到仓库 `data/`，才能加载 `characters/`、`critters/`、`tiled/` 等共用素材。
pub(crate) fn data_dir() -> String {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("data")
        .to_string_lossy()
        .into_owned()
}

fn main() {
    App::new()
        .add_plugins(
            DefaultPlugins
                .set(WindowPlugin {
                    primary_window: Some(Window {
                        title: "Ember Echo · 等距地图 + 8 方向角色（WASD 走一格 / 空格攻击 / Tab 自动演示）"
                            .into(),
                        resolution: WindowResolution::new(1280, 720),
                        ..default()
                    }),
                    ..default()
                })
                .set(AssetPlugin {
                    file_path: data_dir(),
                    ..default()
                })
                // 像素画必须最近邻采样
                .set(ImagePlugin::default_nearest()),
        )
        .add_plugins(TiledPlugin::default())
        .add_plugins(TweeningPlugin)
        .configure_sets(
            Update,
            (
                DemoSet::Input,
                DemoSet::Intent,
                DemoSet::CastIntent,
                AnimationSystem::AnimationUpdate,
                DemoSet::Completion,
                DemoSet::Sync,
            )
                .chain(),
        )
        .add_plugins((
            MapPlugin,
            CharacterPlugin,
            MovementPlugin,
            ControllerPlugin,
            DebugOverlayPlugin,
            AmbientPlugin,
            ViewerPlugin,
            ViewerUiPlugin,
        ))
        .add_systems(Startup, spawn_hud_text)
        .run();
}

/// 左上角操作提示。
fn spawn_hud_text(mut commands: Commands) {
    commands.spawn((
        Text::new(
            "WASD / Arrows : step one tile (8 dirs)\nSpace / J : cast attack\nK : switch WIZARD / KNIGHT\nTab : auto demo on / off\n[ / ] : sprite scale (default 1.0 = native pixels)\n- / = : camera zoom (default 2x)\nG : tile grid + coordinates\nV : character / animation viewer\n\nAmbient: wolf / stag / boar / badger + low-poly props + Spell of Mastery monsters",
        ),
        TextFont {
            font_size: 20.0.into(),
            ..default()
        },
        TextColor(Color::WHITE),
        Node {
            position_type: PositionType::Absolute,
            top: px(10),
            left: px(12),
            ..default()
        },
    ));
}

#[cfg(test)]
mod tests {
    #[test]
    fn asset_root_points_to_repo_data() {
        let root = std::path::PathBuf::from(super::data_dir());
        for path in [
            "tiled/maps/demo.tmx",
            "characters/knight/Idle.png",
            "critters/wolf/wolf-idle.png",
            "spell_of_mastery/monsters/golem.png",
        ] {
            assert!(root.join(path).is_file(), "{path} 不在资产根 {root:?}");
        }
    }
}
