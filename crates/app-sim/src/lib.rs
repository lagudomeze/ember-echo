//! 表现层逻辑（无渲染后端）：场景搭建 → 输入 → AI 决策 → 玩法编排。
//!
//! 分工：
//! - **权威状态全在 `content`**：位置 `Footprint`、生命 `Health`、施法 `CastState`；
//!   本 crate 只把玩家/AI 意图翻译成 content 消息，并在 content 结算后观测（日志/胜负）。
//! - 不依赖渲染后端（`app-render` / `app-hud`）：headless smoke 也能单独驱动。
//! - 输入与 AI 走同一套格规则（`MoveRequest` 统一入口），见 [`gameplay`]。
//!
//! 组合入口是 [`LogicPlugin`]；窗口版由 `app` 在此基础上叠加渲染与 HUD。

pub mod ai;
pub mod aim;
pub mod decision;
pub mod feedback;

pub use decision::DecisionPausePlugin;
pub mod flow;
pub mod gameplay;
pub mod gauge;
pub mod input;
pub mod loadout;
pub mod move_action;
pub mod path_follow;
pub mod path_preview;
pub mod scene;
pub mod story;

use bevy::prelude::*;

/// 纯逻辑插件（场景 / 输入 / AI / 玩法）+ 决策槽推进状态：headless 也用它，不依赖渲染后端。
pub struct LogicPlugin;

impl Plugin for LogicPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<app_core::PathPreview>()
            .add_plugins((
                scene::ArenaPlugin,
                input::InputPlugin,
                ai::AiPlugin,
                gameplay::GameplayPlugin,
                path_follow::PathFollowPlugin,
                flow::SimFlowPlugin,
                gauge::GaugePlugin,
                feedback::FeedbackPlugin,
                story::StoryPlugin,
            ))
            // 预览读的是本帧输入（光标/瞄准），所以排在 Input 之后。
            .add_systems(
                Update,
                path_preview::update_path_preview.after(gameplay::AppSet::Input),
            );
    }
}
