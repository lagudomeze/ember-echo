//! 端到端验收脚本回归：真实逻辑管线跑 9 条关键链路，全绿才算通过。

#[test]
fn acceptance_script_passes_all_checks() {
    let report = app::acceptance::run_acceptance();
    for check in &report.checks {
        assert!(
            check.passed,
            "验收项失败: {} | {}",
            check.name, check.detail
        );
    }
    assert_eq!(report.checks.len(), 9, "验收项数量应保持 9 条");
    for expected in [
        "scene_ready",
        "move_request_moves_player",
        "cast_slot_0_starts",
        "fire_flask_consumes_and_spawns_surface",
        "trap_consumes_and_places",
        "potion_heals_and_consumes",
        "reward_choice_heals",
        "shop_purchase_spends_gold_and_heals",
        "event_choice_resolves",
    ] {
        assert!(
            report.checks.iter().any(|check| check.name == expected),
            "缺少验收项 {expected}"
        );
    }
}
