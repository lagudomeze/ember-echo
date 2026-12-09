//! 职业签名被动：法师护盾/偏转、守卫壁垒、游侠陷阱、武僧血契/庇护/连击、盗贼暗影步。
//!
//! 每个被动 = 一个组件 + 一个 setup 系统 + 一个 tick 系统；条件函数是纯函数，便于单测。

use std::collections::HashSet;

use bevy::prelude::*;
use combat::Health;
use combat_rules::combat::plates::{ArmorPlates, Plate};
use combat_rules::combat::systems::{ApplyEffect, DamageEvent};
use combat_rules::components::Faction;
use combat_rules::stat_modifiers::{StatOp, insert_stat_modifier};
use content_data::loaders::damage_loader;
use resource::{Current, PoolView};
use spatial::{Footprint, TilePos};
use voxel::query::VoxelWorld;

use app_core::{ClassChoice, CombatLog, MetaState, Player, SnareTrap};

use super::ArenaAssets;
use super::summon_tiles;

/// 法师「余烬护盾」（玩法层生存机制）：低血时周期性自愈 + 短暂赋能。
///
/// 只挂在 Pyromancer 玩家身上；其它职业没有这个组件，系统自然跳过。
#[derive(Component, Debug, Clone, Copy)]
pub struct EmberWard {
    /// 剩余冷却（秒）。
    pub cooldown: f32,
}

/// 余烬护盾冷却（秒）。
pub const EMBER_WARD_COOLDOWN: f32 = 12.0;
/// 余烬护盾单次治疗量。
pub const EMBER_WARD_HEAL: i32 = 16;
/// 余烬护盾触发血量上限比例（166 轮从 50% 上调到 60%）。
pub const EMBER_WARD_HP_THRESHOLD: f32 = 0.6;

const _: () = assert!(EMBER_WARD_HEAL == 16, "治疗量必须是 16");
const _: () = assert!(EMBER_WARD_COOLDOWN >= 5.0, "冷却不能太短");
const _: () = assert!(EMBER_WARD_HP_THRESHOLD > 0.5, "阈值必须高于半血");
const _: () = assert!(EMBER_DEFLECT_PLATE_HP == 12, "偏转板耐久必须是 12");
const _: () = assert!(EMBER_DEFLECT_COOLDOWN >= 5.0, "偏转冷却不能太短");

/// 是否应触发护盾：冷却结束且血量低于 50%。
pub fn ember_ward_should_trigger(hp_ratio: f32, cooldown: f32) -> bool {
    cooldown <= 0.0 && hp_ratio < EMBER_WARD_HP_THRESHOLD
}

/// 给法师玩家挂护盾组件（其它职业不挂）。
pub(crate) fn setup_ember_ward(
    class: Option<Res<ClassChoice>>,
    mut commands: Commands,
    players: Query<Entity, (With<Player>, Without<EmberWard>)>,
) {
    if !class.is_some_and(|choice| choice.0 == app_core::PlayerClass::Pyromancer) {
        return;
    }
    for entity in &players {
        commands.entity(entity).insert(EmberWard { cooldown: 0.0 });
    }
}

/// 护盾结算：低血自愈 + 赋能，冷却内不重复触发。
pub(crate) fn tick_ember_ward(
    time: Res<Time>,
    assets: Res<ArenaAssets>,
    meta: Res<MetaState>,
    class: Option<Res<ClassChoice>>,
    mut effects: MessageWriter<ApplyEffect>,
    mut log: ResMut<CombatLog>,
    mut players: ParamSet<(
        Query<(&mut EmberWard, PoolView<Health>), With<Player>>,
        Query<&mut Current<Health>, With<Player>>,
        Query<Entity, With<Player>>,
    )>,
) {
    let mastery = class.map_or(0, |choice| app_core::class_mastery(&meta.profile, choice.0));
    let heal = app_core::mastery_scaled(EMBER_WARD_HEAL, 4, mastery);
    let dt = time.delta_secs();
    let mut triggered = false;
    let max_health;
    {
        let mut ward_query = players.p0();
        let Ok((mut ward, health)) = ward_query.single_mut() else {
            return;
        };
        ward.cooldown = (ward.cooldown - dt).max(0.0);
        let max = health.max().to_f32().max(1.0);
        let ratio = health.current().to_f32() / max;
        max_health = health.max();
        if ember_ward_should_trigger(ratio, ward.cooldown) {
            ward.cooldown = EMBER_WARD_COOLDOWN;
            triggered = true;
        }
    }
    if !triggered {
        return;
    }
    let mut health_query = players.p1();
    if let Ok(mut current) = health_query.single_mut() {
        let healed = (current.current() + value::Milli::from_int(heal)).min(max_health);
        *current.mut_current() = healed;
        *current.mut_current() = healed;
    }
    let player = players.p2().single().ok();
    if let Some(player) = player
        && let Some(boon) = assets.boon_effects.first()
    {
        effects.write(ApplyEffect {
            target: player,
            effect: boon.clone(),
            stacks: 1,
            power: value::Milli::from_int(500),
            kind: damage_loader::PowerKind::Spell,
        });
    }
    log.push(
        app_core::LogKind::System,
        format!("EMBER WARD: +{heal} HP (M{mastery})"),
    );
}

