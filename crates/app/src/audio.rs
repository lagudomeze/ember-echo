//! 程序化音效（窗口版）：用 rodio 直接合成正弦音，不依赖音频素材/解码格式。
//!
//! 背景：工作区 Bevy 默认只启用 Vorbis 解码，离线环境没有 WAV 解码依赖；
//! 但 `bevy_audio` 已经把 `rodio`（playback）带进依赖图，所以这里**直接**用
//! rodio 的 `Player` + `SineWave` 合成短音——零素材、零新增解码器。
//!
//! | 事件 | 音色 |
//! |---|---|
//! | 普通命中 | 220Hz 45ms |
//! | 暴击 | 620Hz 90ms |
//! | 玩家受击 | 140Hz 70ms |
//! | 施法起手（玩家） | 540Hz 35ms |
//! | COUNTER（反应） | 700Hz 70ms |
//! | 九命 | 160+640Hz 和弦 260ms |
//! | 完美时机 | 880Hz 120ms |
//! | 地表元素反应 | 1100Hz 60ms |
//! | Boss 阶段推进 | 90+180Hz 和弦 320ms |
//! | 护甲板破碎（敌人 / 玩家） | 300Hz 70ms / 120Hz 120ms |
//! | 火焰瓶 / 放陷阱 / 陷阱触发 | 420Hz 110ms / 260Hz 50ms / 820Hz 90ms |
//! | Boss 入场 | 70+140Hz 和弦 520ms（低频压迫） |
//! | 深渊里程碑 | 55+110+220Hz 和弦 700ms（更深的三层低音） |
//! | 事件结算 | 收益 760Hz 120ms / 代价 150Hz 140ms |
//! | 成就解锁 | 660+880+1320Hz 琶音和弦 320ms |
//! | 精英击杀 / 选项锁定 / 商店购买 | 620+930Hz / 180+140Hz / 980+1320Hz |
//! | 结算（CLEAR / DEFEATED） | 523+659+784Hz 和弦 420ms / 110Hz 320ms |
//!
//! 约束：无音频设备时**静默降级**（`Sfx(None)`），不 panic；每帧最多播 6 个音，
//! 避免群伤时声音叠成一团。

use core::time::Duration;

use crate::gameplay::{
    AbyssMilestone, BossEncountered, BossPhaseChanged, ConsumableSfx, EventChoiceLocked,
    EventResolvedTone, PurchaseSfx,
};
use bevy::prelude::*;
use combat_rules::combat::cast::CastStarted;
use combat_rules::combat::lethal_save::LethalSaved;
use combat_rules::combat::plates::PlateBroken;
use combat_rules::combat::react::CounterEvent;
use combat_rules::combat::surface::SurfaceReacted;
use combat_rules::combat::systems::DamageApplied;
use combat_rules::components::Faction;
use rodio::source::SineWave;
use rodio::{DeviceSinkBuilder, MixerDeviceSink, Player, Source};

/// 每帧最多播放的音效数（防群伤叠音）。
pub const SFX_BUDGET_PER_FRAME: u32 = 6;

/// 音效系统消费的消息集合（参数超 Bevy 16 个上限，打包成 SystemParam）。
#[derive(bevy::ecs::system::SystemParam)]
struct SfxMessages<'w, 's> {
    applied: MessageReader<'w, 's, DamageApplied>,
    started: MessageReader<'w, 's, CastStarted>,
    counters: MessageReader<'w, 's, CounterEvent>,
    saved: MessageReader<'w, 's, LethalSaved>,
    perfect: MessageReader<'w, 's, app_core::PerfectTiming>,
    reacted: MessageReader<'w, 's, SurfaceReacted>,
    plates: MessageReader<'w, 's, PlateBroken>,
    phases: MessageReader<'w, 's, BossPhaseChanged>,
    consumables: MessageReader<'w, 's, ConsumableSfx>,
    boss_entries: MessageReader<'w, 's, BossEncountered>,
    abyss_events: MessageReader<'w, 's, AbyssMilestone>,
    event_tones: MessageReader<'w, 's, EventResolvedTone>,
    achievements: MessageReader<'w, 's, app_core::AchievementUnlocked>,
    locked_choices: MessageReader<'w, 's, EventChoiceLocked>,
    purchases: MessageReader<'w, 's, PurchaseSfx>,
    defeats: MessageReader<'w, 's, app_core::UnitDefeated>,
    apotheosis: MessageReader<'w, 's, app_core::TriadApotheosis>,
}
/// 音效输出设备（`None` = 无设备/打开失败，静默降级）。
#[derive(Resource, Default)]
struct Sfx(Option<SfxDevice>);

