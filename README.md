# Ember Echo · 余烬回响

像素风 2.5D 俯视角的 Roguelike（类 ToME4），Rust + Bevy ECS。

核心玩法设想：动作有前摇，敌人可以威胁你，你可以用**反射 / 反制 / 打断**插进别人的动作——
不到最后一刻，谁也不知道战斗会怎么收场。

## 仓库结构

```
.
├── crates/
│   ├── prototype/       # 抽象机制层：不定义任何游戏内容
│   ├── game/            # 具体规则层：语义类型 + 规则常量 + 调度
│   ├── content/         # 配置化内容层：data/ 资产 + loader + 施法/体素/制造运行时
│   ├── app/             # 表现层 M1：窗口/像素渲染/输入/HUD/AI 编排（可玩切片）
│   ├── combat-flows/    # 流程验证：用 ToME4 战斗场景检验 prototype 完备性
│   └── test_config/     # 配置化 BSN 示例（配置 → 私有 enum → ScenePatch）
├── data/                # 游戏内容配置（77 个 .scn.json）+ visuals/ 像素素材（PixelForge 生成）
├── docs/                # 设计文档
│   ├── design/          #   机制 / 空间 / 时间 / 内容 / 技术规格 / 配置化内容层
│   └── README.md        #   文档索引
├── design/_research/    # 调研笔记（同类游戏、数值、环境交互）
└── research-env-sim/    # 外部仓库克隆（Brogue 源码），仅本地研究，不纳入版本库
```

## 三块分工

| crate | 只允许出现 | 不能出现 |
|---|---|---|
| `prototype` | trait、泛型、常量模板、通用系统 | 命中/闪避/HP/具体技能 |
| `game` | 语义 NewType、规则常量、具体动作与状态 | 通用机制的重复实现 |
| `content` | 资产类型、领域 loader、`data/` 配置、内容域运行时系统 | 通用机制的重复实现 |

`prototype` 依赖：`bevy_ecs` + `bevy_time` + `rand` + `variadics_please`。

`content` 是配置化内容层的生产实现（`crates/test_config` 只保留为 BSN 用法示例）：
**新领域 = 新资产目录 + 新 loader + 私有 enum**，详细规范见
[`docs/design/配置化内容层-v1.md`](docs/design/配置化内容层-v1.md)。

`combat-flows` 是一次性流程验证 crate：只依赖 `prototype`，用 ToME4 风格的
命中 / 四层减伤 / 动作 / 状态 / 投射物 / 反制场景检验机制层是否够用；
它**不是**最终规则层。完备性结论写在该 crate 的 `lib.rs` 文档里。

## 机制模块

| 模块 | 内容 |
|---|---|
| `value` | 定点 `Value`（1.0 = 1000）/ `Factor`（1.0 = 100）、四种修正、`Accumulator`、属性规格 |
| `stats` | `Stat`（基础属性 + 关系修正 + 缓存）、`Derived`（二级属性，不存 base） |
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

## 状态

- ✅ 机制层：值 / 属性 / 二级属性 / 时间 / 空间 / 随机 / 对抗 / 关系 / 动作调度
- ✅ 配置化内容层：8 个数据领域 + NPC 场景生成 + 施法/反应/打断 + 体素查询 + 制造系统
  （`data/` 74 个配置全量加载；规范见 `docs/design/配置化内容层-v1.md`）
- ✅ 225 个测试全绿（prototype 100 / game 10 / combat-flows 65 / content 50），零警告
- ⬜ 规则层：伤害抗性/护甲/部位、投射物飞行、AI 行为树（配置已就绪，系统待接）
- ⬜ 表现层：渲染、输入、UI、动画插值

## 许可

MIT OR Apache-2.0（见 `Cargo.toml`）。







