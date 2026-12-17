use samplerlib::sampler::{
    ClickMode, LoopCrossfade, Meter, MixerChannel, MusicalKey, PadConfig, Sampler,
    SamplerController, SamplerEvent, TrackConfig, TrackId, TrackPhase, TrackSection,
};
use samplerlib::{cuebank::CueBank, sample::Sample};
use std::{
    collections::{HashMap, HashSet},
    sync::mpsc::Receiver,
};
use wasm_bindgen::prelude::*;

const SAMPLE_RATE: u32 = 48_000;
const PAD_COUNT: usize = 12;

fn meter_name(meter: Meter) -> &'static str {
    match meter {
        Meter::SixEight => "6/8",
        Meter::FourFourEighths => "4/4",
    }
}

#[derive(Clone, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct BrowserTrackSection {
    name: String,
    bars: u32,
}

#[wasm_bindgen]
pub struct BrowserSampler {
    sampler: Sampler,
    controller: SamplerController,
    events: Receiver<SamplerEvent>,
    pads: Vec<Option<String>>,
    selected_pad: usize,
    tracks: HashMap<String, TrackId>,
    track_count_in_before_start: HashSet<String>,
    guide_timeline_tracks: HashMap<String, String>,
    guide_timeline_config: Option<(String, Vec<TrackSection>, Meter)>,
    guide_timeline_track: Option<String>,
    guide_timeline_selected: bool,
    pad_active: bool,
    track_active: bool,
    active_track_id: Option<TrackId>,
    track_section_index: Option<usize>,
    song_id: String,
}

#[wasm_bindgen]
impl BrowserSampler {
    #[wasm_bindgen(constructor)]
    pub fn new(
        warm_pad_mp3: &[u8],
        click_hard_wav: &[u8],
        click_soft_wav: &[u8],
        cue_bank_bytes: &[u8],
    ) -> Result<BrowserSampler, JsValue> {
        let mut cue_bank = CueBank::load(cue_bank_bytes, SAMPLE_RATE).map_err(js_error)?;
        if !cue_bank.contains("slowly-build") {
            let swell = cue_bank
                .get("swell")
                .cloned()
                .ok_or_else(|| JsValue::from_str("Cue bank is missing the `swell` cue"))?;
            cue_bank.insert("slowly-build", swell).map_err(js_error)?;
        }
        let mut sampler = Sampler::new_with_output_buffer_frames(2_048).map_err(js_error)?;
        let events = sampler
            .listen()
            .ok_or_else(|| JsValue::from_str("sampler event receiver is unavailable"))?;
        sampler
            .register_click_hard(Sample::from_wave_bytes(click_hard_wav).map_err(js_error)?)
            .map_err(js_error)?;
        sampler
            .register_click_soft(Sample::from_wave_bytes(click_soft_wav).map_err(js_error)?)
            .map_err(js_error)?;
        sampler.register_cue_bank(cue_bank).map_err(js_error)?;
        let pad_sample = Sample::from_mp3_bytes(warm_pad_mp3).map_err(js_error)?;
        let warm_pad_config = browser_pad_config(0, pad_sample.sample_rate())?;
        let warm_pad = warm_pad_config.id.clone();
        sampler
            .register_pad(warm_pad_config, pad_sample)
            .map_err(js_error)?;
        let controller = sampler.get_controller();
        controller
            .set_muted(MixerChannel::Click, true)
            .map_err(js_error)?;
        controller
            .set_muted(MixerChannel::Track, true)
            .map_err(js_error)?;
        controller
            .set_muted(MixerChannel::Pad, true)
            .map_err(js_error)?;
        controller.stop_guide().map_err(js_error)?;

        Ok(Self {
            sampler,
            controller,
            events,
            pads: std::iter::once(Some(warm_pad))
                .chain(std::iter::repeat_n(None, PAD_COUNT - 1))
                .collect(),
            selected_pad: 0,
            tracks: HashMap::new(),
            track_count_in_before_start: HashSet::new(),
            guide_timeline_tracks: HashMap::new(),
            guide_timeline_config: None,
            guide_timeline_track: None,
            guide_timeline_selected: false,
            pad_active: false,
            track_active: false,
            active_track_id: None,
            track_section_index: None,
            song_id: String::new(),
        })
    }

