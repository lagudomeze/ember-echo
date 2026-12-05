//! 装备/物品领域：`data/objects/{id}.object.scn.json`（材料也是此领域，`kind: material`）。
//!
//! 字段规范见 `docs/design/配置化内容层-v1.md` §2.5：
//! `id` / `name` / `kind` / `slot` / `tier` / `requires_level` / `damage` / `armor` /
//! `accuracy` / `evasion` / `modifiers` / `material_tag` / `quality` / `magic_tag` / `description`。
//!
//! 本领域没有跨资产引用，所以 `ObjectAsset` 可以整体直接 serde。
//! `ObjectKind` / `EquipSlot` / `ObjectModifierOp` 是**领域私有 enum**：match 只允许出现在
//! 本文件和装备系统里；其它领域（制造/NPC）只持有 `Handle<ObjectAsset>`。

use bevy::asset::io::Reader;
use bevy::asset::{Asset, AssetLoader, AssetPath, LoadContext};
use bevy::reflect::TypePath;
use serde::Deserialize;

// ---------------------------------------------------------------------------
// 私有 enum（serde snake_case）
// ---------------------------------------------------------------------------

/// 物品大类：`weapon` / `armor` / `accessory` / `consumable` / `material` / `quest`。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
#[derive(Default)]
pub enum ObjectKind {
    Weapon,
    Armor,
    Accessory,
    Consumable,
    #[default]
    Material,
    Quest,
}

/// 装备槽位：`main_hand` / `off_hand` / `head` / `body` / `hands` / `feet` /
/// `ring` / `amulet` / `none`。
///
/// 内容清单 §5.1 里出现过 `ring1` / `ring2` 的说法；契约 §2.5 只有 `ring`，
/// 这里用 serde alias 容忍旧写法，实际枚举仍是契约的 9 个变体。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EquipSlot {
    MainHand,
    OffHand,
    Head,
    Body,
    Hands,
    Feet,
    #[serde(alias = "ring1", alias = "ring2")]
    Ring,
    Amulet,
    #[default]
    None,
}

/// 词条运算：`set` / `add` / `mul` / `more`（契约 §1.1 的修正 op 全集）。
///
/// 与效果域的 `ModifierOp` 语义相同但**独立定义**：装备域不依赖效果域类型。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ObjectModifierOp {
    Set,
    Add,
    Mul,
    More,
}

/// 诅咒：装备时一并生效的负面词条（名字用于提示/日志，数值走同一条修正链）。
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct CurseSpec {
    /// 诅咒名（中文，如 `血誓`）。
    pub name: String,
    /// 负面修正列表（通常为 `add` 负值 / `more` 负增量）。
    #[serde(default)]
    pub modifiers: Vec<ModifierSpec>,
}

/// 一条装备词条修正：`{ "stat": "strength", "op": "add", "value": 2 }`。
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct ModifierSpec {
    /// 运行时属性/派生键名，如 `strength`、`fire_res`、`max_hp`。
    pub stat: String,
    /// 运算方式。
    pub op: ObjectModifierOp,
    /// 数值（百分比写小数，如 `0.10` = 10%）。
    pub value: f32,
}

// ---------------------------------------------------------------------------
// 资产
// ---------------------------------------------------------------------------

/// 物品资产（装备 + 消耗品 + 材料 + 任务物品共用）。
#[derive(Asset, TypePath, Debug, Clone, Deserialize, Default)]
pub struct ObjectAsset {
    /// 稳定英文 id（= 文件名前缀）。
    pub id: String,
    /// 中文显示名。
    pub name: String,
    /// 物品大类。
    pub kind: ObjectKind,
    /// 装备槽位；非装备类可省略（默认 `none`）。
    #[serde(default)]
    pub slot: EquipSlot,
    /// 装备/物品层级（T1..T5）。
    #[serde(default)]
    pub tier: u8,
    /// 使用/装备所需等级。
    #[serde(default)]
    pub requires_level: u32,
    /// 武器基础伤害。
    #[serde(default)]
    pub damage: i32,
    /// 护甲值（AR）。
    #[serde(default)]
    pub armor: i32,
    /// 命中修正。
    #[serde(default)]
    pub accuracy: i32,
    /// 闪避修正。
    #[serde(default)]
    pub evasion: i32,
    /// 词条修正列表。
    #[serde(default)]
    pub modifiers: Vec<ModifierSpec>,
    /// 材料分类标签（如 `ore` / `leather` / `essence`）；非材料为 `null`。
    #[serde(default)]
    pub material_tag: Option<String>,
    /// 品质等级（0 = 未定义）。
    #[serde(default)]
    pub quality: i32,
    /// 魔法/元素标签（如 `fire`）；普通物品为 `null`。
    #[serde(default)]
    pub magic_tag: Option<String>,
    /// 描述文本。
    #[serde(default)]
    pub description: String,
    /// 诅咒（`None` = 无诅咒）：装备时生效的负面词条。
    #[serde(default)]
    pub curse: Option<CurseSpec>,
}