/// 守卫「壁垒」被动：护甲板全部破碎后，每 15 秒自动补一块全向护甲板。
///
/// 复用护甲板运行时（`combat_rules::combat::plates`），因此真的在扣血前吸收伤害，
/// 而不是单纯回血。只挂 Warden 玩家。
#[derive(Component, Debug, Clone, Copy)]
pub struct Bulwark {
    /// 剩余冷却（秒）。
    pub cooldown: f32,
}

/// 壁垒冷却（秒）。
pub const BULWARK_COOLDOWN: f32 = 15.0;
/// 壁垒护甲板耐久。
pub const BULWARK_PLATE_HP: i32 = 14;

const _: () = assert!(BULWARK_PLATE_HP == 14, "壁垒耐久必须是 14");
const _: () = assert!(BULWARK_COOLDOWN >= 5.0, "壁垒冷却不能太短");

/// 是否应补板：当前没有可用护甲板且冷却结束。
pub fn bulwark_should_restore(has_armor: bool, cooldown: f32) -> bool {
    !has_armor && cooldown <= 0.0
}

/// 给 Warden 玩家挂壁垒组件（其它职业不挂）。
pub(crate) fn setup_bulwark(
    class: Option<Res<ClassChoice>>,
    mut commands: Commands,
    players: Query<Entity, (With<Player>, Without<Bulwark>)>,
) {
    if !class.is_some_and(|choice| choice.0 == app_core::PlayerClass::Warden) {
        return;
    }
    for entity in &players {
        commands.entity(entity).insert(Bulwark { cooldown: 0.0 });
    }
}

/// 壁垒结算：无板且冷却好时补一块护甲板。
pub(crate) fn tick_bulwark(
    mut commands: Commands,
    time: Res<Time>,
    meta: Res<MetaState>,
    class: Option<Res<ClassChoice>>,
    mut log: ResMut<CombatLog>,
    mut players: Query<(Entity, &mut Bulwark, Option<&mut ArmorPlates>), With<Player>>,
) {
    let dt = time.delta_secs();
    let mastery = class.map_or(0, |choice| app_core::class_mastery(&meta.profile, choice.0));
    let plate_hp = app_core::mastery_scaled(BULWARK_PLATE_HP, 3, mastery);
    for (entity, mut bulwark, armor) in &mut players {
        bulwark.cooldown = (bulwark.cooldown - dt).max(0.0);
        let has_armor = armor.as_ref().is_some_and(|armor| armor.has_armor());
        if !bulwark_should_restore(has_armor, bulwark.cooldown) {
            continue;
        }
        bulwark.cooldown = BULWARK_COOLDOWN;
        let plate = Plate::new("壁垒", plate_hp, None, 1);
        match armor {
            Some(mut armor) => armor.plates.push(plate),
            None => {
                commands
                    .entity(entity)
                    .insert(ArmorPlates::new(vec![plate]));
            }
        }
        log.push(
            app_core::LogKind::System,
            format!("BULWARK: plate restored ({plate_hp} HP, M{mastery})"),
        );
    }
}

/// 游侠「捕网陷阱」节奏：每 8 秒放一个、最多 3 个；敌人踩到（切比雪夫距离 ≤1）时结算一次伤害。
#[derive(Component, Debug, Clone, Copy)]
pub struct SnareTrapCooldown {
    /// 剩余冷却（秒）。
    pub remaining: f32,
}