    pub fn configure(
        &mut self,
        bpm: f64,
        numerator: u8,
        denominator: u8,
        key_level: u8,
        song_id: String,
        sections_json: &str,
    ) -> Result<(), JsValue> {
        self.song_id = song_id.clone();
        self.set_song_guide(&song_id, sections_json, numerator, denominator)?;
        if self.controller.guide_enabled().map_err(js_error)? && !self.track_active {
            self.select_guide_timeline()?;
        }
        self.controller.set_bpm(bpm).map_err(js_error)?;
        self.controller
            .set_meter(if numerator == 6 && denominator == 8 {
                Meter::SixEight
            } else {
                Meter::FourFourEighths
            })
            .map_err(js_error)?;
        self.controller
            .set_key(musical_key(key_level))
            .map_err(js_error)?;
        if let Some(pad) = self.pads[self.selected_pad].clone() {
            self.controller
                .set_pad_and_key(pad, musical_key(key_level))
                .map_err(js_error)?;
        }
        Ok(())
    }

    #[wasm_bindgen(js_name = registerPad)]
    pub fn register_pad(&mut self, index: usize, mp3_bytes: &[u8]) -> Result<(), JsValue> {
        if index >= PAD_COUNT {
            return Err(JsValue::from_str("Unsupported pad preset"));
        }
        if self.pads[index].is_some() {
            return Ok(());
        }
        let sample = Sample::from_mp3_bytes(mp3_bytes).map_err(js_error)?;
        let config = browser_pad_config(index, sample.sample_rate())?;
        let pad = config.id.clone();
        self.sampler
            .register_pad(config, sample)
            .map_err(js_error)?;
        self.pads[index] = Some(pad);
        Ok(())
    }

    #[wasm_bindgen(js_name = setPad)]
    pub fn set_pad(&mut self, index: usize, key_level: u8) -> Result<(), JsValue> {
        let pad = self
            .pads
            .get(index)
            .cloned()
            .flatten()
            .ok_or_else(|| JsValue::from_str("Pad preset has not been loaded"))?;
        self.selected_pad = index;
        self.controller
            .set_pad_and_key(pad, musical_key(key_level))
            .map_err(js_error)
    }

    #[wasm_bindgen(js_name = setPadBrightness)]
    pub fn set_pad_brightness(&self, brightness: f32) -> Result<(), JsValue> {
        self.controller
            .set_pad_brightness(brightness)
            .map_err(js_error)
    }

    #[wasm_bindgen(js_name = setPadAttack)]
    pub fn set_pad_attack(&self, milliseconds: f32) -> Result<(), JsValue> {
        self.controller
            .set_pad_attack(milliseconds)
            .map_err(js_error)
    }

    #[wasm_bindgen(js_name = setPadRelease)]
    pub fn set_pad_release(&self, milliseconds: f32) -> Result<(), JsValue> {
        self.controller
            .set_pad_release(milliseconds)
            .map_err(js_error)
    }

    #[wasm_bindgen(js_name = setClickMode)]
    pub fn set_click_mode(&self, mode: &str) -> Result<(), JsValue> {
        let mode = match mode {
            "soft" => ClickMode::Soft,
            "hard" => ClickMode::Hard,
            "weighted" => ClickMode::Weighted,
            _ => return Err(JsValue::from_str("Unsupported click mode")),
        };
        self.controller.set_click_mode(mode).map_err(js_error)
    }

    #[wasm_bindgen(js_name = setMix)]
    pub fn set_mix(&self, click: f32, guide: f32, pad: f32, track: f32) -> Result<(), JsValue> {
        self.controller.set_click_volume(click).map_err(js_error)?;
        self.controller.set_guide_volume(guide).map_err(js_error)?;
        self.controller.set_pad_volume(pad).map_err(js_error)?;
        self.controller.set_track_volume(track).map_err(js_error)
    }

