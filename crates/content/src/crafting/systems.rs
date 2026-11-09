//! 制造系统链：`CraftRequest` → `CraftingJob` → 扣材料 / 加产物 → `CraftCompleted`。
//!
//! 契约 §4 的系统链：
//!
//! ```text
//! craft_start_system     CraftRequest -> 校验(工作台 kind/tier、KnownRecipes、材料、target、技能) -> CraftingJob
//! craft_progress_system  CraftingJob + Time<Fixed>.delta -> 完成时扣材料、加产物/副产物、发 CraftCompleted / CraftFailed
//! recipe_unlock_system   RecipeUnlock -> KnownRecipes 去重加入
//! ```
//!
//! 三个系统都用**普通 system 签名**（不是 exclusive），裸 `World + Schedule` 与 App 的
//! `FixedUpdate` 都能挂；`RecipeKind` / `WorkbenchKind` 的 `match` 只出现在该文件和
//! `crafting/loader.rs`。
//!
//! 消息只做**观测**（日志/UI/回放），因果仍由系统顺序 + 组件写入承载（api-brief §4.4 #5）。

use bevy::prelude::*;
use prototype::prelude::{Chance, Random};

use crate::components::Attributes;
use crate::crafting::components::{CraftingJob, Inventory, KnownRecipes, Workbench};
use crate::crafting::loader::{RecipeAsset, RecipeKind};
use crate::loaders::object_loader::ObjectAsset;

// ---------------------------------------------------------------------------
// 系统集（App 与裸 Schedule 都能用来排序；制造内部顺序 Start -> Progress -> Unlock）
// ---------------------------------------------------------------------------

/// 制造系统集。外部只需把 `ContentSet::Crafting` 排到合适位置，内部顺序由
/// [`add_crafting_systems`] / [`add_crafting_systems_to_fixed_update`] 保证。
#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CraftingSet {
    Start,
    Progress,
    Unlock,
}

// ---------------------------------------------------------------------------
// 消息
// ---------------------------------------------------------------------------

/// 请求制造：谁（actor）在哪个工作台（workbench）上做哪条配方（recipe）。
#[derive(Message, Debug, Clone)]
pub struct CraftRequest {
    pub actor: Entity,
    pub workbench: Entity,
    pub recipe: Handle<RecipeAsset>,
}

/// 制造完成（观测用）。产物已经进 `Inventory`，这里只广播一份事实。
#[derive(Message, Debug, Clone)]
pub struct CraftCompleted {
    pub actor: Entity,
    pub output: Handle<ObjectAsset>,
    pub count: u32,
}

/// 制造失败（观测用，同时是"为什么没开工"的唯一权威分类）。
#[derive(Message, Debug, Clone, Copy)]
pub struct CraftFailed {
    pub actor: Entity,
    pub reason: CraftFailReason,
}

/// 制造失败原因。变体顺序即校验顺序（`validate_craft`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CraftFailReason {
    /// `Assets<RecipeAsset>` 里没有这条配方（文件没加载 / 句柄不对）。
    MissingRecipe,
    /// actor 缺 `Inventory` / `KnownRecipes` / `Attributes`。
    ActorMissingComponents,
    /// 已经有一个 `CraftingJob`。
    JobInProgress,
    /// `KnownRecipes` 里没有这条配方。
    RecipeNotKnown,
    /// `workbench` 实体缺 `Workbench` 组件。
    WorkbenchMissing,
    /// 工作台种类与配方种类不匹配。
    WorkbenchKindMismatch,
    /// 工作台 tier 低于配方 tier（`recipe.tier <= workbench.tier` 才可做）。
    WorkbenchTierTooLow,
    /// 附魔目标缺失：`Enchanting` 配方没声明 `target`，或 target 槽不在材料清单里。
    MissingTarget,
    /// `Attributes.level` 低于配方技能需求（v1 用角色等级近似制造技能等级）。
    SkillLevelTooLow,
    /// 材料数量不足。
    MissingIngredients,
}

impl CraftFailReason {
    /// 稳定的 snake_case 名字（日志 / 报告 / 测试断言用）。
    pub const fn as_str(self) -> &'static str {
        match self {
            CraftFailReason::MissingRecipe => "missing_recipe",
            CraftFailReason::ActorMissingComponents => "actor_missing_components",
            CraftFailReason::JobInProgress => "job_in_progress",
            CraftFailReason::RecipeNotKnown => "recipe_not_known",
            CraftFailReason::WorkbenchMissing => "workbench_missing",
            CraftFailReason::WorkbenchKindMismatch => "workbench_kind_mismatch",
            CraftFailReason::WorkbenchTierTooLow => "workbench_tier_too_low",
            CraftFailReason::MissingTarget => "missing_target",
            CraftFailReason::SkillLevelTooLow => "skill_level_too_low",
            CraftFailReason::MissingIngredients => "missing_ingredients",
        }
    }
}