/// 陷阱放置冷却（秒）。
pub const SNARE_TRAP_COOLDOWN: f32 = 8.0;
/// 陷阱存活时间（秒）。
pub const SNARE_TRAP_LIFETIME: f32 = 12.0;
/// 陷阱触发伤害。
pub const SNARE_TRAP_DAMAGE: i32 = 18;
/// 同时存在的陷阱上限。
pub const SNARE_TRAP_MAX: usize = 3;

/// 是否应放陷阱：未达上限且冷却结束。
pub fn snare_trap_should_drop(placed: usize, cooldown: f32) -> bool {
    placed < SNARE_TRAP_MAX && cooldown <= 0.0
}

/// 敌人是否踩到陷阱（切比雪夫距离 ≤ 1）。
pub fn snare_trap_catches(dx: i32, dy: i32) -> bool {
    dx.abs() <= 1 && dy.abs() <= 1
}

/// 给游侠玩家挂陷阱冷却组件（其它职业不挂）。
pub(crate) fn setup_snare_traps(
    class: Option<Res<ClassChoice>>,
    mut commands: Commands,
    players: Query<Entity, (With<Player>, Without<SnareTrapCooldown>)>,
) {
    if !class.is_some_and(|choice| choice.0 == app_core::PlayerClass::Ranger) {
        return;
    }
    for entity in &players {
        commands.entity(entity).insert(SnareTrapCooldown {
            remaining: SNARE_TRAP_COOLDOWN,
        });
    }
}

/// 陷阱结算：放置 / 倒计时销毁 / 敌人踩中触发伤害。
pub(crate) fn tick_snare_traps(
    time: Res<Time>,
    meta: Res<MetaState>,
    class: Option<Res<ClassChoice>>,
    mut commands: Commands,
    mut players: Query<(&mut SnareTrapCooldown, &Footprint), (With<Player>, Without<SnareTrap>)>,
    mut traps: Query<(Entity, &mut SnareTrap, &Footprint)>,
    enemies: Query<(Entity, &Footprint, &Faction), Without<Player>>,
    mut damage: MessageWriter<DamageEvent>,
    mut log: ResMut<CombatLog>,
) {
    let dt = time.delta_secs();
    let mastery = class.map_or(0, |choice| app_core::class_mastery(&meta.profile, choice.0));
    let trap_damage = app_core::mastery_scaled(SNARE_TRAP_DAMAGE, 4, mastery);
    // ① 冷却与放置。
    if let Ok((mut cooldown, player_footprint)) = players.single_mut() {
        cooldown.remaining = (cooldown.remaining - dt).max(0.0);
        if snare_trap_should_drop(traps.iter().count(), cooldown.remaining) {
            cooldown.remaining = SNARE_TRAP_COOLDOWN;
            commands.spawn((
                SnareTrap {
                    remaining: SNARE_TRAP_LIFETIME,
                },
                Footprint::single(player_footprint.origin),
            ));
            log.push(app_core::LogKind::Info, "SNARE: trap placed".to_string());
        }
    }
    // ② 倒计时 / 触发（就地修改剩余时间，避免对可能已 despawn 的实体排命令）。
    for (trap_entity, mut trap, trap_footprint) in &mut traps {
        trap.remaining -= dt;
        if trap.remaining <= 0.0 {
            commands.entity(trap_entity).try_despawn();
            continue;
        }
        let mut caught = None;
        for (enemy, enemy_footprint, faction) in &enemies {
            if *faction == Faction::Hostile
                && snare_trap_catches(
                    enemy_footprint.origin.x - trap_footprint.origin.x,
                    enemy_footprint.origin.y - trap_footprint.origin.y,
                )
            {
                caught = Some(enemy);
                break;
            }
        }
        if let Some(enemy) = caught {
            damage.write(DamageEvent {
                source: None,
                target: enemy,
                amount: value::Milli::from_int(trap_damage),
                damage_type: None,
                is_attack: false,
                ignores_cover: true,
            });
            commands.entity(trap_entity).try_despawn();
            log.push(
                app_core::LogKind::Info,
                format!("SNARE TRIGGERED: -{trap_damage} HP (M{mastery})"),
            );
        }
    }
}