    #[allow(clippy::too_many_arguments)]
    #[wasm_bindgen(js_name = registerTrack)]
    pub fn register_track(
        &mut self,
        id: String,
        mp3_bytes: &[u8],
        bpm: f64,
        source_key_level: u8,
        offset_samples: f64,
        first_section_offset_beats: f64,
        source_sample_rate: u32,
        sections_json: &str,
        section_count_in_before_start: bool,
    ) -> Result<(), JsValue> {
        if self.tracks.contains_key(&id) {
            return Ok(());
        }
        if source_sample_rate == 0
            || !offset_samples.is_finite()
            || offset_samples < i64::MIN as f64
            || offset_samples >= -(i64::MIN as f64)
            || !first_section_offset_beats.is_finite()
            || first_section_offset_beats < i64::MIN as f64
            || first_section_offset_beats >= -(i64::MIN as f64)
        {
            return Err(JsValue::from_str(
                "Song track sample rate or offset is invalid",
            ));
        }
        let offset_samples = offset_samples as i64;
        let first_section_offset_beats = first_section_offset_beats as i64;

        let sample = Sample::from_mp3_bytes(mp3_bytes).map_err(js_error)?;
        let offset = (offset_samples as f64 * f64::from(SAMPLE_RATE)
            / f64::from(source_sample_rate))
        .round();
        if !offset.is_finite() || offset < i64::MIN as f64 || offset >= -(i64::MIN as f64) {
            return Err(JsValue::from_str("Song track offset is out of range"));
        }
        let config = TrackConfig::new(id.clone())
            .with_bpm(bpm)
            .with_key(musical_key(source_key_level))
            .with_offset(offset as i64, first_section_offset_beats)
            .with_sections(
                serde_json::from_str::<Vec<BrowserTrackSection>>(sections_json)
                    .map_err(js_error)?
                    .into_iter()
                    .map(|section| TrackSection {
                        name: section.name,
                        bars: section.bars,
                    }),
            );
        self.sampler
            .register_track(config, Some(sample))
            .map_err(js_error)?;
        let track_index = self
            .sampler
            .list_tracks()
            .map_err(js_error)?
            .iter()
            .position(|track| track.id == id)
            .ok_or_else(|| JsValue::from_str("Sampler did not register the song track"))?;
        let track_id = TrackId(
            u32::try_from(track_index).map_err(|_| JsValue::from_str("Too many song tracks"))?,
        );
        self.tracks.insert(id.clone(), track_id);
        if section_count_in_before_start {
            self.track_count_in_before_start.insert(id);
        }
        Ok(())
    }

    pub fn toggle(&mut self, channel: &str, track_id: &str) -> Result<String, JsValue> {
        match channel {
            "click" => self.toggle_click()?,
            "guide" => self.toggle_guide(true)?,
            "guide_section" => self.toggle_guide(false)?,
            "pad" => self.toggle_pad()?,
            "linked" => {
                if self.track_is_playing()? && self.controller.guide_enabled().map_err(js_error)? {
                    self.controller.stop_guide().map_err(js_error)?;
                    return self.stop_track();
                }
                // Enable the guide on the real track before the first downbeat. Selecting
                // a guide-only timeline here would replace the MP3 and its section offsets.
                let id = self
                    .tracks
                    .get(track_id)
                    .copied()
                    .ok_or_else(|| JsValue::from_str("Song track is not registered"))?;
                self.select_track(Some(track_id.to_owned()))?;
                self.controller.start_guide().map_err(js_error)?;
                self.controller
                    .set_muted(MixerChannel::Track, false)
                    .map_err(js_error)?;
                self.controller.start().map_err(js_error)?;
                self.track_active = true;
                self.active_track_id = Some(id);
                self.track_section_index = None;
                self.guide_timeline_selected = false;
            }
            "track" => self.toggle_track(track_id, true)?,
            "track_silent" => self.toggle_track(track_id, false)?,
            _ => return Err(JsValue::from_str("Unsupported sampler channel")),
        }
        self.state_json()
    }

    #[wasm_bindgen(js_name = jumpToSection)]
    pub fn jump_to_section(&self, index: usize) -> Result<(), JsValue> {
        self.controller.jump_to_section(index).map_err(js_error)
    }

    #[wasm_bindgen(js_name = stopTrack)]
    pub fn stop_track(&mut self) -> Result<String, JsValue> {
        if !self.track_is_playing()? {
            return self.state_json();
        }
        self.controller
            .set_muted(MixerChannel::Track, true)
            .map_err(js_error)?;
        self.select_track(None)?;
        if !self.any_transport_channel_except_track()? {
            self.controller.pause().map_err(js_error)?;
        }
        self.track_section_index = None;
        self.track_active = false;
        self.active_track_id = None;
        self.guide_timeline_selected = false;
        if self.controller.guide_enabled().map_err(js_error)? {
            self.select_guide_timeline()?;
        }
        self.state_json()
    }

