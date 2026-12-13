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