/// 术士「血契」：以生命换力量——血量充足时定期献祭自身生命，换取赋能与力量。
#[derive(Component, Debug, Clone, Copy)]
pub struct BloodPact {
    /// 剩余冷却（秒）。
    pub remaining: f32,
}

/// 血契冷却（秒）。
pub const BLOOD_PACT_COOLDOWN: f32 = 10.0;
/// 血契自伤量。
pub const BLOOD_PACT_COST: i32 = 6;
/// 血契要求的血量比例下限（太低不献祭，避免自杀）。
pub const BLOOD_PACT_HP_FLOOR: f32 = 0.6;

const _: () = assert!(SANCTUARY_HEAL_PERCENT == 12, "圣所治疗比例必须是 12%");
const _: () = assert!(FLURRY_MAX_STACKS == 3, "连击最多 3 层");
const _: () = assert!(SANCTUARY_COOLDOWN >= 5.0, "圣所冷却不能太短");

const _: () = assert!(BLOOD_PACT_COST == 6, "血契代价必须是 6");
const _: () = assert!(BLOOD_PACT_COOLDOWN >= 5.0, "血契冷却不能太短");

/// 是否应献祭：冷却结束且血量高于下限。
pub fn blood_pact_ready(hp_ratio: f32, cooldown: f32) -> bool {
    cooldown <= 0.0 && hp_ratio > BLOOD_PACT_HP_FLOOR
}

/// 给术士玩家挂血契组件（其它职业不挂）。
pub(crate) fn setup_blood_pact(
    class: Option<Res<ClassChoice>>,
    mut commands: Commands,
    players: Query<Entity, (With<Player>, Without<BloodPact>)>,
) {
    if !class.is_some_and(|choice| choice.0 == app_core::PlayerClass::Warlock) {
        return;
    }
    for entity in &players {
        commands.entity(entity).insert(BloodPact { remaining: 0.0 });
    }
}

/// 血契结算：自伤 + 赋能/力量，冷却内不重复。
pub(crate) fn tick_blood_pact(
    time: Res<Time>,
    assets: Res<ArenaAssets>,
    meta: Res<MetaState>,
    class: Option<Res<ClassChoice>>,
    mut effects: MessageWriter<ApplyEffect>,
    mut damage: MessageWriter<DamageEvent>,
    mut log: ResMut<CombatLog>,
    mut players: ParamSet<(
        Query<(&mut BloodPact, PoolView<Health>), With<Player>>,
        Query<Entity, With<Player>>,
    )>,
) {
    let dt = time.delta_secs();
    let mastery = class.map_or(0, |choice| app_core::class_mastery(&meta.profile, choice.0));
    let empower_stacks = u8::try_from(1 + i32::from(mastery)).unwrap_or(4).min(4);
    let should_offer = {
        let mut query = players.p0();
        let Ok((mut pact, health)) = query.single_mut() else {
            return;
        };
        pact.remaining = (pact.remaining - dt).max(0.0);
        let max = health.max().to_f32().max(1.0);
        let ratio = health.current().to_f32() / max;
        if blood_pact_ready(ratio, pact.remaining) {
            pact.remaining = BLOOD_PACT_COOLDOWN;
            true
        } else {
            false
        }
    };
    if !should_offer {
        return;
    }
    let Ok(player) = players.p1().single() else {
        return;
    };
    damage.write(DamageEvent {
        source: None,
        target: player,
        amount: value::Milli::from_int(BLOOD_PACT_COST),
        damage_type: None,
        is_attack: false,
        ignores_cover: true,
    });
    effects.write(ApplyEffect {
        target: player,
        effect: assets.reward_empower.clone(),
        stacks: empower_stacks,
        power: value::Milli::from_int(500),
        kind: damage_loader::PowerKind::Spell,
    });
    effects.write(ApplyEffect {
        target: player,
        effect: assets.boss_buff.clone(),
        stacks: empower_stacks,
        power: value::Milli::from_int(500),
        kind: damage_loader::PowerKind::Spell,
    });
    log.push(
        app_core::LogKind::System,
        format!("BLOOD PACT: -{BLOOD_PACT_COST} HP, +{empower_stacks} EMPOWER (M{mastery})"),
    );
}

