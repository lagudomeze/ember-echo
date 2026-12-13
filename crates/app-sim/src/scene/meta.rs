//! 跨局 meta 档案与单局存档：读写、启动应用、局末进度入账。
//!
//! 存档是纯数据（`RunSave` / `MetaProfile`），本模块只负责序列化与状态迁移；
//! 场景重建调用父模块的 `install_scenario` / `spawn_wave` 等函数。

use bevy::prelude::*;
use combat::Health;
use combat_rules::combat::systems::ApplyEffect;
use combat_rules::combat::talent_instance::{TalentLevel, TalentList};
use combat_rules::effects::Effects;
use content_data::loaders::damage_loader;
use content_data::loaders::effect_loader::EffectAsset;
use resource::{Current, PoolView};
use talent::{TalentId, TalentKindComp};

use crate::gameplay::{LoadRequest, SaveRequest};
use app_core::{
    ArenaState, AudioSettings, BattleStats, BranchChoice, ChallengeChoice, ClassChoice, ColorMode,
    ColorModeOverride, CombatLog, Difficulty, EquippedSkills, GearQuality, Gold, MetaProfile,
    MetaState, Player, PlayerClass, RewardOffer, RunPlan, RunSave, ShopOffer, SkillLoadout,
    UnitDefeated, meta_bonuses,
};

use super::{
    ArenaAssets, ChallengeCtx, ChallengeMods, Enemy, PendingAct, PendingLoad, PendingLoadScene,
    ProfilePath, SavePath, SceneReady, WaveTracker, request_teardown, spawn_wave, theme_for_act,
};

/// 启动时读取跨局 meta 档案（不存在 = 全 0 的新档案）。
pub(crate) fn load_meta_profile(
    path: Res<ProfilePath>,
    mut meta: ResMut<MetaState>,
    mut audio: ResMut<AudioSettings>,
    mut color: ResMut<ColorMode>,
    color_override: Option<Res<ColorModeOverride>>,
    mut log: ResMut<CombatLog>,
) {
    if meta.loaded {
        return;
    }
    match std::fs::read_to_string(&path.0) {
        Ok(text) => match serde_json::from_str::<MetaProfile>(&text) {
            Ok(profile) => {
                audio.muted = profile.sfx_muted;
                // `--colorblind` 优先于档案记忆值（命令行显式指定）。
                color.0 = color_override
                    .as_deref()
                    .map_or(profile.color_vision, |over| over.0);
                meta.profile = profile;
            }
            Err(error) => {
                log.push(
                    app_core::LogKind::Info,
                    format!("META: profile parse failed: {error}"),
                );
            }
        },
        Err(_) => {
            // 首次运行：没有档案是正常状态，不打扰玩家。
        }
    }
    meta.loaded = true;
}

/// 新局起始：按 meta 解锁给起始金币 / 余烬传承，并把 runs_started +1 落盘。
#[expect(
    clippy::too_many_arguments,
    reason = "起始加成 + 延迟传承一体：要同时读档案/金币/资产/玩家，显式展开便于核对"
)]
pub(crate) fn apply_meta_start(
    path: Res<ProfilePath>,
    mut meta: ResMut<MetaState>,
    mut gold: ResMut<Gold>,
    assets: Res<ArenaAssets>,
    effect_assets: Res<Assets<EffectAsset>>,
    arena: Res<ArenaState>,
    players: Query<Entity, (With<Player>, With<Effects>)>,
    mut difficulty: ResMut<Difficulty>,
    mut effects: MessageWriter<ApplyEffect>,
    mut log: ResMut<CombatLog>,
) {
    if !meta.loaded || arena.cleared || arena.failed {
        return;
    }
    // ① 本局第一帧：应用起始金币并计数（只做一次）。
    if !meta.applied {
        if !difficulty.unlocked(&meta.profile) {
            *difficulty = Difficulty::Normal;
            log.push(
                app_core::LogKind::Info,
                "HARD locked - clear a run first (using NORMAL)".to_string(),
            );
        }
        let bonuses = meta_bonuses(&meta.profile);
        meta.profile.runs_started = meta.profile.runs_started.saturating_add(1);
        gold.0 = gold.0.saturating_add(bonuses.start_gold);
        meta.inheritance_pending = bonuses.inheritance;
        meta.applied = true;
        meta.dirty = true;
        if let Err(error) = write_meta_profile(&path.0, &meta.profile) {
            log.push(
                app_core::LogKind::Info,
                format!("META: save failed: {error}"),
            );
        }
    }
    // ② 余烬传承：等资产与玩家 `Effects` 组件就绪后补写 ApplyEffect（避免丢消息）。
    if meta.inheritance_pending == 0 || effect_assets.get(&assets.reward_inheritance).is_none() {
        return;
    }
    let Ok(player) = players.single() else {
        return;
    };
    effects.write(ApplyEffect {
        target: player,
        effect: assets.reward_inheritance.clone(),
        stacks: meta.inheritance_pending.min(u32::from(u8::MAX)) as u8,
        power: value::Milli::from_int(500),
        kind: damage_loader::PowerKind::Spell,
    });
    meta.inheritance_pending = 0;
}

