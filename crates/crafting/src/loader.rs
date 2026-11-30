//! 制造领域 loader：`data/crafting/recipes/{id}.recipe.scn.json` +
//! `data/crafting/workbenches/{id}.workbench.scn.json`。
//!
//! 设计要点（契约 `配置化内容层-v1` §2.8）：
//! - 配方 / 工作台都是**数据型**资产：文件是 `{ meta, scenes }` 信封，loader 把 meta
//!   与合并后的 scenes 拼成一个对象，再解析成领域 `Asset`。
//! - 跨领域引用（配方里的材料 / 产物）在 JSON 里只写 object **id**；loader 里用
//!   [`content_asset::object_path`] 拼资产根相对路径，再用 `LoadContext::load` 解析成
//!   `Handle<ObjectAsset>`。**运行时系统不依赖 `AssetServer`，只认句柄**。
//! - `RecipeKind` / `IngredientSlot` / `WorkbenchKind` 三个私有 enum 的 `match`
//!   **只允许**出现在本文件和 `crafting/systems.rs`（契约 §5）。
//!
//! 一个 JSON 文件 = 一个配方；加配方只加文件，不改 Rust。

use std::io;

use bevy::asset::io::Reader;
use bevy::asset::{Asset, AssetLoader, Handle, LoadContext, VisitAssetDependencies};
use bevy::reflect::TypePath;
use serde::Deserialize;

use content_asset::read_composed_json;
use content_data::loaders::object_loader::ObjectAsset;

/// id → 资产根相对路径（`objects/{id}.object.scn.json`）。
///
/// Lead 已把全部领域的 id→路径映射集中在 [`content_asset`]，这里只做转出，
/// 方便测试 / 其它领域从制造模块取用，避免重复定义。
pub use content_asset::object_path;

// ---------------------------------------------------------------------------
// 私有 enum（match 只在本文件 + crafting/systems.rs）
// ---------------------------------------------------------------------------

/// 配方种类。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RecipeKind {
    Smithing,
    Alchemy,
    Enchanting,
    Cooking,
}

impl RecipeKind {
    /// 该配方种类需要的**专属工作台**。
    ///
    /// `None` = v1 没有专属工作台（`Cooking` 暂无数据；工作台 enum 里也没有灶台变体），
    /// 任意工作台都可以开工。
    pub const fn required_workbench(self) -> Option<WorkbenchKind> {
        match self {
            RecipeKind::Smithing => Some(WorkbenchKind::Forge),
            RecipeKind::Alchemy => Some(WorkbenchKind::AlchemyTable),
            RecipeKind::Enchanting => Some(WorkbenchKind::EnchantingAltar),
            RecipeKind::Cooking => None,
        }
    }

    /// 稳定的 snake_case 名字（日志 / 存档 / 报告用）。
    pub const fn as_str(self) -> &'static str {
        match self {
            RecipeKind::Smithing => "smithing",
            RecipeKind::Alchemy => "alchemy",
            RecipeKind::Enchanting => "enchanting",
            RecipeKind::Cooking => "cooking",
        }
    }
}

/// 材料槽位（配方的 `inputs[].slot`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IngredientSlot {
    Ore,
    Ingot,
    Leather,
    Essence,
    Catalyst,
    Tool,
}

impl IngredientSlot {
    /// 稳定的 snake_case 名字。
    pub const fn as_str(self) -> &'static str {
        match self {
            IngredientSlot::Ore => "ore",
            IngredientSlot::Ingot => "ingot",
            IngredientSlot::Leather => "leather",
            IngredientSlot::Essence => "essence",
            IngredientSlot::Catalyst => "catalyst",
            IngredientSlot::Tool => "tool",
        }
    }
}

/// 工作台种类。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WorkbenchKind {
    Forge,
    AlchemyTable,
    EnchantingAltar,
}