/// 牧师「圣所」：低血时按最大生命百分比抬血（比例为基准，越肉回得越多）。
#[derive(Component, Debug, Clone, Copy)]
pub struct Sanctuary {
    /// 剩余冷却（秒）。
    pub remaining: f32,
}

/// 圣所冷却（秒）。
pub const SANCTUARY_COOLDOWN: f32 = 10.0;
/// 圣所触发血量上限比例。
pub const SANCTUARY_HP_THRESHOLD: f32 = 0.35;
/// 圣所治疗比例（最大生命百分比）。
pub const SANCTUARY_HEAL_PERCENT: u32 = 12;

/// 是否应触发圣所：冷却结束且血量低于阈值。
pub fn sanctuary_should_trigger(hp_ratio: f32, cooldown: f32) -> bool {
    cooldown <= 0.0 && hp_ratio < SANCTUARY_HP_THRESHOLD
}

/// 圣所治疗量（按最大生命取百分比，至少 1）。
pub fn sanctuary_heal_amount(max_hp: i32) -> i32 {
    ((max_hp.max(0) * SANCTUARY_HEAL_PERCENT as i32) / 100).max(1)
}

/// 给牧师玩家挂圣所组件（其它职业不挂）。
pub(crate) fn setup_sanctuary(
    class: Option<Res<ClassChoice>>,
    mut commands: Commands,
    players: Query<Entity, (With<Player>, Without<Sanctuary>)>,
) {
    if !class.is_some_and(|choice| choice.0 == app_core::PlayerClass::Priest) {
        return;
    }
    for entity in &players {
        commands.entity(entity).insert(Sanctuary { remaining: 0.0 });
    }
}

/// 圣所结算：低血按比例回血。
pub(crate) fn tick_sanctuary(
    time: Res<Time>,
    meta: Res<MetaState>,
    class: Option<Res<ClassChoice>>,
    mut log: ResMut<CombatLog>,
    mut players: ParamSet<(
        Query<(&mut Sanctuary, PoolView<Health>), With<Player>>,
        Query<&mut Current<Health>, With<Player>>,
    )>,
) {
    let dt = time.delta_secs();
    let mastery = class.map_or(0, |choice| app_core::class_mastery(&meta.profile, choice.0));
    let mut heal = None;
    {
        let mut query = players.p0();
        let Ok((mut sanctuary, health)) = query.single_mut() else {
            return;
        };
        sanctuary.remaining = (sanctuary.remaining - dt).max(0.0);
        let max = health.max().to_f32().max(1.0);
        let ratio = health.current().to_f32() / max;
        if sanctuary_should_trigger(ratio, sanctuary.remaining) {
            sanctuary.remaining = SANCTUARY_COOLDOWN;
            heal = Some(health.max());
        }
    }
    let Some(max) = heal else {
        return;
    };
    let base = sanctuary_heal_amount(max.to_int());
    let amount = app_core::mastery_scaled(base, 2, mastery).min(max.to_int());
    let mut query = players.p1();
    if let Ok(mut current) = query.single_mut() {
        let healed = (current.current() + value::Milli::from_int(amount)).min(max);
        *current.mut_current() = healed;
    }
    log.push(
        app_core::LogKind::System,
        format!("SANCTUARY: +{amount} HP (M{mastery})"),
    );
}

/// 武僧「连击（Flurry）」：连击数 ≥5 时叠加赋能层数（最多 3 层），断连清空。
#[derive(Component, Debug, Clone, Copy)]
pub struct Flurry {
    /// 当前叠层（0..=3）。
    pub stacks: u8,
    /// 叠层冷却（秒）。
    pub cooldown: f32,
}

/// 连击叠层阈值（连击数 ≥ 该值开始叠）。
pub const FLURRY_CHAIN_THRESHOLD: u32 = 5;
/// 连击最大叠层。
pub const FLURRY_MAX_STACKS: u8 = 3;
/// 叠层冷却（秒）。
pub const FLURRY_COOLDOWN: f32 = 3.0;

/// 是否应叠一层：连击达标、未满层且冷却结束。
pub fn flurry_should_stack(chain: u32, stacks: u8, cooldown: f32) -> bool {
    flurry_should_stack_with_max(chain, stacks, cooldown, FLURRY_MAX_STACKS)
}

