# AGENTS.md · Rust / Bevy 编码约束

写给在本仓库写代码的 AI agent（也写给人类 reviewer）。**动手写 Rust 之前先读完 §2–§5。**

三份文档分工，不要各自造规则：

| 文档 | 管什么 |
|---|---|
| [`docs/design/工程约束-v1.md`](docs/design/工程约束-v1.md) | 数据与代码一致性、lint 政策；§1/§2 是旧分层口径（文首已标注历史） |
| 本文件 | Rust 语言写法、Bevy ECS 约定与静默 bug、测试与文档、评审顺序 |
| [`.agents/skills/rust-best-practices/SKILL.md`](.agents/skills/rust-best-practices/SKILL.md) | 同样的规则配上做法与反例（Agent Skill，可被支持的客户端自动加载） |

## 1. 项目速览

- **Rust 2024 / MSRV 1.95**，Bevy **0.20** ECS 的单机 Roguelike，CI 在 `windows-latest` 上跑。
- **架构目标（D33，2026-11-30 拍板）**：旧三 crate（`prototype` / `content` / `app`）全部退出，
  按 **机制层 → 领域层 → 表现层** 拆成小 crate；组合用 Bevy `Plugin`，差异用 trait 关联类型。
  完整的 crate 地图、迁移阶段与验收见
  [`docs/discussions/2026-11-30-新crate地图与迁移计划.md`](docs/discussions/2026-11-30-新crate地图与迁移计划.md)。
- **当前状态（2026-12-09，D33 P0–P5 拆包完成）**：`prototype` 已删除，旧 `content` / `app` 已按
  D33 全部拆成小 crate；两个组合根只剩装配职责：
  - 机制层（6 个）：`value` / `adjust` / `recompute` / `resource` / `rng` / `spatial`；
  - 领域层：`combat`（属性/池/动作/Effect trait 家族 + 时间原语 `time` + 对抗公式 `contest`）、
    `combat-rules`（战斗规则运行时 + NPC scene loader）、
    `talent`（天赋 schema + 组件 + loader）、`content-data`（纯 schema + loader）、
    `content-asset`（JSON/组合工具）、`voxel`、`crafting`；
  - 表现层：`app-core` / `app-visuals` / `app-sim` / `app-render` / `app-hud`；
  - 组合根：`content-bootstrap`（loader 注册 + 领域插件装配，约 130 行）、
    `app`（插件装配 + `main` + headless/QA，约 3.3k 行）。
  - `app-sim` 的场景模块已按职责拆分：`scene.rs` 只留编排（约 615 行），`scene/tables.rs`（Boss/主题/
    事件/NPC 外观数据表）、`scene/spawn.rs`（单位/波次/Boss 生成）、`scene/events.rs`
    （幕间事件/商店/奖励结算）、`scene/meta.rs`（跨局档案/单局存档）、
    `scene/class_passives.rs`（职业被动）、`scene/install.rs`（场景/体素/NPC 装配、重开/切幕、
    程序化地图，生成细节在 `install/generated.rs`）、`scene/run.rs`（波次状态机、掉落、挑战、
    局内偏好，子模块 `run/loot.rs` / `run/challenges.rs` / `run/prefs.rs`）、
    `scene/tests.rs`（玩法集成测试）各自独立。
  - **表现层直接依赖领域 crate**（`combat-rules` / `talent` / `content-data` 等）；
    `content-bootstrap` 只作为内容组合根（loader 注册 + 领域插件装配），仅 `app` 依赖它；
    迁移期 facade（旧 `content::combat` 等 re-export）已删除，不要再加回。
- **分支卫生**：PR / 分支合并进 `main` 后**立即删除远端分支**
  （`git push origin --delete <branch>`）、`git fetch --prune` 清 tracking ref，
  并移除对应 worktree；本地只保留 `main`、M2 参考 `backup/combat-v0-slice-b32e0fc`
  与明确要留的 WIP 分支。
- **机制层 / 领域基础 crate 里有的直接用**（时间原语在 `combat::time`、对抗公式在 `combat::contest`）；不够就改小 crate，不许在业务层另写一份。
  新逻辑不再有 `prototype` 这个落点（已删除），旧文档里提到它的地方按历史口径读。
- 数据驱动：数值与内容写在 `data/**.scn.json`，Rust 里只写规则与结构；配置是**内容输入**，
  不是架构核心（组合用 `Scene` / `bsn!`）。