// ---------------------------------------------------------------------------
// loader
// ---------------------------------------------------------------------------

impl ObjectAsset {
    /// 是否武器（表现/装备层用布尔接口，避免跨 crate match 领域 enum）。
    pub fn is_weapon(&self) -> bool {
        matches!(self.kind, ObjectKind::Weapon)
    }

    /// 是否护甲。
    pub fn is_armor(&self) -> bool {
        matches!(self.kind, ObjectKind::Armor)
    }

    /// 是否饰品。
    pub fn is_accessory(&self) -> bool {
        matches!(self.kind, ObjectKind::Accessory)
    }

    /// 是否可装备（武器/护甲/饰品）。
    pub fn is_equipment(&self) -> bool {
        self.is_weapon() || self.is_armor() || self.is_accessory()
    }

    /// 是否带诅咒。
    pub fn has_curse(&self) -> bool {
        self.curse.is_some()
    }
}
/// `data/objects/{id}.object.scn.json` 的 loader（复合扩展名精确匹配）。
/// `meta` 里的字段。
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct ObjectMeta {
    id: String,
    name: String,
    description: String,
}

/// 合并后的字段组。
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct ObjectFile {
    item: Option<ItemGroup>,
    combat: Option<CombatGroup>,
    modifiers: Option<Vec<ModifierSpec>>,
    tags: Option<TagsGroup>,
    curse: Option<CurseSpec>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct ItemGroup {
    kind: ObjectKind,
    slot: EquipSlot,
    tier: u8,
    requires_level: u32,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct CombatGroup {
    damage: i32,
    armor: i32,
    accuracy: i32,
    evasion: i32,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct TagsGroup {
    material_tag: Option<String>,
    quality: i32,
    magic_tag: Option<String>,
}

impl ObjectFile {
    fn build(self, meta: ObjectMeta) -> Result<ObjectAsset, std::io::Error> {
        let item = self.item.unwrap_or_default();
        let combat = self.combat.unwrap_or_default();
        let tags = self.tags.unwrap_or_default();
        Ok(ObjectAsset {
            id: meta.id,
            name: meta.name,
            description: meta.description,
            kind: item.kind,
            slot: item.slot,
            tier: item.tier,
            requires_level: item.requires_level,
            damage: combat.damage,
            armor: combat.armor,
            accuracy: combat.accuracy,
            evasion: combat.evasion,
            modifiers: self.modifiers.unwrap_or_default(),
            material_tag: tags.material_tag,
            quality: tags.quality,
            magic_tag: tags.magic_tag,
            curse: self.curse,
        })
    }
}

#[derive(Debug, TypePath)]
pub struct ObjectLoader;

impl AssetLoader for ObjectLoader {
    type Asset = ObjectAsset;
    type Settings = ();
    type Error = std::io::Error;

    async fn load(
        &self,
        reader: &mut dyn Reader,
        _settings: &Self::Settings,
        load_context: &mut LoadContext<'_>,
    ) -> Result<Self::Asset, Self::Error> {
        let (meta, merged) =
            content_asset::compose_scene_file(load_context, "objects", "object.scn.json", reader)
                .await?;
        let meta: ObjectMeta = serde_json::from_value(meta).map_err(content_asset::invalid_data)?;
        let file: ObjectFile =
            serde_json::from_value(merged).map_err(content_asset::invalid_data)?;
        file.build(meta)
    }

    fn extensions(&self) -> &[&str] {
        &["object.scn.json"]
    }
}

/// 转发 `content_asset::object_path`：`objects/{id}.object.scn.json`。
///
/// 制造领域（crafting）也会用这个 helper 把配方里的 object id 解析成
/// `Handle<ObjectAsset>`，所以必须保持 `pub`。
pub fn object_path(id: &str) -> AssetPath<'static> {
    content_asset::object_path(id)
}
