//! Ember Echo M1 入口。
//!
//! - 正常启动：`cargo run -p app`（打开窗口）
//! - 无头 smoke：`cargo run -p app -- --headless --frames 600`
//! - 无头半即时（决策槽暂停）：`cargo run -p app -- --headless --frames 600 --stg`
//! - 指定地图：`cargo run -p app -- --headless --frames 600 --map island_shallow`
//! - 截图基线：`cargo run -p app -- --screenshot docs/screenshots/combat.png --window-size 1280x720`
//! - 投影开关：`--projection iso|ortho`（只写 `app_core::Projection` 资源；默认 ortho，
//!   iso 仅作调试开关，渲染路径已在 P6 移除）

mod screenshot;

/// `--balance` 取样网格：7 职业（Normal）+ 3 个 Hard/词条对照点，固定帧数。
///
/// 全部确定性（固定步长 + 固定种子），用于人工复盘与文档基线；不是 CI 门禁（跑得久）。
/// `--balance --branches`：21 条职业分支 × Normal（每职业 3 条），用于分支平衡复盘。
/// `--balance --matrix`：7 职业 × 3 难度（Normal/Hard/Abyss），用于难度阶梯复盘。
/// `--balance --all`：三套网格一次跑完（约 12 分钟；人工复盘用，非 CI）。
#[expect(
    clippy::print_stdout,
    reason = "`--balance --all` 的分段标题就是 CLI 产品输出"
)]
fn run_balance_all(
    frames: u32,
    stg: bool,
    map_id: &str,
    difficulty: app_core::Difficulty,
    color_vision: app_core::ColorVision,
    challenges: &app_core::ChallengeChoice,
) {
    println!("=== BALANCE GRID: classes + controls ===");
    headless::print_balance(&headless::run_balance(&balance_grid(
        frames,
        stg,
        map_id,
        difficulty,
        color_vision,
        challenges,
    )));
    println!("=== BALANCE GRID: 21 branches ===");
    headless::print_balance(&headless::run_balance(&balance_branch_grid(
        frames,
        stg,
        map_id,
        color_vision,
    )));
    println!("=== BALANCE GRID: 3 difficulties x 7 classes ===");
    headless::print_balance(&headless::run_balance(&balance_matrix_grid(
        frames,
        stg,
        map_id,
        color_vision,
    )));
}
fn balance_matrix_grid(
    frames: u32,
    stg: bool,
    map_id: &str,
    color_vision: app_core::ColorVision,
) -> Vec<headless::RunSetup> {
    let mut setups = Vec::new();
    for class in app_core::PlayerClass::ALL {
        for difficulty in [
            app_core::Difficulty::Normal,
            app_core::Difficulty::Hard,
            app_core::Difficulty::Abyss,
        ] {
            setups.push(headless::RunSetup {
                frames,
                stg,
                map_id: map_id.to_string(),
                plan: app_core::RunPlan::default_acts(),
                difficulty,
                class,
                branch: 0,
                color_vision,
                challenges: app_core::ChallengeChoice::default(),
                endless: false,
                stress_enemies: 0,
            });
        }
    }
    setups
}
fn balance_branch_grid(
    frames: u32,
    stg: bool,
    map_id: &str,
    color_vision: app_core::ColorVision,
) -> Vec<headless::RunSetup> {
    let mut setups = Vec::new();
    for class in app_core::PlayerClass::ALL {
        for branch in 0..class.branches().len() {
            setups.push(headless::RunSetup {
                frames,
                stg,
                map_id: map_id.to_string(),
                plan: app_core::RunPlan::default_acts(),
                difficulty: app_core::Difficulty::Normal,
                class,
                branch,
                color_vision,
                challenges: app_core::ChallengeChoice::default(),
                endless: false,
                stress_enemies: 0,
            });
        }
    }
    setups
}
fn balance_grid(
    frames: u32,
    stg: bool,
    map_id: &str,
    difficulty: app_core::Difficulty,
    color_vision: app_core::ColorVision,
    challenges: &app_core::ChallengeChoice,
) -> Vec<headless::RunSetup> {
    let mut setups = Vec::new();
    for class in app_core::PlayerClass::ALL {
        setups.push(headless::RunSetup {
            frames,
            stg,
            map_id: map_id.to_string(),
            plan: app_core::RunPlan::default_acts(),
            difficulty,
            class,
            branch: 0,
            color_vision,
            challenges: challenges.clone(),
            endless: false,
            stress_enemies: 0,
        });
    }
    // 对照点：难度阶梯 + 挑战词条（验证难度/词条杠杆方向）。
    for (difficulty, challenges) in [
        (
            app_core::Difficulty::Hard,
            app_core::ChallengeChoice::default(),
        ),
        (
            app_core::Difficulty::Abyss,
            app_core::ChallengeChoice::default(),
        ),
        (
            app_core::Difficulty::Normal,
            app_core::ChallengeChoice::parse("glass_cannon"),
        ),
        (
            app_core::Difficulty::Normal,
            app_core::ChallengeChoice::parse("swarm"),
        ),
    ] {
        setups.push(headless::RunSetup {
            frames,
            stg,
            map_id: map_id.to_string(),
            plan: app_core::RunPlan::default_acts(),
            difficulty,
            class: app_core::PlayerClass::Pyromancer,
            branch: 0,
            color_vision,
            challenges,
            endless: false,
            stress_enemies: 0,
        });
    }
    setups
}