struct SfxDevice {
    /// 必须保活：drop 会停止输出。
    _sink: MixerDeviceSink,
    /// 短音效（受每帧预算限制）。
    player: Player,
    /// 背景乐（循环和弦，独立音量/通道，切轨只清自己）。
    bgm: Player,
}

/// 当前背景乐轨道（主题 id；`None` = 没有播放）。
#[derive(Resource, Default)]
struct BgmTrack(Option<String>);

/// 背景乐音量系数：最终音量 = 主音量 × 该系数（BGM 明显低于 SFX）。
const BGM_GAIN: f32 = 0.06;
/// 一个 BGM 循环的时长（秒）。
const BGM_LOOP_SECONDS: u64 = 4;

// 编译期约束：BGM 必须明显低于 SFX，循环也不能短到能听出接缝。
const _: () = assert!(BGM_GAIN > 0.0 && BGM_GAIN < 0.2, "BGM 增益应在 (0, 0.2)");
const _: () = assert!(BGM_LOOP_SECONDS >= 2, "BGM 循环至少 2 秒");

/// 窗口版音频插件（只挂在窗口 App；headless 不安装）。
pub struct AudioPlugin;

impl Plugin for AudioPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Sfx>()
            .init_resource::<BgmTrack>()
            .add_systems(Startup, init_sfx)
            .add_systems(Update, (feed_sfx, update_bgm));
    }
}

/// 打开默认输出设备；失败只警告一次（容器/无声卡环境很常见）。
fn init_sfx(mut sfx: ResMut<Sfx>) {
    if sfx.0.is_some() {
        return;
    }
    match DeviceSinkBuilder::open_default_sink() {
        Ok(sink) => {
            let player = Player::connect_new(sink.mixer());
            let bgm = Player::connect_new(sink.mixer());
            sfx.0 = Some(SfxDevice {
                _sink: sink,
                player,
                bgm,
            });
        }
        Err(error) => {
            warn!("audio: 无法打开默认音频设备，音效静默（{error}）");
        }
    }
}

/// 护甲板破碎音色 `(频率, 时长毫秒, 音量)`：玩家碎盾更低沉。
fn plate_break_tone(is_player: bool) -> (f32, u64, f32) {
    if is_player {
        (120.0, 120, 0.24)
    } else {
        (300.0, 70, 0.18)
    }
}

/// Boss 阶段推进音色：阶段越高越低沉叠加（换和弦，不换代码分支）。
fn boss_phase_frequency(phase: u8) -> f32 {
    match phase {
        3 => 80.0,
        2 => 90.0,
        _ => 100.0,
    }
}

/// 事件结算音色：收益高亮、代价低沉。
fn event_resolved_tone(tone: app_core::EventTone) -> (f32, u64, f32) {
    match tone {
        app_core::EventTone::Good => (760.0, 120, 0.20),
        app_core::EventTone::Bad => (150.0, 140, 0.24),
        app_core::EventTone::Mixed => (420.0, 150, 0.22),
        app_core::EventTone::Neutral => (520.0, 90, 0.14),
    }
}

/// 主动道具音色。
fn consumable_tone(event: ConsumableSfx) -> (f32, u64, f32) {
    match event {
        ConsumableSfx::FireFlask => (420.0, 110, 0.22),
        ConsumableSfx::TrapPlaced => (260.0, 50, 0.14),
        ConsumableSfx::TrapTriggered => (820.0, 90, 0.22),
    }
}

/// 主题 → BGM 和弦根音与音程：五个主题各一个"调性"，用纯正弦叠加成环境底噪。
///
/// 根音取低音区（55–98Hz），只要是独立调性就能听出"换主题了"，不追求旋律。
fn bgm_chord(theme: &str) -> [f32; 3] {
    match theme {
        "VERDANT" => [110.0, 165.0, 220.0],
        "EMBER" => [98.0, 147.0, 196.0],
        "FROST" => [123.5, 185.0, 247.0],
        "RUIN" => [82.5, 123.5, 165.0],
        _ => [55.0, 82.5, 110.0],
    }
}

