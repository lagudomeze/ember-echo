# Ember Echo · 余烬回响

像素风 2.5D 俯视角的 Roguelike（类 ToME4），Rust + Bevy ECS。

核心玩法设想：动作有前摇，敌人可以威胁你，你可以用**反射 / 反制 / 打断**插进别人的动作——
不到最后一刻，谁也不知道战斗会怎么收场。

**先看文档**：[目标与边界](docs/00-goal.md)｜[路线图与当前进度](docs/ROADMAP.md)｜[文档索引](docs/README.md)。

## 交付与验收

当前可玩版本的内容、操作、验收命令与已知限制见 [docs/DELIVERY.md](docs/DELIVERY.md)；
界面英文与中文设计术语的对照见 [docs/术语对照.md](docs/术语对照.md)。

## 仓库结构

```
.
├── AGENTS.md            # Rust / Bevy 编码约束（给 AI agent 与 reviewer）
├── crates/
│   # ---- 机制层：无游戏内容，可被任何领域复用 ----
│   ├── value/           # 定点 Milli / Factor / Accumulator
│   ├── adjust/          # 数值修正与关系来源
│   ├── recompute/       # 派生链 Final / Computable
│   ├── resource/        # 池与表盘（Pool / Gauge）
│   ├── rng/             # 随机源 / 骰子 / 概率
│   ├── spatial/         # 格子坐标 / 形状 / 占位 / 视线
│   # ---- 领域层：一条规则/一个职责一个 crate ----
│   ├── combat/          # 六主属性 → 九派生、三池、动作槽、Effect trait 家族、时间原语（`time`）、对抗公式（`contest`）
│   ├── combat-rules/    # 战斗规则运行时：属性块/装备/施法/反应/打断/天赋/投射物/效果
│   ├── content-asset/   # 内容资产机械工具：JSON、include 合并、Scene/Bundle 组合
│   ├── content-data/    # 纯配置 schema + 领域 loader（ai/damage/object/effect/variant）
│   ├── talent/          # 天赋 schema + 运行时组件 + ScenePatch loader
│   ├── crafting/        # 配方/工作台资产、背包组件、制造系统
│   ├── voxel/           # 体素资产/查询/破坏（自带 VoxelPlugin）
│   ├── content-bootstrap/ # 内容组合根：loader 注册 + 领域插件装配（约 130 行，仅 app 依赖）
│   # ---- 表现层：一种职责一个 crate ----
│   ├── app-core/        # 共享状态、调度 Set、格→世界坐标、显示名
│   ├── app-visuals/     # 程序化占位纹理、调色板、UnitLook 映射
│   ├── app-sim/         # 场景/输入/AI/玩法编排（无渲染后端，headless 可用）
│   ├── app-render/      # 等距地形/相机、单位 sprite、特效
│   ├── app-hud/         # 资源条、技能栏、战斗日志、波次/暂停
│   ├── app/             # 表现层组合根：插件装配 + main + headless
│   └── test_config/     # 配置化 BSN 示例（配置 → 私有 enum → ScenePatch）
├── data/                # 游戏内容：393 个 .scn.json + visuals/ 像素素材 + characters/ HD 角色图集
│                        #          + critters/ spell_of_mastery/ low_poly_blocks/ 外部素材
│                        #          + tiled/ 地图源文件（Tiled 管线，见 tools/）
│                        #          + scenes/ 场景配置（地图 + 出生点 + 波次）
│                        #          来源与许可：data/ASSETS.md
├── docs/                # 设计文档（入口：docs/README.md）
│   ├── 00-goal.md       #   目标与边界（唯一权威）
│   ├── ROADMAP.md       #   路线图与验收
│   ├── design/          #   机制 / 空间 / 时间 / 内容 / 技术规格 / 配置化内容层
│   ├── _research/       #   调研笔记（同类游戏、数值、环境交互）
│   └── discussions/     #   决策记录与讨论（D1-D41 在 2026-11-16-待决策清单 + 2026-11-30 地图）
└── research-env-sim/    # 外部仓库克隆（Brogue 源码），仅本地研究，不纳入版本库
```

## 分层（D33 crate 地图）

完整地图、迁移阶段与验收见
[新 crate 地图与迁移计划](docs/discussions/2026-11-30-新crate地图与迁移计划.md)。

```text
app（组合根）──> content-bootstrap（内容组合根）──> 领域 crate（combat / combat-rules / talent / …）
                     │                          │
   表现层 app-* ─────┘                          ▼
                              value / adjust / recompute / resource / rng / spatial
```