    #[wasm_bindgen(js_name = playTrackWithKeyAndBpm)]
    pub fn play_track_with_key_and_bpm(
        &mut self,
        track_key: &str,
        bpm: f64,
        numerator: u8,
        denominator: u8,
        key_level: u8,
        audible: bool,
        song_id: String,
        sections_json: &str,
    ) -> Result<String, JsValue> {
        self.set_song_guide(&song_id, sections_json, numerator, denominator)?;
        let track_id = self
            .tracks
            .get(track_key)
            .copied()
            .ok_or_else(|| JsValue::from_str("Song track has not been loaded"))?;
        self.controller
            .play_track_with_key_and_bpm(
                track_key.to_owned(),
                musical_key(key_level),
                bpm,
                if numerator == 6 && denominator == 8 {
                    Meter::SixEight
                } else {
                    Meter::FourFourEighths
                },
                audible,
                (self.song_id != song_id && self.controller.guide_enabled().map_err(js_error)?)
                    || self.track_count_in_before_start.contains(track_key),
            )
            .map_err(js_error)?;
        self.song_id = song_id;
        self.track_active = true;
        self.active_track_id = Some(track_id);
        self.track_section_index = None;
        self.guide_timeline_selected = false;
        self.state_json()
    }

    pub fn shutdown(&mut self) -> Result<(), JsValue> {
        self.controller.stop_guide().map_err(js_error)?;
        self.controller.stop_pad().map_err(js_error)?;
        self.select_track(None)?;
        self.controller
            .set_muted(MixerChannel::Click, true)
            .map_err(js_error)?;
        self.controller
            .set_muted(MixerChannel::Track, true)
            .map_err(js_error)?;
        self.controller
            .set_muted(MixerChannel::Pad, true)
            .map_err(js_error)?;
        self.controller.pause().map_err(js_error)?;
        self.pad_active = false;
        self.track_active = false;
        self.active_track_id = None;
        self.track_section_index = None;
        Ok(())
    }

    #[wasm_bindgen(js_name = stateJson)]
    pub fn state_json(&mut self) -> Result<String, JsValue> {
        let click = !self
            .controller
            .is_muted(MixerChannel::Click)
            .map_err(js_error)?;
        let track = self.track_is_playing()?;
        let guide = self.controller.guide_enabled().map_err(js_error)?;
        let pad = self.pad_active;
        let track_section_index = self
            .track_section_index
            .map_or_else(|| "null".to_owned(), |index| index.to_string());
        Ok(format!(
            "{{\"click\":{click},\"guide\":{guide},\"pad\":{pad},\"track\":{track},\"trackSectionIndex\":{track_section_index}}}"
        ))
    }

    #[wasm_bindgen(js_name = pollSectionEventsJson)]
    pub fn poll_section_events_json(&mut self) -> Result<String, JsValue> {
        serde_json::to_string(&self.drain_section_events()?).map_err(js_error)
    }
}

impl BrowserSampler {
    fn toggle_click(&mut self) -> Result<(), JsValue> {
        let muted = self
            .controller
            .is_muted(MixerChannel::Click)
            .map_err(js_error)?;
        self.controller
            .set_muted(MixerChannel::Click, !muted)
            .map_err(js_error)?;
        if muted {
            self.controller.start().map_err(js_error)?;
        }
        self.pause_if_transport_is_idle()
    }

    fn toggle_guide(&mut self, count_in_next_bar: bool) -> Result<(), JsValue> {
        if self.controller.guide_enabled().map_err(js_error)? {
            self.controller.stop_guide().map_err(js_error)?;
            if !self.track_active {
                self.select_track(None)?;
                self.guide_timeline_selected = false;
            }
        } else {
            if !self.track_active {
                self.select_guide_timeline()?;
            }
            self.controller.start_guide().map_err(js_error)?;
            if count_in_next_bar {
                self.controller.count_in().map_err(js_error)?;
            }
            self.controller.start().map_err(js_error)?;
        }
        self.pause_if_transport_is_idle()
    }

