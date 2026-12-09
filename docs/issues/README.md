# UI 交互改进 · Issue 清单

> **状态**：草案（2026-12-06），等待确认后拆成 GitHub issue。
> **范围**：只讨论交互与表现层方案，**不直接修改代码**；数值公式、战斗结算规则不在本清单内。
> **来源**：用户 5 点反馈——
> ① 用 Kenney 两套 UI 素材重做界面；② 技能最多 10 个、按职业分；
> ③ 只有暂停决策时才能点技能，点完先选目标、不要立刻走时间；
> ④ 点击地点移动，并显示白色点状路径；⑤ 选目标时显示技能范围，超距给出不能施法的提示。

---

## 0. 结论先行

这不是“换一套皮”就能解决的问题。当前代码里有 **3 个会直接破坏交互预期的功能性缺陷**：

| # | 缺陷 | 证据 | 影响 |
|---|---|---|---|
| A | **点击 HUD 会穿透到世界**：点技能格 / 面板时，左键同时被当成“对光标格施放 2 号技能” | [`input.rs`](../../crates/app-sim/src/input.rs#L318-L346) 只读鼠标按键，不检查 UI 命中 | 点技能栏会朝面板后面的地面放火球；点暂停/奖励面板也可能排队一次施法 |
| B | **技能栏上限 18，但默认法师实际有 20 条天赋** | [`SKILL_SLOTS = 18`](../../crates/app-hud/src/skill_bar.rs#L23)、[`skill_keys()` 18 个](../../crates/app-sim/src/input.rs#L97-L118)、EMBER 分支送 2 条（[`BRANCHES`](../../crates/app-core/src/shared/class.rs#L107-L113)），测试明确断言 20（[`scene/tests.rs`](../../crates/app-sim/src/scene/tests.rs#L2822)） | 第 19/20 条 `ember_burst` / `oil_flask` 没有键位、没有格子，默认局即不可用 |
| C | **行动槽只约束 UI 文案，不约束输入**：`WAIT 62%` 时按技能/移动仍然生效；反应技 `intercept` 占一个“READY”格却永远不能主动施放 | [`skill_slot_state`](../../crates/app-hud/src/skill_bar.rs#L187-L208) 声称“槽没满时按什么键都不会出手”；[`player_cast_intent_system`](../../crates/app-sim/src/gameplay.rs#L464-L572)、[`spawn_move_actions`](../../crates/app-sim/src/move_action.rs#L47-L141) 都没有行动槽检查；`cast_start_system` 明确拒绝反应技（[`cast.rs`](../../crates/combat-rules/src/combat/systems/cast.rs#L86)） | “轮到你”的节奏被绕过；技能格显示的状态不可信 |

因此建议的顺序是：**先修输入路由与决策态（A/C），再压技能数量（B），最后换皮与提示**。
先做皮肤会把上述问题一起“美化”得更难发现。

---

## 1. Issue 一览

| ID | 标题 | 优先级 | 规模 | 依赖 | 对应用户反馈 |
|---|---|---|---|---|---|
| [UI-01](UI-01-kenney-ui-pack.md) | 接入 Kenney UI Pack（Adventure + RPG Expansion） | P1 | L | UI-06 | ① |
| [UI-02](UI-02-skill-cap-10.md) | 固定 10 格可配置快捷栏、反应技分离、修复 20 条溢出 | P0 | L | UI-06 / UI-03 | ② |
| [UI-03](UI-03-decision-targeting.md) | 决策态：点技能 → 瞄准 → 确认，确认前不走时间 | P0 | L | UI-06 | ③ |
| [UI-04](UI-04-click-to-move.md) | 点击地面移动 + 白色点状路径预览 | P1 | L | UI-06 / UI-03 | ④ |
| [UI-05](UI-05-range-preview.md) | 技能范围/形状/AoE 预览与超距拒绝反馈 | P0 | L | UI-03 / UI-06 | ⑤ |
| [UI-06](UI-06-ui-pointer-isolation.md) | UI 指针命中隔离与新鼠标语义 | P0 | M | 无 | ③④⑤ 的前置 |
| [UI-07](UI-07-class-grouping.md) | 职业分组、技能书与固定 10 格换装 | P1 | L | UI-02 | ② |
| [UI-08](UI-08-decision-hud-hints.md) | 决策态 HUD、上下文提示与键位收敛 | P1 | M | UI-03 / UI-06 | ③④⑤ 的可读性 |
| [UI-09](UI-09-enemy-cast-info.md) | 敌方施法信息与威胁范围提示 | P1 | M/L | UI-05 / UI-06 / UI-08 | 敌方攻击范围/施法信息 |

> 优先级口径：**P0 = 当前交互会误导/失效**；**P1 = 用户明确要求、直接改善手感**；**P2 = 信息组织与长期可维护性**。

---

## 2. 建议落地顺序

### Sprint 1 · 让输入可信（P0）

1. **UI-06**：UI 命中隔离、点击/悬停路由、去掉“左右键直接施法”的旧语义。
2. **UI-03**：决策态状态机；技能点击只进入瞄准、不填决策槽；确认才写 `PlayerCastIntent`。
3. **UI-05**：瞄准态的范围/形状/AoE 与非法原因；复用 `shape_tiles`，不在 UI 另写一套几何。

> 出口：暂停时点技能不再立刻走时间；超距/无效目标会留在瞄准态并提示；点 HUD 不再触发世界动作。

### Sprint 2 · 压缩信息量（P0/P1）

4. **UI-02**：固定 10 格、可配置 loadout、反应技分离、20 条进池、存档按技能 id 迁移。
5. **UI-04**：点击移动 + 路径白点；与 UI-03 的瞄准态互斥。
6. **UI-08**：`YOUR TURN`、瞄准提示、错误 toast、键位表统一生成。
7. **UI-09**：敌方施法名/倒计时/威胁范围/`INCOMING`。
8. **UI-07**：职业分组、技能书、固定 10 格换装与持久化（用户明确要“可配置快捷栏”）。

> 出口：默认法师不再有“看不见/按不出”的技能；一屏 10 格且可换装；移动有路径预览；敌人要打谁/打哪看得懂。

### Sprint 3 · 换皮（P1）

9. **UI-01**：Kenney 皮肤、九宫格面板、按钮三态、条/横幅/光标。

> 出口：所有 HUD 面板/按钮/条都有统一皮肤与 hover/pressed 状态；截图基线更新。

---

## 3. 全局口径（各 issue 共同遵守）

1. **状态分层**：`app-sim` 持有内部瞄准/路径状态并做迁移；`app-core` 只放跨表现层可读的投影（`PointerState` / `AimUi` / `AimPreview` / `PathPreview`）；`app-render`/`app-hud` **只读**，不各自判定规则。
2. **规则不复制**：射程、形状、资源、冷却、连击门槛的最终判定仍由 `combat-rules` 负责。UI 只能做“预检查 + 解释”，不能另写一份“能不能放”的权威逻辑。
3. **悬停预览、点击提交**：鼠标悬停显示路径/范围/命中格；左键提交；右键/`Esc` 取消。避免“点一下先猜结果”。
4. **只有决策点能提交行动**：`no action && gauge ready && !frozen && !dead`，窗口版再加 `DecisionSlot` 为空；手动 `Esc` 暂停不进入决策态。
5. **UI 文本 ASCII**：当前默认字体无中文字形，所有新增 HUD 文案走 ASCII，并同步 [`docs/术语对照.md`](../术语对照.md)。中文 UI 字体另立 issue，不混进本轮。
6. **素材 CC0**：Kenney 两套包均为 CC0；仍需在 [`data/ASSETS.md`](../../data/ASSETS.md) 登记来源、版本与文件名映射。
7. **无头兼容**：headless 没有 `DecisionSlot`，门控要退化为“行动槽满 + 无 action”；不要为了窗口版把 headless 脚本全改掉。
8. **不改数值**：10 格默认 preset 会改变出场技能组合，但公式、伤害上限、行动槽填充公式不在本清单里改；平衡重采样是 UI-02 的后续验收项。

---

## 4. 第 2 轮拍板口径

| # | 结论 | 落点 |
|---|---|---|
| D1 | **快捷栏固定 10 格、可配置**；默认 preset 按职业特点推荐；技能内容不删，裁掉的进池 | UI-02 / UI-07 |
| D2 | `oil_flask` 是 EMBER 分支的“铺油”技能；本轮不转换、不删除，**放技能池，不默认装备** | UI-02 §1.3 |
| D3 | 反应技 `intercept` 不占主动格，仍走 `SPACE` | UI-02 |
| D4 | 点击移动采用“悬停预览、单击提交”，不做两次确认 | UI-04 |
| D5 | 手动 `Esc` 暂停不能瞄准；只有 `YOUR TURN` 决策暂停能进入瞄准 | UI-03 |
| D6 | 本轮不加中文 UI 字体/本地化，先保持 ASCII | 全局 |
| D7 | 敌方施法需要**技能名 + 剩余时间 + 威胁范围 + 是否瞄准玩家**；信息要精炼 | UI-09 |

> 具体默认 preset 已按“职业特点”给出推荐表（UI-02 §3.3），后续可通过试玩调整；不阻塞主循环。

---

## 5. 全局验收（每条 issue 都要叠加这一层）

### 5.1 自动检查

```powershell
cargo fmt --all
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace --offline -j 2
```

另外建议新增/保留的回归锁：

- [ ] `content_pipeline` 断言：每个职业（含 3 条分支）默认 preset 的**主动技 ≤ 10**，反应技不占主动格。
- [ ] HUD 常量与输入键位一致：`SKILL_SLOTS` 改为 `MAX_ACTIVE_SKILLS`，`skill_key_label(10)` 不再是有效键。
- [ ] 换装：放入/替换/移除/重复拒绝/反应技拒绝；换装后 `TalentLevel` 不变。
- [ ] `--headless --stg` 仍能跑通“槽空 → 下意图 → 施法/移动 → 槽空”的往返。
- [ ] 存档迁移：旧 `talent_levels`（按顺序）不会把等级错配到新技能上；新档按技能 id 恢复。

### 5.2 截图基线

沿用 `--screenshot` + `--demo`，建议新增：

```powershell
cargo run -p app -- --screenshot target/shots/aim_ground.png --demo aim-ground
cargo run -p app -- --screenshot target/shots/aim_unit.png --demo aim-unit
cargo run -p app -- --screenshot target/shots/aim_invalid.png --demo aim-invalid
cargo run -p app -- --screenshot target/shots/move_path.png --demo move-path
cargo run -p app -- --screenshot target/shots/skillbar10.png --demo skills
cargo run -p app -- --screenshot target/shots/enemy_casts.png --demo enemy-casts
cargo run -p app -- --screenshot target/shots/skillbook.png --demo skillbook
```

- [ ] 每张截图都能看到：当前模式、可提交/不可提交、取消方式。
- [ ] 1280×720 下 10 格技能栏不挤压、不遮挡 `CHAIN/GEAR` 等右侧信息。
- [ ] 敌方施法截图能看到：头顶技能名/倒计时、顶部最多 3 行、危险格，以及玩家被瞄准时的 `INCOMING`。
- [ ] 色觉三档下，合法/非法不能只靠红绿区分（加图标/文字）。

### 5.3 人工试玩清单

- [ ] 暂停时点技能：时间仍停；移动鼠标能看到范围；点空地/敌人按规则进入确认；右键取消。
- [ ] 超距目标：留在瞄准态，提示 `OUT OF RANGE`，不消耗资源/冷却。
- [ ] 点击技能栏、奖励面板、商店面板、暂停遮罩：**不触发**任何世界移动/施法。
- [ ] 点击地面：出现白色点路径；点到墙/水/占用格有明确拒绝。
- [ ] 默认法师（EMBER）能看到 10 格；`oil_flask` 等进池，可通过技能书换装，不再有隐形技能。
- [ ] `intercept` 不再以 `READY` 的样子占主动格；反应窗口仍能按 `SPACE` 使用。
- [ ] 悬停敌人能看到威胁范围；敌人施法时头顶有技能名/倒计时，顶部最多 3 行 `INCOMING`；玩家被瞄准时有明确提示。

---

## 6. 明确不做

- 不改伤害/命中/护甲/行动槽填充公式与上限（见 [`战斗数值契约`](../design/战斗数值契约-v1.md)）。
- 不做完整键位重绑定、手柄/触屏适配。
- 不做中文 UI 字体与全量本地化（保持 ASCII，另立 issue）。
- 不做技能树/多套 preset/拖拽换装；v1 只做“固定 10 格 + 单套可配置 loadout”（UI-02/UI-07）。
- 不把 `app-hud` / `app-render` 变成规则判定层；所有“能不能打”仍以 `combat-rules` 为准。

---

## 7. 风险与回滚

| 风险 | 说明 | 缓解 |
|---|---|---|
| 交互状态爆炸 | 瞄准 / 移动 / 反应 / 手动暂停 / 弹窗叠加 | 用单一 `PointerMode` + `AimState`，非法组合直接回 `Idle`；写状态迁移单测 |
| 旧鼠标记忆被破坏 | 现在左右键直接施法，改后会“点了没反应” | UI-08 首局引导 + 错误 toast；保留键盘 1-0 直达瞄准 |
| 默认 preset 影响平衡/存档 | 法师默认只装备 10 条，旧存档按索引存等级 | UI-02 明确“默认 preset + 存档迁移”；重跑 `--balance` 基线 |
| 素材风格冲突 | RPG Expansion 是 2014 扁平奇幻，Adventure 是 2024 手绘感 | 以 RPG Expansion 为主框、Adventure 只做条/横幅/小图标；统一描边与缩放 |
| 九宫格缩放糊边 | 全局 `ImagePlugin::default_nearest()` 是为像素地形设的 | UI 图单独用线性采样或整数倍缩放；截图验收 |
| 路径计算卡顿 | 每帧全图 BFS | 只在光标格变化时算；限制 visited/路径长度；缓存 |

---

## 8. Issue 文件约定

- 每个文件是一篇可直接粘贴到 GitHub 的 issue 正文；标题取文件一级标题。
- 文件头统一写：状态、优先级、规模、依赖、对应反馈。
- 代码引用用仓库相对链接 + 行号；行号是 2026-12-06 快照，改代码后以符号名为准。
- 在本地/仓库里链接写作 `../../crates/...`；粘贴到 GitHub issue 时去掉开头的 `../../`（GitHub 按仓库根解析相对链接）。
- 方案里出现的类型/函数签名是**设计示意**，不是要求照抄；实现时按仓库 lint/分层规则落地。
