use std::{collections::HashMap, path::Path};

use samplerlib::{
    cuebank::CueBank as EncodedCueBank,
    sample::{Sample, SamplePack},
    sampler::{
        AudioOutputRoute as SamplerOutputRoute, DEFAULT_OUTPUT_BUFFER_FRAMES, Meter, MixerChannel,
        Mode, MusicalKey, PadId, Sampler, SamplerController, TrackBank, TrackConfig, TrackId,
        TrackPhase, TrackSection, TransportState,
    },
};
use serde::{Deserialize, Serialize};

use super::sample_assets::{CLICK_ASSETS, pad_configs};

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SongConfig {
    pub song_id: String,
    pub tempo: Option<u32>,
    pub time: Option<[u32; 2]>,
    pub key_level: Option<u8>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SongTrackSection {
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
    pub sections: Vec<SongTrackSection>,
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

    pub(super) fn load_bank(&self, path: &Path) -> Result<TrackBank, String> {
        let bpm = f64::from(self.tempo.clamp(20, 400));
        let track = TrackConfig {
            id: self.cache_key(),
            path: path.to_path_buf(),
            bpm,
            key: MusicalKey::ALL[usize::from(self.track_key_level.min(11))],
            offset: self.offset_samples,
            offset_beats: self.first_section_offset_beats,
            sections: self
                .sections
                .iter()
                .map(|section| TrackSection {
                    name: section.name.clone(),
                    bars: section.bars,
                })
                .collect(),
        };
        let bank = TrackBank::load([track]).map_err(stringify)?;
        Ok(if self.section_count_in_before_start {
            bank.with_generated_track_count_in()
        } else {
            bank
        })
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
    click_mode: Mode,
    pad_brightness: Option<f32>,
    selected_pad: usize,
    playback: PlaybackSnapshot,
    tracks: HashMap<String, TrackId>,
    selected_track_key: Option<String>,
    active_track_key: Option<String>,
}

pub(super) struct SamplerRuntime {
    sampler: Sampler,
    buffer_frames: u32,
    controller: SamplerController,
    pads: Vec<PadId>,
    selected_pad: usize,
}

impl SamplerManager {
    pub(super) fn set_song(&mut self, song: SongConfig) -> Result<(), String> {
        let changed_song = self.song.song_id != song.song_id;
        self.song = song;
        if let Some(runtime) = self.runtime.as_mut() {
            apply_song(runtime, &self.song)?;
            if changed_song && self.playback.guide {
                runtime.controller.count_in_next_bar().map_err(stringify)?;
            }
        }
        Ok(())
    }

    pub(super) fn has_song_track(&self, config: &SongTrackConfig) -> bool {
        self.tracks.contains_key(&config.cache_key())
    }

    pub(super) fn load_song_track(
        &mut self,
        config: SongTrackConfig,
        bank: Option<TrackBank>,
    ) -> Result<(), String> {
        let is_current_song = self.song.song_id == config.song_id;

        let track_key = config.cache_key();
        let track_id = if let Some(track_id) = self.tracks.get(&track_key).copied() {
            track_id
        } else {
            let bank = bank.ok_or_else(|| "Song track has not been downloaded".to_owned())?;
            let track_id = self
                .runtime
                .as_ref()
                .expect("sampler initialized")
                .sampler
                .load_track_bank(bank)
                .map_err(stringify)?
                .into_iter()
                .next()
                .ok_or_else(|| "Sampler did not load the song track".to_owned())?;
            self.tracks.insert(track_key.clone(), track_id);
            track_id
        };

        if is_current_song {
            self.selected_track_key = Some(track_key.clone());
        }
        if is_current_song
            && config.auto_start_if_playing
            && self.playback.track
            && self.active_track_key.as_deref() != Some(&track_key)
        {
            self.runtime
                .as_ref()
                .expect("sampler initialized")
                .controller
                .play_track(track_id)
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
        let track_id = self
            .tracks
            .get(&track_key)
            .copied()
            .ok_or_else(|| "Song track has not been loaded".to_owned())?;
        let bpm = f64::from(request.song.tempo.unwrap_or(120)).clamp(20.0, 400.0);
        let meter = if request.song.time == Some([6, 8]) {
            Meter::SixEight
        } else {
            Meter::FourFourEighths
        };
        let guide_count_in = self.playback.guide && self.song.song_id != request.song.song_id;
        let key = song_key(&request.song);
        let runtime = self
            .runtime
            .as_ref()
            .ok_or_else(|| "Sampler is not initialized".to_owned())?;
        runtime
            .controller
            .play_track_with_key_and_bpm(track_id, key, bpm, meter, request.audible, guide_count_in)
            .map_err(stringify)?;

        self.song = request.song;
        self.selected_track_key = Some(track_key.clone());
        self.active_track_key = Some(track_key);
        self.playback.track = true;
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
            let pad = *runtime
                .pads
                .get(index)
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

    pub(super) fn set_click_mode(&mut self, mode: &str) -> Result<(), String> {
        self.click_mode = match mode {
            "soft" => Mode::Soft,
            "hard" => Mode::Hard,
            "weighted" => Mode::Weighted,
            _ => return Err("Unsupported click mode".into()),
        };
        if let Some(runtime) = self.runtime.as_ref() {
            runtime
                .controller
                .set_mode(self.click_mode)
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
                    runtime.controller.start_guide().map_err(stringify)?;
                    if channel == "guide" {
                        runtime.controller.count_in_next_bar().map_err(stringify)?;
                        runtime.controller.start().map_err(stringify)?;
                    }
                } else {
                    runtime.controller.stop_guide().map_err(stringify)?;
                }
            }
            "pad" => {
                self.playback.pad = !self.playback.pad;
                let pad = *runtime
                    .pads
                    .get(runtime.selected_pad)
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
                let track_id = self
                    .tracks
                    .get(track_key)
                    .copied()
                    .ok_or_else(|| "No song track is loaded".to_owned())?;
                if self.playback.track {
                    if self.playback.click || self.playback.guide {
                        runtime.controller.toggle_track().map_err(stringify)?;
                    } else {
                        runtime.controller.set_track(None).map_err(stringify)?;
                        runtime.controller.pause().map_err(stringify)?;
                    }
                    self.playback.track = false;
                    self.active_track_key = None;
                } else {
                    runtime
                        .controller
                        .set_muted(MixerChannel::Track, channel == "track_silent")
                        .map_err(stringify)?;
                    runtime.controller.play_track(track_id).map_err(stringify)?;
                    self.playback.track = true;
                    self.active_track_key = Some(track_key.clone());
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
        if let Some(runtime) = self.runtime.as_ref() {
            runtime
                .controller
                .set_muted(MixerChannel::Track, true)
                .map_err(stringify)?;
            runtime.controller.set_track(None).map_err(stringify)?;
            if !self.playback.click && !self.playback.guide {
                runtime.controller.pause().map_err(stringify)?;
            }
        }
        self.playback.track = false;
        self.playback.track_section_index = None;
        self.active_track_key = None;
        Ok(self.snapshot())
    }

    pub(super) fn jump_to_section(&self, index: usize) -> Result<(), String> {
        if !self.playback.track {
            return Err("No song track is playing".into());
        }
        let runtime = self
            .runtime
            .as_ref()
            .ok_or_else(|| "Sampler is not initialized".to_owned())?;
        runtime.controller.jump_next(index).map_err(stringify)
    }

    pub(super) fn snapshot(&mut self) -> PlaybackSnapshot {
        if let Some(runtime) = self.runtime.as_ref()
            && let Ok(status) = runtime.controller.playback_status()
        {
            if status
                .track
                .is_some_and(|track| track.phase == TrackPhase::Finished)
            {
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
            .set_mode(self.click_mode)
            .map_err(stringify)?;
        runtime
            .controller
            .set_pad_brightness(self.pad_brightness.unwrap_or(1.0))
            .map_err(stringify)?;
        apply_mix(&runtime.controller, self.mix)?;
        runtime.selected_pad = self.selected_pad;
        apply_song(&runtime, &self.song)?;
        self.runtime = Some(runtime);
        Ok(())
    }
}

impl SamplerRuntime {
    pub(super) fn new(
        root: &Path,
        routes: &SampleOutputRoutes,
        buffer_frames: u32,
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
        let sample_pack = SamplePack {
            click_hard: load_wave(&click_dir, CLICK_ASSETS[0])?,
            click_soft: load_wave(&click_dir, CLICK_ASSETS[1])?,
            guide_count_one: cue_sample(&cue_bank, "one")?,
            guide_count_two: cue_sample(&cue_bank, "two")?,
            guide_count_three: cue_sample(&cue_bank, "three")?,
            guide_count_four: cue_sample(&cue_bank, "four")?,
        };
        let open_sampler = |frames| {
            Sampler::new_with_audio_output_routes_and_buffer_frames(routes.sampler_routes(), frames)
        };
        let (sampler, buffer_frames) = match open_sampler(buffer_frames) {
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
        sampler.set_sample_pack(sample_pack).map_err(stringify)?;
        sampler.register_cue_bank(cue_bank).map_err(stringify)?;

        let pads = sampler
            .load_pads(pad_configs(&pad_dir))
            .map_err(stringify)?;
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
        })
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

fn cue_sample(bank: &EncodedCueBank, id: &str) -> Result<Sample, String> {
    let cue = bank
        .get(id)
        .ok_or_else(|| format!("Cue bank is missing the `{id}` count sample"))?;
    let mut stereo = Vec::new();
    stereo
        .try_reserve_exact(cue.samples.len().saturating_mul(2))
        .map_err(|_| "Could not allocate count sample".to_owned())?;
    for &sample in cue.samples.iter() {
        stereo.extend_from_slice(&[sample, sample]);
    }
    Sample::from_samples(stereo).map_err(stringify)
}

fn apply_song(runtime: &SamplerRuntime, song: &SongConfig) -> Result<(), String> {
    let bpm = f64::from(song.tempo.unwrap_or(120)).clamp(20.0, 400.0);
    let meter = if song.time == Some([6, 8]) {
        Meter::SixEight
    } else {
        Meter::FourFourEighths
    };
    if runtime.controller.transport_state().map_err(stringify)? == TransportState::Playing {
        runtime
            .controller
            .set_bpm_next_bar(bpm)
            .map_err(stringify)?;
        runtime
            .controller
            .set_meter_next_bar(meter)
            .map_err(stringify)?;
    } else {
        runtime.controller.set_bpm(bpm).map_err(stringify)?;
        runtime.controller.set_meter(meter).map_err(stringify)?;
    }
    let pad = *runtime
        .pads
        .get(runtime.selected_pad)
        .ok_or_else(|| "Pad preset is unavailable".to_owned())?;
    runtime
        .controller
        .set_pad_and_key(pad, song_key(song))
        .map_err(stringify)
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
