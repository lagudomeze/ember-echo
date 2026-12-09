//! 局内偏好：静音/音量/色觉切换（写入跨局档案）与战绩导出。

use bevy::prelude::*;

use crate::gameplay::{CycleColorVision, ToggleMute};
use app_core::{
    ArenaState, AudioSettings, BattleStats, BranchChoice, ChallengeChoice, ClassChoice, ColorMode,
    CombatLog, Difficulty, MetaState, RunTimer,
};

use super::super::{ProfilePath, write_meta_profile};

/// 切换静音：写 `AudioSettings` 并同步到 meta 档案（跨局记住）。
pub(crate) fn handle_toggle_mute(
    mut requests: MessageReader<ToggleMute>,
    mut audio: ResMut<AudioSettings>,
    mut meta: ResMut<MetaState>,
    path: Res<ProfilePath>,
    mut log: ResMut<CombatLog>,
) {
    if requests.read().next().is_none() {
        return;
    }
    let next = audio.toggled();
    *audio = next;
    meta.profile.sfx_muted = next.muted;
    meta.dirty = true;
    log.push(app_core::LogKind::Info, next.label());
    if let Err(error) = write_meta_profile(&path.0, &meta.profile) {
        log.push(
            app_core::LogKind::Info,
            format!("META: save failed: {error}"),
        );
    }
}
/// 音量调整：写 `AudioSettings` 并同步到 meta 档案（跨局记住）。
pub(crate) fn handle_volume(
    mut up: MessageReader<crate::gameplay::VolumeUp>,
    mut down: MessageReader<crate::gameplay::VolumeDown>,
    mut audio: ResMut<AudioSettings>,
    mut meta: ResMut<MetaState>,
    path: Res<ProfilePath>,
    mut log: ResMut<CombatLog>,
) {
    let up_count = up.read().count();
    let down_count = down.read().count();
    if up_count == 0 && down_count == 0 {
        return;
    }
    for _ in 0..up_count {
        *audio = audio.volume_up();
    }
    for _ in 0..down_count {
        *audio = audio.volume_down();
    }
    meta.profile.sfx_volume = audio.volume;
    meta.dirty = true;
    log.push(app_core::LogKind::Info, audio.label());
    if let Err(error) = write_meta_profile(&path.0, &meta.profile) {
        log.push(
            app_core::LogKind::Info,
            format!("META: save failed: {error}"),
        );
    }
}

/// 导出当前战绩卡到 `target/last_result.txt`（`K` 键）。
pub(crate) fn handle_export_result(
    mut requests: MessageReader<crate::gameplay::ExportResult>,
    arena: Res<ArenaState>,
    stats: Res<BattleStats>,
    difficulty: Res<Difficulty>,
    challenges: Option<Res<ChallengeChoice>>,
    class: Option<Res<ClassChoice>>,
    branch: Option<Res<BranchChoice>>,
    timer: Res<RunTimer>,
    meta: Res<MetaState>,
    mut log: ResMut<CombatLog>,
) {
    if requests.read().next().is_none() {
        return;
    }
    let trials = challenges
        .as_deref()
        .map_or(0, |choice| choice.0.len() as u32);
    let class = class.map_or(app_core::PlayerClass::Pyromancer, |choice| choice.0);
    let branch = branch.map_or(BranchChoice(0), |choice| *choice);
    let class_label = app_core::class_branch_label(class, branch).to_lowercase();
    let text = app_core::result_export_text(
        &arena,
        &stats,
        difficulty.id(),
        &arena.theme,
        trials,
        &class_label,
        timer.0.max(0.0).round() as u32,
        &meta.profile,
    );
    match std::fs::write("target/last_result.txt", &text) {
        Ok(()) => log.push(
            app_core::LogKind::System,
            "EXPORT: target/last_result.txt".to_string(),
        ),
        Err(error) => log.push(
            app_core::LogKind::Info,
            format!("EXPORT: write failed: {error}"),
        ),
    }
    match copy_to_clipboard(&text) {
        Ok(()) => log.push(
            app_core::LogKind::System,
            "EXPORT: copied to clipboard".to_string(),
        ),
        Err(error) => log.push(
            app_core::LogKind::Info,
            format!("EXPORT: clipboard unavailable ({error})"),
        ),
    }
}

/// 把文本写进系统剪贴板（尽力而为：Windows 用 `clip`，其它平台返回不支持）。
fn copy_to_clipboard(text: &str) -> Result<(), String> {
    use std::io::Write;
    use std::process::{Command, Stdio};
    if cfg!(target_os = "windows") {
        let mut child = Command::new("clip")
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|error| error.to_string())?;
        if let Some(stdin) = child.stdin.as_mut() {
            stdin
                .write_all(text.as_bytes())
                .map_err(|error| error.to_string())?;
        }
        let status = child.wait().map_err(|error| error.to_string())?;
        if status.success() {
            Ok(())
        } else {
            Err(format!("clip exited {status}"))
        }
    } else {
        Err("unsupported platform".to_string())
    }
}

/// 切换色觉模式：写 `ColorMode` 并同步到 meta 档案（跨局记住）。
pub(crate) fn handle_cycle_color_vision(
    mut requests: MessageReader<CycleColorVision>,
    mut mode: ResMut<ColorMode>,
    mut meta: ResMut<MetaState>,
    path: Res<ProfilePath>,
    mut log: ResMut<CombatLog>,
) {
    if requests.read().next().is_none() {
        return;
    }
    let next = mode.0.next();
    mode.0 = next;
    meta.profile.color_vision = next;
    meta.dirty = true;
    log.push(app_core::LogKind::Info, format!("COLOR: {}", next.label()));
    if let Err(error) = write_meta_profile(&path.0, &meta.profile) {
        log.push(
            app_core::LogKind::Info,
            format!("META: save failed: {error}"),
        );
    }
}
