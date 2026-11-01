# 01 · 类 ToME4 游戏清单（含新游与链接）

> 用途：给你自己"看游戏"用的一页纸清单。每条都有链接，点开就能看视频/截图/评论。
> 配套：`02-features.md`（逐条特点拆解）、`03-environment.md`（环境交互怎么落地）、`04-numbers.md`（数值设计）、`05-needs.md`（玩家需求）、`06-spec.md`（需求规格）。
> **核实时间：2026-10-30。** 评价数/好评率为当日快照，会随时间变化，不必当精确值。
> 说明：`web_fetch` 对本环境的 Steam 商店页返回 404（抓取端屏蔽，不是链接坏了），因此评价数据来自搜索摘要与第三方站快照；拿不到的一律标"待核实"，**没有编造链接或数字**。

---

## 0. 先看这 7 个（按"对你项目的价值"排序）

1. **Caves of Qud**（2024-12-05 1.0，95%/约 1.07 万，$30）—— 2D 像素俯视 + 深度模拟的商业标杆，你的"形态 + 深度"双参照。 <https://store.steampowered.com/app/333640/>
2. **Tales of Maj'Eyal**（94%/7,514，$6.99）—— 品类旗舰，深度天花板；但 2023-06-30 后 Steam 零公告，**事实停滞 = 你的窗口**。 <https://store.steampowered.com/app/259680/>
3. **Path of Achra**（2024-05-07，98%/1,573）—— "短局 + 构筑爆点前置"的最佳低成本配方。 <https://store.steampowered.com/app/2128270/>
4. **Stoneshard**（像素俯视 2.5D，约 74.6%/3.4 万）—— **形态最接近你**的参照物（也是"EA 六年"的反面教材）。 <https://store.steampowered.com/app/625960/>
5. **The Last Spell**（91%/1.05 万）—— **像素等距 2.5D + 回合制**的现成视觉方案。 <https://store.steampowered.com/app/1105670/>
6. **Halls of Torment**（95%/2.4 万）—— 像素等距 2.5D 的"表现力"样本（玩法浅，但看起来最像你要的爽感）。 <https://store.steampowered.com/app/2218750/>
7. **Rift Wizard 3**（2026-06-23，90%/354）—— "每层=一道法术题"的纯回合制硬核，系列化产品线。 <https://store.steampowered.com/app/4366330/>

---

## A 类｜ToME4 直接同类：回合制、职业/技能/装备驱动、长线战役

