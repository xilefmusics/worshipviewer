use super::{
    sample_assets::{CLICK_ASSETS, pad_configs},
    sample_output::Output,
};
pub use player_audio::{PlaybackSnapshot, Song as SongConfig};
use player_audio::{Player, Recording, Section as SongSection};
use samplerlib::{
    cuebank::CueBank,
    sample::Sample,
    sampler::{ClickMode, SAMPLE_RATE, SamplerCommand},
};
use serde::{Deserialize, Serialize};
use std::path::Path;
use tauri::{Emitter, Manager, WebviewWindow};

pub(super) const SECTION_CHANGE_EVENT: &str = "audio-sampler-section-changed";

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SongTrackConfig {
    pub song_id: String,
    pub track_id: String,
    pub tempo: u32,
    pub track_key_level: u8,
    pub offset_samples: i64,
    #[serde(default)]
    pub first_section_offset_beats: i64,
    pub sample_rate_hz: u32,
    #[serde(default)]
    pub sections: Vec<SongSection>,
    #[serde(default)]
    pub section_count_in_before_start: bool,
    #[serde(default = "default_true")]
    pub auto_start_if_playing: bool,
}

impl SongTrackConfig {
    fn cache_key(&self) -> String {
        let sections = serde_json::to_string(&self.sections).unwrap_or_default();
        format!(
            "{}:{}:{}:{}:{}:{}:{}:{}:{}",
            self.song_id,
            self.track_id,
            self.tempo,
            self.track_key_level.min(11),
            self.offset_samples,
            self.first_section_offset_beats,
            self.sample_rate_hz,
            sections,
            self.section_count_in_before_start,
        )
    }

    pub(super) fn load_track(&self, path: &Path) -> Result<Sample, String> {
        Sample::load_from_mp3(path).map_err(stringify)
    }
}