/// 跨局进度追踪：最深幕/波、通关计数；有变化就落盘。
#[expect(
    clippy::too_many_arguments,
    reason = "跨局进度要同时看战局/战斗统计/掉落品质/难度与击杀消息，显式展开便于核对"
)]
pub(crate) fn track_meta_progress(
    season: Option<Res<app_core::SeasonRun>>,
    path: Res<ProfilePath>,
    mut meta: ResMut<MetaState>,
    players: Query<PoolView<Health>, With<Player>>,
    endless: Option<Res<app_core::EndlessMode>>,
    class_choice: Option<Res<ClassChoice>>,
    challenge_choice: Option<Res<ChallengeChoice>>,
    challenges: Option<Res<ChallengeMods>>,
    daily: Option<Res<app_core::DailyRun>>,
    arena: Res<ArenaState>,
    mut stats: ResMut<BattleStats>,
    quality: Res<GearQuality>,
    difficulty: Res<Difficulty>,
    mut unlocked_sfx: MessageWriter<crate::gameplay::AchievementUnlocked>,
    mut defeated: MessageReader<UnitDefeated>,
    mut log: ResMut<CombatLog>,
) {
    if !meta.loaded {
        return;
    }
    // 通关瞬间记录血量百分比（UNTOUCHED 成就用；只记第一次）。
    if arena.cleared
        && stats.clear_hp_percent == 0
        && let Ok(view) = players.single()
    {
        let max = view.max().to_f32().max(1.0);
        let percent = (view.current().to_f32() / max * 100.0).round() as u32;
        stats.clear_hp_percent = percent.min(100);
    }
    // 成就：每次击杀/阶段推进都评估一遍，新解锁的写入档案并写日志。
    let mut boss_kills_now = 0u32;
    for event in defeated.read() {
        if !event.hostile {
            continue;
        }
        if event.boss {
            meta.boss_killed = true;
            boss_kills_now += 1;
            stats.boss_kills_run = stats.boss_kills_run.saturating_add(1);
        }
        if event.elite {
            stats.elites_killed = stats.elites_killed.saturating_add(1);
        }
        if event.name == "Abyss Spawn" {
            stats.abyss_spawns_killed = stats.abyss_spawns_killed.saturating_add(1);
        }
    }
    if boss_kills_now > 0 {
        meta.profile.boss_kills = meta.profile.boss_kills.saturating_add(boss_kills_now);
        meta.dirty = true;
    }
    let gear_slots = [quality.weapon, quality.armor, quality.accessory]
        .into_iter()
        .flatten()
        .count() as u32;
    let unlocked = app_core::evaluate_achievements(app_core::AchievementInput {
        best_act: arena.act,
        best_chain: stats.best_chain,
        nine_lives: stats.nine_lives,
        perfects: stats.perfects,
        gold_earned: stats.gold_earned,
        boss_killed: meta.boss_killed,
        gear_slots,
        cleared: arena.cleared,
        hard: *difficulty == Difficulty::Hard,
        endless: endless.as_deref().is_some_and(|mode| mode.0),
        challenges: challenge_choice
            .as_deref()
            .map_or(0, |choice| choice.0.len() as u32),
        boss_kills: meta.profile.boss_kills,
        shields_broken: stats.shields_broken,
        events_resolved: stats.events_resolved,
        consumables_used: stats.consumables_used,
        curses_equipped: stats.curses_equipped,
        curse_tier: app_core::curse_tier(stats.curses_equipped),
        daily: daily.is_some(),
        season: season.is_some(),
        relics: u32::try_from(meta.profile.relics.len()).unwrap_or(0),
        max_hit: stats.max_hit,
        daily_streak: meta.profile.daily_streak,
        clear_hp_percent: stats.clear_hp_percent,
        ember_cleared: meta
            .profile
            .cleared_themes
            .iter()
            .any(|theme| theme == "EMBER"),
        frost_cleared: meta
            .profile
            .cleared_themes
            .iter()
            .any(|theme| theme == "FROST"),
        ruin_cleared: meta
            .profile
            .cleared_themes
            .iter()
            .any(|theme| theme == "RUIN"),
        elite_hunt_cleared: arena.cleared
            && challenge_choice
                .as_deref()
                .is_some_and(|choice| choice.0.iter().any(|id| id == "elite_hunt")),
        multi_trial_cleared: arena.cleared
            && challenge_choice
                .as_deref()
                .is_some_and(|choice| choice.0.len() >= 2),
        abyss_clear: arena.cleared && *difficulty == Difficulty::Abyss,
        triple_trial_cleared: arena.cleared
            && challenge_choice
                .as_deref()
                .is_some_and(|choice| choice.0.len() >= 3),
        elites_killed: stats.elites_killed,
        abyss_spawns_killed: stats.abyss_spawns_killed,
        bosses_killed: stats.boss_kills_run,
        abyss_difficulty: *difficulty == Difficulty::Abyss,
        crits: stats.crits,
        chain_covenant: app_core::has_event_flag(&meta.profile, "covenant"),
        chain_reward: app_core::has_event_flag(&meta.profile, "reward"),
        chain_verdict: app_core::has_event_flag(&meta.profile, "verdict"),
        chain_trinity: app_core::has_event_flag(&meta.profile, "covenant")
            && app_core::has_event_flag(&meta.profile, "reward")
            && app_core::has_event_flag(&meta.profile, "verdict"),
        mastery_max: PlayerClass::ALL
            .iter()
            .map(|class| app_core::class_mastery(&meta.profile, *class))
            .max()
            .unwrap_or(0),
    });
    for achievement in unlocked {
        if meta
            .profile
            .achievements
            .iter()
            .any(|id| id == achievement.id())
        {
            continue;
        }
        meta.profile.achievements.push(achievement.id().to_string());
        meta.dirty = true;
        unlocked_sfx.write(crate::gameplay::AchievementUnlocked {
            label: achievement.label().to_string(),
        });
        log.push(
            app_core::LogKind::System,
            format!("ACHIEVEMENT: {}", achievement.label()),
        );
    }
    // 走廊结束（通关或阵亡）时写入本地历史前 5（每局一次）。
    if (arena.cleared || arena.failed) && !meta.history_recorded && arena.act > 0 {
        let record = app_core::RunRecord {
            act: arena.act,
            wave: arena.wave,
            kills: stats.kills,
            cleared: arena.cleared,
            score: app_core::RunRecord::score_for(arena.act, arena.wave, stats.kills),
            class: class_choice
                .as_deref()
                .map_or_else(String::new, |choice| choice.0.id().to_string()),
            theme: theme_for_act(arena.act.saturating_sub(1) as usize)
                .label()
                .to_string(),
            trials: challenge_choice
                .as_deref()
                .map_or(0, |choice| choice.0.len() as u32),
        };
        app_core::record_run(&mut meta.profile, record);
        meta.history_recorded = true;
        meta.dirty = true;
    }
    if arena.act > meta.profile.best_act {
        meta.profile.best_act = arena.act;
        meta.dirty = true;
    }
    if arena.wave > meta.profile.best_wave {
        meta.profile.best_wave = arena.wave;
        meta.dirty = true;
    }
    if arena.cleared && !meta.clear_counted {
        // 记录通关主题（成就 & 档案展示；同一主题只记一次）。
        let cleared_theme = theme_for_act(arena.act.saturating_sub(1) as usize)
            .label()
            .to_string();
        if !meta.profile.cleared_themes.contains(&cleared_theme) {
            meta.profile.cleared_themes.push(cleared_theme);
            meta.dirty = true;
        }
        meta.profile.runs_cleared = meta.profile.runs_cleared.saturating_add(1);
        meta.clear_counted = true;
        meta.dirty = true;
        log.push(
            app_core::LogKind::System,
            format!(
                "META: clear #{} (runs {})",
                meta.profile.runs_cleared, meta.profile.runs_started
            ),
        );
    }
    // 一局结束（通关或阵亡）：金币收入折算成余烬，并只结算一次。
    if (arena.cleared || arena.failed) && !meta.run_finished {
        let base = app_core::embers_earned(meta.profile.gold_earned);
        // 挑战词条：结算余烬加成（多条相加）。
        let bonus = challenges.as_deref().map_or(0.0, |mods| mods.ember_bonus);
        // 诅咒等级：每级 +10% 结算余烬。
        let curse_mult =
            app_core::curse_tier_ember_multiplier(app_core::curse_tier(stats.curses_equipped));
        let earned = ((base as f32) * (1.0 + bonus) * curse_mult).round() as u32;
        meta.profile.embers = meta.profile.embers.saturating_add(earned);
        meta.run_finished = true;
        meta.dirty = true;
        log.push(
            app_core::LogKind::System,
            format!("META: +{earned} embers (total {})", meta.profile.embers),
        );
    }
    if !meta.dirty {
        return;
    }
    if let Err(error) = write_meta_profile(&path.0, &meta.profile) {
        log.push(
            app_core::LogKind::Info,
            format!("META: save failed: {error}"),
        );
        return;
    }
    meta.dirty = false;
}

