//! 仓库策略检查入口：`cargo xtask layering`。
//!
//! 规则实现在 [`xtask::rules`]，这里只做子命令分发与退出码：
//! 全部规则通过返回 0，任一失败打印违反项并返回 1（CI 可直接调用）。

use std::process::ExitCode;

use xtask::rules;

/// 子命令要跑的全部规则。新增规则时同步这里与 `tests/layering.rs`。
const CHECKS: &[(&str, fn() -> Result<(), String>)] = &[
    (
        "domain-enums",
        rules::domain_enums_are_only_matched_where_they_are_interpreted,
    ),
    (
        "fixtures-not-production",
        rules::test_fixture_crates_are_not_production_dependencies,
    ),
    (
        "mechanism-deps",
        rules::mechanism_crates_only_depend_on_mechanisms,
    ),
    (
        "domain-leaf-deps",
        rules::domain_leaf_crates_only_depend_downwards,
    ),
    ("expect-not-allow", rules::source_uses_expect_not_allow),
];

#[expect(clippy::print_stderr, reason = "命令行工具：用法与错误信息走 stderr")]
fn main() -> ExitCode {
    let mut args = std::env::args().skip(1);
    match args.next().as_deref() {
        Some("layering") => run_layering(),
        Some(other) => {
            eprintln!("未知子命令 `{other}`；用法：cargo xtask layering");
            ExitCode::FAILURE
        }
        None => {
            eprintln!("用法：cargo xtask layering");
            ExitCode::FAILURE
        }
    }
}

#[expect(
    clippy::print_stdout,
    reason = "命令行工具：规则通过时把结果写到 stdout"
)]
#[expect(
    clippy::print_stderr,
    reason = "命令行工具：规则失败时把违反项写到 stderr"
)]
fn run_layering() -> ExitCode {
    let mut failed = false;
    for (name, check) in CHECKS {
        match check() {
            Ok(()) => println!("ok: {name}"),
            Err(message) => {
                eprintln!("FAIL: {name}\n{message}");
                failed = true;
            }
        }
    }
    if failed {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}