impl WorkbenchKind {
    /// 这个工作台能否承接某种配方。
    ///
    /// 规则：每种配方有专属工作台；`Cooking` 在 v1 没有专属工作台（见
    /// [`RecipeKind::required_workbench`]），任意工作台都可用。
    pub const fn accepts(self, kind: RecipeKind) -> bool {
        match (self, kind) {
            (WorkbenchKind::Forge, RecipeKind::Smithing) => true,
            (WorkbenchKind::AlchemyTable, RecipeKind::Alchemy) => true,
            (WorkbenchKind::EnchantingAltar, RecipeKind::Enchanting) => true,
            // 无专属工作台的配方：任意工作台都能做（v1 只有 Cooking 走这条）。
            (_, RecipeKind::Cooking) => true,
            _ => false,
        }
    }

    /// 稳定的 snake_case 名字（同时就是 `workbench` 资产的 id 前缀约定）。
    pub const fn as_str(self) -> &'static str {
        match self {
            WorkbenchKind::Forge => "forge",
            WorkbenchKind::AlchemyTable => "alchemy_table",
            WorkbenchKind::EnchantingAltar => "enchanting_altar",
        }
    }
}

// ---------------------------------------------------------------------------
// 配方资产
// ---------------------------------------------------------------------------

/// 一条材料需求。`object` 是解析后的 `Handle<ObjectAsset>`（材料也是 ObjectAsset，
/// 契约 §2.5：`kind: material`）。
#[derive(Debug, Clone, VisitAssetDependencies)]
pub struct RecipeInput {
    /// 材料槽位：用于事件描述 / 后续「按槽位换材料」的扩展，不参与数量计算。
    pub slot: IngredientSlot,
    /// 材料对象句柄。
    #[dependency]
    pub object: Handle<ObjectAsset>,
    /// 需求数量（>= 1，loader 校验）。
    pub count: u32,
}

/// 配方产物。
#[derive(Debug, Clone, VisitAssetDependencies)]
pub struct RecipeOutput {
    /// 产物对象句柄。
    #[dependency]
    pub object: Handle<ObjectAsset>,
    /// 产出数量（>= 1，loader 校验）。
    pub count: u32,
}

/// 副产物：`chance` 是掉落概率（0.0-1.0）。运行时若无随机源，只产出 `chance >= 1.0` 的条目。
#[derive(Debug, Clone, VisitAssetDependencies)]
pub struct RecipeByproduct {
    /// 副产物对象句柄。
    #[dependency]
    pub object: Handle<ObjectAsset>,
    /// 产出数量（>= 1，loader 校验）。
    pub count: u32,
    /// 产出概率（0.0-1.0，loader 校验并夹取）。
    pub chance: f32,
}

/// 配方技能需求。运行时用 `Attributes.level` 近似（v1 没有独立的制造技能等级）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
pub struct RecipeSkill {
    /// 技能种类（与配方 `kind` 一致）。
    pub kind: RecipeKind,
    /// 需求等级（1 = 入门；工作台 tier 不够仍会先失败）。
    pub level: u32,
}

/// 配方资产。
///
/// 字段名与契约 §2.8 一一对应：`id/name/kind/target/inputs/output/byproducts/workbench/skill/time`，
/// 另加内容清单 §8.2 的 `tier` 与可选的 `description`。
#[derive(Asset, TypePath, Debug, Clone)]
pub struct RecipeAsset {
    /// 稳定 snake_case id，与文件名一致（`{id}.recipe.scn.json`）。
    pub id: String,
    /// 显示名。
    pub name: String,
    /// 配方种类（决定专属工作台）。
    pub kind: RecipeKind,
    /// 配方 tier：`recipe.tier <= workbench.tier` 才可制作（内容清单 §8.3 的规则）。
    pub tier: u8,
    /// 被附魔 / 被改造的目标槽位。
    ///
    /// v1 语义：**`Enchanting` 配方必须声明 `target`，且该槽位必须出现在 `inputs` 里**
    /// （"附魔需要目标存在"）。其它种类可以为 `null`。
    pub target: Option<IngredientSlot>,
    /// 材料需求。
    #[dependency]
    pub inputs: Vec<RecipeInput>,
    /// 主产物。
    #[dependency]
    pub output: RecipeOutput,
    /// 副产物（可为空）。
    #[dependency]
    pub byproducts: Vec<RecipeByproduct>,
    /// 需要的工作台种类（与 `kind` 的专属工作台一致；运行时用 `Workbench.kind` 校验）。
    pub workbench: WorkbenchKind,
    /// 技能需求。
    pub skill: RecipeSkill,
    /// 制造耗时（秒，f32；固定步长按 60Hz 推进）。
    pub time: f32,
    /// 可选说明文本（UI 用）。
    pub description: String,
}