/// 原子写：先写同目录临时文件再 rename，避免断电/崩溃留下半截文件。
///
/// `rename` 在同一文件系统内是原子的（Windows 上 `std::fs::rename` 覆盖已存在文件也成立），
/// 所以读取方看到的要么是旧整份、要么是新整份。
pub(crate) fn atomic_write(path: &std::path::Path, content: &str) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
    }
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, content).map_err(|error| error.to_string())?;
    std::fs::rename(&tmp, path).map_err(|error| {
        let _ = std::fs::remove_file(&tmp);
        error.to_string()
    })
}
/// meta 档案序列化到磁盘（自动建父目录）。
pub(crate) fn write_meta_profile(
    path: &std::path::Path,
    profile: &MetaProfile,
) -> Result<(), String> {
    let json = serde_json::to_string_pretty(profile).map_err(|error| error.to_string())?;
    atomic_write(path, &json)
}
/// 写存档：只允许波间安全点（无敌人、无奖励/商店待选、未结算）。
#[expect(
    clippy::too_many_arguments,
    reason = "存档要汇总地图/波次/金币/血量/技能等级，显式展开便于核对字段来源"
)]
pub(crate) fn handle_save_request(
    mut requests: MessageReader<SaveRequest>,
    path: Res<SavePath>,
    assets: Res<ArenaAssets>,
    plan: Res<RunPlan>,
    ready: Res<SceneReady>,
    arena: Res<ArenaState>,
    tracker: Res<WaveTracker>,
    gold: Res<Gold>,
    reward: Res<RewardOffer>,
    shop: Res<ShopOffer>,
    players: Query<(&Current<Health>, &TalentList, Option<&EquippedSkills>), With<Player>>,
    levels: Query<&TalentLevel>,
    ids: Query<&TalentId>,
    class: Option<Res<ClassChoice>>,
    branch: Option<Res<BranchChoice>>,
    mut log: ResMut<CombatLog>,
) {
    for _ in requests.read() {
        if !ready.ready || arena.cleared || arena.failed {
            log.push(app_core::LogKind::Info, "SAVE: unavailable".to_string());
            continue;
        }
        // 商店/奖励面板期间不存（避免把"待选择"状态写进存档）。
        if reward.is_active() || shop.is_active() {
            log.push(
                app_core::LogKind::Info,
                "SAVE: finish reward/shop first".to_string(),
            );
            continue;
        }
        let Ok((health, list, equipped)) = players.single() else {
            continue;
        };
        // 职业/分支缺省与 `init_skill_loadout` 同口径（法师 / 分支 A）。
        let class = class
            .as_deref()
            .map_or(PlayerClass::Pyromancer, |choice| choice.0);
        let branch = branch.as_deref().map_or(BranchChoice(0), |choice| *choice);
        let save = RunSave {
            map_id: assets
                .map_id
                .clone()
                .unwrap_or_else(|| plan.acts.first().cloned().unwrap_or_default()),
            act: arena.act.max(1),
            wave: (tracker.spawned_waves as u32).max(1),
            gold: gold.0,
            player_hp: health.current().to_int(),
            // 旧字段只读：新档用 `skill_levels`（按技能 id），不再按位置写。
            talent_levels: Vec::new(),
            class: class.id().to_string(),
            branch: branch.resolve(class).id.to_string(),
            // 配置组件还没挂上时退回默认 preset，保证新档一定带着可用的 10 格。
            active_skills: equipped
                .map_or_else(
                    || app_core::default_loadout(class, branch.0),
                    |equipped| equipped.loadout().clone(),
                )
                .slots()
                .to_vec(),
            skill_levels: list
                .collection()
                .iter()
                .filter_map(|instance| {
                    let id = ids.get(*instance).ok()?;
                    let level = levels.get(*instance).map_or(1, |level| level.0);
                    Some((id.0.clone(), level.max(1)))
                })
                .collect(),
        };
        let result = write_save(&path.0, &save);
        match result {
            Ok(()) => log.push(
                app_core::LogKind::System,
                format!("SAVED: wave {} cleared, gold {}", save.wave, save.gold),
            ),
            Err(error) => log.push(app_core::LogKind::Info, format!("SAVE failed: {error}")),
        }
    }
}