| 层 | crate | 规则 |
|---|---|---|
| 机制层 | `value` `adjust` `recompute` `resource` `rng` `spatial` | 不 import 领域层，不定义游戏语义（没有 HP / 命中 / 状态）；只依赖 `bevy_ecs` / `bevy_time` 等底层 |
| 领域层 | `combat`、`combat-rules`、`talent`、`content-data`、`content-asset`、`voxel`、`crafting`、`content-bootstrap` | 用机制层 trait + 类型组合规则；领域 crate 只能向下依赖，`content-bootstrap` 是内容组合根（约 130 行） |
| 表现层 | `app-core` → `app-visuals` → `app-sim` / `app-render` / `app-hud` → `app` | 一种职责一个 crate；`app` 只做插件装配与入口；表现层直连领域 crate（`combat-rules` / `talent` / `content-data`），`content-bootstrap` 只给 `app` 做内容装配 |

机器检查：`crates/xtask/tests/layering.rs`（`cargo xtask layering` 同源）锁住"机制层只依赖机制"、
"测试夹具不进生产依赖"、"`#[allow]` 必须带 reason"。

## 机制模块速查

| crate | 提供 |
|---|---|
| `value` | 定点 `Milli`（1.0 = 1000）/ `Factor`（1.0 = 10000）/ `Accumulator` |
| `adjust` | `Modifier`（Flat / Incr / More）、`Adjust<T>`、关系组 `EntitySpec` |
| `recompute` | `Final<T>` / `Computable` / `ComputedMut` / 标准重算系统 |
| `resource` | `Pool`（当前值 + 派生上限 + 自动截断）/ `Gauge`；`FillOnSpawn` |
| `rng` | `Random`（`rand::StdRng`）/ `Chance` |
| `spatial` | `TilePos` / `Shape` / `Footprint` / 视线 |

`timeline` / `contest` 已按"战斗基础"口径并入 `combat`（`combat::time` / `combat::contest`）。

## 三条关键决定

1. **时间连续推进 + 固定步长 60Hz**：反制/反射可以在任意时刻打断，不能跳到下一个事件。
2. **暂停不是排期，是状态**：玩家槽位为空 → 暂停；填上 action → 继续。没有"决策点时间表"。
3. **没有全局事件队列**：deadline 挂在实体上，despawn 即消失，零同步。

## 常用命令

```bash
cargo test --workspace --offline -j 2       # 全部测试（-j 2 防本机并发 rustc OOM）
cargo clippy --workspace --all-targets -j 2 -- -D warnings
cargo fmt --all -- --check
cargo doc --offline --open -p combat        # 单个领域 crate 的文档
cargo run -p app -- --headless --frames 600  # 连续推进 smoke（默认森林空地）
cargo run -p app -- --headless --frames 600 --map island_shallow  # 岛图场景
cargo run -p app -- --headless --frames 600 --map gen:42        # 程序化洞窟（同 seed 同地图）
cargo run -p app --offline -- --hard                            # 困难难度（需先通关 1 局解锁）
cargo run -p app --offline -- --screenshot target/shots/game.png # 窗口版截图自检（自动退出）
cargo run -p app --offline -- --screenshot target/shots/reward.png --demo reward # 指定界面截图（combat/trials/shield/event/shop/metashop/result/defeat/pause/profile/enemy_casts/aim_*）
pwsh tools/screenshots.ps1                                       # 重拍 docs/screenshots/ 全套 UI 基线（详见 docs/截图基线.md）
pwsh tools/screenshots.ps1 -Check                                # 与基线做像素差异回归对比
cargo run -p app --  # 窗口版（默认森林空地）；--map island_shallow 换岛图
cargo run -p app -- --headless --frames 600 --stg  # 半即时验收：决策槽暂停 + 施法/命中
```

## 给 AI agent 的约束

- [`AGENTS.md`](AGENTS.md)：Rust 写法、Bevy 0.20 约定、ECS 静默 bug、测试与文档、评审顺序。
- [`docs/design/工程约束-v1.md`](docs/design/工程约束-v1.md)：数据与代码一致性、lint 政策、
  旧实现的历史分层（重建期不作为新架构约束）。
- [`.agents/skills/rust-best-practices/SKILL.md`](.agents/skills/rust-best-practices/SKILL.md)：
  同规则的 Agent Skill 版本（支持 skills 的客户端会自动加载）。

## 状态

> 最新核对：2026-12-09（文档数字已按当前代码校准；本次只改文档，测试与 clippy
> 未重跑，以当次命令结果为准）。里程碑与验收见 [`docs/ROADMAP.md`](docs/ROADMAP.md)。

- ✅ **机制层已收口**：6 个机制 crate 承载数值/空间/随机原语（时间与对抗原语并入 `combat`），旧 `prototype` 已删除
- ✅ **数值/池收口（P1）**：属性块与资源池直接用 `combat::{stats,derived,pools}` +
  `adjust`/`recompute`/`resource`；旧 `content::resource` 重复实现已删除