use app::{build_windowed_app_with_plan_and_size, headless};
use screenshot::ScreenshotPlugin;

/// 窗口版 App 构建：`--map` 指定单幕，否则默认五幕；分辨率来自 `--window-size`。
///
/// `projection` 来自 `--projection`，只覆盖 `app_core::Projection` 这一个资源；
/// 初始相机取景按它在 Startup 读取（之后 `render_terrain` 按轴对齐包围盒重算）。
fn windowed_app(
    map_id: &str,
    explicit_map: bool,
    resolution: Option<(u32, u32)>,
    projection: app_core::Projection,
) -> bevy::prelude::App {
    let plan = if explicit_map {
        app_core::RunPlan::single(map_id)
    } else {
        app_core::RunPlan::default_acts()
    };
    let mut app =
        build_windowed_app_with_plan_and_size(map_id, plan, resolution.unwrap_or((1280, 720)));
    app.insert_resource(projection);
    app
}

/// `--window-size 1280x720`：截图基线固定分辨率用；缺省/非法值回落 1280×720。
fn parse_window_size(args: &[String]) -> Option<(u32, u32)> {
    let raw = parse_arg(args, "--window-size")?;
    let (width, height) = raw.split_once('x')?;
    let width = width.parse::<u32>().ok()?;
    let height = height.parse::<u32>().ok()?;
    (width > 0 && height > 0).then_some((width, height))
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let map_id = app_core::MapChoice::from_args(&args);
    let explicit_map = args.iter().any(|arg| arg == "--map");
    let difficulty = app_core::Difficulty::from_args(&args);
    let class = parse_arg(&args, "--class")
        .and_then(|raw| app_core::PlayerClass::parse(&raw))
        .unwrap_or_default();
    let branch = parse_arg(&args, "--branch")
        .and_then(|raw| app_core::parse_branch(class, &raw))
        .unwrap_or(0);
    let color_vision = parse_arg(&args, "--colorblind")
        .and_then(|raw| app_core::ColorVision::parse(&raw))
        .unwrap_or_default();
    let challenges = parse_arg(&args, "--challenge")
        .map(|raw| app_core::ChallengeChoice::parse(&raw))
        .unwrap_or_default();
    // `--projection iso|ortho`：只写投影资源；非法值回落到默认（Ortho）。
    let projection = parse_arg(&args, "--projection")
        .and_then(|raw| app_core::Projection::parse(&raw))
        .unwrap_or_default();
    let endless = app_core::EndlessMode(args.iter().any(|arg| arg == "--endless"));
    // `--daily`：按 UTC 日期派生地图种子 + 当日挑战词条（跨机可复现的每日挑战）。
    let daily = args.iter().any(|arg| arg == "--daily").then(|| {
        let days = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |elapsed| elapsed.as_secs() / 86_400) as i64;
        app_core::daily_run(days)
    });
    // `--season`：按年月派生地图种子 + 2 词条组合（与每日挑战互斥，优先每日）。
    let season = (daily.is_none() && args.iter().any(|arg| arg == "--season")).then(|| {
        let days = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |elapsed| elapsed.as_secs() / 86_400) as i64;
        app_core::season_run(app_core::season_year_month(days))
    });
    if let Some(season) = season.as_ref() {
        #[expect(
            clippy::print_stdout,
            reason = "`--season` 需要在启动时打印本季种子与词条"
        )]
        {
            println!(
                "SEASON | {} | seed={} | challenges={}",
                season.label,
                season.seed,
                season.challenges.join(",")
            );
        }
    }
    let (map_id, explicit_map, challenges) = if let Some(daily) = daily.as_ref() {
        (
            app_core::MapChoice(format!("gen:{}", daily.seed)),
            true,
            app_core::ChallengeChoice::parse(&daily.challenge),
        )
    } else if let Some(season) = season.as_ref() {
        (
            app_core::MapChoice(format!("gen:{}", season.seed)),
            true,
            app_core::ChallengeChoice(season.challenges.clone()),
        )
    } else {
        (map_id, explicit_map, challenges)
    };
    if let Some(daily) = daily.as_ref() {
        #[expect(
            clippy::print_stdout,
            reason = "`--daily` 需要在启动时打印当日种子与词条"
        )]
        {
            println!(
                "DAILY | {} | seed={} | challenge={}",
                daily.label, daily.seed, daily.challenge
            );
        }
    }
    if args.iter().any(|arg| arg == "--headless") {
        let frames = parse_frames(&args);
        let stg = args.iter().any(|arg| arg == "--stg");
        let plan = if explicit_map {
            app_core::RunPlan::single(map_id.id())
        } else {
            app_core::RunPlan::default_acts()
        };
        // `--headless --summary [path]`：打印跨局档案 ASCII 战绩卡（可选写文件）。
        #[expect(
            clippy::print_stdout,
            reason = "`--summary` 的产品输出就是这份战绩卡和写盘提示"
        )]
        if args.iter().any(|arg| arg == "--summary") {
            let out = args
                .iter()
                .position(|arg| arg == "--summary-out")
                .and_then(|index| args.get(index + 1))
                .map(String::as_str);
            let text = headless::run_summary(out);
            println!("{text}");
            if let Some(out) = out {
                println!("SUMMARY saved: {out}");
            }
            return;
        }

        if args.iter().any(|arg| arg == "--acceptance") {
            // 端到端验收脚本：真实逻辑管线跑一遍关键链路，失败非 0 退出。
            let report = app::acceptance::run_acceptance();
            app::acceptance::print_acceptance(&report);
            if !report.passed() {
                std::process::exit(1);
            }
            return;
        }
        if let Some(index) = args.iter().position(|arg| arg == "--stress") {
            // `--stress [count]`：不给数量默认 60 个额外敌人。
            let enemies = args
                .get(index + 1)
                .and_then(|raw| raw.parse::<u32>().ok())
                .unwrap_or(60);
            let setup = headless::RunSetup {
                frames,
                stg,
                map_id: map_id.id().to_string(),
                plan,
                difficulty,
                class,
                branch,
                color_vision,
                challenges,
                endless: args.iter().any(|arg| arg == "--endless"),
                stress_enemies: enemies,
            };
            headless::print_stress(&headless::run_stress(setup, enemies));
        } else if args.iter().any(|arg| arg == "--balance") {
            if args.iter().any(|arg| arg == "--all") {
                run_balance_all(
                    frames,
                    stg,
                    map_id.id(),
                    difficulty,
                    color_vision,
                    &challenges,
                );
            } else {
                let setups = if args.iter().any(|arg| arg == "--branches") {
                    balance_branch_grid(frames, stg, map_id.id(), color_vision)
                } else if args.iter().any(|arg| arg == "--matrix") {
                    balance_matrix_grid(frames, stg, map_id.id(), color_vision)
                } else {
                    balance_grid(
                        frames,
                        stg,
                        map_id.id(),
                        difficulty,
                        color_vision,
                        &challenges,
                    )
                };
                headless::print_balance(&headless::run_balance(&setups));
            }
        } else {
            headless::run(
                frames,
                stg,
                map_id.id(),
                plan,
                difficulty,
                class,
                branch,
                color_vision,
                challenges,
            );
        }
    } else if let Some(index) = args.iter().position(|arg| arg == "--perf") {
        // 窗口版性能取样：`--perf [enemies] --frames N`（默认 100 敌人 / 240 采样帧）。
        let enemies = args
            .get(index + 1)
            .and_then(|raw| raw.parse::<u32>().ok())
            .unwrap_or(100);
        let mut app = windowed_app(
            map_id.id(),
            explicit_map,
            parse_window_size(&args),
            projection,
        );
        app.insert_resource(difficulty);
        app.insert_resource(app_core::ClassChoice(class));
        app.insert_resource(app_core::BranchChoice(branch));
        app.insert_resource(app_core::ColorMode(color_vision));
        app.insert_resource(challenges);
        app.insert_resource(endless);
        app::perf::install(&mut app, enemies, parse_frames(&args));
        app.run();
    } else {
        let path = parse_screenshot_path(&args);
        let mut app = windowed_app(
            map_id.id(),
            explicit_map,
            parse_window_size(&args),
            projection,
        );
        app.insert_resource(difficulty);
        app.insert_resource(app_core::ClassChoice(class));
        app.insert_resource(app_core::BranchChoice(branch));
        app.insert_resource(app_core::ColorMode(color_vision));
        app.insert_resource(challenges);
        app.insert_resource(endless);
        if let Some(daily) = daily {
            app.insert_resource(daily);
        }
        if let Some(season) = season {
            app.insert_resource(season);
        }
        if let Some(act) = parse_arg(&args, "--act").and_then(|raw| raw.parse::<usize>().ok()) {
            app.insert_resource(app_sim::scene::ActStart(act));
            // 深层截图（如虚空主题第 9 幕）需要更长的计划，否则场景加载失败。
            if act >= app_core::RunPlan::default_acts().acts.len() {
                app.insert_resource(app_core::RunPlan {
                    acts: vec![map_id.id().to_string(); act + 1],
                });
            }
        }
        if parse_arg(&args, "--colorblind").is_some() {
            app.insert_resource(app_core::ColorModeOverride(color_vision));
        }
        // 史书默认开启（#9）：结算页的 THIS RUN 区块不再依赖 `--story`。
        app.insert_resource(app_hud::StoryShowcase(true));
        // 截图自检：`--demo` 时注入一段演示账本，保证史书截图有内容可看。
        if args.iter().any(|arg| arg == "--demo") {
            let mut ledger = app_core::StoryLedger::default();
            for (kind, target, amount) in [
                (app_core::StoryKind::Chain, "Wolves", Some(4)),
                (app_core::StoryKind::EliteKill, "Elite Wolf", None),
                (app_core::StoryKind::BossKill, "TRIAD", None),
            ] {
                ledger.push(app_core::StoryEvent::new(
                    2,
                    4,
                    kind,
                    app_core::StoryRef::new("player", "你"),
                    app_core::StoryRef::new(target, target),
                    None,
                    amount,
                    false,
                ));
            }
            ledger.push(app_core::StoryEvent::new(
                2,
                4,
                app_core::StoryKind::Down,
                app_core::StoryRef::new("triad", "TRIAD"),
                app_core::StoryRef::new("player", "你"),
                None,
                None,
                false,
            ));
            app.insert_resource(ledger);
        }
        if let Some(path) = path {
            let demo = parse_arg(&args, "--demo");
            // 截图自检用独立档案：预置一份"老兵"进度，保证截图里的 meta 数字稳定，
            // 且不会污染玩家真实 profile。
            if let Some(profile) = seed_demo_profile() {
                app.insert_resource(profile);
            }
            app.add_plugins(ScreenshotPlugin::new(path).with_demo(demo));
        }
        app.run();
    }
}