impl RecipeAsset {
    /// 所有材料的总数（UI / 校验辅助）。
    pub fn total_input_count(&self) -> u32 {
        self.inputs.iter().map(|input| input.count).sum()
    }

    /// 该配方能否在这个工作台上开工（种类 + tier 两条规则合在一起）。
    pub fn workbench_allows(&self, kind: WorkbenchKind, tier: u8) -> bool {
        self.workbench == kind && self.tier <= tier
    }
}

// ---------------------------------------------------------------------------
// 工作台资产
// ---------------------------------------------------------------------------

/// 工作台资产。运行时由 `Workbench` 组件承载 `kind/tier` 的副本。
#[derive(Asset, TypePath, Debug, Clone)]
pub struct WorkbenchAsset {
    /// 稳定 snake_case id，与文件名一致（`{id}.workbench.scn.json`）。
    pub id: String,
    /// 显示名。
    pub name: String,
    /// 工作台种类。
    pub kind: WorkbenchKind,
    /// 工作台 tier：`recipe.tier <= tier` 才可制作。
    pub tier: u8,
    /// 该工作台能承接的配方种类（内容清单 §8.3 的 `recipe_kinds`）。
    pub recipe_kinds: Vec<RecipeKind>,
    /// 交互半径（格；v1 只存数据，系统暂不校验距离）。
    pub interaction_radius: f32,
    /// 制造速度倍率（1.0 = 标准；v1 只存数据，`CraftingJob.time` 直接取配方 `time`）。
    pub craft_speed: f32,
}

impl WorkbenchAsset {
    /// 该工作台能否承接某种配方（`recipe_kinds` 白名单）。
    pub fn accepts(&self, kind: RecipeKind) -> bool {
        self.recipe_kinds.contains(&kind)
    }
}

// ---------------------------------------------------------------------------
// loader
// ---------------------------------------------------------------------------

/// 配方 loader：扩展名 `recipe.scn.json`。
#[derive(TypePath, Debug, Clone, Copy, Default)]
pub struct RecipeLoader;

impl AssetLoader for RecipeLoader {
    type Asset = RecipeAsset;
    type Settings = ();
    type Error = io::Error;

    async fn load(
        &self,
        reader: &mut dyn Reader,
        _settings: &Self::Settings,
        load_context: &mut LoadContext<'_>,
    ) -> Result<Self::Asset, Self::Error> {
        let raw: RawRecipe =
            read_composed_json(load_context, "crafting/recipes", "recipe.scn.json", reader).await?;
        raw.resolve(load_context)
    }

    fn extensions(&self) -> &[&str] {
        &["recipe.scn.json"]
    }
}

/// 工作台 loader：扩展名 `workbench.scn.json`。
#[derive(TypePath, Debug, Clone, Copy, Default)]
pub struct WorkbenchLoader;

impl AssetLoader for WorkbenchLoader {
    type Asset = WorkbenchAsset;
    type Settings = ();
    type Error = io::Error;

    async fn load(
        &self,
        reader: &mut dyn Reader,
        _settings: &Self::Settings,
        load_context: &mut LoadContext<'_>,
    ) -> Result<Self::Asset, Self::Error> {
        let raw: RawWorkbench = read_composed_json(
            load_context,
            "crafting/workbenches",
            "workbench.scn.json",
            reader,
        )
        .await?;
        raw.resolve()
    }

    fn extensions(&self) -> &[&str] {
        &["workbench.scn.json"]
    }
}

// ---------------------------------------------------------------------------
// 原始 serde 结构（JSON → 资产的中转；跨领域引用在这里是 String id）
// ---------------------------------------------------------------------------

