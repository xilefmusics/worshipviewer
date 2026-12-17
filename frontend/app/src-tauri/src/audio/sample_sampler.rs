use std::{collections::HashMap, path::Path};

use samplerlib::{
    cuebank::CueBank as EncodedCueBank,
    sample::Sample,
    sampler::{
        AudioOutputRoute as SamplerOutputRoute, ClickMode, DEFAULT_OUTPUT_BUFFER_FRAMES, Meter,
        MixerChannel, MusicalKey, NextBarChange, Sampler, SamplerController, SamplerEvent,
        TrackConfig, TrackPhase, TrackSection, TransportState,
    },
};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use tauri::{Emitter, Manager, WebviewWindow};

pub(super) const SECTION_CHANGE_EVENT: &str = "audio-sampler-section-changed";

use super::sample_assets::{CLICK_ASSETS, pad_configs};

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SongConfig {
    pub song_id: String,
    pub tempo: Option<u32>,
    pub time: Option<[u32; 2]>,
    pub key_level: Option<u8>,
    #[serde(default)]
    pub sections: Vec<SongSection>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SongSection {
    pub name: String,
    pub bars: u32,
}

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

    pub(super) fn load_track(&self, path: &Path) -> Result<(TrackConfig, Sample), String> {
        if self.sample_rate_hz == 0 {
            return Err("Invalid song track sample rate".into());
        }
        let sample = Sample::load_from_mp3(path).map_err(stringify)?;
        let offset_frames = (self.offset_samples as f64 * f64::from(sample.sample_rate())
            / f64::from(self.sample_rate_hz))
        .round();
        if !offset_frames.is_finite()
            || offset_frames < i64::MIN as f64
            || offset_frames >= -(i64::MIN as f64)
        {
            return Err("Song track offset is out of range".into());
        }
        let bpm = f64::from(self.tempo.clamp(20, 400));
        let track = TrackConfig::new(self.cache_key())
            .with_bpm(bpm)
            .with_key(MusicalKey::ALL[usize::from(self.track_key_level.min(11))])
            .with_offset(offset_frames as i64, self.first_section_offset_beats)
            .with_sections(self.sections.iter().map(|section| TrackSection {
                name: section.name.clone(),
                bars: section.bars,
            }));
        Ok((track, sample))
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
pub struct SampleOutputRoute {
    pub device_id: Option<String>,
    pub channel_start: u16,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct SampleOutputRoutes {
    pub click: SampleOutputRoute,
    pub pad: SampleOutputRoute,
    pub guide: SampleOutputRoute,
    pub track: SampleOutputRoute,
}

impl SampleOutputRoutes {
    fn sampler_routes(&self) -> [SamplerOutputRoute; 4] {
        [&self.click, &self.pad, &self.guide, &self.track].map(|route| SamplerOutputRoute {
            device_id: route.device_id.clone(),
            channel_start: route.channel_start,
        })
    }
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

#[derive(Clone, Copy, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlaybackSnapshot {
    click: bool,
    guide: bool,
    pad: bool,
    track: bool,
    track_section_index: Option<usize>,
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
    playback: PlaybackSnapshot,
    tracks: HashSet<String>,
    track_count_in_before_start: HashSet<String>,
    selected_track_key: Option<String>,
    active_track_key: Option<String>,
}

pub(super) struct SamplerRuntime {
    sampler: Sampler,
    buffer_frames: u32,
    controller: SamplerController,
    pads: Vec<String>,
    selected_pad: usize,
    guide_timeline_tracks: HashMap<String, String>,
    guide_timeline_config: Option<(String, Vec<TrackSection>, Meter)>,
    guide_timeline_track: Option<String>,
    guide_timeline_selected: bool,
    next_bar_change_id: u64,
}

impl SamplerManager {
    pub(super) fn set_song(&mut self, song: SongConfig) -> Result<(), String> {
        let changed_song = self.song.song_id != song.song_id;
        self.song = song;
        if let Some(runtime) = self.runtime.as_mut() {
            apply_song(runtime, &self.song)?;
            runtime.set_song_guide(&self.song)?;
            if changed_song && self.playback.guide {
                runtime.controller.count_in().map_err(stringify)?;
            }
            if self.playback.guide && !self.playback.track {
                runtime.select_guide_timeline()?;
            }
        }
        Ok(())
    }

    pub(super) fn has_song_track(&self, config: &SongTrackConfig) -> bool {
        self.tracks.contains(&config.cache_key())
    }

    pub(super) fn load_song_track(
        &mut self,
        config: SongTrackConfig,
        track: Option<(TrackConfig, Sample)>,
    ) -> Result<(), String> {
        let is_current_song = self.song.song_id == config.song_id;

        let track_key = config.cache_key();
        if !self.tracks.contains(&track_key) {
            let (track_config, sample) =
                track.ok_or_else(|| "Song track has not been downloaded".to_owned())?;
            self.runtime
                .as_ref()
                .expect("sampler initialized")
                .sampler
                .register_track(track_config, Some(sample))
                .map_err(stringify)?;
            self.tracks.insert(track_key.clone());
        }
        if config.section_count_in_before_start {
            self.track_count_in_before_start.insert(track_key.clone());
        } else {
            self.track_count_in_before_start.remove(&track_key);
        }

        if is_current_song {
            self.selected_track_key = Some(track_key.clone());
        }
        if is_current_song
            && config.auto_start_if_playing
            && self.playback.track
            && self.active_track_key.as_deref() != Some(&track_key)
        {
            let runtime = self.runtime.as_ref().expect("sampler initialized");
            if config.section_count_in_before_start {
                runtime.controller.count_in().map_err(stringify)?;
            }
            runtime
                .controller
                .play_track(track_key.clone())
                .map_err(stringify)?;
            self.active_track_key = Some(track_key);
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
        let track_key = request.track.cache_key();
        if !self.tracks.contains(&track_key) {
            return Err("Song track has not been loaded".into());
        }
        let bpm = f64::from(request.song.tempo.unwrap_or(120)).clamp(20.0, 400.0);
        let meter = if request.song.time == Some([6, 8]) {
            Meter::SixEight
        } else {
            Meter::FourFourEighths
        };
        let guide_count_in = (self.playback.guide && self.song.song_id != request.song.song_id)
            || request.track.section_count_in_before_start;
        let key = song_key(&request.song);
        let runtime = self
            .runtime
            .as_mut()
            .ok_or_else(|| "Sampler is not initialized".to_owned())?;
        runtime.set_song_guide(&request.song)?;
        runtime
            .controller
            .play_track_with_key_and_bpm(
                track_key.clone(),
                key,
                bpm,
                meter,
                request.audible,
                guide_count_in,
            )
            .map_err(stringify)?;

        self.song = request.song;
        self.selected_track_key = Some(track_key.clone());
        self.active_track_key = Some(track_key);
        self.playback.track = true;
        runtime.guide_timeline_selected = false;
        Ok(self.snapshot())
    }

    pub(super) fn set_output_routes(&mut self, routes: SampleOutputRoutes) -> Result<(), String> {
        if let Some(runtime) = self.runtime.as_ref() {
            runtime.update_output_routes(&self.output_routes(), &routes)?;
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
        if let Some(runtime) = self.runtime.as_ref() {
            apply_mix(&runtime.controller, self.mix)?;
        }
        Ok(())
    }

    pub(super) fn set_pad(&mut self, index: usize) -> Result<(), String> {
        if index >= 12 {
            return Err("Unsupported pad preset".into());
        }
        self.selected_pad = index;
        if let Some(runtime) = self.runtime.as_mut() {
            let pad = runtime
                .pads
                .get(index)
                .cloned()
                .ok_or_else(|| "Pad preset is unavailable".to_owned())?;
            runtime.selected_pad = index;
            runtime
                .controller
                .set_pad_and_key(pad, song_key(&self.song))
                .map_err(stringify)?;
        }
        Ok(())
    }

    pub(super) fn set_pad_brightness(&mut self, brightness: f32) -> Result<(), String> {
        if !brightness.is_finite() {
            return Err("Pad brightness must be finite".into());
        }
        let brightness = brightness.clamp(0.0, 1.0);
        if let Some(runtime) = self.runtime.as_ref() {
            runtime
                .controller
                .set_pad_brightness(brightness)
                .map_err(stringify)?;
        }
        self.pad_brightness = Some(brightness);
        Ok(())
    }

    pub(super) fn set_pad_attack(&mut self, milliseconds: f32) -> Result<(), String> {
        if !milliseconds.is_finite() {
            return Err("Pad attack must be finite".into());
        }
        let milliseconds = milliseconds.clamp(0.0, 10000.0);
        if let Some(runtime) = self.runtime.as_ref() {
            runtime
                .controller
                .set_pad_attack(milliseconds)
                .map_err(stringify)?;
        }
        self.pad_attack = Some(milliseconds);
        Ok(())
    }

    pub(super) fn set_pad_release(&mut self, milliseconds: f32) -> Result<(), String> {
        if !milliseconds.is_finite() {
            return Err("Pad release must be finite".into());
        }
        let milliseconds = milliseconds.clamp(0.0, 10000.0);
        if let Some(runtime) = self.runtime.as_ref() {
            runtime
                .controller
                .set_pad_release(milliseconds)
                .map_err(stringify)?;
        }
        self.pad_release = Some(milliseconds);
        Ok(())
    }

    pub(super) fn set_click_mode(&mut self, mode: &str) -> Result<(), String> {
        self.click_mode = match mode {
            "soft" => ClickMode::Soft,
            "hard" => ClickMode::Hard,
            "weighted" => ClickMode::Weighted,
            _ => return Err("Unsupported click mode".into()),
        };
        if let Some(runtime) = self.runtime.as_ref() {
            runtime
                .controller
                .set_click_mode(self.click_mode)
                .map_err(stringify)?;
        }
        Ok(())
    }

    pub(super) fn toggle(&mut self, channel: &str) -> Result<PlaybackSnapshot, String> {
        let runtime = self.runtime.as_mut().expect("sampler initialized");
        apply_song(runtime, &self.song)?;
        match channel {
            "click" => {
                self.playback.click = !self.playback.click;
                runtime
                    .controller
                    .set_muted(MixerChannel::Click, !self.playback.click)
                    .map_err(stringify)?;
                if self.playback.click {
                    runtime.controller.start().map_err(stringify)?;
                }
            }
            "guide" | "guide_section" => {
                self.playback.guide = !self.playback.guide;
                if self.playback.guide {
                    if !self.playback.track {
                        runtime.select_guide_timeline()?;
                    }
                    runtime.controller.start_guide().map_err(stringify)?;
                    if channel == "guide" {
                        runtime.controller.count_in().map_err(stringify)?;
                    }
                    runtime.controller.start().map_err(stringify)?;
                } else {
                    runtime.controller.stop_guide().map_err(stringify)?;
                    if !self.playback.track {
                        runtime.controller.set_track(None).map_err(stringify)?;
                        runtime.guide_timeline_selected = false;
                    }
                }
            }
            "pad" => {
                self.playback.pad = !self.playback.pad;
                let pad = runtime
                    .pads
                    .get(runtime.selected_pad)
                    .cloned()
                    .ok_or_else(|| "Pad preset is unavailable".to_owned())?;
                runtime
                    .controller
                    .set_pad_and_key(pad, song_key(&self.song))
                    .map_err(stringify)?;
                runtime
                    .controller
                    .set_muted(MixerChannel::Pad, !self.playback.pad)
                    .map_err(stringify)?;
                if self.playback.pad {
                    runtime.controller.start_pad().map_err(stringify)?;
                } else {
                    runtime.controller.stop_pad().map_err(stringify)?;
                }
            }
            "track" | "track_silent" => {
                let track_key = self
                    .selected_track_key
                    .as_ref()
                    .ok_or_else(|| "No song track is loaded".to_owned())?;
                if !self.tracks.contains(track_key) {
                    return Err("No song track is loaded".into());
                }
                if self.playback.track {
                    if self.playback.click || self.playback.guide {
                        runtime.controller.toggle_track().map_err(stringify)?;
                    } else {
                        runtime.controller.set_track(None).map_err(stringify)?;
                        runtime.controller.pause().map_err(stringify)?;
                    }
                    self.playback.track = false;
                    self.active_track_key = None;
                    runtime.guide_timeline_selected = false;
                    if self.playback.guide {
                        runtime.select_guide_timeline()?;
                    }
                } else {
                    runtime
                        .controller
                        .set_muted(MixerChannel::Track, channel == "track_silent")
                        .map_err(stringify)?;
                    if self.track_count_in_before_start.contains(track_key) {
                        runtime.controller.count_in().map_err(stringify)?;
                    }
                    runtime
                        .controller
                        .play_track(track_key.clone())
                        .map_err(stringify)?;
                    self.playback.track = true;
                    self.active_track_key = Some(track_key.clone());
                    runtime.guide_timeline_selected = false;
                }
            }
            _ => return Err("Unsupported sample audio channel".into()),
        }

        if !self.playback.click && !self.playback.guide && !self.playback.track {
            runtime.controller.pause().map_err(stringify)?;
        }
        Ok(self.snapshot())
    }

    pub(super) fn stop_track(&mut self) -> Result<PlaybackSnapshot, String> {
        if !self.playback.track {
            return Ok(self.playback);
        }
        if let Some(runtime) = self.runtime.as_mut() {
            runtime
                .controller
                .set_muted(MixerChannel::Track, true)
                .map_err(stringify)?;
            runtime.controller.set_track(None).map_err(stringify)?;
            runtime.guide_timeline_selected = false;
            if self.playback.guide {
                runtime.select_guide_timeline()?;
            } else if !self.playback.click {
                runtime.controller.pause().map_err(stringify)?;
            }
        }
        self.playback.track = false;
        self.playback.track_section_index = None;
        self.active_track_key = None;
        Ok(self.snapshot())
    }

    pub(super) fn jump_to_section(&self, index: usize) -> Result<(), String> {
        if !self.playback.track && !self.playback.guide {
            return Err("No song track or guide is playing".into());
        }
        let runtime = self
            .runtime
            .as_ref()
            .ok_or_else(|| "Sampler is not initialized".to_owned())?;
        runtime.controller.jump_to_section(index).map_err(stringify)
    }

    pub(super) fn snapshot(&mut self) -> PlaybackSnapshot {
        if let Some(runtime) = self.runtime.as_mut()
            && let Ok(status) = runtime.controller.playback_status()
        {
            if status
                .track
                .is_some_and(|track| track.phase == TrackPhase::Finished)
            {
                if self.playback.guide {
                    let _ = runtime.select_guide_timeline();
                }
                if !self.playback.click && !self.playback.guide {
                    let _ = runtime.controller.pause();
                }
                self.playback.track = false;
                self.active_track_key = None;
            }
            self.playback.track_section_index = status
                .track
                .filter(|track| track.phase == TrackPhase::Section)
                .and_then(|track| track.section)
                .map(|section| section.index);
        } else {
            self.playback.track_section_index = None;
        }
        self.playback
    }

    pub(super) fn is_ready(&self) -> bool {
        self.runtime.is_some()
    }

    pub(super) fn active_buffer_frames(&self) -> Option<u32> {
        self.runtime.as_ref().map(|runtime| runtime.buffer_frames)
    }

    pub(super) fn finish_preparing(
        &mut self,
        mut runtime: SamplerRuntime,
        initial_routes: &SampleOutputRoutes,
    ) -> Result<(), String> {
        let routes = self.output_routes();
        runtime.update_output_routes(initial_routes, &routes)?;
        runtime
            .controller
            .set_click_mode(self.click_mode)
            .map_err(stringify)?;
        runtime
            .controller
            .set_pad_brightness(self.pad_brightness.unwrap_or(1.0))
            .map_err(stringify)?;
        runtime
            .controller
            .set_pad_attack(self.pad_attack.unwrap_or(5039.0))
            .map_err(stringify)?;
        runtime
            .controller
            .set_pad_release(self.pad_release.unwrap_or(5039.0))
            .map_err(stringify)?;
        apply_mix(&runtime.controller, self.mix)?;
        runtime.selected_pad = self.selected_pad;
        apply_song(&mut runtime, &self.song)?;
        runtime.set_song_guide(&self.song)?;
        self.runtime = Some(runtime);
        Ok(())
    }
}

impl SamplerRuntime {
    pub(super) fn new(
        root: &Path,
        routes: &SampleOutputRoutes,
        buffer_frames: u32,
        window: WebviewWindow,
    ) -> Result<Self, String> {
        let click_dir = root.join("click");
        let pad_dir = root.join("pad");
        let load_wave = |directory: &Path, (_, filename): (&str, &str)| {
            Sample::load_from_wave(directory.join(filename)).map_err(stringify)
        };
        let mut cue_bank = EncodedCueBank::load_from_file(root.join("cue/cues.cuebank"), 48_000)
            .map_err(stringify)?;
        if !cue_bank.contains("slowly-build") {
            let swell = cue_bank
                .get("swell")
                .cloned()
                .ok_or_else(|| "Cue bank is missing the `swell` cue".to_owned())?;
            cue_bank.insert("slowly-build", swell).map_err(stringify)?;
        }
        let open_sampler = |frames| {
            Sampler::new_with_audio_output_routes_and_buffer_frames(routes.sampler_routes(), frames)
        };
        let (mut sampler, buffer_frames) = match open_sampler(buffer_frames) {
            Ok(sampler) => (sampler, buffer_frames),
            Err(error)
                if buffer_frames != DEFAULT_OUTPUT_BUFFER_FRAMES
                    && error.downcast_ref::<cpal::Error>().is_some_and(|error| {
                        matches!(
                            error.kind(),
                            cpal::ErrorKind::UnsupportedConfig
                                | cpal::ErrorKind::InvalidInput
                                | cpal::ErrorKind::BackendError
                        )
                    }) =>
            {
                let fallback = DEFAULT_OUTPUT_BUFFER_FRAMES;
                let sampler = open_sampler(fallback).map_err(|fallback_error| {
                    format!("{error}. The {fallback}-frame fallback also failed: {fallback_error}")
                })?;
                (sampler, fallback)
            }
            Err(error) => return Err(stringify(error)),
        };
        let events = sampler
            .listen()
            .ok_or_else(|| "sampler event receiver is unavailable".to_owned())?;
        let app = window.app_handle().clone();
        std::thread::Builder::new()
            .name("sampler-section-events".into())
            .spawn(move || {
                for event in events {
                    if let SamplerEvent::SectionChanged { section } = event
                        && app
                            .emit(SECTION_CHANGE_EVENT, section.map(|(_, index)| index))
                            .is_err()
                    {
                        break;
                    }
                }
            })
            .map_err(|error| format!("Could not start sampler event loop: {error}"))?;
        sampler
            .register_click_hard(load_wave(&click_dir, CLICK_ASSETS[0])?)
            .map_err(stringify)?;
        sampler
            .register_click_soft(load_wave(&click_dir, CLICK_ASSETS[1])?)
            .map_err(stringify)?;
        sampler.register_cue_bank(cue_bank).map_err(stringify)?;

        let pads = pad_configs(&pad_dir)
            .map(|(config, path)| {
                let id = config.id.clone();
                let sample = Sample::load_from_wave(path).map_err(stringify)?;
                sampler.register_pad(config, sample).map_err(stringify)?;
                Ok(id)
            })
            .collect::<Result<Vec<_>, String>>()?;
        let controller = sampler.get_controller();
        controller
            .set_muted(MixerChannel::Click, true)
            .map_err(stringify)?;
        controller
            .set_muted(MixerChannel::Track, true)
            .map_err(stringify)?;
        controller
            .set_muted(MixerChannel::Pad, true)
            .map_err(stringify)?;
        controller.stop_guide().map_err(stringify)?;

        Ok(Self {
            sampler,
            buffer_frames,
            controller,
            pads,
            selected_pad: 0,
            guide_timeline_tracks: HashMap::new(),
            guide_timeline_config: None,
            guide_timeline_track: None,
            guide_timeline_selected: false,
            next_bar_change_id: 1,
        })
    }

    fn set_song_guide(&mut self, song: &SongConfig) -> Result<(), String> {
        let sections_json = serde_json::to_string(&song.sections).map_err(stringify)?;
        let guide_timeline_config = if song.sections.is_empty() {
            None
        } else {
            let meter = song_meter(song.time);
            Some((
                format!("{}:{}:{sections_json}", song.song_id, meter_name(meter)),
                song.sections
                    .iter()
                    .map(|section| TrackSection {
                        name: section.name.clone(),
                        bars: section.bars,
                    })
                    .collect(),
                meter,
            ))
        };
        if self.guide_timeline_config.as_ref().map(|(key, _, _)| key)
            != guide_timeline_config.as_ref().map(|(key, _, _)| key)
        {
            self.guide_timeline_selected = false;
        }
        self.guide_timeline_config = guide_timeline_config;
        self.guide_timeline_track = self
            .guide_timeline_config
            .as_ref()
            .and_then(|(key, _, _)| self.guide_timeline_tracks.get(key).cloned());
        Ok(())
    }

    fn select_guide_timeline(&mut self) -> Result<(), String> {
        // Let TrackPlayer supply the same section and count-in status used by a real track.
        if self.guide_timeline_track.is_none()
            && let Some((key, sections, meter)) = self.guide_timeline_config.clone()
        {
            let config = samplerlib_guide_timeline::guide_timeline_config(&key, &sections, meter)
                .map_err(stringify)?;
            let track_id = config.id.clone();
            self.sampler
                .register_track(config, None)
                .map_err(stringify)?;
            self.guide_timeline_tracks.insert(key, track_id.clone());
            self.guide_timeline_track = Some(track_id);
        }
        self.controller
            .set_muted(MixerChannel::Track, true)
            .map_err(stringify)?;
        if !self.guide_timeline_selected {
            self.controller
                .set_track(self.guide_timeline_track.clone())
                .map_err(stringify)?;
            self.guide_timeline_selected = self.guide_timeline_track.is_some();
        }
        Ok(())
    }

    fn update_output_routes(
        &self,
        previous: &SampleOutputRoutes,
        routes: &SampleOutputRoutes,
    ) -> Result<(), String> {
        let previous = [
            &previous.click,
            &previous.pad,
            &previous.guide,
            &previous.track,
        ];
        let next = [&routes.click, &routes.pad, &routes.guide, &routes.track];
        for (index, (previous, route)) in previous.into_iter().zip(next).enumerate() {
            if previous != route {
                self.sampler
                    .set_audio_output_route(
                        index,
                        SamplerOutputRoute {
                            device_id: route.device_id.clone(),
                            channel_start: route.channel_start,
                        },
                    )
                    .map_err(stringify)?;
            }
        }
        Ok(())
    }
}

fn apply_song(runtime: &mut SamplerRuntime, song: &SongConfig) -> Result<(), String> {
    let bpm = f64::from(song.tempo.unwrap_or(120)).clamp(20.0, 400.0);
    let meter = if song.time == Some([6, 8]) {
        Meter::SixEight
    } else {
        Meter::FourFourEighths
    };
    if runtime.controller.transport_state().map_err(stringify)? == TransportState::Playing {
        let id = runtime.next_bar_change_id;
        runtime.next_bar_change_id = runtime.next_bar_change_id.wrapping_add(1);
        runtime
            .controller
            .apply_changes(NextBarChange {
                id,
                bpm: Some(bpm),
                meter: Some(meter),
                ..NextBarChange::default()
            })
            .map_err(stringify)?;
    } else {
        runtime.controller.set_bpm(bpm).map_err(stringify)?;
        runtime.controller.set_meter(meter).map_err(stringify)?;
    }
    let pad = runtime
        .pads
        .get(runtime.selected_pad)
        .cloned()
        .ok_or_else(|| "Pad preset is unavailable".to_owned())?;
    runtime
        .controller
        .set_pad_and_key(pad, song_key(song))
        .map_err(stringify)
}

fn song_meter(time: Option<[u32; 2]>) -> Meter {
    if time == Some([6, 8]) {
        Meter::SixEight
    } else {
        Meter::FourFourEighths
    }
}

fn meter_name(meter: Meter) -> &'static str {
    if meter == Meter::SixEight {
        "6/8"
    } else {
        "4/4"
    }
}

fn song_key(song: &SongConfig) -> MusicalKey {
    MusicalKey::ALL[usize::from(song.key_level.unwrap_or(0).min(11))]
}

fn apply_mix(controller: &SamplerController, mix: SampleMix) -> Result<(), String> {
    controller.set_click_volume(mix.click).map_err(stringify)?;
    controller.set_guide_volume(mix.guide).map_err(stringify)?;
    controller.set_track_volume(mix.track).map_err(stringify)?;
    controller.set_pad_volume(mix.pad).map_err(stringify)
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