/// 背景乐系统：主题变化时切轨；静音/无设备时清空 BGM。
///
/// BGM 走独立 `Player`：切轨不会清掉正在播放的短音效。
fn update_bgm(
    sfx: Option<Res<Sfx>>,
    audio: Res<app_core::AudioSettings>,
    arena: Option<Res<app_core::ArenaState>>,
    mut track: ResMut<BgmTrack>,
) {
    let device = sfx.as_deref().and_then(|sfx| sfx.0.as_ref());
    let Some(device) = device else {
        return;
    };
    let theme = arena
        .as_deref()
        .map(|arena| arena.theme.clone())
        .filter(|theme| !theme.is_empty());
    let want = theme.filter(|_| !audio.muted);
    if track.0 == want {
        return;
    }
    device.bgm.clear();
    track.0 = None;
    let Some(theme) = want else {
        return;
    };
    let chord = bgm_chord(&theme);
    let source = SineWave::new(chord[0])
        .mix(SineWave::new(chord[1]))
        .mix(SineWave::new(chord[2]))
        .take_duration(Duration::from_secs(BGM_LOOP_SECONDS))
        .amplify((audio.volume.clamp(0.0, 1.0) * BGM_GAIN).max(0.0))
        .repeat_infinite();
    device.bgm.append(source);
    track.0 = Some(theme);
}

/// 一个短正弦音。
fn play_tone(device: &SfxDevice, frequency: f32, millis: u64, volume: f32) {
    let source = SineWave::new(frequency)
        .take_duration(Duration::from_millis(millis))
        .amplify(volume);
    device.player.append(source);
}

