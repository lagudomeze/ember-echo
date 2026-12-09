//! 仓库策略检查（见 `docs/design/工程约束-v1.md` §3/§5.3）。
//!
//! 这里的检查都是"扫源码文本"级别的粗检查，目的不是完备，而是让**最容易被悄悄破坏**
//! 的那几条规则在 CI 里变红：领域 enum 的 match 边界、依赖方向、`#[allow]` 静默压制。
//!
//! 规则常量与判定逻辑只在这里维护：
//! - `cargo xtask layering` 逐条运行并打印结果；
//! - `tests/layering.rs` 用同样的函数做断言，`cargo test --workspace` 会跑到。
//!
//! 不负责：编译期无法表达的规则（例如运行时字段消费者），那些由设计与评审兜底。

pub mod rules {
    use std::path::{Path, PathBuf};

    /// 仓库根目录：`CARGO_MANIFEST_DIR` = `crates/xtask`，上两级即仓库根。
    fn repo_root() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("..")
    }

    /// 递归收集 `dir` 下的 `.rs` 文件（跳过 `target/` 与 `.git/`）。
    fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let name = entry.file_name();
            if name == "target" || name == ".git" {
                continue;
            }
            if path.is_dir() {
                rust_files(&path, out);
            } else if path.extension().is_some_and(|ext| ext == "rs") {
                out.push(path);
            }
        }
    }

    fn all_rust_files() -> Vec<PathBuf> {
        let mut files = Vec::new();
        rust_files(&repo_root().join("crates"), &mut files);
        files.sort();
        files
    }

    /// 去掉行注释与块注释，避免文档里举例的 `EffectTick::Damage` 被当成代码。
    fn strip_comments(source: &str) -> String {
        let mut out = String::with_capacity(source.len());
        let mut chars = source.chars().peekable();
        let mut in_line = false;
        let mut block_depth = 0usize;

        while let Some(ch) = chars.next() {
            if in_line {
                if ch == '\n' {
                    in_line = false;
                    out.push(ch);
                }
                continue;
            }
            if block_depth > 0 {
                if ch == '*' && chars.peek() == Some(&'/') {
                    chars.next();
                    block_depth -= 1;
                } else if ch == '/' && chars.peek() == Some(&'*') {
                    chars.next();
                    block_depth += 1;
                }
                continue;
            }
            if ch == '/' && chars.peek() == Some(&'/') {
                chars.next();
                in_line = true;
                continue;
            }
            if ch == '/' && chars.peek() == Some(&'*') {
                chars.next();
                block_depth = 1;
                continue;
            }
            out.push(ch);
        }
        out
    }

    fn rel(path: &Path) -> String {
        path.strip_prefix(repo_root())
            .unwrap_or(path)
            .to_string_lossy()
            .replace('\\', "/")
    }

    /// 只保留被测 crate 的生产代码：跳过测试夹具与测试文件，并截掉 `#[cfg(test)]` 之后的部分。
    ///
    /// 测试里构造资产、断言 enum 取值是正常写法，不属于"跨领域 match"。
    fn production_source(path: &Path) -> Option<String> {
        let path_text = rel(path);
        if path_text.contains("/test_config/") {
            return None;
        }
        if path_text.contains("/tests/") {
            return None;
        }
        let source = std::fs::read_to_string(path).ok()?;
        let code = match source.find("#[cfg(test)]") {
            Some(index) => source[..index].to_string(),
            None => source,
        };
        Some(code)
    }

    // -----------------------------------------------------------------------
    // 1. 领域私有 enum 只允许在"定义文件的 loader"和"它的运行时解释处"被 match
    // -----------------------------------------------------------------------

    /// (enum 名, 允许出现 `Enum::` 的文件后缀白名单)
    const DOMAIN_ENUMS: &[(&str, &[&str])] = &[
        (
            "TalentKind",
            &[
                "talent/src/lib.rs",
                "combat-rules/src/combat/systems/cast.rs",
                "combat-rules/src/combat/systems/talent_effect.rs",
            ],
        ),
        ("ScalingCurve", &["talent/src/lib.rs"]),
        (
            "InterruptClass",
            &["talent/src/lib.rs", "combat-rules/src/combat/interrupt.rs"],
        ),
        (
            "ReactKind",
            &[
                "talent/src/lib.rs",
                "combat-rules/src/combat/systems/reaction.rs",
            ],
        ),
        (
            "TargetShape",
            &["talent/src/lib.rs", "combat-rules/src/combat/projectile.rs"],
        ),
        (
            "ProjectileBehavior",
            &["talent/src/lib.rs", "combat-rules/src/combat/projectile.rs"],
        ),
        (
            "EffectTick",
            &[
                "content-data/src/loaders/effect_loader.rs",
                "combat-rules/src/combat/effect_runtime.rs",
            ],
        ),
        (
            "Stacking",
            &[
                "content-data/src/loaders/effect_loader.rs",
                "combat-rules/src/combat/effect_runtime.rs",
            ],
        ),
        (
            "AmountKind",
            &[
                "content-data/src/loaders/effect_loader.rs",
                "combat-rules/src/combat/effect_runtime.rs",
            ],
        ),
        ("ObjectKind", &["content-data/src/loaders/object_loader.rs"]),
        ("EquipSlot", &["content-data/src/loaders/object_loader.rs"]),
        (
            "VoxelShape",
            &[
                "voxel/src/loader.rs",
                "voxel/src/systems.rs",
                "voxel/src/generator.rs",
            ],
        ),
        (
            "RecipeKind",
            &["crafting/src/loader.rs", "crafting/src/systems.rs"],
        ),
        ("WorkbenchKind", &["crafting/src/loader.rs"]),
    ];

    /// # Errors
    ///
    /// 有领域私有 enum 在定义/解释处之外被 `match` 时返回违反清单。
    pub fn domain_enums_are_only_matched_where_they_are_interpreted() -> Result<(), String> {
        let files = all_rust_files();
        let mut violations = Vec::new();

        for (name, allowed) in DOMAIN_ENUMS {
            let needle = format!("{name}::");
            for file in &files {
                let Some(source) = production_source(file) else {
                    continue;
                };
                let code = strip_comments(&source);
                if !code.contains(&needle) {
                    continue;
                }
                let path = rel(file);
                if allowed.iter().any(|suffix| path.ends_with(suffix)) {
                    continue;
                }
                violations.push(format!("{path} 使用了 {needle}"));
            }
        }

        if violations.is_empty() {
            Ok(())
        } else {
            Err(format!(
                "领域私有 enum 只允许在定义处与解释处被 match（工程约束 §3）：\n  {}",
                violations.join("\n  ")
            ))
        }
    }

    // -----------------------------------------------------------------------
    // 2. 依赖方向：测试夹具不参与生产，机制层不依赖表现层
    // -----------------------------------------------------------------------

    /// # Errors
    ///
    /// 生产 crate 依赖了测试夹具 `test_config` 时返回违反清单。
    pub fn test_fixture_crates_are_not_production_dependencies() -> Result<(), String> {
        let manifests = [
            "crates/content-bootstrap/Cargo.toml",
            "crates/app/Cargo.toml",
        ];
        let fixtures = ["test_config"];
        let mut violations = Vec::new();

        for manifest in manifests {
            let text = std::fs::read_to_string(repo_root().join(manifest)).unwrap_or_default();
            for fixture in fixtures {
                if text.contains(fixture) {
                    violations.push(format!("{manifest} 依赖了测试夹具 {fixture}"));
                }
            }
        }

        if violations.is_empty() {
            Ok(())
        } else {
            Err(format!(
                "测试夹具不得被生产 crate 依赖（工程约束 §1）：\n  {}",
                violations.join("\n  ")
            ))
        }
    }

    /// 机制层 crate 的依赖白名单：只能依赖机制层其他 crate + 少数底层库。
    ///
    /// # Errors
    ///
    /// 机制层 crate 出现白名单外的依赖时返回违反清单。
    pub fn mechanism_crates_only_depend_on_mechanisms() -> Result<(), String> {
        /// 机制层 crate 全表（新 crate 加进来时同步这里）。
        const MECHANISMS: &[&str] = &["adjust", "recompute", "resource", "rng", "spatial", "value"];
        /// 机制层允许的外部依赖。
        const EXTERNAL: &[&str] = &[
            "bevy_app",
            "bevy_asset",
            "bevy_ecs",
            "bevy_reflect",
            "bevy_time",
            "rand",
            "serde",
            "variadics_please",
        ];
        /// 只允许出现在 `[dev-dependencies]` 的依赖（测试夹具专用）。
        const DEV_ONLY: &[&str] = &["serde_json"];

        let mut violations = Vec::new();
        for crate_name in MECHANISMS {
            let manifest = format!("crates/{crate_name}/Cargo.toml");
            let Some(text) = std::fs::read_to_string(repo_root().join(&manifest)).ok() else {
                continue;
            };
            let mut section = String::new();
            for line in text.lines() {
                let line = line.trim();
                if line.starts_with('[') {
                    section = line.to_string();
                    continue;
                }
                let in_deps = section == "[dependencies]" || section == "[dev-dependencies]";
                if !in_deps || line.is_empty() || line.starts_with('#') {
                    continue;
                }
                let Some(dep) = line.split(['.', ' ', '=']).next() else {
                    continue;
                };
                if MECHANISMS.contains(&dep) || EXTERNAL.contains(&dep) {
                    continue;
                }
                if section == "[dev-dependencies]" && DEV_ONLY.contains(&dep) {
                    continue;
                }
                violations.push(format!("{crate_name} -> {dep}"));
            }
        }

        if violations.is_empty() {
            Ok(())
        } else {
            Err(format!(
                "机制层 crate 只允许依赖机制层与 {EXTERNAL:?}，发现：{violations:?}（D33）"
            ))
        }
    }

    /// 领域叶子 crate：只能依赖机制层 + 更底层的领域 crate + bevy/serde。
    ///
    /// 锁的是"领域 crate 不反向依赖组合根"：`voxel` 不能 import `content` / `combat`，
    /// `content-asset` 不能 import 任何领域 crate。
    ///
    /// # Errors
    ///
    /// 领域 crate 出现白名单外的依赖时返回违反清单。
    pub fn domain_leaf_crates_only_depend_downwards() -> Result<(), String> {
        /// 机制层 crate（叶子可以依赖它们）。
        const MECHANISMS: &[&str] = &["adjust", "recompute", "resource", "rng", "spatial", "value"];
        /// 允许的外部依赖（领域 crate 可以用完整 Bevy + serde）。
        const EXTERNAL: &[&str] = &["bevy", "serde", "serde_json"];
        /// 只允许出现在 `[dev-dependencies]` 的依赖。
        const DEV_ONLY: &[&str] = &["serde_json"];
        /// `(crate, 允许依赖的更底层领域 crate)`。
        ///
        /// `app-render -> app-hud` 只出现在 `[dev-dependencies]`（渲染集成测试要装配完整表现层）。
        const POLICIES: &[(&str, &[&str])] = &[
            ("app-core", &[]),
            (
                "app-sim",
                &[
                    "app-core",
                    "app-visuals",
                    "combat",
                    "combat-rules",
                    "content-asset",
                    "content-bootstrap",
                    "content-data",
                    "talent",
                    "voxel",
                ],
            ),
            ("app-visuals", &[]),
            (
                "app-hud",
                &[
                    "app-core",
                    "app-visuals",
                    "combat",
                    "combat-rules",
                    "content-data",
                    "talent",
                ],
            ),
            (
                "app-render",
                &[
                    "app-core",
                    "app-hud",
                    "app-visuals",
                    "combat",
                    "combat-rules",
                    "content-asset",
                    "content-bootstrap",
                    "content-data",
                    "talent",
                    "voxel",
                ],
            ),
            ("content-asset", &[]),
            ("content-data", &["content-asset"]),
            ("talent", &["combat", "content-asset", "content-data"]),
            (
                "combat-rules",
                &["combat", "content-asset", "content-data", "talent", "voxel"],
            ),
            ("crafting", &["combat", "content-asset", "content-data"]),
            ("voxel", &["content-asset"]),
        ];

        let mut violations = Vec::new();
        for (crate_name, lower) in POLICIES {
            let manifest = format!("crates/{crate_name}/Cargo.toml");
            let Some(text) = std::fs::read_to_string(repo_root().join(&manifest)).ok() else {
                violations.push(format!("{crate_name}: 清单缺失 {manifest}"));
                continue;
            };
            let mut section = String::new();
            for line in text.lines() {
                let line = line.trim();
                if line.starts_with('[') {
                    section = line.to_string();
                    continue;
                }
                let in_deps = section == "[dependencies]" || section == "[dev-dependencies]";
                if !in_deps || line.is_empty() || line.starts_with('#') {
                    continue;
                }
                let Some(dep) = line.split(['.', ' ', '=']).next() else {
                    continue;
                };
                let allowed = MECHANISMS.contains(&dep)
                    || EXTERNAL.contains(&dep)
                    || lower.contains(&dep)
                    || (section == "[dev-dependencies]" && DEV_ONLY.contains(&dep));
                if !allowed {
                    violations.push(format!("{crate_name} -> {dep}"));
                }
            }
        }

        if violations.is_empty() {
            Ok(())
        } else {
            Err(format!(
                "领域叶子 crate 只能依赖机制层/更底层领域/{EXTERNAL:?}，发现：{violations:?}（D33）"
            ))
        }
    }

    // -----------------------------------------------------------------------
    // 3. 源码里禁止 `#[allow]` 静默压制（统一用带 reason 的 `#[expect]`）
    // -----------------------------------------------------------------------

    /// # Errors
    ///
    /// `src/` 下出现 `#[allow(...)]` / `#![allow(...)]` 时返回违反清单。
    pub fn source_uses_expect_not_allow() -> Result<(), String> {
        let mut violations = Vec::new();
        for file in all_rust_files() {
            let path = rel(&file);
            if path.ends_with("tests/layering.rs") || !path.contains("/src/") {
                continue;
            }
            let source = std::fs::read_to_string(&file).unwrap_or_default();
            for (index, line) in source.lines().enumerate() {
                let trimmed = line.trim_start();
                if trimmed.starts_with("#[allow(") || trimmed.starts_with("#![allow(") {
                    violations.push(format!("{path}:{}", index + 1));
                }
            }
        }

        if violations.is_empty() {
            Ok(())
        } else {
            Err(format!(
                "禁止用 #[allow] 静默压制 lint，改用 `#[expect(lint, reason = \"...\")]`（工程约束 §5.2）：\n  {}",
                violations.join("\n  ")
            ))
        }
    }
}