/// 读存档到内存；场景就绪后由 [`apply_pending_load`] 应用。
pub(crate) fn handle_load_request(
    mut requests: MessageReader<LoadRequest>,
    path: Res<SavePath>,
    mut pending: ResMut<PendingLoad>,
    class: Option<Res<ClassChoice>>,
    branch: Option<Res<BranchChoice>>,
    mut log: ResMut<CombatLog>,
) {
    for _ in requests.read() {
        match read_save(&path.0) {
            Ok(save) => {
                // 职业/分支不匹配直接拒绝：旧档（无 class/branch）放行走映射。
                let class = class
                    .as_deref()
                    .map_or(PlayerClass::Pyromancer, |choice| choice.0);
                let branch = branch.as_deref().map_or(BranchChoice(0), |choice| *choice);
                if let Err(reject) = save.check_identity(class, branch.0) {
                    log.push(app_core::LogKind::Info, format!("LOAD rejected: {reject}"));
                    continue;
                }
                // 跨幕/跨图读档会在 apply_pending_load 里先切场景再应用数值。
                pending.0 = Some(save);
                log.push(app_core::LogKind::System, "LOAD: applying...".to_string());
            }
            Err(error) => log.push(app_core::LogKind::Info, format!("LOAD failed: {error}")),
        }
    }
}

