//! 成就判定测试。

// 统一基线（各字段零值 + 少量既有进度），供本模块多个测试复用。
use crate::AchievementInput;
fn base_input() -> AchievementInput {
    AchievementInput {
        best_act: 1,
        best_chain: 0,
        nine_lives: 0,
        perfects: 0,
        gold_earned: 0,
        boss_killed: false,
        gear_slots: 0,
        cleared: false,
        chain_covenant: false,
        chain_reward: false,
        chain_verdict: false,
        chain_trinity: false,
        mastery_max: 0,
        curse_tier: 0,
        daily: false,
        season: false,
        relics: 0,
        max_hit: 0,
        daily_streak: 0,
        hard: false,
        endless: false,
        challenges: 0,
        boss_kills: 0,
        shields_broken: 0,
        events_resolved: 0,
        consumables_used: 0,
        curses_equipped: 0,
        clear_hp_percent: 0,
        ember_cleared: false,
        frost_cleared: false,
        ruin_cleared: false,
        elite_hunt_cleared: false,
        multi_trial_cleared: false,
        abyss_clear: false,
        triple_trial_cleared: false,
        elites_killed: 0,
        abyss_spawns_killed: 0,
        bosses_killed: 0,
        abyss_difficulty: false,
        crits: 0,
    }
}

