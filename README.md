# Ember Echo · 余烬回响

像素风 2.5D 俯视角的 Roguelike（类 ToME4），Rust + Bevy ECS。

核心玩法设想：动作有前摇，敌人可以威胁你，你可以用**反射 / 反制 / 打断**插进别人的动作——
不到最后一刻，谁也不知道战斗会怎么收场。

## 仓库结构

```
.
├── AGENTS.md            # Rust / Bevy 编码约束（给 AI agent 与 reviewer）
├── crates/
│   ├── prototype/       # 抽象机制层：不定义任何游戏内容
│   ├── content/         # 唯一的规则+内容运行时：data/ 资产 + loader + 战斗/体素/制造
│   ├── app/             # 表现层 M1：窗口/像素渲染/输入/HUD/AI 编排（可玩切片）
│   └── test_config/     # 配置化 BSN 示例（配置 → 私有 enum → ScenePatch）
├── data/                # 游戏内容配置（77 个 .scn.json）+ visuals/ 像素素材（PixelForge 生成）
├── docs/                # 设计文档
│   ├── design/          #   机制 / 空间 / 时间 / 内容 / 技术规格 / 配置化内容层
│   ├── _research/       #   调研笔记（同类游戏、数值、环境交互）
│   └── README.md        #   文档索引
└── research-env-sim/    # 外部仓库克隆（Brogue 源码），仅本地研究，不纳入版本库
```

## 分层

**只有一条运行时**：`content`。`prototype` 是它依赖的机制库，`app` 是它的表现层；
`test_config` 是 BSN 用法示例，不参与生产。详见
[`docs/design/工程约束-v1.md`](docs/design/工程约束-v1.md)。

| crate | 只允许出现 | 不能出现 |
|---|---|---|
| `prototype` | trait、泛型、常量模板、通用系统 | 游戏内容、资产、具体技能 |
| `content` | 语义类型、规则常量、资产类型、loader、`data/` 配置、内容运行时系统 | 通用机制的重复实现（改用 `prototype`） |
| `app` | 窗口、渲染、输入、HUD、AI 编排 | 权威游戏状态（全部来自 `content`） |

`prototype` 依赖：`bevy_ecs` + `bevy_time` + `rand` + `variadics_please`；
`content` 依赖 `bevy`（asset/scene/ecs）+ `prototype` + `serde`。

`content` 是配置化内容层的生产实现（`crates/test_config` 只保留为 BSN 用法示例）：
**新领域 = 新资产目录 + 新 loader + 私有 enum**，详细规范见
[`docs/design/配置化内容层-v1.md`](docs/design/配置化内容层-v1.md)。

`combat-flows`（ToME4 流程验证夹具）已于 2026-11-10 删除：它的机制全部迁进
`content`，耐久断言搬成了 `content` 的测试（尤其 `tests/scene_flow.rs` 的全链路）。
数值规格留在 [`docs/design/战斗数值契约-v1.md`](docs/design/战斗数值契约-v1.md)。

## 机制模块

| 模块 | 内容 |
|---|---|
| `value` | 定点 `Value`（1.0 = 1000）/ `Factor`（1.0 = 100）、四种修正、`Accumulator`、属性规格 |
| `base` | `BaseStat`（存 `Raw` + 缓存 `Final` + 关系修正 `Adjust`） |
| `computed` | `Computed`（不存 base，只由上游 `Final` 派生出 `Final`） |
| `resource` | `Pool`（当前值 + 派生上限 + 自动截断）/ `Gauge`（current/target/diff）；`PoolView` / `PoolViewMut` |
| `time` | `ExpiresAt(Duration)` + 到期系统；模拟跑在 Bevy `Time<Fixed>` |
| `spatial` | `TilePos` / `Shape` / `Footprint` / 视线 |
| `random` | `Random`（`rand::StdRng`）/ `Dice` / `Chance` |
| `combat` | `Contest`（差值→概率）/ `Potency`（差值→倍率）/ `ScaledDuration` / `Falloff` |
| `relationship` | `restore_empty`：`RelationshipTarget` 空集合自动补回 |
| `action` | `Deadline`（到点）/ `DecisionSlot`（槽位空即暂停） |

## 三条关键决定

1. **时间连续推进 + 固定步长 60Hz**：反制/反射可以在任意时刻打断，不能跳到下一个事件。
2. **暂停不是排期，是状态**：玩家槽位为空 → 暂停；填上 action → 继续。没有"决策点时间表"。
3. **没有全局事件队列**：deadline 挂在实体上，despawn 即消失，零同步。

## 常用命令

```bash
cargo test --offline          # 全部测试
cargo test --offline -p prototype
cargo doc --offline --open -p prototype
```

## 给 AI agent 的约束

- [`AGENTS.md`](AGENTS.md)：Rust 写法、Bevy 0.20 约定、ECS 静默 bug、测试与文档、评审顺序。
- [`docs/design/工程约束-v1.md`](docs/design/工程约束-v1.md)：分层、唯一运行时、数据与代码一致性、lint 政策。
- [`.agents/skills/rust-best-practices/SKILL.md`](.agents/skills/rust-best-practices/SKILL.md)：
  同规则的 Agent Skill 版本（支持 skills 的客户端会自动加载）。

## 状态

- ✅ 机制层：值 / 属性 / 二级属性 / 时间 / 空间 / 随机 / 对抗 / 关系 / 动作调度
- ✅ 配置化内容层：9 个数据领域 + NPC 场景生成 + 施法/反应/打断 + 体素查询 + 制造系统
  （`data/` 79 个配置全量加载；规范见 `docs/design/配置化内容层-v1.md`）
- ✅ 241 个测试全绿（prototype 100 / content 108 / app 33），3 个 ignored
- ✅ `cargo fmt --check` 通过、`clippy --workspace --all-targets -- -D warnings` 零警告，CI 强制
- ✅ 分层约束有机器检查（`crates/content/tests/layering.rs`），规则见 `docs/design/工程约束-v1.md`
- ✅ 规则层：六项主属性 → 九项二级属性的 `BaseStat → Computed → Final` 派生链（数据只写输入）
- ✅ 资源层：生命/耐力/法力走 `prototype` 的 `Pool`，上限由主属性派生
- ✅ 时间层：施法相位与效果到期/周期走 `Deadline`/`ExpiresAt` 绝对时刻；效果是实体
- ✅ 规则接线：效果豁免（`Potency`）、AoE 衰减（`Falloff`）
- ⬜ 规则层：装备生效、行动调度
- ⬜ 表现层：动画插值、UI 打磨

## 许可

MIT OR Apache-2.0（见 `Cargo.toml`）。