/// 解锁配方（观测消息）：拿到消息的系统 / UI 负责发，`recipe_unlock_system` 落到 `KnownRecipes`。
#[derive(Message, Debug, Clone)]
pub struct RecipeUnlock {
    pub actor: Entity,
    pub recipe: Handle<RecipeAsset>,
}

// ---------------------------------------------------------------------------
// 系统
// ---------------------------------------------------------------------------

/// `CraftRequest` → 校验 → 写入 `CraftingJob`（或发 `CraftFailed`）。
pub fn craft_start_system(
    mut commands: Commands,
    mut requests: MessageReader<CraftRequest>,
    recipes: Res<Assets<RecipeAsset>>,
    actors: Query<(&Inventory, &KnownRecipes, &Attributes, Option<&CraftingJob>)>,
    workbenches: Query<&Workbench>,
    mut failures: MessageWriter<CraftFailed>,
) {
    for request in requests.read() {
        let actor = request.actor;
        let Ok((inventory, known, attributes, job)) = actors.get(actor) else {
            failures.write(CraftFailed {
                actor,
                reason: CraftFailReason::ActorMissingComponents,
            });
            continue;
        };
        if job.is_some() {
            failures.write(CraftFailed {
                actor,
                reason: CraftFailReason::JobInProgress,
            });
            continue;
        }
        let Some(recipe) = recipes.get(&request.recipe) else {
            failures.write(CraftFailed {
                actor,
                reason: CraftFailReason::MissingRecipe,
            });
            continue;
        };

        let workbench = workbenches.get(request.workbench).ok();
        let verdict = validate_craft(
            recipe,
            &request.recipe,
            inventory,
            known,
            attributes,
            workbench,
        );
        match verdict {
            Ok(()) => {
                commands
                    .entity(actor)
                    .insert(CraftingJob::new(request.recipe.clone(), recipe.time));
            }
            Err(reason) => {
                failures.write(CraftFailed { actor, reason });
            }
        }
    }
}

/// 开工校验（顺序 = `CraftFailReason` 变体顺序；只读，不改任何状态）。
fn validate_craft(
    recipe: &RecipeAsset,
    recipe_handle: &Handle<RecipeAsset>,
    inventory: &Inventory,
    known: &KnownRecipes,
    attributes: &Attributes,
    workbench: Option<&Workbench>,
) -> Result<(), CraftFailReason> {
    if !known.knows(recipe_handle) {
        return Err(CraftFailReason::RecipeNotKnown);
    }

    let workbench = workbench.ok_or(CraftFailReason::WorkbenchMissing)?;
    match recipe.kind.required_workbench() {
        Some(expected) => {
            if workbench.kind != expected {
                return Err(CraftFailReason::WorkbenchKindMismatch);
            }
        }
        None => {
            // 没有专属工作台的配方（v1 只有 Cooking）：任意工作台都能做，
            // 但工作台种类仍必须自己承认这类配方。
            if !workbench.kind.accepts(recipe.kind) {
                return Err(CraftFailReason::WorkbenchKindMismatch);
            }
        }
    }
    if workbench.tier < recipe.tier {
        return Err(CraftFailReason::WorkbenchTierTooLow);
    }

    // 附魔：必须声明 target 槽，且 target 槽必须出现在材料清单里（"目标存在"）。
    match (recipe.kind, recipe.target) {
        (RecipeKind::Enchanting, None) => return Err(CraftFailReason::MissingTarget),
        (_, Some(slot)) if !recipe.inputs.iter().any(|input| input.slot == slot) => {
            return Err(CraftFailReason::MissingTarget);
        }
        _ => {}
    }

    if attributes.level < recipe.skill.level {
        return Err(CraftFailReason::SkillLevelTooLow);
    }

    for input in &recipe.inputs {
        if !inventory.has(&input.object, input.count) {
            return Err(CraftFailReason::MissingIngredients);
        }
    }

    Ok(())
}