fn default_tier() -> u8 {
    1
}

fn default_interaction_radius() -> f32 {
    1.0
}

fn default_craft_speed() -> f32 {
    1.0
}

#[derive(Debug, Deserialize)]
struct RawRecipe {
    id: String,
    name: String,
    kind: RecipeKind,
    #[serde(default = "default_tier")]
    tier: u8,
    #[serde(default)]
    target: Option<IngredientSlot>,
    #[serde(default)]
    inputs: Vec<RawRecipeInput>,
    output: RawRecipeOutput,
    #[serde(default)]
    byproducts: Vec<RawRecipeByproduct>,
    workbench: WorkbenchKind,
    skill: RecipeSkill,
    time: f32,
    #[serde(default)]
    description: String,
}

#[derive(Debug, Deserialize)]
struct RawRecipeInput {
    slot: IngredientSlot,
    /// object id（跨领域引用只写 id）。
    object: String,
    count: u32,
}

#[derive(Debug, Deserialize)]
struct RawRecipeOutput {
    object: String,
    count: u32,
}

#[derive(Debug, Deserialize)]
struct RawRecipeByproduct {
    object: String,
    count: u32,
    #[serde(default = "default_chance")]
    chance: f32,
}

fn default_chance() -> f32 {
    1.0
}

#[derive(Debug, Deserialize)]
struct RawWorkbench {
    id: String,
    name: String,
    kind: WorkbenchKind,
    #[serde(default = "default_tier")]
    tier: u8,
    #[serde(default)]
    recipe_kinds: Vec<RecipeKind>,
    #[serde(default = "default_interaction_radius")]
    interaction_radius: f32,
    #[serde(default = "default_craft_speed")]
    craft_speed: f32,
}

fn invalid(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.into())
}

impl RawRecipe {
    /// 纯数据校验（不碰 `LoadContext`，单测可直接调）。
    fn validate(&self) -> io::Result<()> {
        if self.output.count == 0 {
            return Err(invalid(format!(
                "配方 `{}`: output.count 必须 >= 1",
                self.id
            )));
        }
        for (index, input) in self.inputs.iter().enumerate() {
            if input.count == 0 {
                return Err(invalid(format!(
                    "配方 `{}`: inputs[{index}].count 必须 >= 1",
                    self.id
                )));
            }
        }
        for (index, byproduct) in self.byproducts.iter().enumerate() {
            if byproduct.count == 0 {
                return Err(invalid(format!(
                    "配方 `{}`: byproducts[{index}].count 必须 >= 1",
                    self.id
                )));
            }
            if !(0.0..=1.0).contains(&byproduct.chance) {
                return Err(invalid(format!(
                    "配方 `{}`: byproducts[{index}].chance 必须在 0.0-1.0 之间（当前 {}）",
                    self.id, byproduct.chance
                )));
            }
        }
        if !self.time.is_finite() || self.time < 0.0 {
            return Err(invalid(format!(
                "配方 `{}`: time 必须是 >= 0 的有限秒数（当前 {}）",
                self.id, self.time
            )));
        }
        // 配方声明的工作台种类必须与配方种类一致（数据自检，避免运行时才发现）。
        if let Some(expected) = self.kind.required_workbench()
            && self.workbench != expected
        {
            return Err(invalid(format!(
                "配方 `{}`: kind = {} 需要工作台 `{}`，但声明的是 `{}`",
                self.id,
                self.kind.as_str(),
                expected.as_str(),
                self.workbench.as_str()
            )));
        }

        // 附魔类配方必须声明被附魔目标槽（运行时 craft_start_system 会再校验一次）。
        if self.kind == RecipeKind::Enchanting && self.target.is_none() {
            return Err(invalid(format!(
                "配方 `{}`: kind = enchanting 必须声明 target 槽位",
                self.id
            )));
        }

        Ok(())
    }

