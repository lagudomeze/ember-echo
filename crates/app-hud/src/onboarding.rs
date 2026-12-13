//! 开局操作引导：中央提示，数秒后淡出，遇面板/结算/暂停时隐藏。
//!
//! 只读计时与面板状态。

use bevy::prelude::*;

use app_core::{ArenaState, EventOffer, MetaShopOffer, RewardOffer, ShopOffer, UserPaused};

use crate::HudAnim;
use crate::skill_bar::skill_keys_line;
use crate::widgets::label;

/// 开局操作引导总时长（秒）。
pub const ONBOARDING_SECS: f32 = 14.0;

/// 引导透明度（纯函数）：前段全亮，最后 1.5s 淡出。
pub fn onboarding_alpha(timer: f32) -> f32 {
    (timer / 1.5).clamp(0.0, 1.0)
}

/// 开局操作引导（中央，几秒后淡出）。
#[derive(Component)]
pub(crate) struct HudOnboardingRoot;

/// 引导文本（淡出用）。
#[derive(Component)]
pub(crate) struct HudOnboardingText;

/// 屏幕中央偏下：开局操作引导（几秒后淡出；玩家施放第一个技能后提前收起）。
pub(crate) fn spawn_onboarding(root: &mut ChildSpawnerCommands<'_>) {
    root.spawn((
        Node {
            position_type: PositionType::Absolute,
            top: Val::Percent(38.0),
            width: Val::Percent(100.0),
            flex_direction: FlexDirection::Column,
            align_items: AlignItems::Center,
            row_gap: Val::Px(3.0),
            ..default()
        },
        HudOnboardingRoot,
    ))
    .with_children(|wrap| {
        wrap.spawn((
            label(
                18.0,
                Color::srgba(1.0, 0.90, 0.55, 0.95),
                format!("WASD MOVE   {} SKILLS   TAB LOCK", skill_keys_line()),
            ),
            HudOnboardingText,
        ));
        wrap.spawn((
            label(
                14.0,
                Color::srgba(0.90, 0.90, 0.86, 0.85),
                "SPACE REACT   B SKILL BOOK   F POTION   G FLASK   V TRAP   P PROFILE   N BESTIARY   ESC PAUSE",
            ),
            HudOnboardingText,
        ));
        wrap.spawn((
            label(
                13.0,
                Color::srgba(0.62, 0.86, 1.0, 0.80),
                "survive two waves in the clearing",
            ),
            HudOnboardingText,
        ));
    });
}

/// 引导计时：默认 14s；玩家第一次施法后 2s 内收起（不打断战斗）。
#[expect(
    clippy::too_many_arguments,
    reason = "引导显隐要同时看计时、首施法与四类面板/结算状态"
)]
pub(crate) fn update_onboarding(
    real: Res<Time<Real>>,
    mut anim: ResMut<HudAnim>,
    mut cast: MessageReader<combat_rules::combat::cast::CastStarted>,
    reward: Option<Res<RewardOffer>>,
    shop: Option<Res<ShopOffer>>,
    meta_shop: Option<Res<MetaShopOffer>>,
    event: Option<Res<EventOffer>>,
    arena: Option<Res<ArenaState>>,
    paused: Option<Res<UserPaused>>,
    mut roots: Query<&mut Node, With<HudOnboardingRoot>>,
    mut texts: Query<&mut TextColor, With<HudOnboardingText>>,
) {
    if cast.read().next().is_some() {
        anim.onboarding_timer = anim.onboarding_timer.min(2.0);
    }
    anim.onboarding_timer = (anim.onboarding_timer - real.delta_secs()).max(0.0);
    let timer = anim.onboarding_timer;
    let alpha = onboarding_alpha(timer);
    // 有面板/结算时隐藏引导，避免文字压住弹窗。
    let modal = reward.as_deref().is_some_and(RewardOffer::is_active)
        || shop.as_deref().is_some_and(ShopOffer::is_active)
        || meta_shop.as_deref().is_some_and(MetaShopOffer::is_active)
        || event.as_deref().is_some_and(EventOffer::is_active);
    let finished = arena
        .as_deref()
        .is_some_and(|arena| arena.cleared || arena.failed);
    let paused = paused.as_deref().is_some_and(|paused| paused.0);
    for mut root in &mut roots {
        let display = if timer > 0.0 && !modal && !finished && !paused {
            Display::Flex
        } else {
            Display::None
        };
        if root.display != display {
            root.display = display;
        }
    }
    for mut color in &mut texts {
        color.0 = color.0.with_alpha(alpha * 0.95);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn onboarding_fades_at_the_end() {
        assert_eq!(onboarding_alpha(0.0), 0.0);
        assert!((onboarding_alpha(0.75) - 0.5).abs() < 1e-6);
        assert_eq!(onboarding_alpha(ONBOARDING_SECS), 1.0);
        assert_eq!(onboarding_alpha(50.0), 1.0);
    }
}