/// 推进 `CraftingJob`；完成时扣材料、加产物/副产物、清 job、发消息。
///
/// 时间推进用 `Time<Fixed>.delta_secs()`：裸 World 测试里手动 `advance_by(1/60s)`，
/// App 里由固定步长循环推进。
pub fn craft_progress_system(
    mut commands: Commands,
    time: Res<Time<Fixed>>,
    recipes: Res<Assets<RecipeAsset>>,
    mut random: Option<ResMut<Random>>,
    mut jobs: Query<(Entity, &mut CraftingJob, Option<&mut Inventory>)>,
    mut completed: MessageWriter<CraftCompleted>,
    mut failed: MessageWriter<CraftFailed>,
) {
    let dt = time.delta_secs();

    for (entity, mut job, inventory) in &mut jobs {
        job.progress += dt;
        if job.progress < job.time {
            continue;
        }

        let Some(recipe) = recipes.get(&job.recipe) else {
            failed.write(CraftFailed {
                actor: entity,
                reason: CraftFailReason::MissingRecipe,
            });
            commands.entity(entity).remove::<CraftingJob>();
            continue;
        };
        let Some(mut inventory) = inventory else {
            failed.write(CraftFailed {
                actor: entity,
                reason: CraftFailReason::ActorMissingComponents,
            });
            commands.entity(entity).remove::<CraftingJob>();
            continue;
        };

        // 兜底：开工后材料可能被别处花掉——不足则不消耗、不产出，直接失败清 job。
        if recipe
            .inputs
            .iter()
            .any(|input| !inventory.has(&input.object, input.count))
        {
            failed.write(CraftFailed {
                actor: entity,
                reason: CraftFailReason::MissingIngredients,
            });
            commands.entity(entity).remove::<CraftingJob>();
            continue;
        }

        for input in &recipe.inputs {
            inventory.remove(&input.object, input.count);
        }
        inventory.add(recipe.output.object.clone(), recipe.output.count);
        for byproduct in &recipe.byproducts {
            if byproduct_succeeds(byproduct.chance, random.as_deref_mut()) {
                inventory.add(byproduct.object.clone(), byproduct.count);
            }
        }

        commands.entity(entity).remove::<CraftingJob>();
        completed.write(CraftCompleted {
            actor: entity,
            output: recipe.output.object.clone(),
            count: recipe.output.count,
        });
    }
}

/// 副产物判定：`chance >= 1.0` 必出、`<= 0.0` 必不出；中间值需要 `Random` 资源
/// （没有随机源时按"不出"处理，保持确定性）。
fn byproduct_succeeds(chance: f32, random: Option<&mut Random>) -> bool {
    if chance >= 1.0 {
        return true;
    }
    if chance <= 0.0 {
        return false;
    }
    let Some(random) = random else {
        return false;
    };
    let percent = (chance * 100.0).round().clamp(0.0, 100.0) as i32;
    Chance::from_percent(percent).roll(&mut **random)
}

/// `RecipeUnlock` 消息 → 去重加入 `KnownRecipes`。
pub fn recipe_unlock_system(
    mut unlocks: MessageReader<RecipeUnlock>,
    mut actors: Query<&mut KnownRecipes>,
) {
    for unlock in unlocks.read() {
        if let Ok(mut known) = actors.get_mut(unlock.actor) {
            known.unlock(unlock.recipe.clone());
        }
    }
}

// ---------------------------------------------------------------------------
// 接线辅助（App / 裸 Schedule 都能用；plugin.rs 只需各调一次）
// ---------------------------------------------------------------------------

/// App 用：注册制造领域全部消息（必须在系统之前；`App::add_message`）。
pub fn add_crafting_messages(app: &mut App) {
    app.add_message::<CraftRequest>()
        .add_message::<CraftCompleted>()
        .add_message::<CraftFailed>()
        .add_message::<RecipeUnlock>();
}

/// 裸 `World` 用：只初始化 `Messages<M>` 资源（不建 App 的测试用；
/// 之后可以 `world.write_message(msg)` 或直接从 `Messages` 里 `drain()`）。
pub fn init_crafting_messages(world: &mut World) {
    world.init_resource::<Messages<CraftRequest>>();
    world.init_resource::<Messages<CraftCompleted>>();
    world.init_resource::<Messages<CraftFailed>>();
    world.init_resource::<Messages<RecipeUnlock>>();
}

/// 把制造系统链按顺序加进任意 `Schedule`（裸 `World + Schedule` 测试用）。
pub fn add_crafting_systems(schedule: &mut Schedule) {
    schedule.add_systems(
        (
            craft_start_system.in_set(CraftingSet::Start),
            craft_progress_system.in_set(CraftingSet::Progress),
            recipe_unlock_system.in_set(CraftingSet::Unlock),
        )
            .chain(),
    );
}

/// App 用：把制造系统链挂到 `FixedUpdate`（链内顺序 Start → Progress → Unlock）。
pub fn add_crafting_systems_to_fixed_update(app: &mut App) {
    app.add_systems(
        FixedUpdate,
        (
            craft_start_system.in_set(CraftingSet::Start),
            craft_progress_system.in_set(CraftingSet::Progress),
            recipe_unlock_system.in_set(CraftingSet::Unlock),
        )
            .chain(),
    );
}