/// 带自定义层数上限的连击判定（职业精通会抬高上限）。
pub fn flurry_should_stack_with_max(chain: u32, stacks: u8, cooldown: f32, max_stacks: u8) -> bool {
    chain >= FLURRY_CHAIN_THRESHOLD && stacks < max_stacks.max(1) && cooldown <= 0.0
}

/// 给武僧玩家挂连击组件（其它职业不挂）。
pub(crate) fn setup_flurry(
    class: Option<Res<ClassChoice>>,
    mut commands: Commands,
    players: Query<Entity, (With<Player>, Without<Flurry>)>,
) {
    if !class.is_some_and(|choice| choice.0 == app_core::PlayerClass::Monk) {
        return;
    }
    for entity in &players {
        commands.entity(entity).insert(Flurry {
            stacks: 0,
            cooldown: 0.0,
        });
    }
}

/// 连击叠层结算：连击达标叠赋能，断连清空。
pub(crate) fn tick_flurry(
    time: Res<Time>,
    meta: Res<MetaState>,
    class: Option<Res<ClassChoice>>,
    combo: Res<app_core::ComboState>,
    mut effects: MessageWriter<ApplyEffect>,
    mut log: ResMut<CombatLog>,
    assets: Res<ArenaAssets>,
    mut players: Query<(Entity, &mut Flurry), With<Player>>,
) {
    let dt = time.delta_secs();
    let mastery = class.map_or(0, |choice| app_core::class_mastery(&meta.profile, choice.0));
    let max_stacks =
        app_core::mastery_scaled(i32::from(FLURRY_MAX_STACKS), 1, mastery).clamp(1, 8) as u8;
    for (entity, mut flurry) in &mut players {
        flurry.cooldown = (flurry.cooldown - dt).max(0.0);
        if combo.count < FLURRY_CHAIN_THRESHOLD {
            if flurry.stacks > 0 {
                flurry.stacks = 0;
                log.push(app_core::LogKind::Info, "FLURRY: reset".to_string());
            }
            continue;
        }
        if !flurry_should_stack_with_max(combo.count, flurry.stacks, flurry.cooldown, max_stacks) {
            continue;
        }
        flurry.stacks = flurry.stacks.saturating_add(1);
        flurry.cooldown = FLURRY_COOLDOWN;
        effects.write(ApplyEffect {
            target: entity,
            effect: assets.reward_empower.clone(),
            stacks: 1,
            power: value::Milli::from_int(500),
            kind: damage_loader::PowerKind::Spell,
        });
        log.push(
            app_core::LogKind::Info,
            format!(
                "FLURRY: stack {}/{} (M{mastery})",
                flurry.stacks, max_stacks
            ),
        );
    }
}

/// 盗贼「暗影步」：低血时瞬移到附近空位并回一点血，摆脱近身包围。
#[derive(Component, Debug, Clone, Copy)]
pub struct ShadowStep {
    /// 剩余冷却（秒）。
    pub cooldown: f32,
}

/// 暗影步冷却（秒）。
pub const SHADOW_STEP_COOLDOWN: f32 = 12.0;
/// 暗影步触发血量上限比例。
pub const SHADOW_STEP_HP_THRESHOLD: f32 = 0.45;
/// 暗影步回血量。
pub const SHADOW_STEP_HEAL: i32 = 6;

/// 是否应触发暗影步：冷却结束且血量低于阈值。
pub fn shadow_step_should_activate(hp_ratio: f32, cooldown: f32) -> bool {
    cooldown <= 0.0 && hp_ratio < SHADOW_STEP_HP_THRESHOLD
}

/// 给盗贼玩家挂暗影步组件（其它职业不挂）。
pub(crate) fn setup_shadow_step(
    class: Option<Res<ClassChoice>>,
    mut commands: Commands,
    players: Query<Entity, (With<Player>, Without<ShadowStep>)>,
) {
    if !class.is_some_and(|choice| choice.0 == app_core::PlayerClass::Shade) {
        return;
    }
    for entity in &players {
        commands.entity(entity).insert(ShadowStep { cooldown: 0.0 });
    }
}

