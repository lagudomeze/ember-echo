# 调研 B：2023-2026 类 ToME4 新游清单与卖点

> **核实时间**：2026-10-30（会话日期）。所以"2025 即将发售"多数已落地，本文按**实际已发生**的事实写，宁少勿错。
> **核实方式**：`web_search` 抓取 Steam / SteamDB / 官网 / 媒体的页面摘要 + `web_fetch` 直读可访问站点（cataclysmdda.org、steampeek.hu、isitdoneyet.gg、roguebasin 等）。
> **工具限制（重要，请 Lead 注意）**：本会话 `web_fetch` 对 `store.steampowered.com`、`steamdb.info`、`en.wikipedia.org`、`te4.org` 等域名返回 **HTTP 404**（抓取端屏蔽，非链接错误），所以 Steam 商店页**无法直接读取**。评价数/好评率/发售日来自搜索引擎返回的 Steam 页面与 SteamDB/第三方站摘要，属于"某日快照"，与实时值可能有偏差；凡未拿到可靠数字的一律标 **待核实**，不猜。

---

## ① TL;DR（5 条）

1. **"像素 2.5D 俯视 + ToME 级回合制构筑"这个格子目前是空的。** 现有深度回合制几乎全是"扁平 tile 俯视"（ToME4、DCSS、CDDA、Qud、Cogmind）；像素俯视做得好的 Stoneshard 是回合制但 EA 六年未完成；像素等距做得好的 The Last Spell / Halls of Torment 是塔防/幸存者。用户目标形态的直接竞品≈0，这是最大机会点。
2. **传统 roguelike 在 2024-2026 有一波可核实的小复兴，但天花板清晰**：Path of Achra（2024-05，98%/1,573 条）、Caves of Qud 1.0（2024-12，95%/约 1.07 万）、Elin（2024-11 EA，35 万份/93%）、Rift Wizard 3（2026-06，90%/354 条）、Cataclysm: The Last Generation（2025-07，90%/302 条）。对比 roguelite 量级（Hades II 4.39 万条、Slay the Spire 2 两天 1.6 万条），**硬核回合制的评价体量普遍在 1k-1万级**。
3. **玩家真正买账的是"可验证的 build 组合"，不是"随机性"**。PoA 98%、Rift Wizard 93%/90%、StS2 94% 的共同点：单局短、组件间有乘算关系、每级选择都看得见结果。纯随机装备池已不够。
4. **差评第一大来源是 EA 烂尾与内容密度**：Stoneshard EA 6 年仍 0.9、ToME4 自 2023-06-30 起 Steam 零公告（第四资料片 The Lost Land 2019 年公布至今未发）、SULFUR EA 两年、Monomyth 官方称 EA 到 2027。**"承诺边界 + 开发节奏"本身就是卖点**。
5. **环境交互是差异化也是成本陷阱**：Noita/Qud 用十年堆"系统耦合"；小团队应做"有限但可组合的交互矩阵"（元素 × 材质 × 状态 × 派系），并用 Halls of Torment（95%/2.4 万）、Hades II（94%/4.4 万）级别的**信息可读性与打击反馈**兜底。

---

## ② 主表（按类分四张，字段一致）

> 说明：A=ToME4 直接同类（回合制深度构筑/长线战役）；B=环境/涌现模拟；C=2023-2026 新作与口碑作；D=可读性/爽感参照（不单列，见 ③-D，避免与 C 重复）。"评价量级"为该游戏 Steam 全部评价的条数/好评率快照。

### A 类｜ToME4 直接同类（回合制、职业/技能/装备驱动）