    /// 校验 → 解析跨领域引用（`object id` → `Handle<ObjectAsset>`）→ 构造资产。
    fn resolve(self, load_context: &mut LoadContext<'_>) -> io::Result<RecipeAsset> {
        self.validate()?;

        // 跨领域引用：id → AssetPath → Handle<ObjectAsset>（登记进资产依赖图）。
        let inputs = self
            .inputs
            .into_iter()
            .map(|input| RecipeInput {
                slot: input.slot,
                object: load_object(load_context, &input.object),
                count: input.count,
            })
            .collect();
        let output = RecipeOutput {
            object: load_object(load_context, &self.output.object),
            count: self.output.count,
        };
        let byproducts = self
            .byproducts
            .into_iter()
            .map(|byproduct| RecipeByproduct {
                object: load_object(load_context, &byproduct.object),
                count: byproduct.count,
                chance: byproduct.chance,
            })
            .collect();

        Ok(RecipeAsset {
            id: self.id,
            name: self.name,
            kind: self.kind,
            tier: self.tier,
            target: self.target,
            inputs,
            output,
            byproducts,
            workbench: self.workbench,
            skill: self.skill,
            time: self.time,
            description: self.description,
        })
    }
}

impl RawWorkbench {
    /// 纯数据校验。
    fn validate(&self) -> io::Result<()> {
        if !self.craft_speed.is_finite() || self.craft_speed <= 0.0 {
            return Err(invalid(format!(
                "工作台 `{}`: craft_speed 必须是 > 0 的有限数（当前 {}）",
                self.id, self.craft_speed
            )));
        }
        if !self.interaction_radius.is_finite() || self.interaction_radius < 0.0 {
            return Err(invalid(format!(
                "工作台 `{}`: interaction_radius 必须是 >= 0 的有限数（当前 {}）",
                self.id, self.interaction_radius
            )));
        }
        Ok(())
    }

    fn resolve(self) -> io::Result<WorkbenchAsset> {
        self.validate()?;
        Ok(WorkbenchAsset {
            id: self.id,
            name: self.name,
            kind: self.kind,
            tier: self.tier,
            recipe_kinds: self.recipe_kinds,
            interaction_radius: self.interaction_radius,
            craft_speed: self.craft_speed,
        })
    }
}