| 游戏 | 年份/状态 | 画面 | 核心循环 | 三个辨识度卖点 | 评价量级 | 对你的借鉴点 | 链接 |
|---|---|---|---|---|---|---|---|
| **Tales of Maj'Eyal (ToME4)** | 2013-12 正式；本体免费版持续更新；**2023-06-30 后 Steam 零公告**；已发 3 个 DLC（Ashes of Urh'Rok 2014、Embers of Rage 2016、Forbidden Cults 2018），第四资料片 The Lost Land 未发 | 2D 平铺 tile（可切 ASCII），俯视 | 地牢→天赋树配点→装备/符文→Boss→解锁新职业→重开 | ① 天赋树 + 海量可解锁职业，构筑自由度行业天花板 ② 永久死亡/冒险/探索三档难度 ③ T-Engine + Lua 全量 mod | 94% / **7,514**；$6.99 | **骨架**：能量制、四层减伤、状态、类别点、资源区分职业。反面：UI/美术十年未升级 | [Steam](https://store.steampowered.com/app/259680/) · [官网](https://te4.org/) · [Wiki](https://te4.org/wiki/) |
| **Dungeon Crawl Stone Soup** | 免费开源；0.33.x 持续更新（2026 当前版） | tile / ASCII，俯视 | 自动探索→神祇→分支地牢→集 3 符文→Zot | ① 自动探索把跑图成本降到≈0 ② 神祇系统改写玩法 ③ 高信息密度 | 免费（无 Steam 评价体系） | **云/水/火/蒸汽的回合制管理范本**；操作效率教科书 | [官网](https://crawl.develz.org/) |
| **Caves of Qud** | 2015 EA → **2024-12-05 1.0** | 2D 像素 tile，俯视 | 开放世界→变异/义体双线 build→派系/村庄→深层遗迹 | ① 液体/气体/温度/相变全模拟 ② 变异 vs 义体两套成长 ③ 手写级世界观文本 | **95% / 约 1.07 万**；$30 | **"深度 + 2D 像素俯视"商业可行的最强证据** | [Steam](https://store.steampowered.com/app/333640/) · [Wiki](https://wiki.cavesofqud.com/) |
| **Cataclysm: DDA** | 免费开源；0.I-1 稳定版 + 每日实验版 | tile / ASCII，俯视 | 搜刮→制作→载具→医疗→对抗丧尸/异形 | ① 载具/制作/身体医疗的耦合 ② 每日构建 + 巨大 mod 生态 ③ 真实到"反游戏"的生存压力 | 免费 | **field 系统（火/烟/蒸汽/毒气）的工程实现**；也是"可读性灾难"反面教材 | [官网](https://cataclysmdda.org/) · [GitHub](https://github.com/CleverRaven/Cataclysm-DDA) |
| **Cataclysm: Bright Nights** | 免费开源分支；v0.8.0（2025-04-29） | 同上 | 同上，但更"游戏化"、去繁琐 | ① 砍冗余模拟、强战斗平衡 ② 迭代快 ③ 与 DDA 形成"硬核 vs 可玩"双分支 | 免费 | **"把硬核系统可玩化"的产品思路**，正对你的诉求 | [GitHub](https://github.com/cataclysmbnteam/Cataclysm-BN) |
| **Brogue CE** | 免费开源；1.15.x 持续维护 | 极简高对比 tile，俯视 | 逐层下探→靠物品与环境过关，**无经验值** | ① 无 XP、纯物品与地形博弈 ② 火/水/气/毒元素链 ③ **业界公认的视觉可读性标杆** | 免费 | **元素交互 + 极简可读性**，最适合作"像素 2.5D"的表现力基准 | [GitHub](https://github.com/tmewett/BrogueCE) |
| **Sil-Q** | 免费开源；1.5.x | tile / ASCII，俯视 | 潜入地牢→技能而非等级→对抗 Morgoth | ① 潜行/光照/声音的"感知"系统 ② 无等级、纯技能装备 ③ 意志对抗终局 | 免费 | **"感知层"是环境交互里性价比最高的一档**（只加一层就改变整个游戏） | [GitHub](https://github.com/sil-quirk/sil-q) |
| **Zorbus** | Steam 版 2020 起持续更新 | 2D tile，俯视 | 短局地牢→同伴/宠物→Boss | ① 可招募同伴 AI ② 房间"记忆"与信息回溯 ③ 短局节奏 | 90% / 365 | 小体量 + AI 同伴 = 低成本差异化 | [Steam](https://store.steampowered.com/app/2125420/) |
| **Jupiter Hell** | 2021-08-05 正式 | 2.5D 伪 3D（**俯视、可旋转**） | 逐层清场→枪械/技能→掩体射击 | ① 回合制里做出"射击爽感" ② 金属乐 + 90 年代科幻美学 ③ 三职业差异大 | 91% / 1,446 | **证明回合制也能有爽感**；"2.5D 俯视"视角表现可直接借鉴 | [Steam](https://store.steampowered.com/app/811320/) |
| **Cogmind** | 2017-10-16 Steam EA；Beta 持续扩内容，10 种结局 | ASCII/俯视 tile，**UI 极清晰** | 爬塔→拆零件组装自身→潜行/黑客/外交多路线 | ① "身体=零件"，装什么决定能力与血量 ② 三条通关路线 ③ ASCII 下的顶级信息设计 | 口碑极好（总量待核实） | **UI 信息层级**：复杂系统也能看得懂 | [Steam](https://store.steampowered.com/app/722730/) |
| **Tangledeep** | 2018-02-01 正式 | 2D 像素，俯视（16bit 风） | 地牢→职业混搭→宠物/装备→城镇成长 | ① 职业可自由混搭 ② 宠物与装备成长 ③ 16bit 美术 + 音乐亲和力 | 83% / 1,044 | 美术亲和力能把硬核品类拉进大众视野 | [Steam](https://store.steampowered.com/app/628770/) |
| **Dungeonmans** | 2014-12-09 正式 | 2D tile，俯视 | 单局爬行→死亡→学院永久成长 | ① 学院（Academy）永久 meta ② 幽默基调降门槛 ③ 死后传承 | 90% / 942 | **meta 进度是最便宜的留存手段** | [Steam](https://store.steampowered.com/app/288120/) |
| **Sword of the Stars: The Pit** | 2013-02-21 正式 | 2D tile，俯视 | 逐层下探→制作/饥饿/病毒→三档难度 | ① 制作 + 生存压力 ② 三档难度 ③ B 级科幻幽默 | 84% / 1,111 | 生存压力作为"节奏阀门" | [Steam](https://store.steampowered.com/app/233700/) |
| **Dungeons of Dredmor** | 2011-07-13 正式 | 2D 手绘，俯视 | 地牢→技能树随便混搭→刷装备 | ① 技能树自由混搭 ② 强烈幽默感 ③ 高随机装备词条 | 94% / 3,518 | 技能组合 + 幽默 = 老作品仍 94% | [Steam](https://store.steampowered.com/app/98800/) |
| **Rift Wizard 1/2/3** | 2021-09 / 2024-03 EA / **2026-06-23** | 2D tile，俯视 | 逐层传送门→商店买法术→清场 | ① 每层都是"解题"，法术组合即答案 ② 资源极简 ③ 纯回合制硬核 | 93% / 924；2 待核实；**3: 90% / 354** | **"关卡=谜题"** 的紧凑结构，适合小团队 | [1](https://store.steampowered.com/app/1271280/) · [2](https://store.steampowered.com/app/2058570/) · [3](https://store.steampowered.com/app/4366330/) |
| **Path of Achra** | 2024-05-07 正式（非 EA） | 2D 俯视像素 | 单局 2-4 小时→每次升级拿组件→叠乘算 combo→冲 Obelisk | ① 极简操作把复杂度压在构筑 ② 组件间大量乘算联动 ③ 短局高密度、失败成本低 | **98% / 1,573** | **"broken build sandbox"**：低成本高口碑配方 | [Steam](https://store.steampowered.com/app/2128270/) |
| **Elin** | 2024-11-01 EA；计划 2026 底 1.0；销量 35 万 | 2D tile，俯视 | 开放世界生存→家园建造→信仰/变异/偷窃→长线养成 | ① 极高自由度（几乎一切可交互/犯罪） ② 家园建造 + 生存经营 ③ Elona 血统的"野性" | **93%** / 35 万份；¥110 | **自由度 + 长线经营**是东亚市场强需求；中文支持明显拉动销量 | [Steam](https://store.steampowered.com/app/2135150/) |
| **The Doors of Trithius** | EA（发售年待核实） | 2D 俯视像素 | 开放世界→技能"用进"成长→派系/战争→地牢 | ① 技能用进成长 ② 活世界（派系战争、巨兽游荡） ③ 单局 20-30h | 96% / 470 | **"使用即成长"比配点更沉浸** | [Steam](https://store.steampowered.com/app/1519490/) |
| **Approaching Infinity** | 2020-08-05 EA（现状待核实） | 2D tile，俯视 | 星际探索→战斗/外交/采矿/贸易→永久进度 | ① 无限进度 + 10 次胜利硬核目标 ② 外交/贸易非战斗路线 ③ 太空 4X 味 | 未核实 | **非战斗路线**是构筑深度的重要补充 | [Steam](https://store.steampowered.com/app/551620/) |
| **Cataclysm: The Last Generation** | 2025-07-11 正式；CC BY-SA 3.0 开源 | 2D tile，俯视 | 同 CDDA 骨架，重做平衡与引导 | ① CDDA 的商业化重制 ② 更友好上手 ③ 开源协议下可持续 | 90% / 302 | **开源分支商业化**的可行性样本 | [Steam](https://store.steampowered.com/app/3560030/) |
| **ADOM** | 1994→，付费重制 | ASCII/像素，俯视 | 最"老派"的深度 RL 之一 | 老派玩家的需求参照 | — | 不要照抄它的繁琐 | [Steam](https://store.steampowered.com/app/333300/) |
| **Angband** | 1990→，免费开源 | ASCII，俯视 | 地牢爬行 + 装备词条的老祖宗 | 装备词条/掉落表结构 | 免费 | 装备系统的"原始语法" | [官网](https://angband.github.io/angband/) |

---

## B 类｜环境 / 涌现模拟驱动：你想做的"水火风"的源头

| 游戏 | 年份/状态 | 画面/视角 | 核心 | 三个卖点 | 评价量级 | 借鉴点 | 链接 |
|---|---|---|---|---|---|---|---|
| **Noita** | 2020-10-15 正式 | **2D 侧视像素**（非俯视） | 下探矿洞→法杖/法术编辑→元素反应→圣山 | ① 每像素物理模拟 ② 魔杖"编程" ③ 世界级链式反应 | **95% / 63,498** | **反应表的黄金标准**；但侧视 ≠ 你要的俯视 | [Steam](https://store.steampowered.com/app/881100/) · [Wiki](https://noita.wiki.gg/) |
| **Dwarf Fortress** | Steam 2022-12-06；Adventure 2025-01 上线；销量 100 万+ | 2D tile/ASCII，俯视 | 要塞经营 或 冒险模式探索 | ① 生成带完整历史的世界 ② 情绪/物理/生态模拟 ③ 双模式 | **95% / 24,267** | "世界即叙事"；也证明模拟深度需要十年 | [Steam](https://store.steampowered.com/app/975370/) |
| **Stoneshard** | 2020 起 EA，2025 仍 0.9，1.0 无日期 | **像素俯视 2.5D**（形态最接近你） | 接契约→探索地牢→身体部位/疼痛/饥饿→技能树 | ① 身体部位 + 疼痛/感染/饥饿 ② 像素俯视 2.5D 表现力 ③ 技能树 + 装备构筑 | 约 74.6% / 约 3.4 万 | **视觉与系统双重参照**；反面：EA 六年、更新慢 | [Steam](https://store.steampowered.com/app/625960/) |
| **SULFUR** | 2024-10-28 EA → **1.0 2026-10-28** | 第一人称（非俯视） | 下地牢→枪械改装→搜刮→撤离 | ① 枪械部件改装 ② 搜刮循环 ③ 卡通渲染 | EA 期约 86% / 3,000 | "内容密度不足"是差评主因 | [Steam](https://store.steampowered.com/app/2124120/) |
| **Barony** | 2015 起长期更新；**2026-06 销量破 100 万** | 第一人称 3D | 地牢→职业/陷阱/秘密→合作闯关 | ① 硬核职业与陷阱 ② 多人合作 ③ 图鉴式长线收集 | 92% / 4,870 | **长尾靠"每次加一点"**，不是一次性大版本 | [Steam](https://store.steampowered.com/app/371970/) |
| **KeeperRL** | 2024-02-29 1.0（EA 自 2014） | 2D tile，俯视 | 建造地牢→管理爪牙→入侵冒险者 | ① 建造/经营/入侵三合一 ② 爪牙 AI ③ mod 支持 | 84% / 1,461 | "模拟 + 爬行"融合，适合长线 | [Steam](https://store.steampowered.com/app/329970/) |
| **Divinity: Original Sin 2** | 2017 | 3D 俯视 | 地表系统：火/水/蒸汽/电/油连锁 | **商业上最成功的"环境连锁"可读性设计** | — | **强烈建议学它的"预判可视"** | [Steam](https://store.steampowered.com/app/435150/) |

---

## C 类｜2023-2026 新作与口碑作（含像素 2.5D 俯视）

| 游戏 | 年份/状态 | 画面/视角 | 核心 | 三个卖点 | 评价量级 | 借鉴点 | 链接 |
|---|---|---|---|---|---|---|---|
| **Hades II** | 2024-05 EA → **2025-09-25 1.0** | 2.5D 手绘等距俯视 | 逐房清怪→神祝福→Boss→叙事推进 | ① 顶级手感与打击反馈 ② 死亡推进叙事 ③ Boon 组合 | **94% / 43,916** | 可读性/爽感/叙事驱动重复 | [Steam](https://store.steampowered.com/app/1145350/) |
| **Slay the Spire 2** | **2026-03-05 EA** | 2D 侧视（非俯视） | 爬塔→卡组构筑→精英/Boss | ① 卡牌构筑定义者 ② 角色机制差异大 ③ 决策密度 | **94% / 1.6 万+** | **敌人意图完全透明**的节奏设计 | [Steam](https://store.steampowered.com/app/2868840/) |
| **Wildfrost** | 2023-04-12 正式 | 2D 手绘侧视 | 战斗→倒计时结算→伙伴/护符 | ① 倒计时机制改回合 ② 乘算组合 ③ 高辨识度美术 | 82% / 7,571 | **"改一条规则"就能立住辨识度** | [Steam](https://store.steampowered.com/app/1811990/) |
| **Halls of Torment** | 2023-05 EA → 2024-09-24 1.0；100 万+ | **像素等距 2.5D 俯视** | 20 分钟一波→刷装备/技能→Boss | ① 类暗黑刷宝 + 幸存者割草 ② 像素等距 2.5D ③ 装备词条 | **95% / 24,263** | **表现力最接近你的样本**（玩法浅） | [Steam](https://store.steampowered.com/app/2218750/) |
| **The Last Spell** | 2023-03-09 1.0 | **像素等距 2.5D 俯视** | 白天建城→夜晚波次防守→永久成长 | ① 像素等距大规模战场 ② 回合制 + 塔防 ③ 英雄构筑 + 城防 | 91% / 10,490 | **像素 2.5D 俯视 + 回合制的现成视觉方案** | [Steam](https://store.steampowered.com/app/1105670/) |
| **Emberward** | 2024-06-25 EA | 2D 俯视像素 | 俄罗斯方块式铺路→建塔→守波次 | ① 方块拼接地形 ② 26 塔 + 40 神器 ③ 空间规划即构筑 | 96% / 1,436 | **"空间规划"也能当构筑深度** | [Steam](https://store.steampowered.com/app/2459550/) |
| **ZERO Sievert** | EA → **2024-10-23 1.0**；60 万+ | **像素俯视 2.5D** | 出击→搜刮→撤离→升级基地 | ① 像素俯视 + 硬核背包 ② 枪械/弹药细分 ③ 撤离式风险收益 | 85% / 11,319 | **像素俯视 + 硬核系统**的量级样本 | [Steam](https://store.steampowered.com/app/1782120/) |
| **MENACE** | **2026-02-05 EA**；$29.99 | 3D 俯视战场 | 小队战术战斗→战役层资源/装备 | ① 深度小队战术 ② 动态战役 ③ 高制作规格 | 约 87%，首发 2 万在线 | **战术层 + 战役层**的外圈结构参考 | [Steam](https://store.steampowered.com/app/2432860/) |
| **Shadowed: The Demon Castle of Ooe** | 2024-10 EA → 2025-08-17 1.0 | 2D 俯视像素 | 潜行/战斗→6 职业 200+ perk→关卡规划 | ① 重潜行与规划 ② 200+ perk ③ 高难度 | 极小（峰值 8 人） | **反面案例：无曝光 = 再好也卖不动** | [Steam](https://store.steampowered.com/app/2825130/) |

---

## D 类｜可读性/爽感参照（不是同类，但"体验层"必须学）

- **Hades II（94%/4.4 万）**：信息可读性天花板——敌我状态用颜色/轮廓/音效三重编码；死亡即叙事。
- **Slay the Spire 2（94%，EA 两天 1.6 万）**：**敌人意图完全透明**，难度来自决策而非隐藏信息。
- **Halls of Torment（95%/2.4 万）**：像素等距 + 割草 + 掉落的即时正反馈 = "低深度高爽感"最优解。
- **The Last Spell（91%/1.05 万）**：像素等距 2.5D 能承载大规模回合制战场。
- 反面：ToME4 / CDDA / Qud 信息密度极高但**视觉编码极弱**——新手前 30 分钟流失是这类游戏的共同死因。

---

## 横向结论（7 条，选品/定位用）

1. **"像素 2.5D 俯视 × 回合制 × ToME 级构筑"目前没有成功样本**——深度回合制全是扁平 tile；像素 2.5D 俯视要么浅度（Halls of Torment、The Last Spell）要么半成品（Stoneshard EA 6 年）。**这是最大空位，但首曝必须自己解释品类。**
2. **量级按 1-3 万条评价 / 10-30 万份做预算**：硬核回合制普遍 1k-1 万条（PoA 1,573 / Qud 1.07 万 / ToME 7,514 / RW3 354），roguelite 头部才 2-4 万（Hades II 4.4 万 / StS2 1.6 万）。**别按 Hades 量级规划。**
3. **玩家买账的是"可验证的 build 组合"，不是随机性**：PoA 98%、RW 93/90%、StS2 94% 的共同点 = 单局短、组件间有乘算、每级选择看得见结果。
4. **差评第一来源是 EA 烂尾与内容密度，不是难度**：Stoneshard（EA 6 年/0.9）、ToME（3 年零公告）、SULFUR、Monomyth 是反例；Barony 靠 11 年稳定小更新破 100 万。→ **把"scope 写死 + 小版本节奏"写进 pitch。**
5. **可读性 ROI > 系统数量**：Shadowed（6 职业 200+ perk）峰值 8 人沉底；Halls of Torment（系统浅但有反馈）2.4 万条。
6. **环境交互是差异化也是成本陷阱**：Noita/Qud 用十年堆耦合；小团队应做**有限但可组合的交互矩阵**（4-5 元素 × 5-6 材质 × 3-4 状态）。
7. **品类天花板清晰**：这是"几万核心玩家"的品类，不是大众品类——**要么控成本做长尾（1-3 万份），要么靠可读性/节奏出圈（10-30 万份）**，不要两头都想要。

---

## 2024-2026 值得关注 / 即将发售（只写能核实的）

- **Rift Wizard 3**（2026-06-23 已发售）：系列化第三作，500+ 法术/神器。
- **Elin**（EA 中，计划 2026 底 1.0）：自由度 + 长线经营，东亚市场强需求样本。
- **Cataclysm: The Last Generation**（2025-07 已发售）：开源分支商业化。
- **SULFUR 1.0**（2026-10-28 已上线）：EA 两年转正。
- **MENACE**（2026-02-05 EA）：战术层 + 战役层的高规格样本。
- 注意：ToME4 第四资料片 **The Lost Land 长期未发**（2019 公布），第五资料片未定——**品类旗舰停滞 = 窗口期**。

---

## 信息源（自己继续挖）

- r/roguelikes：<https://www.reddit.com/r/roguelikes/>（真实玩家抱怨与推荐）
- Roguelike Celebration（每年开发者演讲）：<https://roguelike.club/>
- ToME4 Wiki：<https://te4.org/wiki/>
- DCSS 官网/学习页：<https://crawl.develz.org/>
- Caves of Qud Wiki：<https://wiki.cavesofqud.com/>
- Noita Wiki（材料反应表）：<https://noita.wiki.gg/>
- Steam 标签组合筛选：`Roguelike` + `Turn-Based` + `Pixel Graphics`，分别按"最多评价"和"新品"排序
- **ToME4 种族 / 技能 / 天赋数据**：<https://tometips.github.io/> —— 按种族、职业、天赋树整理的速查站，做构筑参考与数值对照时最省事