- 中文写文档与注释，英文写标识符；模块顶部 `//!` 说明"负责什么、不负责什么"。

## 2. 硬规则

1. **错误是值，panic 是 bug。** 资产缺失、实体已消失、输入非法 → 返回 `Result` / `Option` / `continue`；
   `panic!` 只用于测试断言和"绝不可能发生"的不变量。
2. **`unwrap()` 只允许出现在测试里**（`clippy.toml` 已对 `#[test]` 放行）。生产代码用 `?`、
   `let ... else`、`expect("为什么这里不可能失败")`。**禁止先检查再 unwrap**（`is_some()` 后接 `unwrap()`）。
3. **不为了过借用检查而 `clone`。** 先试：命名中间量 / 块作用域缩短借用 / `mem::take` / 拆分结构体 /
   改用索引。确实需要复制时，注释说明代价。
4. **参数用最通用的借用类型。** `&str` 而不是 `&String`，`&[T]` 而不是 `&Vec<T>`，`&T` 而不是 `&Box<T>`；
   只有需要保存或消费时才拿 `T`。
5. **新写的公开签名不要 `bool` 参数。** 用两态 enum 或两个方法；缺失用 `Option`，不用 `-1`、`""` 哨兵。
   （存量 `damage_stages` / `spawn_unit` 两处待清理，见工程约束 §5.2 的暂缓表。）
6. **用类型表达语义。** newtype 区分单位与 ID，enum 表达互斥状态，`NonZero*` 只在内部用；
   一个概念只有一份定义（工程约束 §3）。
7. **公开项写 `///`；返回 `Result` 的写 `# Errors`，会 panic 的写 `# Panics`。**
   文档示例用 `?` 而不是 `unwrap()`——用户会照抄。
8. **注释解释 why。** 不留 `dbg!` / `todo!` / `unimplemented!`（CI 直接 `deny`）；
   魔法数字变成命名常量，并说明来源。
9. **抑制 lint 用 `#[expect(lint, reason = "...")]`**，禁止 `#[allow]`（有 lint 和测试双重拦截）；
   禁止 `#![deny(warnings)]`——由 CI 的 `-D warnings` 承担。
10. **依赖和 `unsafe` 都要理由。** 能复用 `[workspace.dependencies]` 就不新增；
    `unsafe_code = "forbid"`，确需 FFI 先改根 `Cargo.toml` 并给出 `// SAFETY:` 论证。

## 3. Bevy 0.20：不要对抗框架

Bevy 负责调用系统、构造参数，几条通用 Rust 建议在这里是错的：

- **系统参数按值取。** `Res<T>` / `ResMut<T>` / `Query<D, F>` / `Single<D, F>` / `Commands` /
  `Local<T>` / `MessageReader<M>` / `MessageWriter<M>` 本身就是借用；**不要改成 `&Res<T>`**。
  系统内部和它调用的普通函数仍然照常借用（传 `&Health`，不传整个 `Query`）。
- **用 `use bevy::prelude::*`。** 这是 Bevy 的文档写法，clippy 的 `wildcard_imports` 对 `prelude`
  有豁免；自己的模块不要 glob，也不要自造应用 prelude。
- **纯数据组件 / 资源可以 `pub` 字段**（`Health(pub u32)`）。只有字段之间存在不变量
  （比如"列表必须有序"）时才私有，并在构造时校验。
- **Query 复杂、系统参数多是正常的。** 根 `Cargo.toml` 已为 Bevy 关掉 `needless_pass_by_value` /
  `type_complexity` / `too_many_arguments`；**不要为了消警告拆系统**，也不要用 `SystemParam` 包装；
  参数组被多个系统复用时才派生 `SystemParam`。

## 4. ECS 的静默 bug（编译通过，运行时才炸）

每写一个系统都过一遍：