/// 暗影步结算：低血瞬移到附近空格并回血。
pub(crate) fn tick_shadow_step(
    time: Res<Time>,
    world: Res<VoxelWorld>,
    meta: Res<MetaState>,
    class: Option<Res<ClassChoice>>,
    mut log: ResMut<CombatLog>,
    footprints: Query<&Footprint, Without<Player>>,
    enemies: Query<&Footprint, (With<Faction>, Without<Player>)>,
    mut players: ParamSet<(
        Query<(&mut ShadowStep, PoolView<Health>, &mut Footprint), With<Player>>,
        Query<&mut Current<Health>, With<Player>>,
    )>,
) {
    let dt = time.delta_secs();
    let mastery = class.map_or(0, |choice| app_core::class_mastery(&meta.profile, choice.0));
    let heal = app_core::mastery_scaled(SHADOW_STEP_HEAL, 3, mastery);
    let mut activate = None;
    let max_health;
    {
        let mut query = players.p0();
        let Ok((mut step, health, footprint)) = query.single_mut() else {
            return;
        };
        step.cooldown = (step.cooldown - dt).max(0.0);
        let max = health.max().to_f32().max(1.0);
        max_health = health.max();
        let ratio = health.current().to_f32() / max;
        if shadow_step_should_activate(ratio, step.cooldown) {
            step.cooldown = SHADOW_STEP_COOLDOWN;
            activate = Some(footprint.origin);
        }
    }
    let Some(origin) = activate else {
        return;
    };
    // 找最近敌人方向，反方向 2 格内的空位（只用可走 + 未被占用格）。
    let nearest_enemy = enemies
        .iter()
        .min_by_key(|enemy| (enemy.origin.x - origin.x).abs() + (enemy.origin.y - origin.y).abs())
        .map(|enemy| enemy.origin);
    let occupied: HashSet<TilePos> = footprints
        .iter()
        .map(|footprint| footprint.origin)
        .collect();
    let tiles = summon_tiles(origin, 2, 4, &occupied, |pos| world.is_walkable(pos));
    let target = nearest_enemy
        .and_then(|enemy| {
            tiles
                .iter()
                .copied()
                .max_by_key(|pos| -(pos.x - enemy.x).abs() - (pos.y - enemy.y).abs())
        })
        .or_else(|| tiles.first().copied());
    let Some(target) = target else {
        return;
    };
    {
        let mut query = players.p0();
        if let Ok((_, _, mut footprint)) = query.single_mut() {
            footprint.origin = target;
        }
    }
    if let Ok(mut current) = players.p1().single_mut() {
        let healed = (current.current() + value::Milli::from_int(heal)).min(max_health);
        *current.mut_current() = healed;
    }
    log.push(
        app_core::LogKind::System,
        format!("SHADOW STEP: repositioned, +{heal} HP (M{mastery})"),
    );
}

/// 职业精通的常驻属性加成：新玩家实体出现时按精通等级挂 `strength/constitution +2/级`。
///
/// 挂在 `ModifierOf` 修正链上（与装备/事件同一条重算路径），每局重生只加一次。
pub(crate) fn apply_class_mastery_bonus(
    mut commands: Commands,
    class: Option<Res<ClassChoice>>,
    meta: Res<MetaState>,
    players: Query<Entity, Added<Player>>,
) {
    let class = class.map_or(app_core::PlayerClass::Pyromancer, |choice| choice.0);
    let mastery = app_core::class_mastery(&meta.profile, class);
    if mastery == 0 {
        return;
    }
    let bonus = f32::from(mastery) * 2.0;
    for player in &players {
        let mut source = commands.spawn(combat::ModifierOf(player));
        insert_stat_modifier(&mut source, "strength", StatOp::Add, bonus);
        insert_stat_modifier(&mut source, "constitution", StatOp::Add, bonus);
        source.insert(Name::new("class_mastery_bonus"));
    }
}

/// 法师「余烬偏转」：低血时补一块一次性护甲板，专门吃第 2 波远程集火。
///
/// 与守卫「壁垒」的区别：只在血量 <55% 时补、耐久更小（10）、冷却一致但**不与壁垒叠加**
/// （法师没有基础护甲板，所以等价于"低血才出现的一次性挡弹"）。
#[derive(Component, Debug, Clone, Copy)]
pub struct EmberDeflect {
    /// 剩余冷却（秒）。
    pub cooldown: f32,
}

