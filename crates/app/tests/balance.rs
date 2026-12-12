//! 平衡取样回归：固定步长 + 固定种子，跑 2 个代表配置，锁"能开局、能推进、难度方向正确"。
//!
//! 全量 `--headless --balance` 网格跑得久，只用于人工复盘；这里只锁最基本的回归信号。

use app::headless::{RunSetup, run_balance};

fn setup(
    class: app_core::PlayerClass,
    difficulty: app_core::Difficulty,
    challenges: &str,
) -> RunSetup {
    RunSetup {
        frames: 300,
        class,
        difficulty,
        challenges: app_core::ChallengeChoice::parse(challenges),
        ..RunSetup::default()
    }
}

#[test]
fn balance_sample_reaches_first_wave_with_expected_hp() {
    let rows = run_balance(&[
        setup(
            app_core::PlayerClass::Warden,
            app_core::Difficulty::Normal,
            "",
        ),
        setup(
            app_core::PlayerClass::Warden,
            app_core::Difficulty::Normal,
            "glass_cannon",
        ),
    ]);
    assert_eq!(rows.len(), 2);
    for row in &rows {
        assert!(
            row.ready_frame < 240,
            "场景应在超时前就绪（实际 {}）",
            row.ready_frame
        );
        assert!(
            row.wave >= 1 && row.total_waves >= 1,
            "至少进入第 1 波（{} / {}）",
            row.wave,
            row.total_waves
        );
        assert!(row.max_hp > 0, "生命上限应为正");
        assert!(row.hp > 0, "300 帧内不应阵亡（hp {}）", row.hp);
    }
    // 玻璃大炮：生命上限应显著低于普通（×0.70）。
    let base = rows[0].max_hp;
    let glass = rows[1].max_hp;
    assert!(glass < base, "玻璃大炮应压低生命上限：{base} -> {glass}");
    // 生命公式含固定基数（25 + 体质×3.5），所以"体质 ×0.7"不等于"生命 ×0.7"：
    // 只锁"明显更低但不会被压到一半以下"。
    let base = f32::from(i16::try_from(base).unwrap_or(0));
    let glass = f32::from(i16::try_from(glass).unwrap_or(0));
    assert!(
        glass >= base * 0.5,
        "玻璃大炮不应把生命砍半（{base} -> {glass}）"
    );
}

#[test]
fn balance_sample_hard_does_not_break_startup() {
    let rows = run_balance(&[setup(
        app_core::PlayerClass::Pyromancer,
        app_core::Difficulty::Hard,
        "",
    )]);
    assert_eq!(rows.len(), 1);
    let row = &rows[0];
    assert!(row.ready_frame < 240);
    assert!(row.wave >= 1 && row.hp > 0, "Hard 也应正常开局");
}

#[test]
fn stress_mode_spawns_requested_enemies_and_reports_frames() {
    use app::headless::{RunSetup, run_stress};

    // CI 的 windows-latest 跑 24 敌人约 13ms；8ms 是本地目标，不是 CI 契约。
    // 这里用宽松阈值只防“数量级回归”，避免机器负载把 CI 变成红。
    const AVG_FRAME_BUDGET_MS: f64 = 20.0;
    const MAX_FRAME_BUDGET_MS: f64 = 150.0;

    let setup = RunSetup {
        frames: 120,
        stress_enemies: 24,
        ..RunSetup::default()
    };
    let report = run_stress(setup, 24);
    assert_eq!(report.spawned, 24, "应按请求刷出额外敌人");
    assert_eq!(report.frames, 120);
    assert!(
        report.entity_count >= report.spawned,
        "报告应统计到全部压力敌人（含本波普通敌人）：entities={} spawned={}",
        report.entity_count,
        report.spawned
    );
    assert!(
        report.avg_ms < AVG_FRAME_BUDGET_MS,
        "24 敌人的平均帧耗时超出预算 {AVG_FRAME_BUDGET_MS}ms（实际 {:.2}ms）",
        report.avg_ms
    );
    assert!(
        report.max_ms < MAX_FRAME_BUDGET_MS,
        "单帧最坏耗时超出预算 {MAX_FRAME_BUDGET_MS}ms（实际 {:.2}ms）",
        report.max_ms
    );
}
#[test]
fn balance_rows_carry_branch_index() {
    // `--balance --branches` 依赖 `BalanceRow.branch` 区分三条分支；这里锁字段传递。
    let setups: Vec<RunSetup> = (0..3)
        .map(|branch| RunSetup {
            frames: 180,
            class: app_core::PlayerClass::Monk,
            difficulty: app_core::Difficulty::Normal,
            branch,
            ..RunSetup::default()
        })
        .collect();
    let rows = run_balance(&setups);
    assert_eq!(rows.len(), 3);
    for (index, row) in rows.iter().enumerate() {
        assert_eq!(row.branch, index, "分支序号应原样带回");
        assert!(row.wave >= 1, "第 {index} 条分支应至少进入第 1 波");
        assert!(row.max_hp > 0);
    }
    // 三条分支的 id 各不相同（分支表完整）。
    let monk = app_core::PlayerClass::Monk;
    let ids: Vec<&str> = monk.branches().iter().map(|branch| branch.id).collect();
    assert_eq!(ids, vec!["fist", "flow", "storm"]);
}
#[test]
fn balance_rows_carry_difficulty() {
    // `--balance --matrix` 依赖 BalanceRow.difficulty 区分三档；这里锁字段传递。
    let setups: Vec<RunSetup> = [
        app_core::Difficulty::Normal,
        app_core::Difficulty::Hard,
        app_core::Difficulty::Abyss,
    ]
    .into_iter()
    .map(|difficulty| RunSetup {
        frames: 180,
        class: app_core::PlayerClass::Warden,
        difficulty,
        ..RunSetup::default()
    })
    .collect();
    let rows = run_balance(&setups);
    assert_eq!(rows.len(), 3);
    let got: Vec<&str> = rows.iter().map(|row| row.difficulty.id()).collect();
    assert_eq!(got, vec!["normal", "hard", "abyss"]);
    for row in &rows {
        assert!(row.wave >= 1, "{} 应至少进入第 1 波", row.difficulty.id());
        assert!(row.max_hp > 0);
    }
}