#[test]
fn achievements_unlock_from_milestones() {
    use crate::{Achievement, AchievementInput, evaluate_achievements};

    let fresh = AchievementInput {
        best_act: 1,
        best_chain: 2,
        nine_lives: 0,
        perfects: 0,
        gold_earned: 10,
        boss_killed: false,
        gear_slots: 0,
        cleared: false,
        chain_covenant: false,
        chain_reward: false,
        chain_verdict: false,
        chain_trinity: false,
        mastery_max: 0,
        curse_tier: 0,
        daily: false,
        season: false,
        relics: 0,
        max_hit: 20,
        daily_streak: 0,
        hard: false,
        endless: false,
        challenges: 0,
        boss_kills: 0,
        shields_broken: 0,
        events_resolved: 0,
        consumables_used: 0,
        curses_equipped: 0,
        clear_hp_percent: 0,
        ember_cleared: false,
        frost_cleared: false,
        ruin_cleared: false,
        elite_hunt_cleared: false,
        multi_trial_cleared: false,
        abyss_clear: false,
        triple_trial_cleared: false,
        elites_killed: 0,
        abyss_spawns_killed: 0,
        bosses_killed: 0,
        abyss_difficulty: false,
        crits: 0,
    };
    assert!(
        evaluate_achievements(fresh).is_empty(),
        "新手局不该解锁成就"
    );

    let veteran = AchievementInput {
        best_act: 10_500,
        best_chain: 24,
        nine_lives: 1,
        perfects: 3,
        gold_earned: 400,
        boss_killed: true,
        gear_slots: 3,
        cleared: true,
        chain_covenant: true,
        chain_reward: true,
        chain_verdict: true,
        chain_trinity: true,
        mastery_max: 5,
        curse_tier: 4,
        daily: true,
        season: true,
        relics: 2,
        max_hit: 130,
        daily_streak: 7,
        hard: true,
        endless: true,
        challenges: 2,
        boss_kills: 20,
        shields_broken: 6,
        events_resolved: 585,
        consumables_used: 5,
        curses_equipped: 4,
        clear_hp_percent: 100,
        ember_cleared: true,
        frost_cleared: true,
        ruin_cleared: true,
        elite_hunt_cleared: true,
        multi_trial_cleared: true,
        abyss_clear: true,
        triple_trial_cleared: true,
        elites_killed: 8,
        abyss_spawns_killed: 10,
        bosses_killed: 2,
        abyss_difficulty: true,
        crits: 25,
    };
    let unlocked = evaluate_achievements(veteran);
    // 两条"零条件"成就在同一份输入里和 CURSE MASTER/SHIELD BREAKER 互斥，单独验证。
    assert_eq!(
        unlocked.len(),
        Achievement::ALL.len() - 2,
        "除零条件成就外全部解锁"
    );
    for achievement in Achievement::ALL {
        if matches!(
            achievement,
            Achievement::ShieldlessClear | Achievement::NoCurseClear
        ) {
            continue;
        }
        assert!(unlocked.contains(&achievement), "{achievement:?} 未解锁");
        assert_eq!(Achievement::from_id(achievement.id()), Some(achievement));
    }
    assert!(
        evaluate_achievements(AchievementInput {
            cleared: true,
            shields_broken: 0,
            curses_equipped: 0,
            ..fresh
        })
        .contains(&Achievement::ShieldlessClear)
    );
    assert!(
        evaluate_achievements(AchievementInput {
            cleared: true,
            curses_equipped: 0,
            ..fresh
        })
        .contains(&Achievement::NoCurseClear)
    );
    // 已解锁计数。
    let profile = crate::MetaProfile {
        achievements: vec!["boss_slayer".into(), "chain_ten".into()],
        ..Default::default()
    };
    assert_eq!(crate::achievement_progress(&profile), "ACH 2/302");
    // 只有通关 + Hard 才给 HARD CLEAR。
    let normal_clear = AchievementInput {
        cleared: true,
        ..fresh
    };
    assert!(!evaluate_achievements(normal_clear).contains(&Achievement::HardClear));
    // 新成就各自有独立门槛（不互相误触发）。
    assert_eq!(
        evaluate_achievements(AchievementInput {
            endless: true,
            best_act: 6,
            ..fresh
        })
        .iter()
        .filter(|achievement| **achievement == Achievement::EndlessDeep)
        .count(),
        0,
        "第 6 幕还不够 ENDLESS DEEP（要第 7 幕）"
    );
    assert!(
        evaluate_achievements(AchievementInput {
            cleared: true,
            challenges: 2,
            ..fresh
        })
        .contains(&Achievement::ChallengeClear)
    );
    assert!(
        evaluate_achievements(AchievementInput {
            boss_kills: 5,
            ..fresh
        })
        .contains(&Achievement::BossHunter)
    );
    assert!(
        evaluate_achievements(AchievementInput {
            shields_broken: 6,
            ..fresh
        })
        .contains(&Achievement::ShieldBreaker)
    );
    // 新成就：事件/道具/诅咒/满血通关各有独立门槛。
    assert!(
        evaluate_achievements(AchievementInput {
            events_resolved: 4,
            ..fresh
        })
        .contains(&Achievement::EventMaster)
    );
    assert!(
        evaluate_achievements(AchievementInput {
            consumables_used: 5,
            ..fresh
        })
        .contains(&Achievement::Tinkerer)
    );
    assert!(
        evaluate_achievements(AchievementInput {
            curses_equipped: 2,
            ..fresh
        })
        .contains(&Achievement::CursedCollector)
    );
    assert!(
        evaluate_achievements(AchievementInput {
            cleared: true,
            clear_hp_percent: 80,
            ..fresh
        })
        .contains(&Achievement::Untouched)
    );
    assert!(
        !evaluate_achievements(AchievementInput {
            cleared: true,
            clear_hp_percent: 79,
            ..fresh
        })
        .contains(&Achievement::Untouched),
        "没到 80% 血线不给 UNTOUCHED"
    );
}

#[test]
fn max_hit_achievement_uses_run_peak() {
    use crate::{Achievement, AchievementInput, evaluate_achievements};
    let base = AchievementInput {
        best_act: 1,
        best_chain: 2,
        gold_earned: 10,
        max_hit: 20,
        ..base_input()
    };
    assert!(!evaluate_achievements(base).contains(&Achievement::MaxHit));
    assert!(
        evaluate_achievements(AchievementInput {
            max_hit: 130,
            ..base
        })
        .contains(&Achievement::MaxHit)
    );
    assert!(
        !evaluate_achievements(AchievementInput {
            max_hit: 119,
            ..base
        })
        .contains(&Achievement::MaxHit),
        "119 不达门槛"
    );
}