/// object id → `Handle<ObjectAsset>`（同时把该路径登记成当前资产的依赖）。
fn load_object(load_context: &mut LoadContext<'_>, id: &str) -> Handle<ObjectAsset> {
    load_context.load(object_path(id))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recipe_kind_requires_expected_workbench() {
        assert_eq!(
            RecipeKind::Smithing.required_workbench(),
            Some(WorkbenchKind::Forge)
        );
        assert_eq!(
            RecipeKind::Alchemy.required_workbench(),
            Some(WorkbenchKind::AlchemyTable)
        );
        assert_eq!(
            RecipeKind::Enchanting.required_workbench(),
            Some(WorkbenchKind::EnchantingAltar)
        );
        assert_eq!(RecipeKind::Cooking.required_workbench(), None);
    }

    #[test]
    fn workbench_kind_accepts_only_its_recipe_kind() {
        assert!(WorkbenchKind::Forge.accepts(RecipeKind::Smithing));
        assert!(!WorkbenchKind::Forge.accepts(RecipeKind::Alchemy));
        assert!(WorkbenchKind::AlchemyTable.accepts(RecipeKind::Alchemy));
        assert!(WorkbenchKind::EnchantingAltar.accepts(RecipeKind::Enchanting));
        // v1：Cooking 没有专属工作台，任意工作台可做。
        assert!(WorkbenchKind::Forge.accepts(RecipeKind::Cooking));
    }

    #[test]
    fn object_path_matches_contract() {
        let path = object_path("iron_sword");
        assert_eq!(
            path.path().to_string_lossy(),
            "objects/iron_sword.object.scn.json"
        );
    }

    // -----------------------------------------------------------------------
    // serde enum 解析 + loader 校验分支（不依赖 App / 资产 IO）
    // -----------------------------------------------------------------------

    fn raw_recipe(json: &str) -> RawRecipe {
        serde_json::from_str(json).expect("测试 JSON 应能按契约 §2.8 反序列化")
    }

    /// 内容清单 §8.5 的合法配方（含空 byproducts）。
    const VALID_RECIPE: &str = r#"
    {
      "id": "recipe_iron_sword",
      "name": "锻造铁剑",
      "kind": "smithing",
      "tier": 1,
      "target": null,
      "inputs": [
        {"slot": "ingot", "object": "iron_ingot", "count": 2},
        {"slot": "tool", "object": "smith_hammer", "count": 1}
      ],
      "output": {"object": "iron_sword", "count": 1},
      "byproducts": [{"object": "iron_ore", "count": 1, "chance": 0.25}],
      "workbench": "forge",
      "skill": {"kind": "smithing", "level": 1},
      "time": 6.0
    }
    "#;

    #[test]
    fn raw_recipe_parses_contract_schema() {
        let raw = raw_recipe(VALID_RECIPE);
        assert_eq!(raw.kind, RecipeKind::Smithing);
        assert_eq!(raw.workbench, WorkbenchKind::Forge);
        assert_eq!(raw.tier, 1);
        assert_eq!(raw.target, None);
        assert_eq!(raw.inputs.len(), 2);
        assert_eq!(raw.inputs[0].slot, IngredientSlot::Ingot);
        assert_eq!(raw.inputs[1].slot, IngredientSlot::Tool);
        assert_eq!(raw.output.object, "iron_sword");
        assert_eq!(raw.byproducts[0].chance, 0.25);
        assert_eq!(raw.skill.kind, RecipeKind::Smithing);
        assert_eq!(raw.skill.level, 1);
        assert_eq!(raw.time, 6.0);
        assert!(raw.validate().is_ok(), "合法配方必须通过校验");
    }

    #[test]
    fn recipe_validation_rejects_enchanting_without_target() {
        let json = VALID_RECIPE
            .replace("\"kind\": \"smithing\"", "\"kind\": \"enchanting\"")
            .replace(
                "\"workbench\": \"forge\"",
                "\"workbench\": \"enchanting_altar\"",
            );
        let raw = raw_recipe(&json);
        let error = raw.validate().expect_err("附魔配方缺 target 必须被拒绝");
        assert!(
            error.to_string().contains("target"),
            "错误信息应提到 target"
        );
    }

    #[test]
    fn recipe_validation_rejects_workbench_kind_mismatch() {
        let json = VALID_RECIPE.replace("\"smithing\"", "\"alchemy\"");
        let raw = raw_recipe(&json);
        let error = raw
            .validate()
            .expect_err("kind = alchemy 却声明 forge 必须被拒绝");
        assert!(error.to_string().contains("alchemy_table"));
    }

    #[test]
    fn recipe_validation_rejects_zero_counts_and_bad_chance() {
        let zero_input = raw_recipe(&VALID_RECIPE.replace("\"count\": 2", "\"count\": 0"));
        assert!(
            zero_input.validate().is_err(),
            "inputs.count = 0 必须被拒绝"
        );

        let bad_chance = raw_recipe(&VALID_RECIPE.replace("\"chance\": 0.25", "\"chance\": 1.5"));
        assert!(
            bad_chance.validate().is_err(),
            "byproducts.chance > 1 必须被拒绝"
        );

        let negative_time = raw_recipe(&VALID_RECIPE.replace("\"time\": 6.0", "\"time\": -1.0"));
        assert!(negative_time.validate().is_err(), "time < 0 必须被拒绝");
    }

    #[test]
    fn workbench_validation_and_schema() {
        let raw: RawWorkbench = serde_json::from_str(
            r#"{
              "id": "forge", "name": "锻炉", "kind": "forge",
              "tier": 1, "recipe_kinds": ["smithing"],
              "interaction_radius": 1.0, "craft_speed": 1.0
            }"#,
        )
        .expect("工作台 JSON 应能反序列化");
        assert_eq!(raw.kind, WorkbenchKind::Forge);
        assert_eq!(raw.recipe_kinds, vec![RecipeKind::Smithing]);
        assert!(raw.validate().is_ok());

        let mut bad = raw;
        bad.craft_speed = 0.0;
        assert!(bad.validate().is_err(), "craft_speed = 0 必须被拒绝");
    }
}