| 游戏 | 年份/状态 | 类型 | 视角/画面 | 核心循环 | 三个辨识度卖点 | 评价量级 | 可借鉴点 | 链接 |
|---|---|---|---|---|---|---|---|---|
| **Tales of Maj'Eyal**（ToME4） | 2013-12 正式；本体持续免费版更新，但 **2023-06-30 后 Steam 零公告**；已发 3 个付费 DLC（Ashes of Urh'Rok 2014-10、Embers of Rage 2016-02、Forbidden Cults 2018-05），第四资料片 The Lost Land 未发 | 传统 roguelike RPG | 2D 俯视 tile（可切 ASCII） | 地牢爬行→天赋树配点→装备/符文→Boss→解锁新职业种族→重开 | ① 天赋树 + 海量可解锁职业/种族，构筑自由度是行业天花板 ② 永久死亡/冒险/探索三档难度 ③ T-Engine + Lua 全量 mod（Steam 创意工坊） | 94% 好评 / **7,514 条**；$6.99 | 解锁驱动 + 难度分层 + mod 生态 = 十年长尾；反面教训：UI/美术十年未升级，新玩家流失 | [Steam](https://store.steampowered.com/app/259680/) |
| **Path of Achra** | 2024-05-07 正式（非 EA）；开发者 Ulfsire | 传统 roguelike / build 沙盒 | 2D 俯视像素 | 单局 2-4 小时→每次升级拿"组件"→叠出乘算 combo→冲 Obelisk | ① 极简操作把复杂度全压在构筑上 ② 组件/技能之间存在大量乘算联动，"坏 build"是设计目标 ③ 短局高密度，失败成本低 | **98% 好评 / 1,573 条** | 单局短 + 构筑爆点前置；"broken build sandbox"是低成本高口碑的配方 | [Steam](https://store.steampowered.com/app/2128270/) |
| **Rift Wizard**（1） | 2021-09-01 正式 | 传统 roguelike / 法术模拟 | 2D 俯视 tile | 传送门逐层推进→商店买法术/被动/神器→清场 | ① 每层都是"解题"，法术组合即答案 ② 资源极简（只有法术与充能） ③ 难度硬核、无叙事负担 | 93% / 924 条 | "关卡=谜题"的紧凑结构，适合小团队 | [Steam](https://store.steampowered.com/app/1271280/) |
| **Rift Wizard 2** | 2024-03-24 **EA**（官方称 EA 约 1 年） | 同上续作 | 2D 俯视 tile | 同上，法术/被动/神器池扩大 | ① 法术数量与组合爆炸 ② 每层可重开路线 ③ 前作口碑托底 | **待核实**（EA 中，规模数百级） | 续作靠"内容量 ×2"而非换皮，EA 定价可上探 | [Steam](https://store.steampowered.com/app/2058570/) |
| **Rift Wizard 3** | 2026-06-23 正式 | 同上 | 2D 俯视 tile | 500+ 法术/神器，20 层纯回合制解题 | ① 500+ 法术与神器的组合深度 ② 系列三作沉淀的平衡 ③ 纯回合制硬核定位 | 90% / 354 条（新作早期） | 系列化=最低风险的产品线策略 | [Steam](https://store.steampowered.com/app/4366330/) |
| **Dungeon Crawl Stone Soup** | 免费开源；0.33.0 约 2025-05，**0.33.1 为 2026-10 当前版**；0.33 新增 Forgewright 技能/职业 | 传统 roguelike | 2D 俯视 tile / ASCII | 自动探索→神祇信仰→分支地牢→集 3 符文→Zot | ① 自动探索 + 一键 travel 把"跑图"成本降到最低 ② 神祇系统改写玩法（献祭/禁忌） ③ 每局 3 符文的高信息密度 | 免费，无 Steam 评价体系 | **可读性/操作效率的教科书**：把繁琐自动化，把决策留给玩家 | [官网](https://crawl.develz.org/) |
| **Caves of Qud** | 2024-12-05 **1.0**（EA 自 2015）；1.0.3 于 2025-07 上线，官方称正为本地化与资料片铺路 | 传统 roguelike / 深度模拟 | 2D 俯视 tile | 开放世界探索→变异或赛博义体双线 build→派系/村庄→深层遗迹 | ① 全物品可交互的模拟（液体、温度、电、气体） ② 变异 vs 义体两套完全不同的成长树 ③ 手写级世界观文本量 | **95% / 约 1.07 万条**（2025-08 快照：10.2K 正 + 524 负）；PC Gamer 94/100；$30 | 环境交互系统化 + 世界观叙事密度；证明"深度"能撑起 $30 定价与 1 万+ 评价量级 | [Steam](https://store.steampowered.com/app/333640/) |
| **Cataclysm: Dark Days Ahead** | 免费开源；当前稳定版 **0.I-1 "Ito-1"**，实验版每日构建 | 生存模拟 roguelike | 2D 俯视 tile / ASCII | 搜刮→制作→载具→医疗→对抗丧尸/机器人/异形 | ① 载具、制作、身体部位医疗的耦合深度 ② 每日实验构建 + 巨大 mod 生态 ③ 真实到"反游戏"的生存压力 | 免费，无 Steam 评价 | 系统耦合的极限参考；但也是"可读性灾难"的反面教材 | [官网](https://cataclysmdda.org/) |
| **Cataclysm: Bright Nights** | 免费开源分支；稳定版 **v0.8.0（2025-04-29）** | 生存模拟 roguelike | 同上 | 同上，但更"游戏化"、去繁琐 | ① 砍掉冗余模拟、强化战斗与平衡 ② 更快的迭代节奏 ③ 与 DDA 形成"硬核 vs 可玩"双分支 | 免费，无 Steam 评价 | **"把硬核系统可玩化"的产品思路**，正对用户诉求 | [GitHub](https://github.com/cataclysmbnteam/Cataclysm-BN) |
| **Brogue CE** | 免费开源；社区版 **1.15.1**（持续维护） | 传统 roguelike | 2D 俯视 tile（极简高对比） | 逐层下探→靠物品与环境过关，无经验值 | ① 无 XP、纯物品与地形博弈 ② 火/水/气/毒的元素链式反应 ③ **业界公认的视觉可读性标杆** | 免费，无 Steam 评价 | 元素交互 + 极简可读性，最适合作为"像素 2.5D"的表现力基准 | [GitHub](https://github.com/tmewett/BrogueCE) |
| **Sil-Q** | 免费开源；1.5.0 稳定，1.5.1-beta1（2026-05） | 传统 roguelike | 2D 俯视 tile / ASCII | 潜入 Angband 风格地牢→技能而非等级→对抗 Morgoth | ① 潜行/光照/声音的"感知"系统 ② 无等级、纯技能与装备 ③ 意志对抗的终局设计 | 免费，无 Steam 评价 | **感知/潜行系统**是环境交互里最便宜也最有味道的一档 | [GitHub](https://github.com/sil-quirk/sil-q) |
| **Zorbus** | Steam 版约 2020 起持续更新（首发日待核实）；已不再免费 | 传统 roguelike | 2D 俯视 tile | 短局地牢→同伴/宠物→Boss | ① 可招募同伴 AI ② 房间"记忆"与信息回溯 ③ 短局节奏（比 ToME 短得多） | 90% / 365 条；R$16.99（低价档） | 小体量 + AI 同伴 = 低成本差异化 | [Steam](https://store.steampowered.com/app/2125420/) |
| **Jupiter Hell** | 2021-08-05 正式 | 回合制射击 roguelike | 2.5D 伪 3D（俯视可旋转视角） | 逐层清场→枪械/技能→掩体射击 | ① 回合制里做出"射击爽感"与掩体战术 ② 金属乐 + 90 年代科幻美学 ③ 三职业差异化明显 | 91% / 1,446 条 | **证明回合制也能有爽感**；视角表现值得直接借鉴 | [Steam](https://store.steampowered.com/app/811320/) |
| **Cogmind** | 2017-10-16 上 Steam **EA**（Alpha 自 2015）；Beta 14/15 仍在扩内容，已 10 种结局 | 机器人构筑 roguelike | ASCII/俯视 tile，UI 极清晰 | 爬塔→拆零件组装自身→潜行/黑客/外交多路线 | ① "身体=零件"，装什么决定能力与血量 ② 潜行/黑客/战斗三条通关路线 ③ ASCII 下的顶级信息设计 | 未取到总量（长期 EA，口碑极好） | **UI 信息层级**的参考：复杂系统也能看得懂 | [Steam](https://store.steampowered.com/app/722730/) |
| **Tangledeep** | 2018-02-01 正式 | 传统 roguelike + 日式 RPG | 2D 俯视像素（16bit 风） | 地牢→职业混搭→宠物/装备→城镇成长 | ① 职业可自由混搭（副职） ② 宠物与装备成长线 ③ 16bit 美术 + 音乐亲和力 | 83% / 1,044 条 | 美术亲和力能把硬核品类拉进大众视野 | [Steam](https://store.steampowered.com/app/628770/) |
| **Dungeonmans** | 2014-12-09 正式 | 传统 roguelike | 2D 俯视 tile | 单局爬行→死亡→学院永久成长 | ① 学院（Academy）永久 meta 进度 ② 幽默基调降低门槛 ③ 死后传承机制 | 90% / 942 条 | meta 进度是最便宜的留存手段 | [Steam](https://store.steampowered.com/app/288120/) |
| **Sword of the Stars: The Pit** | 2013-02-21 正式 | 科幻生存 roguelike | 2D 俯视 tile | 逐层下探→制作/饥饿/病毒→三层难度 | ① 制作 + 生存压力（饥饿/疾病） ② 三档难度 ③ B 级科幻幽默 | 84% / 1,111 条 | 生存压力作为"节奏阀门" | [Steam](https://store.steampowered.com/app/233700/) |
| **Dungeons of Dredmor** | 2011-07-13 正式 | 传统 roguelike | 2D 俯视 tile | 地牢→技能树混搭→刷装备 | ① 技能树自由混搭（可全点生活技能） ② 强烈幽默感 ③ 高随机装备词条 | 94% / 3,518 条 | 技能组合 + 幽默 = 老作品仍 94% | [Steam](https://store.steampowered.com/app/98800/) |
| **Elin** | 2024-11-01 **EA**；官方计划 2026 年底 1.0；销量 **35 万份**（2026-01） | 沙盒生存 roguelike RPG | 2D 俯视 tile | 开放世界生存→家园建造→信仰/变异/偷窃→长线养成 | ① 极高自由度（几乎一切可交互/可犯罪） ② 家园建造 + 生存经营 ③ Elona 血统的"野性"气质 | **93% 特别好评** / 35 万份；¥110（约 $16.4） | 自由度 + 长线经营是东亚市场的强需求；中文支持明显拉动销量 | [Steam](https://store.steampowered.com/app/2135150/) |
| **The Doors of Trithius** | **EA**（发售年待核实） | 开放世界 RPG roguelike | 2D 俯视像素 | 开放世界→技能使用即成长→派系/战争→地牢 | ① 技能"用进"成长（非点数分配） ② 活世界（派系战争、巨兽游荡） ③ 单局 20-30 小时可通关 | 96% / 470 条 | "使用即成长"比配点更沉浸，值得抄 | [Steam](https://store.steampowered.com/app/1519490/) |
| **Approaching Infinity** | 2020-08-05 **EA**；开发者 2025 年称计划完成，现状**待核实** | 太空 roguelike | 2D 俯视 tile | 星际探索→战斗/外交/采矿/贸易→永久进度 | ① 无限进度 + 10 次胜利的硬核目标 ② 外交/贸易非战斗路线 ③ 太空 4X 味的 roguelike | 未取到总量（小体量长线 EA） | 非战斗路线是构筑深度的重要补充 | [Steam](https://store.steampowered.com/app/551620/) |
| **Cataclysm: The Last Generation** | 2025-07-11 正式；**CC BY-SA 3.0 开源**，源码在 GitHub | 生存模拟 roguelike（CDDA 血统） | 2D 俯视 tile | 同 CDDA 骨架，重做平衡与引导 | ① 基于 CDDA 的"商业化重制" ② 更友好的上手曲线 ③ 开源协议下的可持续模式 | 90% / 302 条 | **开源分支商业化**的可行性样本 | [Steam](https://store.steampowered.com/app/3560030/) |

### B 类｜环境/涌现模拟驱动

| 游戏 | 年份/状态 | 类型 | 视角/画面 | 核心循环 | 三个辨识度卖点 | 评价量级 | 可借鉴点 | 链接 |
|---|---|---|---|---|---|---|---|---|
| **Noita** | 2020-10-15 正式 | 物理沙盒 roguelite | **2D 侧视像素**（非俯视） | 下探矿洞→法杖/法术编辑→元素反应→圣山 | ① 每个像素都物理模拟 ② 魔杖"编程"（法术排序决定效果） ③ 世界级链式反应（烧/冻/熔/蒸发） | **95% / 63,498 条** | 环境反应链的黄金标准；但侧视 ≠ 用户要的俯视 | [Steam](https://store.steampowered.com/app/881100/) |
| **Dwarf Fortress** | Steam 2022-12-06（$29.99）；**Adventure Mode 2025-01-23** 正式上线；Steam 销量 100 万（2025-04） | 世界模拟 / roguelike | 2D 俯视 tile（可 ASCII） | 要塞经营 或 冒险模式单角色探索 | ① 生成带完整历史的世界 ② 情绪/物理/生态模拟 ③ 要塞与冒险双模式 | **95% / 24,267 条** | "世界即叙事"；但也证明模拟深度需要十年 | [Steam](https://store.steampowered.com/app/975370/) |
| **Stoneshard** | 2020 起 **EA**，2025 年仍为 0.9，1.0 无日期 | 硬核生存 roguelike RPG | **像素俯视 2.5D**（用户目标形态最接近者） | 接契约→探索地牢→身体部位/疼痛/饥饿→技能树 | ① 身体部位 + 疼痛/感染/饥饿的硬核状态 ② 像素俯视的 2.5D 表现力 ③ 技能树 + 装备驱动的构筑 | **约 74.6% 好评 / 约 3.4 万条**（SteamDB 快照）；Metacritic 70 | 视觉与系统**双重参照物**；反面教训：EA 6 年、更新慢、玩家信任流失 | [Steam](https://store.steampowered.com/app/625960/) |
| **SULFUR** | 2024-10-28 **EA** → **1.0 于 2026-10-28** 上线（PC + 主机） | FPS roguelike | **第一人称**（非俯视） | 下地牢→枪械改装→搜刮→撤离 | ① 枪械部件改装 ② 地牢搜刮循环 ③ 卡通渲染 + 黑色幽默 | EA 期 10 万份、约 3,000 条 86%（2025-01） | EA 两年才 1.0；"内容密度不足"是主要差评点 | [Steam](https://store.steampowered.com/app/2124120/) |
| **Barony** | 2015-06 Greenlight 上线，长期更新（V4.3.0）；**2026-06 销量破 100 万** | 第一人称 roguelike | 第一人称 3D | 地牢→职业/陷阱/秘密→合作闯关 | ① 硬核职业与陷阱 ② 多人合作 ③ 秘密/图鉴（Compendium）式长线收集 | 92% / 4,870 条 | 长尾更新 + 合作 = 十一年后仍在增长 | [Steam](https://store.steampowered.com/app/371970/) |
| **KeeperRL** | 2024-02-29 **1.0** 正式（EA 自 2014） | 地下城主模拟 + roguelike | 2D 俯视 tile | 建造地牢→管理爪牙→入侵冒险者 | ① 建造/经营/入侵三合一 ② 爪牙 AI 与装备 ③ mod 支持 | 84% / 1,461 条 | "模拟 + 爬行"融合，适合做长线而非单局 | [Steam](https://store.steampowered.com/app/329970/) |

### C 类｜2023-2026 新作与口碑作

| 游戏 | 年份/状态 | 类型 | 视角/画面 | 核心循环 | 三个辨识度卖点 | 评价量级 | 可借鉴点 | 链接 |
|---|---|---|---|---|---|---|---|---|
| **Hades II** | 2024-05 EA → **2025-09-25 1.0** | 动作 roguelite | 2.5D 俯视等距（手绘） | 逐房间清怪→神祝福构筑→Boss→叙事推进 | ① 顶级战斗手感与打击反馈 ② 每次死亡都推进叙事 ③ 祝福（Boon）组合构筑 | **94% / 43,916 条** | 可读性/爽感/叙事驱动重复的标杆 | [Steam](https://store.steampowered.com/app/1145350/) |
| **Slay the Spire 2** | **2026-03-05 EA** | 卡牌 roguelike | 2D 侧视（非俯视） | 爬塔→卡组构筑→精英/Boss | ① 卡牌构筑的品类定义者 ② 角色机制差异极大 ③ 路线/事件决策密度 | **94% / 1.6 万+ 条**（EA 两天），峰值 50 万在线 | 局内"每一步都在做选择"的节奏设计 | [Steam](https://store.steampowered.com/app/2868840/) |
| **Wildfrost** | 2023-04-12 正式 | 卡牌 roguelike | 2D 侧视（手绘，非俯视） | 战斗→倒计时结算→伙伴/护符构筑 | ① 倒计时（counter）机制改写回合节奏 ② 伙伴牌与护符的乘算 ③ 高辨识度美术 | 82% / 7,571 条 | 机制上"改一条规则"就能立住辨识度 | [Steam](https://store.steampowered.com/app/1811990/) |
| **Halls of Torment** | 2023-05-24 EA → **2024-09-24 1.0**；销量 100 万+ | 幸存者类 action roguelite | **像素等距 2.5D 俯视** | 20 分钟一波→刷装备/技能→Boss | ① 类暗黑刷宝 + 幸存者割草 ② 像素等距的 2.5D 表现 ③ 装备掉落与词条 | **95% / 24,263 条** | 与用户目标形态最接近的**表现力**样本（但玩法浅） | [Steam](https://store.steampowered.com/app/2218750/) |
| **The Last Spell** | 2023-03-09 1.0 | 回合制塔防 roguelite | **像素等距 2.5D 俯视** | 白天建城→夜晚波次防守→永久成长 | ① 像素等距的大规模战场表现 ② 回合制 + 塔防的独特混合 ③ 英雄构筑 + 城防建设 | 91% / 10,490 条 | **像素 2.5D 俯视 + 回合制**的现成视觉方案 | [Steam](https://store.steampowered.com/app/1105670/) |
| **Emberward** | 2024-06-25 **EA**（官方称 6-12 个月完成） | 塔防 roguelite | 2D 俯视像素 | 俄罗斯方块式铺路→建塔→守波次 | ① 方块拼接地形决定塔位 ② 26 种塔 + 40 神器 ③ 空间规划即构筑 | 96% / 1,436 条 | "空间规划"也能当构筑深度 | [Steam](https://store.steampowered.com/app/2459550/) |
| **ZERO Sievert** | EA → **2024-10-23 1.0**；销量 60 万+ | 俯视提取射击 roguelite | **像素俯视 2.5D** | 出击→搜刮→撤离→升级基地 | ① 像素俯视 + 硬核背包 ② 枪械/弹药细分 ③ 撤离式风险收益 | 85% / 11,319 条 | 像素俯视 + 硬核系统的量级样本 | [Steam](https://store.steampowered.com/app/1782120/) |
| **MENACE** | **2026-02-05 EA**；$29.99；发行 Hooded Horse | 回合制战术（非 roguelike） | 3D 俯视战场 | 小队战术战斗→战役层资源/装备 | ① 深度小队战术 ② 动态战役 ③ 高制作规格 | 约 87% 好评、首发 2 万同时在线 | 战术层 + 战役层的组合，可作"外圈结构"参考 | [Steam](https://store.steampowered.com/app/2432860/) |
| **Shadowed: The Demon Castle of Ooe** | 2024-10-13 EA → **2025-08-17 1.0**；¥62 | 传统 roguelike | 2D 俯视像素 | 潜行/战斗→6 职业 200+ perk→关卡规划 | ① 重潜行与长期规划 ② 200+ perk 的构筑 ③ 高难度 | **量级极小**（SteamDB 记录同时在线峰值仅 8 人） | **反面案例**：无曝光 = 再好也卖不动 | [Steam](https://store.steampowered.com/app/2825130/) |
| **House of Necrosis** | 2025-10-06 正式 | 回合制恐怖 RPG roguelike | 复古 32-bit 3D 视角（非俯视） | 探索随机变化的宅邸→战斗→解谜 | ① 复古 32-bit 3D 美术 ② 每次进入地图变化 ③ 恐怖氛围 | 待核实（新作） | "复古 3D 视角"是不走像素的另一条路 | [Steam](https://store.steampowered.com/app/2005870/) |

---

## ③ 分 A/B/C/D 类短评

### A 类：ToME4 直接同类——"深度已经够深，表达全都过时"

这一类的共同现状是**系统极深、表现极旧**。ToME4 本体 7,514 条 94% 说明品类需求真实存在，但它的 UI、格子美术、信息呈现基本停留在 2013 年；更要命的是**自 2023-06-30 起 Steam 再无公告**，第四资料片 The Lost Land（2019 年公布，2023-02 预览 6 新种族 / 3 新职业 / 22 新区域 / 新战役）长期停在"beta 即将开始"，第五资料片 Beneath the Tides 只公布过合作开发。**品类旗舰处于事实停滞状态**——这对新项目是明确的窗口。

真正在 2024-2026 抢到新血的，是"**短局 + 高构筑密度**"的一派：Path of Achra（98%/1,573）用 2-4 小时单局把 combo 爆点前置；Rift Wizard 系列（93% → 90%）把每层做成"法术解题"；Elin（93%/35 万份）走相反方向——用自由度和家园经营把 roguelike 拉成长期养成。Elona 血统 + 中文支持 + ¥110 的定价，说明**东亚市场对"自由到野"的像素 RPG 有强需求**。

DCSS / Brogue / Sil-Q / CDDA 这条开源线提供了最便宜的"设计资产"：DCSS 的自动探索把跑图成本降到几乎为零（用户项目应当直接抄这个交互范式）；Brogue 的元素链与高对比视觉是可读性标杆；Sil-Q 的潜行/光照/声音感知系统是"环境交互"里性价比最高的一档——它只用一个"感知"层就改变了整个游戏。**ToME4 与 Brogue 之间那条缝（深度 + 可读 + 像素 2.5D）就是用户要站的位置。**

### B 类：环境/涌现模拟——差异化最大，成本也最大

B 类的真相是：**涌现不是设计出来的，是养出来的**。Qud 从 2007 年做到 2024 年才 1.0；Noita 的"每像素物理"是自研引擎十年；DF 的模拟深度换来 100 万销量但也换来"新手劝退"的恶名。对独立团队，正解不是"做一个 Noita"，而是**做一张有限但可组合的交互矩阵**：元素（火/水/毒/电/冰/烟）× 材质（木/草/油/金属/血肉）× 状态（湿/燃/冻/导电/腐蚀），四五个元素 × 五六种材质已经能产出玩家津津乐道的"意外"，成本却是一个数量级以内。

Stoneshard 是**目标形态最接近的参照物**：像素俯视、身体部位/疼痛/感染/饥饿、技能树 + 装备构筑，视觉上就是"像素 2.5D 俯视回合制深度 RPG"。但它是反面教材的另一半：EA 六年、2025 年仍是 0.9、约 74.6% 好评（3.4 万条）、差评集中在"更新慢、1.0 遥遥无期"。**它的美术和状态系统值得学，它的开发节奏绝不能学。** SULFUR（EA 两年、1.0 于 2026-10-28 上线）同样是"EA 期内容密度不足"的教训；Barony 则是正例——2015 年上线、持续更新到 2026 年销量破 100 万，**长尾靠的是"每次都加一点"的稳定输出，而不是一次性大版本**。

### C 类：2023-2026 新作——量级由"可读性 + 节奏"决定，不由"系统数量"决定

C 类的数据非常一致：Halls of Torment 95%/2.4 万、Hades II 94%/4.4 万、The Last Spell 91%/1.05 万、ZERO Sievert 85%/1.13 万、Slay the Spire 2 两天 1.6 万条 94%。它们的系统深度**远不如** ToME4，但每一项机制都能被玩家"看见"：伤害数字、掉落光效、敌人意图、明确的 next goal。反观 Shadowed（2025-08 发售，同时在线峰值 8 人）——6 职业 200+ perk 的传统 roguelike，系统不差，但没有曝光、没有可读的视觉钩子，直接沉底。

**对用户项目最直接的两条结论**：① 像素 2.5D 俯视 + 回合制的视觉方案，The Last Spell 和 Halls of Torment 已经验证过"好看且好卖"，可直接作为表现基准；② 深度必须"可见"——把构筑结果外显为数值跳字、特效、状态图标、敌人行为变化，否则 40 个技能树也换不来一个好评。

### D 类（可读性/爽感参照，不单列游戏）

- **Hades II（94%/4.4 万）**：信息可读性天花板——每屏敌我状态用颜色/轮廓/音效三重编码；死亡即叙事推进，把"失败"变成奖励。
- **Slay the Spire 2（94%，EA 两天 1.6 万条）**：每回合都在做有信息支撑的选择；敌人意图完全透明，难度来自决策而非隐藏信息。
- **Halls of Torment（95%/2.4 万）**：像素等距 + 割草 + 装备掉落的即时正反馈，是"低深度高爽感"的最优解。
- **The Last Spell（91%/1.05 万）**：证明像素等距 2.5D 能承载大规模回合制战场。
- 反面：ToME4 / CDDA / Qud 的信息密度极高但**视觉编码极弱**，新手前 30 分钟流失率是这类游戏的共同死因。

---

## ④ 2024-2026 值得关注 / 即将发售（只写能核实的）

**已发售、值得回看（按时间）**
- 2024-03-24 **Rift Wizard 2** 进 EA（[Steam](https://store.steampowered.com/app/2058570/)）
- 2024-05-07 **Path of Achra** 正式发售，98%/1,573（[Steam](https://store.steampowered.com/app/2128270/)）
- 2024-09-24 **Halls of Torment** 1.0，95%/2.4 万、销量破百万（[Steam](https://store.steampowered.com/app/2218750/)）
- 2024-10-23 **ZERO Sievert** 1.0，85%/1.13 万、销量 60 万（[Steam](https://store.steampowered.com/app/1782120/)）
- 2024-11-01 **Elin** 进 EA，93%/35 万份（[Steam](https://store.steampowered.com/app/2135150/)）
- 2024-12-05 **Caves of Qud 1.0**，95%/约 1.07 万、$30（[Steam](https://store.steampowered.com/app/333640/)）
- 2025-01-23 **Dwarf Fortress Adventure Mode** 正式上线（[Steam](https://store.steampowered.com/app/975370/)）
- 2025-07-11 **Cataclysm: The Last Generation** 发售，90%/302（[Steam](https://store.steampowered.com/app/3560030/)）
- 2025-08-17 **Shadowed: The Demon Castle of Ooe** 1.0（销量惨淡，反面案例）（[Steam](https://store.steampowered.com/app/2825130/)）
- 2025-09-25 **Hades II 1.0**，94%/4.4 万（[Steam](https://store.steampowered.com/app/1145350/)）
- 2025-10-06 **House of Necrosis** 发售（[Steam](https://store.steampowered.com/app/2005870/)）
- 2026-02-05 **MENACE** 进 EA，$29.99，约 87%（[Steam](https://store.steampowered.com/app/2432860/)）
- 2026-03-05 **Slay the Spire 2** 进 EA，94%/1.6 万+、峰值 50 万在线（[Steam](https://store.steampowered.com/app/2868840/)）
- 2026-06-23 **Rift Wizard 3** 正式发售，90%/354（[Steam](https://store.steampowered.com/app/4366330/)）
- 2026-10-28 **SULFUR 1.0** 上线 PC + 主机（[Steam](https://store.steampowered.com/app/2124120/)）

**尚未发售 / 时间未定（可核实部分）**
- **ToME4「The Lost Land」**：2019 年公布，2023-02 官方预览 6 种族 / 3 职业 / 22 区域 / 新战役，1.7.5（2023-05）、1.7.6（2023-06）为其铺路；此后 Steam 无公告，**是否仍在开发待核实**（[isitdoneyet 评估](https://isitdoneyet.gg/game/tales-of-majeyal)）
- **ToME4「Beneath the Tides」**：官方仅公布与社区 modder 合作开发，无日期
- **Elin 1.0**：官方口径"计划 2026 年底结束 EA"
- **Stoneshard 1.0**：EA 六年仍 0.9，无日期（[官网路线图](https://stoneshard.com/wiki/Development_roadmap)）
- **Monomyth**：Steam 页明示"EA 预计持续到 2027"（第一人称地牢 RPG，非本类核心，仅作 EA 周期参照）（[Steam](https://store.steampowered.com/app/908360/)）
- **Approaching Infinity 完成版**：开发者 2025 年称计划完成，现状待核实（[Steam](https://store.steampowered.com/app/551620/)）

> **信号**：因为核实日期已是 2026-10，原本"2025 即将发售"的名单几乎清空——**传统 roguelike 的供给端非常稀疏**，这既是空位，也说明这个品类"做得出来的人少、卖得爆的人更少"。

---

## ⑤ 横向洞察（7 条）

1. **视觉品类空位**：深度回合制 = 扁平 tile 俯视（ToME4 / DCSS / CDDA / Qud / Cogmind）；像素 2.5D 俯视 = 要么浅度（Halls of Torment / The Last Spell 是塔防/幸存者）、要么半成品（Stoneshard 回合制像素俯视，但 EA 六年仍 0.9）。**"像素 2.5D 俯视 × 回合制 × ToME 级构筑"没有成功样本**——这是用户项目最锋利的差异化，也意味着没有现成的受众预期可以蹭，首曝必须自己讲清楚"这是什么"。
2. **量级预期要现实**：硬核回合制的评价体量普遍 1k-1 万（PoA 1,573、Qud 1.07 万、ToME 7,514、RW3 354），而 roguelite 头部 2-4 万起（HoT 2.4 万、Hades II 4.4 万）。**可对标的目标是"1-3 万条评价、10-30 万份"**，别按 Hades 的量级做预算。
3. **构筑深度必须"可验证"**：98%/95%/94% 的那批游戏，玩家能在 30 秒内看出"这个 build 变强了"。设计上要把乘算关系、阈值突破、状态连锁做成**可观测事件**（跳字、音效、敌人行为改变），而不是藏在伤害公式里。
4. **玩家最恨的不是难，是"看不到进度"**：Stoneshard（EA 6 年/0.9/74.6%）、SULFUR（EA 两年，差评集中在"2-3 小时后重复"）、Monomyth（EA 到 2027）、ToME（三年无公告）。**把 scope 写死、把路线图兑现、把小版本节奏稳定**，本身就是竞争力；反之，"深度模拟"会被玩家读成"又一个烂尾 EA"。
5. **环境交互要做"矩阵"不要做"物理"**：Noita/Qud 的成本是十年；可行解是 4-6 种元素 × 5-6 种材质 × 5-6 种状态的可组合表，加上"玩家能预测"的规则文案。**可预测的涌现 > 不可预测的混乱**（Brogue 用极简规则做出了最好的涌现口碑）。
6. **可读性投资的 ROI 最高**：HoT（95%/2.4 万）系统极浅但反馈极强；ToME/CDDA/Qud 系统极深但信息编码极弱，新手 30 分钟流失。用户项目若走"深度"路线，**必须把 UI/UX 当核心玩法做**：敌我状态图标化、伤害来源可视化、下一步目标常驻显示、自动探索（抄 DCSS）。
7. **平台与本地化有额外红利**：Elin 35 万份（¥110、中文支持）、ZERO Sievert 60 万、SULFUR EA 10 万，说明"像素 + 硬核"在东亚/欧洲有超预期市场；**Steam 标签 `Traditional Roguelike`（tag 831157）只有 532 款游戏**，是精准但小众的流量入口，头部评分 8.4（ToME）——上线时标签选择与首周曝光比系统深度更决定生死。

---

## ⑥ 参考链接汇总

**A 类**
- Tales of Maj'Eyal：[Steam](https://store.steampowered.com/app/259680/) ｜ [isitdoneyet 开发状态评估](https://isitdoneyet.gg/game/tales-of-majeyal) ｜ [RogueBasin](https://www.roguebasin.com/index.php/Tales_of_Maj%27Eyal)
- Path of Achra：[Steam](https://store.steampowered.com/app/2128270/)
- Rift Wizard：[Steam](https://store.steampowered.com/app/1271280/) ｜ Rift Wizard 2：[Steam](https://store.steampowered.com/app/2058570/) ｜ Rift Wizard 3：[Steam](https://store.steampowered.com/app/4366330/)
- Dungeon Crawl Stone Soup：[官网](https://crawl.develz.org/)
- Caves of Qud：[Steam](https://store.steampowered.com/app/333640/)
- Cataclysm: DDA：[官网](https://cataclysmdda.org/) ｜ Cataclysm: Bright Nights：[GitHub](https://github.com/cataclysmbnteam/Cataclysm-BN)
- Brogue CE：[GitHub](https://github.com/tmewett/BrogueCE) ｜ Sil-Q：[GitHub](https://github.com/sil-quirk/sil-q)
- Zorbus：[Steam](https://store.steampowered.com/app/2125420/) ｜ Jupiter Hell：[Steam](https://store.steampowered.com/app/811320/) ｜ Cogmind：[Steam](https://store.steampowered.com/app/722730/)
- Tangledeep：[Steam](https://store.steampowered.com/app/628770/) ｜ Dungeonmans：[Steam](https://store.steampowered.com/app/288120/) ｜ SotS: The Pit：[Steam](https://store.steampowered.com/app/233700/) ｜ Dungeons of Dredmor：[Steam](https://store.steampowered.com/app/98800/)
- Elin：[Steam](https://store.steampowered.com/app/2135150/) ｜ The Doors of Trithius：[Steam](https://store.steampowered.com/app/1519490/) ｜ Approaching Infinity：[Steam](https://store.steampowered.com/app/551620/) ｜ Cataclysm: The Last Generation：[Steam](https://store.steampowered.com/app/3560030/)

**B 类**
- Noita：[Steam](https://store.steampowered.com/app/881100/) ｜ Dwarf Fortress：[Steam](https://store.steampowered.com/app/975370/)
- Stoneshard：[Steam](https://store.steampowered.com/app/625960/) ｜ [开发路线图](https://stoneshard.com/wiki/Development_roadmap)
- SULFUR：[Steam](https://store.steampowered.com/app/2124120/) ｜ Barony：[Steam](https://store.steampowered.com/app/371970/) ｜ KeeperRL：[Steam](https://store.steampowered.com/app/329970/)

**C 类**
- Hades II：[Steam](https://store.steampowered.com/app/1145350/) ｜ Slay the Spire 2：[Steam](https://store.steampowered.com/app/2868840/)
- Halls of Torment：[Steam](https://store.steampowered.com/app/2218750/) ｜ The Last Spell：[Steam](https://store.steampowered.com/app/1105670/) ｜ Wildfrost：[Steam](https://store.steampowered.com/app/1811990/)
- Emberward：[Steam](https://store.steampowered.com/app/2459550/) ｜ ZERO Sievert：[Steam](https://store.steampowered.com/app/1782120/)
- MENACE：[Steam](https://store.steampowered.com/app/2432860/) ｜ Shadowed: The Demon Castle of Ooe：[Steam](https://store.steampowered.com/app/2825130/) ｜ House of Necrosis：[Steam](https://store.steampowered.com/app/2005870/)

**检索工具/数据源**
- [SteamPeek · Traditional Roguelike 标签页（532 款）](https://steampeek.hu/?tagid=831157)
- [isitdoneyet.gg（EA/开发状态追踪）](https://isitdoneyet.gg/game/tales-of-majeyal)
- [RogueBasin（开源 roguelike 百科）](https://www.roguebasin.com/)
- [Cataclysm DDA 官网下载页（稳定版 0.I-1）](https://cataclysmdda.org/)

---

### 附：未核实清单（不猜，留给后续补）

| 项目 | 状态 |
|---|---|
| Rift Wizard 2 评价条数/好评率 | 待核实（EA 中，只确认 EA 起始日 2024-03-24） |
| Cogmind 评价总数 | 待核实（长期 EA，只确认 EA 起始 2017-10-16） |
| Approaching Infinity 当前完成度 | 待核实（开发者 2025 年称计划完成） |
| Zorbus Steam 首次上架日 | 待核实（约 2020，商店 365 条 90%） |
| The Doors of Trithius 发售年 | 待核实（EA 中，470 条 96%） |
| House of Necrosis 评价量 | 待核实（2025-10-06 新作） |
| ToME4「The Lost Land」是否仍在开发 | 待核实（2023-06 后无官方公告） |
| 各作实时价格 | 多为地区定价快照（ToME $6.99、Qud $30、Elin ¥110、MENACE $29.99、Shadowed ¥62 可核实；其余未逐一核实） |