- ✅ 配置化内容层：9 个数据领域 + NPC 场景生成 + 施法/反应/打断 + 体素查询 + 制造系统
  （`data/` 393 个配置全量加载；旧实现规范见 `docs/design/配置化内容层-v1.md`）
- ✅ 规则层：六项主属性 → 九项二级属性的派生链（数据只写输入）
- ✅ 规则接线：效果豁免（`Potency`）、AoE 衰减（`Falloff`）、装备生效（`Loadout` → 装备实体 → `Adjust`）
- ✅ **P2 战斗规则收口（完成）**：命中/豁免/时长/衰减已切到 `combat::contest`，随机源已切到 `rng`；
  伤害金额管线（`DamageEvent`/`DamageApplied`/`damage_stages`）已切到 `Milli`；
  `CombatStats` 快照已移除（伤害管线直读 `Final<T>`，组件只剩护甲穿透/韧性/暴击等旋钮）；
  暂停原因已统一为 `PauseReasons`；**action 实体化 S1/S2/S4 完成**（执行 = `ActionOf` + `CastState`
  实体，HUD/渲染/AI 改读关系）；**S3 窗口版完成**：`DecisionPausePlugin` 让玩家空闲时冻结逻辑时间，
  下意图/行动时推进（半即时节奏），headless 用 `--stg` 同样验收；**移动已升级为 action 实体**；**行动槽 gauge 已接入**（槽满才进入决策；AI 同规则节流；HUD 显示蓄力条）；**状态效果属性修正**已接入（buff/debuff 改 `Final<T>`，战吼已接玩家技能栏并进入 headless 实战循环；控制效果 frozen 已生效；行动槽按速度蓄满 + HUD 显示剩余秒数；效果变体家族全部有运行时解释；**打击反馈包**：顿帧 + 屏幕震动 + 受击闪白 + HP 残影条 + 伤害数字弹出 + 状态效果行；**交互清晰度包**：目标锁定环 + 反应倒计时 + 蓄满脉冲 + 命中火花；**信息即交互**：敌人前摇倒计时数字 + 技能格四态；**击杀与换波反馈**：死亡爆散 + 击倒提示 + 换波闪字；**聚能与危险反馈**：玩家前摇聚能环 + 低血红色边框心跳；**射程可视化**：虚线射程圈 + 锁定环绿/红 + HUD 射程提示；**节奏联动**：技能格 WAIT 态 + 敌方蓄力汇总；**连击**：CHAIN xN 三档配色 + 弹出；**完美时机**：PERFECT 弹窗 + 结算统计面板；**轮到你**：决策暂停时的 YOUR TURN 呼吸提示；**危险格预警**：敌人技能命中格高亮（读到"它会打哪"）；**日志分色**：按事件类型上色 + ASCII 前缀；**被动触发**：未命中累积"专注"（命中重置），Trigger 层数据驱动；**技能组合器**：火花对低血目标额外燃烧（条件执行树，数据驱动）；**位移技能**：冲锋（施法者冲到目标相邻格）、猛踹（击退 2 格，撞墙追加伤害+冻结）；技能栏扩到 7 格；**九命**：玩家致命伤害留 1–4 血一次，`NINE LIVES` 金色爆闪 + 强震动；**地表/元素反应**：造水术铺水洼、电击命中水洼转化为带电地表并施加濡湿（地表有覆盖层渲染）；**技能执行反馈**：施法头顶技能名弹出、位移残影 + 撞墙冲击、地表反应电光；**技能栏说明**：悬停技能格显示键位/消耗/冷却/射程；**元素配色**：伤害飘字按火/冰/电/毒/精神/真实分色，暴击提亮；地表覆盖层淡入淡出；新技能程序化像素图标（17 个技能：火花/火球/引燃/拦截/战吼/冲锋/猛踹/造水/电击/引爆/灼烧/火种/焚城/火墙/陨石/处决·烬/熔岩步；陨石与处决需要 CHAIN x3；熔岩步向落点踏步 1~2 格）；反应窗口时反制技能格金色脉冲；开局操作引导自动淡出；单位头顶状态色点；环境氛围粒子（带电地表电弧、燃烧余烬、濡湿水滴、冻结碎屑）；程序化地图（`--map gen[:seed]` 按 seed 轮换 Cave/Arena/Rift 三种布局，同 seed 同地图；岸边自动铺水洼地表，可被电击反应；清波奖励随机 3 选 1，奖励期间暂停刷波、数字键选择，tooltip 显示等级；击杀掉金币，波间商店可买药水/力量护符；第 4/5 波加入精英敌人（精英狼/精英弓手/精英盾卫，等级 3 属性全面强化）；第 6 波 Boss 按幕换主题（余烬领主→潮汐领主→霜语主母→毒母→余烬君主，裂隙领主用于无尽轮换）且有三阶段（阶段 2/3 解锁专属技能 + 召唤援军/狂暴）；**六个可玩职业 × 2 分支**（`--class` + `--branch`；分支开局送 1 条签名天赋，技能栏 18 格）；**色觉模式**（`C` 循环，伤害数字加类型字母）；**21 条元素反应**（油火爆炸/蒸汽/冰面/酸液/火势蔓延）；**部位护甲**（可破坏盾牌/甲壳 + 背刺/绕盾定向）；**诅咒装备**（高收益 + 负面词条）；**挑战词条**（`--challenge`，5 条可叠加）+ **无尽模式**（`--endless`）+ **6 个数据驱动幕间事件** + **玩家盾牌（副手槽/正面格挡）** + **无头平衡取样**（`--headless --balance`，脚本会喝药/风筝）+ **五幕各异 Boss** + **12 条成就** + **Boss 阶段专属技能** + **主动道具（`G` 火焰瓶 / `V` 陷阱）** + **程序化音效（含 Boss 阶段/破板/道具）** + **性能压力测试（`--headless --stress`）** + **无尽深度奖励曲线** + **窗口版性能取样（`--perf`）** + **敌人变体（余烬猎犬/霜灵）** + **事件发放装备（诅咒交易）** + **程序化地图主题（火山/冰窟）** + **16 条成就 / 精英 5 档词缀** + **9 个幕间事件（赌装备/伏击选项）** + **无尽深层威胁曲线（18 条成就）** + **端到端验收脚本（`--headless --acceptance`）** + **第 7 职业影刃（SHADE）** + **6 件诅咒装备 / 结算活跃度统计** + **档案/成就面板（`P`）** + **第 4 主题废墟 / 事件选项着色** + **21 条职业分支（7×3）** + **9 Boss 阵容（主题 Boss ×3）** + **主题事件 ×3 / 主题敌人组合** + **无尽深渊里程碑 / 20 条成就** + **Boss 入场/深渊/事件音效 + 结算世界标注** + **成就 toast（排队）/ 最佳对比 / 历史前 5 局** + **主题敌人 ×2** | **事件图标 / `--summary` 战绩卡**；**治疗后排 AI**（哥布林萨满）+ **召唤行为**（军阀召狼群）+ **成组协同站位**（前排挡线/后排保距）；中后期波次有施法型敌人「余烬侍僧」（火球/灼烧），精英带随机词缀（EMPOWERED：+2 力量/+2 护甲；RALLYING：+3 力量/+1 护甲），第 3-5 幕敌人每层 +2 力量/护甲；友方增益（empower/rally/传承）不吃目标豁免；`--hard` 困难难度（通关后解锁，敌人额外强化）；通关结算显示 S/A/B/C 评级；敌人会根据 AI 档案概率格挡/闪避/反射玩家技能（COUNTER! 演出）；Esc 暂停显示 PAUSED 遮罩与操作提示；F5 存档 / F9 读档（读档重打当前波，保留金币/血量/技能等级）；R 随时重开一局；M 静音；16 条跨局成就（HUD 显示 ACH n/16）；跨局 meta 进度（局数/击杀/最深幕/余烬，解锁起始金币与余烬传承；幕间 meta 商店可买永久升级；幕间随机事件（神龛/宝库：金币或 30 秒 empower）；Boss 击杀掉落装备并自动装备（戒指/护甲/头盔/武器/饰品），每件带稀有度（COMMON/RARE/EPIC）与随机词缀（+1/+2/+3 体质·力量·敏捷·法强）；清波奖励随机 3 选 1（含本局永久祝福：生机 +3 体质 / 专注 +10% 法强 +2 命中，可叠加）；商店可买治疗药水（上限 3，F 键饮用 +30 HP）；左侧 HUD 显示 GOLD / META / POTIONS / GEAR；焚城会留下火焰地表，站在上面每秒 4 点火焰伤害并叠加燃烧；窗口版程序化音效（rodio 合成，无素材依赖））
- ✅ **P3/P4 拆包完成**：`content-bootstrap` **127 行**（只剩 loader 注册 + 领域插件装配）；
  `app` 约 **3.3k 行**（插件装配 + main + headless/QA）；共 21 个小 crate
- ✅ 行动调度：`DecisionSlot` + `SimFlow` + 暂停联动已完成，见 ROADMAP §4
- ⬜ 表现层动画插值、UI 打磨、正式美术

## 许可

MIT OR Apache-2.0（见 `Cargo.toml`）。