| 症状 | 原因 | 正确做法 |
|---|---|---|
| 首帧 panic，报 B0001 / B0002 | 同一系统的两个 `Query` 可能可变访问同一组件；或 `Res<T>` 与 `ResMut<T>` 并存 | 用 `With` / `Without` 让集合互斥；真重叠用 `ParamSet`。按业务规则选过滤条件，而不是"哪个能编译" |
| 看不到刚 spawn 的实体 | `Commands` 在同步点才应用 | 需要的系统显式排序（`.chain()` / `.after()` / 同一 `SystemSet`） |
| 偶尔算错、慢一帧 | 同一个 tuple 注册的系统**没有顺序** | 读写同一资源 / 消息 / 组件的系统放进同一 `SystemSet` 并 `chain()`（工程约束 §6.4） |
| 玩家死亡后崩游戏 | `Query::single()` 后接 `.unwrap()` | `Single<D, F>`（不满足时跳过该系统）或 `let Ok(..) = .. else { return }` |
| despawn 之后再发命令，崩 | 命令在实体消失后才应用 | 用 `try_insert` / `try_despawn`，或先确认存活 |
| 消息少读一帧 | `MessageReader` 每条只读一次；reader 排在 writer 之前就要等下一帧 | 需要同帧反应时把 reader 排在 writer 之后 |

## 5. 测试

- 纯逻辑单测放模块内 `#[cfg(test)] mod tests`；需要 `App` / 资产 / scene 的集成测试放 `tests/`，
  共享夹具放 `tests/common/mod.rs`。
- **修 bug 必须带一个能复现的测试**；断言要带值上下文：
  `assert_eq!(got, want, "input {input:?}")`。
- 驱动系统用无头 `App`：`App::new()` + 只初始化需要的资源 + 手动 `advance_by` 推进 `Time`；
  **不要** `DefaultPlugins`，不要 sleep，不要依赖真实时间。
- 每个 plugin 至少一个 smoke test：装上插件，`app.update()` 两次。缺资源和查询冲突只在系统第一次跑时
  暴露，逐个加系统的测试会全绿而插件首帧 panic。

## 6. 交付前必跑

```bash
cargo fmt --all
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

零警告是硬约束：CI（`.github/workflows/ci.yml`）三步任何一步失败即红。本地网络受限时加 `--offline`。

## 7. Lint 政策

根 `Cargo.toml` 的 `[workspace.lints]` 与根目录 `clippy.toml` 是**唯一配置点**，不要在 crate 里散落
`#![warn]` / `#![deny]`。已启用清单、暂缓项与暂缓原因见
[`工程约束-v1.md` §5.2](docs/design/工程约束-v1.md#52-workspace-lints根-cargotoml)。

两条硬要求：

- 新代码必须让 `clippy -- -D warnings` 保持绿色；**不要**通过调低 workspace lint 来"修"警告。
- 需要例外时，在**最窄的项**上写 `#[expect]` 并给出 reason：

```rust
#[expect(clippy::unwrap_used, reason = "字面量正则，编译期必然成功")]
```

`#[expect]` 在 lint 不再触发时会自己报 `unfulfilled_lint_expectations`，等于给豁免设了过期检查。

## 8. 评审顺序（review 别人或自检）

1. **会 panic 吗**：`unwrap` / 索引 / `single()` / 资产缺失。
2. **会静默错吗**：系统顺序、`Commands` 延迟、查询冲突、配置字段没有消费者（工程约束 §4）。
3. **概念重复了吗**：机制层小 crate（`value` / `adjust` / `recompute` / `resource` / `rng` /
   `spatial`）与领域基础 crate（`combat` 的 `time` / `contest` 模块）里有没有现成机制；`prototype` 已删除，只在历史文档/备份分支里出现，不是新代码的落点。
4. **数据写进代码了吗**：数值应在 `data/`，派生值不应手写。
5. **借用是否过度**：多余的 `clone`、`&String`、`Rc<RefCell<_>>`。
6. **文档与测试**：新行为有断言，公共项有 `///`，失败模式写进 `# Errors`。

## 9. 来源与许可

§2–§5 改编自 [BeautifulRust](https://github.com/morganlinton/BeautifulRust)
（MIT，© 2026 Morgan Linton，本仓库对齐的上游提交 `b9718436`）。上游把五份指南压缩成可执行规则：

- [Google Rust Style Guide](https://google.github.io/styleguide/rustguide.html)
- [Rust API Guidelines](https://rust-lang.github.io/api-guidelines/)
- [Effective Rust](https://www.lurklurk.org/effective-rust/)
- [Rust Design Patterns](https://rust-unofficial.github.io/patterns/)
- [Microsoft Pragmatic Rust Guidelines](https://microsoft.github.io/rust-guidelines/)

本仓库的差异：中文表述、按本项目分层与数据驱动改写、Bevy 0.20 约定，以及"零警告 + `#[expect]`"的
既有政策。英文原文与全部例子见上游 `skills/rust-best-practices/`。