/// 应用已读取的存档：判断是否需要换幕，并把存档登记给 `apply_loaded_save` 应用数值。
pub(crate) fn apply_pending_load(
    mut pending: ResMut<PendingLoad>,
    mut pending_scene: ResMut<PendingLoadScene>,
    mut pending_act: ResMut<PendingAct>,
    ready: Res<SceneReady>,
    assets: Res<ArenaAssets>,
    arena: Res<ArenaState>,
    mut log: ResMut<CombatLog>,
) {
    if !ready.ready {
        return;
    }
    let Some(save) = pending.0.take() else {
        return;
    };
    // 同一幕：登记给第二段应用即可。
    if Some(save.map_id.clone()) == assets.map_id && save.act == arena.act {
        pending_scene.0 = Some(save);
        return;
    }
    // 跨幕/跨图：交给 advance_act 走标准换幕流程（清场/清体素/换地图），
    // 新场景就绪后由 apply_loaded_save 覆盖金币/血量/技能等级/波次。
    let next = save.act.saturating_sub(1) as usize;
    log.push(
        app_core::LogKind::System,
        format!("LOAD: switching to act {} ({})", save.act, save.map_id),
    );
    pending_act.0 = Some(next);
    pending_scene.0 = Some(save);
}
/// 读档第二段：目标幕的场景与第 1 波就绪后，把存档数值（金币/血量/技能等级/波次）应用上去。
#[expect(
    clippy::too_many_arguments,
    reason = "数值应用要同时改金币/血量/技能等级/波次并重生成敌人，显式展开便于核对"
)]
pub(crate) fn apply_loaded_save(
    mut pending_scene: ResMut<PendingLoadScene>,
    ready: Res<SceneReady>,
    assets: Res<ArenaAssets>,
    mut gold: ResMut<Gold>,
    mut arena: ResMut<ArenaState>,
    mut tracker: ResMut<WaveTracker>,
    mut reward: ResMut<RewardOffer>,
    mut shop: ResMut<ShopOffer>,
    time: Res<Time>,
    mut commands: Commands,
    mut players: ParamSet<(
        Query<PoolView<Health>, With<Player>>,
        Query<
            (
                &TalentList,
                &mut Current<Health>,
                Option<&mut EquippedSkills>,
            ),
            With<Player>,
        >,
    )>,
    mut levels: Query<&mut TalentLevel>,
    ids: Query<(&TalentId, Option<&TalentKindComp>)>,
    enemies: Query<Entity, With<Enemy>>,
    challenge: ChallengeCtx,
    mut log: ResMut<CombatLog>,
) {
    if !ready.ready || arena.wave == 0 {
        return;
    }
    let Some(save) = pending_scene.0.clone() else {
        return;
    };
    // 等目标场景真正装载完成（程序化地图也走这里）。
    let Some(scenario) = assets.scenario_data.as_ref() else {
        return;
    };
    if scenario.id != save.map_id {
        return;
    }
    pending_scene.0 = None;
    // 清掉当前波已生成的敌人，重开存档的那一波（延迟销毁，避开场景补丁队列）。
    for entity in &enemies {
        request_teardown(&mut commands, entity);
    }
    arena.act = save.act.max(1);
    gold.0 = save.gold;
    let max_hp = players.p0().single().ok().map(|view| view.max());
    if let Ok((list, mut health, equipped)) = players.p1().single_mut() {
        let hp = match max_hp {
            Some(max_hp) => value::Milli::from_int(save.player_hp).min(max_hp),
            None => value::Milli::from_int(save.player_hp),
        };
        *health.mut_current() = hp;
        // 等级按技能 id 恢复；旧档没有 id，先按当前技能书顺序映射一次。
        let learned_ids: Vec<String> = list
            .collection()
            .iter()
            .filter_map(|instance| ids.get(*instance).ok().map(|(id, _)| id.0.clone()))
            .collect();
        let levels_by_id = save.resolved_skill_levels(&learned_ids);
        for instance in list.collection() {
            let Ok((id, _)) = ids.get(*instance) else {
                continue;
            };
            let Some(level) = levels_by_id.get(&id.0) else {
                continue;
            };
            if let Ok(mut current) = levels.get_mut(*instance) {
                current.0 = (*level).max(1);
            }
        }
        // 新档以存档的 10 格配置为准（含"全部清空"）；旧档保留默认 preset。
        // 读档校验：只保留玩家技能书里存在且不是反应技的 id——未知 id 与 reaction 不进主动槽。
        let catalog: Vec<&str> = list
            .collection()
            .iter()
            .filter_map(|instance| {
                let (id, kind) = ids.get(*instance).ok()?;
                let reaction = kind.is_some_and(TalentKindComp::is_reaction);
                (!reaction).then_some(id.0.as_str())
            })
            .collect();
        let saved_loadout =
            SkillLoadout::from_slots_checked(save.active_skills.iter().cloned(), |id| {
                catalog.contains(&id)
            });
        if let Some(mut equipped) = equipped
            && !save.is_legacy()
            && *equipped.loadout() != saved_loadout
        {
            *equipped = EquippedSkills::new(saved_loadout);
        }
    }
    let wave_index = save.wave.saturating_sub(1) as usize;
    tracker.spawned_waves = (wave_index + 1).min(scenario.wave_count());
    tracker.rewarded_wave = wave_index;
    tracker.shop_wave = wave_index;
    tracker.wave_started_at = Some(time.elapsed_secs());
    arena.wave = (wave_index + 1) as u32;
    arena.total_waves = scenario.wave_count() as u32;
    arena.cleared = false;
    arena.failed = false;
    reward.clear();
    shop.clear();
    spawn_wave(
        &mut commands,
        &assets,
        &challenge.world,
        challenge.mods.as_ref().map_or(0, |mods| mods.extra_enemies),
        wave_index,
        challenge
            .mods
            .as_ref()
            .map_or(0.0, |mods| mods.elite_chance),
    );
    log.push(
        app_core::LogKind::System,
        format!(
            "LOADED: act {} wave {} (gold {})",
            arena.act, tracker.spawned_waves, save.gold
        ),
    );
}

/// 存档序列化到磁盘（自动建父目录；原子写）。
pub(crate) fn write_save(path: &std::path::Path, save: &RunSave) -> Result<(), String> {
    let json = serde_json::to_string_pretty(save).map_err(|error| error.to_string())?;
    atomic_write(path, &json)
}

/// 从磁盘读取存档。
pub(crate) fn read_save(path: &std::path::Path) -> Result<RunSave, String> {
    let text = std::fs::read_to_string(path).map_err(|error| error.to_string())?;
    serde_json::from_str(&text).map_err(|error| error.to_string())
}