fn default_true() -> bool {
    true
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SongTrackStartRequest {
    pub song: SongConfig,
    pub track: SongTrackConfig,
    pub audible: bool,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SampleMix {
    pub click: f32,
    pub track: f32,
    pub guide: f32,
    pub pad: f32,
}

#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct SampleOutputRoutes {
    pub device_id: Option<String>,
    pub click: u16,
    pub guide: u16,
    pub track: u16,
    pub pad: u16,
}

impl Default for SampleMix {
    fn default() -> Self {
        Self {
            click: 0.8,
            track: 0.8,
            guide: 0.8,
            pad: 0.35,
        }
    }
}

#[derive(Default)]
pub(super) struct SamplerManager {
    runtime: Option<SamplerRuntime>,
    song: SongConfig,
    output_routes: Option<SampleOutputRoutes>,
    mix: SampleMix,
    click_mode: ClickMode,
    pad_brightness: Option<f32>,
    pad_attack: Option<f32>,
    pad_release: Option<f32>,
    selected_pad: usize,
    selected_track_key: Option<String>,
}

pub(super) struct SamplerRuntime {
    player: Player,
    output: Output,
}

impl SamplerManager {
    fn player(&mut self) -> Result<&mut Player, String> {
        self.runtime
            .as_mut()
            .map(|r| &mut r.player)
            .ok_or_else(|| "Sampler is not initialized".into())
    }

    pub(super) fn set_song(&mut self, song: SongConfig) -> Result<(), String> {
        if let Some(runtime) = self.runtime.as_mut() {
            runtime.player.configure(song.clone())?;
        }
        if self.song.song_id != song.song_id {
            self.selected_track_key = None;
        }
        self.song = song;
        Ok(())
    }

    pub(super) fn has_song_track(&self, config: &SongTrackConfig) -> bool {
        self.runtime
            .as_ref()
            .is_some_and(|r| r.player.has_track(&config.cache_key()))
    }

    pub(super) fn load_song_track(
        &mut self,
        config: SongTrackConfig,
        sample: Option<Sample>,
    ) -> Result<(), String> {
        let key = config.cache_key();
        if let Some(sample) = sample {
            self.player()?.register_track(
                key.clone(),
                Recording {
                    tempo: config.tempo.into(),
                    key: config.track_key_level,
                    offset_samples: config.offset_samples as f64,
                    sample_rate: config.sample_rate_hz,
                    offset_beats: config.first_section_offset_beats as f64,
                    sections: config.sections,
                    count_in: config.section_count_in_before_start,
                },
                sample,
            )?;
        }
        if self.song.song_id == config.song_id {
            if config.auto_start_if_playing {
                self.player()?.switch_track(&key)?;
            }
            self.selected_track_key = Some(key);
        }
        Ok(())
    }

    pub(super) fn play_track_with_key_and_bpm(
        &mut self,
        request: SongTrackStartRequest,
    ) -> Result<PlaybackSnapshot, String> {
        if request.song.song_id != request.track.song_id {
            return Err("Song and track identifiers do not match".into());
        }
        let key = request.track.cache_key();
        self.player()?
            .launch(&key, request.song.clone(), request.audible, false)?;
        self.song = request.song;
        self.selected_track_key = Some(key);
        Ok(self.snapshot())
    }

    pub(super) fn set_output_routes(&mut self, routes: SampleOutputRoutes) -> Result<(), String> {
        if routes != self.output_routes()
            && let Some(runtime) = self.runtime.as_mut()
        {
            runtime.output.update(&routes)?;
        }
        self.output_routes = Some(routes);
        Ok(())
    }

    pub(super) fn set_initial_output_routes(&mut self, routes: SampleOutputRoutes) {
        if self.runtime.is_none() {
            self.output_routes.get_or_insert(routes);
        }
    }

    pub(super) fn output_routes(&self) -> SampleOutputRoutes {
        self.output_routes.clone().unwrap_or_default()
    }

    pub(super) fn set_mix(&mut self, mix: SampleMix) -> Result<(), String> {
        self.mix = SampleMix {
            click: sanitize_volume(mix.click, 0.8),
            track: sanitize_volume(mix.track, 0.8),
            guide: sanitize_volume(mix.guide, 0.8),
            pad: sanitize_volume(mix.pad, 0.35),
        };
        if let Some(runtime) = self.runtime.as_mut() {
            runtime.player.mix(self.mix.levels())?;
        }
        Ok(())
    }

    pub(super) fn set_pad(&mut self, index: usize) -> Result<(), String> {
        if index >= 12 {
            return Err("Unsupported pad preset".into());
        }
        if let Some(runtime) = self.runtime.as_ref() {
            runtime.player.select_pad(index)?;
        }
        self.selected_pad = index;
        Ok(())
    }

    fn control(&mut self, command: SamplerCommand) -> Result<(), String> {
        if let Some(runtime) = self.runtime.as_mut() {
            runtime.player.control(command)?;
        }
        Ok(())
    }

    pub(super) fn set_pad_brightness(&mut self, value: f32) -> Result<(), String> {
        if !value.is_finite() {
            return Err("Pad brightness must be finite".into());
        }
        let value = value.clamp(0., 1.);
        self.control(SamplerCommand::PadSetBrightness(value))?;
        self.pad_brightness = Some(value);
        Ok(())
    }

    pub(super) fn set_pad_attack(&mut self, value: f32) -> Result<(), String> {
        if !value.is_finite() {
            return Err("Pad attack must be finite".into());
        }
        let value = value.clamp(0., 10000.);
        self.control(SamplerCommand::PadSetAttackMs(value))?;
        self.pad_attack = Some(value);
        Ok(())
    }

    pub(super) fn set_pad_release(&mut self, value: f32) -> Result<(), String> {
        if !value.is_finite() {
            return Err("Pad release must be finite".into());
        }
        let value = value.clamp(0., 10000.);
        self.control(SamplerCommand::PadSetReleaseMs(value))?;
        self.pad_release = Some(value);
        Ok(())
    }

    pub(super) fn set_click_mode(&mut self, mode: &str) -> Result<(), String> {
        let mode = mode.parse().map_err(stringify)?;
        self.control(SamplerCommand::ClickSetMode(mode))?;
        self.click_mode = mode;
        Ok(())
    }

    pub(super) fn toggle(&mut self, channel: &str) -> Result<PlaybackSnapshot, String> {
        let runtime = self.runtime.as_mut().ok_or("Sampler is not initialized")?;
        runtime.player.toggle(
            channel,
            self.selected_track_key.as_deref().unwrap_or_default(),
        )?;
        Ok(self.snapshot())
    }

    pub(super) fn stop_track(&mut self) -> Result<PlaybackSnapshot, String> {
        if let Some(runtime) = self.runtime.as_mut() {
            runtime.player.stop_track()?;
        }
        Ok(self.snapshot())
    }

    pub(super) fn jump_to_section(&mut self, index: usize) -> Result<(), String> {
        self.player()?.jump(index)
    }

    pub(super) fn snapshot(&mut self) -> PlaybackSnapshot {
        self.runtime
            .as_mut()
            .map(|r| r.player.snapshot())
            .unwrap_or_default()
    }

    pub(super) fn is_ready(&self) -> bool {
        self.runtime.is_some()
    }
    pub(super) fn active_buffer_frames(&self) -> Option<u32> {
        self.runtime.as_ref()?.output.buffer_frames()
    }

    pub(super) fn finish_preparing(
        &mut self,
        mut runtime: SamplerRuntime,
        initial_routes: &SampleOutputRoutes,
    ) -> Result<(), String> {
        let routes = self.output_routes();
        if &routes != initial_routes {
            runtime.output.update(&routes)?;
        }
        let player = &mut runtime.player;
        player.control(SamplerCommand::ClickSetMode(self.click_mode))?;
        player.control(SamplerCommand::PadSetBrightness(
            self.pad_brightness.unwrap_or(1.),
        ))?;
        player.control(SamplerCommand::PadSetAttackMs(
            self.pad_attack.unwrap_or(5039.),
        ))?;
        player.control(SamplerCommand::PadSetReleaseMs(
            self.pad_release.unwrap_or(5039.),
        ))?;
        player.mix(self.mix.levels())?;
        player.select_pad(self.selected_pad)?;
        player.configure(self.song.clone())?;
        self.runtime = Some(runtime);
        Ok(())
    }
}

impl SampleMix {
    fn levels(self) -> [f32; 4] {
        [self.click, self.guide, self.track, self.pad]
    }
}

impl SamplerRuntime {
    pub(super) fn new(
        root: &Path,
        routes: &SampleOutputRoutes,
        buffer_frames: u32,
        window: WebviewWindow,
    ) -> Result<Self, String> {
        let [hard, soft] = CLICK_ASSETS.map(|(_, filename)| {
            Sample::load_from_wave(root.join("click").join(filename)).map_err(stringify)
        });
        let bank = CueBank::load_from_file(root.join("cue/cues.cuebank"), SAMPLE_RATE)
            .map_err(stringify)?;
        let mut player = Player::new(hard?, soft?, bank)?;
        for (index, (_, path)) in pad_configs(&root.join("pad")).enumerate() {
            player.register_pad(index, Sample::load_from_wave(path).map_err(stringify)?)?;
        }
        let output = Output::new(player.source(), routes, buffer_frames)?;
        let app = window.app_handle().clone();
        let observer = player.section_observer();
        std::thread::Builder::new()
            .name("sampler-section-events".into())
            .spawn(move || {
                let mut last = None;
                while let Some(section) = observer() {
                    if section != last {
                        if app.emit(SECTION_CHANGE_EVENT, section).is_err() {
                            break;
                        }
                        last = section;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(16));
                }
            })
            .map_err(stringify)?;
        Ok(Self { player, output })
    }
}

fn sanitize_volume(volume: f32, fallback: f32) -> f32 {
    if volume.is_finite() {
        volume.clamp(0.0, 1.0)
    } else {
        fallback
    }
}

fn stringify(error: impl std::fmt::Display) -> String {
    error.to_string()
}
