//! 分层约束的机器检查（见 `docs/design/工程约束-v1.md` §3/§5.3）。
//!
//! 规则实现与常量在 `xtask::rules`；本文件保留 5 条规则的测试，供
//! `cargo test --workspace` / `cargo test -p xtask` 直接运行。
//!
//! 断言都是"扫源码文本"级别的粗检查，目的不是完备，而是让**最容易被悄悄破坏**
//! 的那几条规则在 CI 里变红：领域 enum 的 match 边界、依赖方向、`#[allow]` 静默压制。

/// 规则实现返回 `Err(完整失败信息)`；测试只负责把它变成 panic。
fn assert_rule(result: Result<(), String>) {
    if let Err(message) = result {
        panic!("{message}");
    }
}

#[test]
fn domain_enums_are_only_matched_where_they_are_interpreted() {
    assert_rule(xtask::rules::domain_enums_are_only_matched_where_they_are_interpreted());
}

#[test]
fn test_fixture_crates_are_not_production_dependencies() {
    assert_rule(xtask::rules::test_fixture_crates_are_not_production_dependencies());
}

#[test]
fn mechanism_crates_only_depend_on_mechanisms() {
    assert_rule(xtask::rules::mechanism_crates_only_depend_on_mechanisms());
}

#[test]
fn domain_leaf_crates_only_depend_downwards() {
    assert_rule(xtask::rules::domain_leaf_crates_only_depend_downwards());
}

#[test]
fn source_uses_expect_not_allow() {
    assert_rule(xtask::rules::source_uses_expect_not_allow());
}