/// 事件 → 音效（每帧有预算）。
fn feed_sfx(
    sfx: Option<Res<Sfx>>,
    audio: Res<app_core::AudioSettings>,
    messages: SfxMessages,
    arena: Option<Res<app_core::ArenaState>>,
    mut run_state: Local<(bool, bool)>,
    factions: Query<&Faction>,
) {
    let SfxMessages {
        mut applied,
        mut started,
        mut counters,
        mut saved,
        mut perfect,
        mut reacted,
        mut plates,
        mut phases,
        mut consumables,
        mut boss_entries,
        mut abyss_events,
        mut event_tones,
        mut achievements,
        mut locked_choices,
        mut purchases,
        mut defeats,
        mut apotheosis,
    } = messages;
    // 静音：吞消息（不播、不积压）。
    let device = sfx.as_deref().and_then(|sfx| sfx.0.as_ref());
    if let Some(device) = device {
        // 主音量：统一作用在 player 上（静音另走 muted 早退）。
        device.player.set_volume(audio.volume.clamp(0.0, 1.0));
    }
    let Some(device) = device.filter(|_| !audio.muted) else {
        // 静默吞掉消息，避免积压。
        applied.clear();
        started.clear();
        counters.clear();
        saved.clear();
        perfect.clear();
        reacted.clear();
        plates.clear();
        phases.clear();
        consumables.clear();
        boss_entries.clear();
        abyss_events.clear();
        event_tones.clear();
        achievements.clear();
        locked_choices.clear();
        purchases.clear();
        defeats.clear();
        apotheosis.clear();
        return;
    };
    let mut budget = SFX_BUDGET_PER_FRAME;
    let take = |budget: &mut u32| -> bool {
        if *budget == 0 {
            return false;
        }
        *budget -= 1;
        true
    };

    for event in applied.read() {
        if !event.hit {
            continue;
        }
        if !take(&mut budget) {
            break;
        }
        let target_is_player = factions
            .get(event.target)
            .is_ok_and(|faction| *faction == Faction::Player);
        if event.crit {
            play_tone(device, 620.0, 90, 0.28);
        } else if target_is_player {
            play_tone(device, 140.0, 70, 0.24);
        } else {
            play_tone(device, 220.0, 45, 0.20);
        }
    }
    for event in started.read() {
        let is_player = factions
            .get(event.actor)
            .is_ok_and(|faction| *faction == Faction::Player);
        if !is_player || !take(&mut budget) {
            continue;
        }
        play_tone(device, 540.0, 35, 0.12);
    }
    for _ in counters.read() {
        if !take(&mut budget) {
            break;
        }
        play_tone(device, 700.0, 70, 0.22);
    }
    for _ in saved.read() {
        if !take(&mut budget) {
            break;
        }
        // 九命：低频 + 高音的和弦，"捡回一条命"的强调。
        let chord = SineWave::new(160.0)
            .mix(SineWave::new(640.0))
            .take_duration(Duration::from_millis(260))
            .amplify(0.26);
        device.player.append(chord);
    }
    for _ in perfect.read() {
        if !take(&mut budget) {
            break;
        }
        play_tone(device, 880.0, 120, 0.22);
    }
    for _ in reacted.read() {
        if !take(&mut budget) {
            break;
        }
        play_tone(device, 1100.0, 60, 0.18);
    }
    for event in plates.read() {
        if !take(&mut budget) {
            break;
        }
        let is_player = factions
            .get(event.unit)
            .is_ok_and(|faction| *faction == Faction::Player);
        let (frequency, millis, volume) = plate_break_tone(is_player);
        play_tone(device, frequency, millis, volume);
    }
    for event in phases.read() {
        if !take(&mut budget) {
            break;
        }
        let low = boss_phase_frequency(event.phase);
        let chord = SineWave::new(low)
            .mix(SineWave::new(low * 2.0))
            .take_duration(Duration::from_millis(320))
            .amplify(0.30);
        device.player.append(chord);
    }
    for event in consumables.read() {
        if !take(&mut budget) {
            break;
        }
        let (frequency, millis, volume) = consumable_tone(*event);
        play_tone(device, frequency, millis, volume);
    }
    for _ in apotheosis.read() {
        if !take(&mut budget) {
            break;
        }
        // 三王终焉：55Hz 基础 + 165/330Hz 泛音的"终末低频轰鸣"，时长 1.2s。
        let chord = SineWave::new(55.0)
            .mix(SineWave::new(165.0))
            .mix(SineWave::new(330.0))
            .take_duration(Duration::from_millis(1200))
            .amplify(0.34);
        device.player.append(chord);
    }
    for _ in boss_entries.read() {
        if !take(&mut budget) {
            break;
        }
        let chord = SineWave::new(70.0)
            .mix(SineWave::new(140.0))
            .take_duration(Duration::from_millis(520))
            .amplify(0.30);
        device.player.append(chord);
    }
    for event in abyss_events.read() {
        if !take(&mut budget) {
            break;
        }
        // 里程碑：三层低音，层数按幕数（10/15）略微收紧。
        let base = if event.act >= 15 { 50.0 } else { 55.0 };
        let chord = SineWave::new(base)
            .mix(SineWave::new(base * 2.0))
            .mix(SineWave::new(base * 4.0))
            .take_duration(Duration::from_millis(700))
            .amplify(0.28);
        device.player.append(chord);
    }
    for event in event_tones.read() {
        if !take(&mut budget) {
            break;
        }
        let (frequency, millis, volume) = event_resolved_tone(event.tone);
        play_tone(device, frequency, millis, volume);
    }
    for _ in locked_choices.read() {
        if !take(&mut budget) {
            break;
        }
        // 选项锁定：两声短促低音（"不行"）。
        play_tone(device, 180.0, 70, 0.20);
        play_tone(device, 140.0, 90, 0.18);
    }
    for _ in purchases.read() {
        if !take(&mut budget) {
            break;
        }
        // 购买成功：金币声 980Hz + 1320Hz。
        play_tone(device, 980.0, 80, 0.16);
        play_tone(device, 1320.0, 90, 0.14);
    }
    for event in defeats.read() {
        if !event.hostile || !event.elite {
            continue;
        }
        if !take(&mut budget) {
            break;
        }
        // 精英击杀：比普通击杀更亮的双音。
        play_tone(device, 620.0, 90, 0.18);
        play_tone(device, 930.0, 110, 0.16);
    }
    if let Some(arena) = arena.as_deref() {
        if arena.cleared && !run_state.0 {
            run_state.0 = true;
            let clear = SineWave::new(523.0)
                .mix(SineWave::new(659.0))
                .mix(SineWave::new(784.0))
                .take_duration(Duration::from_millis(420))
                .amplify(0.22);
            device.player.append(clear);
        }
        if arena.failed && !run_state.1 {
            run_state.1 = true;
            play_tone(device, 110.0, 320, 0.26);
        }
    }
    for _ in achievements.read() {
        if !take(&mut budget) {
            break;
        }
        // 成就：三段上行琶音，比普通提示更"值得纪念"。
        let arpeggio = SineWave::new(660.0)
            .mix(SineWave::new(880.0))
            .mix(SineWave::new(1320.0))
            .take_duration(Duration::from_millis(320))
            .amplify(0.24);
        device.player.append(arpeggio);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sfx_mappings_are_distinct_and_sane() {
        // 玩家碎盾比敌人碎甲更低沉、更长（听觉上区分"自己吃亏"）。
        let (player_freq, player_ms, _) = plate_break_tone(true);
        let (enemy_freq, enemy_ms, _) = plate_break_tone(false);
        assert!(player_freq < enemy_freq);
        assert!(player_ms > enemy_ms);
        // 阶段越高音高越低（压迫感递增）。
        assert!(boss_phase_frequency(3) < boss_phase_frequency(2));
        assert!(boss_phase_frequency(2) < boss_phase_frequency(1));
        // 三种道具音色互不相同。
        let fire = consumable_tone(ConsumableSfx::FireFlask);
        let placed = consumable_tone(ConsumableSfx::TrapPlaced);
        let triggered = consumable_tone(ConsumableSfx::TrapTriggered);
        assert_ne!(fire.0, placed.0);
        assert_ne!(placed.0, triggered.0);
        assert!(triggered.0 > fire.0, "触发音应比投掷音更亮");
    }

    #[test]
    fn bgm_tracks_have_distinct_roots_and_sane_gain() {
        let themes = ["VERDANT", "EMBER", "FROST", "RUIN", "VOID"];
        let roots: Vec<f32> = themes.iter().map(|theme| bgm_chord(theme)[0]).collect();
        for (index, root) in roots.iter().enumerate() {
            assert!(
                !roots[..index].contains(root),
                "主题根音应互不相同: {themes:?} {roots:?}"
            );
        }
        // 未知主题回退到 VOID 调性（最深的一档），不会 panic 也不静音。
        assert_eq!(bgm_chord("UNKNOWN"), bgm_chord("VOID"));
        // BGM 增益与循环长度的下限用编译期断言（clippy 不接受测试里的常量断言）。
    }

    #[test]
    fn update_bgm_without_device_is_silent_noop() {
        use app_core::AudioSettings;

        let mut app = App::new();
        app.add_plugins(MinimalPlugins);
        app.insert_resource(Sfx(None));
        app.init_resource::<AudioSettings>();
        app.init_resource::<BgmTrack>();
        app.add_systems(Update, update_bgm);
        app.update();
        // 没有设备时不应记住任何轨道（避免设备热插拔后误判"已在播"）。
        assert!(app.world().resource::<BgmTrack>().0.is_none());
    }

    #[test]
    fn feed_sfx_consumes_new_events_without_audio_device() {
        use app_core::AudioSettings;

        let mut app = App::new();
        app.add_plugins(MinimalPlugins);
        // 预置"无设备"状态：测试环境通常没有音频输出，静默降级路径必须不 panic。
        app.insert_resource(Sfx(None));
        app.init_resource::<AudioSettings>();
        app.add_message::<DamageApplied>()
            .add_message::<CastStarted>()
            .add_message::<CounterEvent>()
            .add_message::<LethalSaved>()
            .add_message::<app_core::PerfectTiming>()
            .add_message::<SurfaceReacted>()
            .add_message::<PlateBroken>()
            .add_message::<BossPhaseChanged>()
            .add_message::<ConsumableSfx>()
            .add_message::<BossEncountered>()
            .add_message::<AbyssMilestone>()
            .add_message::<EventResolvedTone>()
            .add_message::<app_core::AchievementUnlocked>()
            .add_message::<EventChoiceLocked>()
            .add_message::<PurchaseSfx>()
            .add_message::<app_core::UnitDefeated>()
            .add_message::<app_core::TriadApotheosis>();
        app.add_systems(Update, feed_sfx);

        let unit = app.world_mut().spawn(Faction::Player).id();
        app.world_mut().write_message(PlateBroken {
            unit,
            name: "木盾".to_string(),
        });
        app.world_mut().write_message(BossPhaseChanged { phase: 2 });
        app.world_mut().write_message(ConsumableSfx::FireFlask);
        app.update();
        app.update();
    }
}