/// 余烬偏转冷却（秒）。
pub const EMBER_DEFLECT_COOLDOWN: f32 = 12.0;
/// 余烬偏转护甲板耐久。
pub const EMBER_DEFLECT_PLATE_HP: i32 = 12;
/// 余烬偏转触发血量上限比例。
pub const EMBER_DEFLECT_HP_THRESHOLD: f32 = 0.6;
/// 法师开局护甲板耐久（第 1 波远程集火的缓冲；只加一次）。
pub const EMBER_START_PLATE_HP: i32 = 8;

/// 法师开局护壳：进场时给一块 8 耐久护甲板（精通 +1/级）。
pub(crate) fn setup_ember_plate(
    mut commands: Commands,
    class: Option<Res<ClassChoice>>,
    meta: Res<MetaState>,
    mut log: ResMut<CombatLog>,
    players: Query<(Entity, Option<&ArmorPlates>), (With<Player>, Added<Player>)>,
) {
    let Some(class) = class.as_deref() else {
        return;
    };
    if class.0 != app_core::PlayerClass::Pyromancer {
        return;
    }
    let mastery = app_core::class_mastery(&meta.profile, class.0);
    let plate_hp = app_core::mastery_scaled(EMBER_START_PLATE_HP, 1, mastery);
    for (entity, armor) in &players {
        let plate = Plate::new("余烬护壳", plate_hp, None, 1);
        match armor {
            Some(armor) if armor.has_armor() => {}
            Some(_) => {
                commands
                    .entity(entity)
                    .insert(ArmorPlates::new(vec![plate]));
            }
            None => {
                commands
                    .entity(entity)
                    .insert(ArmorPlates::new(vec![plate]));
            }
        }
        log.push(
            app_core::LogKind::System,
            format!("EMBER SHELL: {plate_hp} plate"),
        );
    }
}

/// 是否应补板：没有可用护甲板、血量低于阈值且冷却结束。
pub fn ember_deflect_ready(has_armor: bool, hp_ratio: f32, cooldown: f32) -> bool {
    !has_armor && hp_ratio < EMBER_DEFLECT_HP_THRESHOLD && cooldown <= 0.0
}

/// 给法师玩家挂余烬偏转组件（其它职业不挂）。
pub(crate) fn setup_ember_deflect(
    class: Option<Res<ClassChoice>>,
    mut commands: Commands,
    players: Query<Entity, (With<Player>, Without<EmberDeflect>)>,
) {
    if !class.is_some_and(|choice| choice.0 == app_core::PlayerClass::Pyromancer) {
        return;
    }
    for entity in &players {
        commands
            .entity(entity)
            .insert(EmberDeflect { cooldown: 0.0 });
    }
}

/// 余烬偏转结算：低血且无护甲板时补一块一次性护甲板。
pub(crate) fn tick_ember_deflect(
    mut commands: Commands,
    time: Res<Time>,
    meta: Res<MetaState>,
    class: Option<Res<ClassChoice>>,
    mut log: ResMut<CombatLog>,
    mut players: Query<
        (
            Entity,
            &mut EmberDeflect,
            PoolView<Health>,
            Option<&mut ArmorPlates>,
        ),
        With<Player>,
    >,
) {
    let dt = time.delta_secs();
    let mastery = class.map_or(0, |choice| app_core::class_mastery(&meta.profile, choice.0));
    let plate_hp = app_core::mastery_scaled(EMBER_DEFLECT_PLATE_HP, 2, mastery);
    for (entity, mut deflect, health, armor) in &mut players {
        deflect.cooldown = (deflect.cooldown - dt).max(0.0);
        let has_armor = armor.as_ref().is_some_and(|armor| armor.has_armor());
        let max = health.max().to_f32().max(1.0);
        let ratio = health.current().to_f32() / max;
        if !ember_deflect_ready(has_armor, ratio, deflect.cooldown) {
            continue;
        }
        deflect.cooldown = EMBER_DEFLECT_COOLDOWN;
        let plate = Plate::new("余烬偏转", plate_hp, None, 1);
        match armor {
            Some(mut armor) => armor.plates.push(plate),
            None => {
                commands
                    .entity(entity)
                    .insert(ArmorPlates::new(vec![plate]));
            }
        }
        log.push(
            app_core::LogKind::System,
            format!("EMBER DEFLECT: plate ready ({plate_hp} HP, M{mastery})"),
        );
    }
}