    fn set_song_guide(
        &mut self,
        song_id: &str,
        sections_json: &str,
        numerator: u8,
        denominator: u8,
    ) -> Result<(), JsValue> {
        let sections =
            serde_json::from_str::<Vec<BrowserTrackSection>>(sections_json).map_err(js_error)?;
        let meter = if numerator == 6 && denominator == 8 {
            Meter::SixEight
        } else {
            Meter::FourFourEighths
        };
        let timeline_key = format!("{song_id}:{}:{sections_json}", meter_name(meter));
        let guide_timeline_config = if sections.is_empty() {
            None
        } else {
            Some((
                timeline_key.clone(),
                sections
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
            self.track_section_index = None;
        }
        self.guide_timeline_config = guide_timeline_config;
        self.guide_timeline_track = self
            .guide_timeline_config
            .as_ref()
            .and_then(|(key, _, _)| self.guide_timeline_tracks.get(key).cloned());
        Ok(())
    }

    fn select_track(&self, track: Option<String>) -> Result<(), JsValue> {
        // Click and pad can run before any track is registered. Samplerlib
        // rejects even clearing the selection when the track bank is empty.
        if track.is_none() && self.tracks.is_empty() {
            return Ok(());
        }
        self.controller.set_track(track).map_err(js_error)
    }

    fn select_guide_timeline(&mut self) -> Result<(), JsValue> {
        // Let TrackPlayer supply the same section and count-in status used by a real track.
        if self.guide_timeline_track.is_none() {
            if let Some((key, sections, meter)) = self.guide_timeline_config.clone() {
                let config =
                    samplerlib_guide_timeline::guide_timeline_config(&key, &sections, meter)
                        .map_err(js_error)?;
                let track_id = config.id.clone();
                self.sampler
                    .register_track(config, None)
                    .map_err(js_error)?;
                let track_index = self
                    .sampler
                    .list_tracks()
                    .map_err(js_error)?
                    .iter()
                    .position(|track| track.id == track_id)
                    .ok_or_else(|| {
                        JsValue::from_str("Sampler did not register the guide timeline")
                    })?;
                self.tracks.insert(
                    track_id.clone(),
                    TrackId(
                        u32::try_from(track_index)
                            .map_err(|_| JsValue::from_str("Too many sampler tracks"))?,
                    ),
                );
                self.guide_timeline_tracks.insert(key, track_id.clone());
                self.guide_timeline_track = Some(track_id);
            }
        }
        self.controller
            .set_muted(MixerChannel::Track, true)
            .map_err(js_error)?;
        if !self.guide_timeline_selected {
            self.select_track(self.guide_timeline_track.clone())?;
            self.guide_timeline_selected = self.guide_timeline_track.is_some();
        }
        Ok(())
    }

    fn toggle_pad(&mut self) -> Result<(), JsValue> {
        let playing = self.pad_active;
        self.controller
            .set_muted(MixerChannel::Pad, playing)
            .map_err(js_error)?;
        if playing {
            self.controller.stop_pad().map_err(js_error)?;
        } else {
            self.controller.start_pad().map_err(js_error)?;
        }
        self.pad_active = !playing;
        Ok(())
    }

    fn toggle_track(&mut self, requested_id: &str, audible: bool) -> Result<(), JsValue> {
        if self.track_is_playing()? {
            if self.any_transport_channel_except_track()? {
                self.controller.toggle_track().map_err(js_error)?;
            } else {
                self.select_track(None)?;
                self.controller.pause().map_err(js_error)?;
            }
            self.track_active = false;
            self.active_track_id = None;
            self.guide_timeline_selected = false;
            if self.controller.guide_enabled().map_err(js_error)? {
                self.select_guide_timeline()?;
            }
            return Ok(());
        }
        if requested_id.is_empty() {
            return Err(JsValue::from_str("No song track is loaded"));
        }
        let track = self
            .tracks
            .get(requested_id)
            .copied()
            .ok_or_else(|| JsValue::from_str("Song track is not registered in the sampler"))?;
        self.controller
            .set_muted(MixerChannel::Track, !audible)
            .map_err(js_error)?;
        if self.track_count_in_before_start.contains(requested_id) {
            self.controller.count_in().map_err(js_error)?;
        }
        self.controller
            .play_track(requested_id.to_owned())
            .map_err(js_error)?;
        self.track_active = true;
        self.active_track_id = Some(track);
        self.track_section_index = None;
        self.guide_timeline_selected = false;
        Ok(())
    }

    fn track_is_playing(&mut self) -> Result<bool, JsValue> {
        let finished = self
            .controller
            .track_status()
            .map_err(js_error)?
            .is_some_and(|track| {
                Some(track.id) == self.active_track_id && track.phase == TrackPhase::Finished
            });
        if finished {
            self.track_active = false;
            self.active_track_id = None;
            self.track_section_index = None;
            self.guide_timeline_selected = false;
            self.controller.stop_guide().map_err(js_error)?;
            if !self.any_transport_channel_except_track()? {
                self.controller.pause().map_err(js_error)?;
            }
        }
        Ok(self.track_active)
    }

    fn any_transport_channel_except_track(&self) -> Result<bool, JsValue> {
        Ok(!self
            .controller
            .is_muted(MixerChannel::Click)
            .map_err(js_error)?
            || self.controller.guide_enabled().map_err(js_error)?)
    }

    fn pause_if_transport_is_idle(&mut self) -> Result<(), JsValue> {
        if !self.track_is_playing()? && !self.any_transport_channel_except_track()? {
            self.controller.pause().map_err(js_error)?;
        }
        Ok(())
    }

    fn drain_section_events(&mut self) -> Result<Vec<Option<usize>>, JsValue> {
        let expected_track_id = self.active_track_id.or_else(|| {
            self.guide_timeline_selected
                .then(|| self.guide_timeline_track.as_ref())
                .flatten()
                .and_then(|track| self.tracks.get(track).copied())
        });
        let mut section_updates = Vec::new();
        loop {
            match self.events.try_recv() {
                Ok(SamplerEvent::SectionChanged {
                    section: Some((track_id, index)),
                }) if Some(track_id) == expected_track_id => {
                    self.track_section_index = Some(index);
                    section_updates.push(Some(index));
                }
                Ok(SamplerEvent::SectionChanged { section: None }) => {
                    let status_track = self.controller.track_status().map_err(js_error)?;
                    if status_track.is_none_or(|status| Some(status.id) == expected_track_id) {
                        self.track_section_index = None;
                        section_updates.push(None);
                    }
                }
                Ok(_) => {}
                Err(std::sync::mpsc::TryRecvError::Empty) => break,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    return Err(JsValue::from_str("sampler event receiver disconnected"));
                }
            }
        }
        Ok(section_updates)
    }
}

fn browser_pad_config(index: usize, sample_rate: u32) -> Result<PadConfig, JsValue> {
    const PAD_IDS: [&str; PAD_COUNT] = [
        "warm",
        "bright",
        "dark",
        "choir",
        "organ",
        "guitar",
        "strings",
        "pure",
        "evolving",
        "reverse-piano",
        "simple",
        "classic",
    ];
    let id = PAD_IDS
        .get(index)
        .ok_or_else(|| JsValue::from_str("Unsupported pad preset"))?;
    let crossfade_frames = (49_965_u64 * u64::from(sample_rate) + 22_050) / 44_100;
    Ok(PadConfig {
        id: (*id).to_owned(),
        key: MusicalKey::FSharp,
        loop_crossfade_frames: usize::try_from(crossfade_frames)
            .map_err(|_| JsValue::from_str("Pad crossfade is too long"))?,
        crossfade: LoopCrossfade::EqualPower,
        gain_db: if index == 0 { 7.0 } else { 0.0 },
    })
}

fn musical_key(level: u8) -> MusicalKey {
    MusicalKey::ALL[usize::from(level.min(11))]
}

fn js_error(error: impl std::fmt::Display) -> JsValue {
    JsValue::from_str(&error.to_string())
}

#[cfg(all(test, target_arch = "wasm32"))]
mod wasm_tests {
    use samplerlib::sample::Sample;
    use wasm_bindgen_test::wasm_bindgen_test;

    #[wasm_bindgen_test]
    fn mp3_samples_decode_in_wasm() {
        let bytes = include_bytes!("../tests/fixtures/sine-wave.mp3");
        let sample = Sample::from_mp3_bytes(bytes).expect("decode sample MP3");
        assert!(sample.frames() > 0);
    }
}