/// 截图自检专用档案：每次重写一份固定进度的 profile，返回路径资源。
fn seed_demo_profile() -> Option<app_sim::scene::ProfilePath> {
    const DEMO_PROFILE: &str = r#"{
  "runs_started": 7,
  "runs_cleared": 2,
  "kills": 91,
  "gold_earned": 240,
  "best_act": 3,
  "best_wave": 6,
  "embers": 166,
  "upgrades": [],
  "achievements": [
    "boss_slayer",
    "chain_ten",
    "nine_lives",
    "perfect_three",
    "greedy",
    "full_kit",
    "shield_breaker",
    "theme_ember_clear",
    "theme_frost_clear"
  ],
  "boss_kills": 2,
  "cleared_themes": ["EMBER", "FROST"],
  "history": [
    { "act": 12, "wave": 4, "kills": 96, "cleared": false, "score": 1564, "class": "shade", "theme": "RUIN", "trials": 2 },
    { "act": 5, "wave": 6, "kills": 61, "cleared": true, "score": 1161, "class": "monk", "theme": "RUIN", "trials": 0 },
    { "act": 4, "wave": 2, "kills": 38, "cleared": false, "score": 438, "class": "ranger", "theme": "FROST", "trials": 1 }
  ],
  "daily_best": [
    { "date": "2026-12-06", "score": 1204, "cleared": true }
  ],
  "daily_streak": 3,
  "season_best": { "label": "SEASON 2026-12", "score": 1564, "cleared": true },
  "relics": ["templar_plate", "weaver_orb"],
  "sfx_muted": false
}"#;
    let path = std::path::Path::new("target/shots/demo-profile.json");
    std::fs::create_dir_all("target/shots").ok()?;
    std::fs::write(path, DEMO_PROFILE).ok()?;
    Some(app_sim::scene::ProfilePath(path.to_path_buf()))
}

/// `--screenshot <path>`：窗口版截图自检。
fn parse_screenshot_path(args: &[String]) -> Option<String> {
    parse_arg(args, "--screenshot")
}

/// `<flag> <value>` 形式的参数取值。
fn parse_arg(args: &[String], flag: &str) -> Option<String> {
    args.iter()
        .position(|arg| arg == flag)
        .and_then(|index| args.get(index + 1).cloned())
}

fn parse_frames(args: &[String]) -> u32 {
    args.iter()
        .position(|arg| arg == "--frames")
        .and_then(|index| args.get(index + 1))
        .and_then(|value| value.parse().ok())
        .unwrap_or(600)
}
