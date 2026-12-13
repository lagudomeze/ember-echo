//! HUD 节点树装配：在 Startup 建一次，具体面板由各自模块负责。

use bevy::prelude::*;

use crate::HudAnim;
use crate::boss_bar::spawn_boss_bar;
use crate::cast_bar::spawn_cast_bar;
use crate::combat_hints::{
    spawn_cast_list, spawn_chain, spawn_danger_overlay, spawn_enemy_casting, spawn_wave_banner,
    spawn_your_turn,
};
use crate::combat_log::spawn_combat_log;
use crate::counters::{
    spawn_audio_hint, spawn_color_hint, spawn_curse_hint, spawn_daily_hint, spawn_gear_counter,
    spawn_meta_counter, spawn_potion_counter, spawn_season_hint, spawn_trials_hint,
};
use crate::onboarding::{ONBOARDING_SECS, spawn_onboarding};
use crate::panels::{
    spawn_event_panel, spawn_gold_counter, spawn_meta_shop_panel, spawn_shop_panel,
};
use crate::pause::spawn_pause_overlay;
use crate::profile::{spawn_bestiary_panel, spawn_profile_panel};
use crate::reaction::spawn_reaction_prompt;
use crate::result::spawn_result_banner;
use crate::reward::spawn_reward_panel;
use crate::skill_bar::spawn_skill_bar;
use crate::skill_book::{spawn_skill_book, spawn_skill_book_backdrop};
use crate::skill_tooltip::spawn_skill_tooltip;
use crate::status::spawn_status_panel;
use crate::toasts::{
    spawn_achievement_toast, spawn_defeat_toast, spawn_lethal_toast, spawn_perfect_toast,
};

pub(crate) fn setup_hud(mut commands: Commands, mut anim: ResMut<HudAnim>) {
    anim.onboarding_timer = ONBOARDING_SECS;
    commands
        .spawn((
            Node {
                width: Val::Percent(100.0),
                height: Val::Percent(100.0),
                ..default()
            },
            Name::new("hud_root"),
        ))
        .with_children(|root| {
            // 最先铺技能书的模态遮挡：层级最低，其它面板画在它上面。
            spawn_skill_book_backdrop(root);
            spawn_status_panel(root);
            spawn_skill_bar(root);
            spawn_skill_tooltip(root);
            spawn_onboarding(root);
            spawn_reward_panel(root);
            spawn_pause_overlay(root);
            spawn_shop_panel(root);
            spawn_gold_counter(root);
            spawn_meta_counter(root);
            spawn_potion_counter(root);
            spawn_gear_counter(root);
            spawn_audio_hint(root);
            spawn_color_hint(root);
            spawn_trials_hint(root);
            spawn_curse_hint(root);
            spawn_daily_hint(root);
            spawn_season_hint(root);
            spawn_meta_shop_panel(root);
            spawn_event_panel(root);
            spawn_cast_bar(root);
            spawn_reaction_prompt(root);
            spawn_combat_log(root);
            spawn_wave_banner(root);
            spawn_boss_bar(root);
            spawn_result_banner(root);
            spawn_profile_panel(root);
            spawn_bestiary_panel(root);
            spawn_skill_book(root);
            spawn_defeat_toast(root);
            spawn_danger_overlay(root);
            spawn_enemy_casting(root);
            spawn_cast_list(root);
            spawn_chain(root);
            spawn_perfect_toast(root);
            spawn_lethal_toast(root);
            spawn_achievement_toast(root);
            spawn_your_turn(root);
        });
}

#[cfg(test)]
mod tests {
    use bevy::prelude::*;

    use app_core::UiPointerBlocker;

    use super::setup_hud;
    use crate::HudAnim;
    use crate::panels::{HudEventRoot, HudMetaShopRoot, HudShopRoot};
    use crate::pause::HudPauseRoot;
    use crate::profile::{HudBestiaryRoot, HudProfileRoot};
    use crate::result::HudResultRoot;
    use crate::reward::HudRewardRoot;
    use crate::skill_book::{HudSkillBookBackdrop, HudSkillBookRoot};
    use crate::skill_tooltip::HudTooltipRoot;

    /// UI-06：可交互/模态根节点必须带 `UiPointerBlocker`，否则世界指针输入会穿透。
    #[test]
    fn interactive_and_modal_roots_capture_pointer() {
        let mut app = App::new();
        app.init_resource::<HudAnim>()
            .add_systems(Startup, setup_hud);
        // 插件冒烟约定：至少跑两帧，确认 Startup 产物稳定。
        app.update();
        app.update();

        fn blocked<T: Component>(app: &mut App) -> usize {
            let world = app.world_mut();
            let mut query = world.query_filtered::<Entity, (With<T>, With<UiPointerBlocker>)>();
            query.iter(world).count()
        }

        assert_eq!(blocked::<HudPauseRoot>(&mut app), 1, "暂停遮罩应捕获指针");
        assert_eq!(
            blocked::<HudSkillBookRoot>(&mut app),
            1,
            "技能书面板应捕获指针（UI-06）"
        );
        assert_eq!(
            blocked::<HudSkillBookBackdrop>(&mut app),
            1,
            "技能书模态遮挡应捕获面板外的指针"
        );
        assert_eq!(blocked::<HudRewardRoot>(&mut app), 1, "奖励面板应捕获指针");
        assert_eq!(blocked::<HudShopRoot>(&mut app), 1, "商店面板应捕获指针");
        assert_eq!(blocked::<HudEventRoot>(&mut app), 1, "事件面板应捕获指针");
        assert_eq!(
            blocked::<HudMetaShopRoot>(&mut app),
            1,
            "meta 商店应捕获指针"
        );
        assert_eq!(blocked::<HudTooltipRoot>(&mut app), 1, "技能说明应捕获指针");
        assert_eq!(blocked::<HudProfileRoot>(&mut app), 1, "档案面板应捕获指针");
        assert_eq!(
            blocked::<HudBestiaryRoot>(&mut app),
            1,
            "图鉴面板应捕获指针"
        );
        assert_eq!(blocked::<HudResultRoot>(&mut app), 1, "结算面板应捕获指针");

        let skill_bar_blocked = {
            let world = app.world_mut();
            let mut query = world.query::<(&Name, Has<UiPointerBlocker>)>();
            query
                .iter(world)
                .any(|(name, blocked)| name.as_str() == "hud_skill_bar" && blocked)
        };
        assert!(skill_bar_blocked, "技能栏应捕获指针，避免点技能格穿透");
    }
}
