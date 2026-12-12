use samplerlib::sampler::{
    Meter, MixerChannel, Mode, MusicalKey, PadId, PadSampleBank, Sampler, SamplerController,
    TrackBank, TrackConfig, TrackId, TrackPhase, TrackSection,
};
use samplerlib::{
    cuebank::CueBank,
    sample::{Sample, SamplePack},
};
use std::collections::HashMap;
use std::path::PathBuf;
use wasm_bindgen::prelude::*;

const SAMPLE_RATE: u32 = 48_000;
const PAD_COUNT: usize = 12;

fn cue_sample(bank: &CueBank, id: &str) -> Result<Sample, JsValue> {
    let cue = bank.get(id).ok_or_else(|| {
        JsValue::from_str(&format!("Cue bank is missing the `{id}` count sample"))
    })?;
    let capacity = cue
        .samples
        .len()
        .checked_mul(2)
        .ok_or_else(|| JsValue::from_str("Count sample is too large"))?;
    let mut stereo = Vec::new();
    stereo
        .try_reserve_exact(capacity)
        .map_err(|_| JsValue::from_str("Could not allocate count sample"))?;
    for &sample in cue.samples.iter() {
        stereo.extend_from_slice(&[sample, sample]);
    }
    Sample::from_samples(stereo).map_err(js_error)
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct BrowserTrackSection {
    name: String,
    bars: u32,
}

#[wasm_bindgen]
pub struct BrowserSampler {
    sampler: Sampler,
    controller: SamplerController,
    pads: Vec<Option<PadId>>,
    selected_pad: usize,
    tracks: HashMap<String, TrackId>,
    pad_active: bool,
    track_active: bool,
    active_track_id: Option<TrackId>,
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
        let sampler = Sampler::new_with_output_buffer_frames(2_048).map_err(js_error)?;
        sampler
            .set_sample_pack(SamplePack {
                click_hard: Sample::from_wave_bytes(click_hard_wav).map_err(js_error)?,
                click_soft: Sample::from_wave_bytes(click_soft_wav).map_err(js_error)?,
                guide_count_one: cue_sample(&cue_bank, "one")?,
                guide_count_two: cue_sample(&cue_bank, "two")?,
                guide_count_three: cue_sample(&cue_bank, "three")?,
                guide_count_four: cue_sample(&cue_bank, "four")?,
            })
            .map_err(js_error)?;
        sampler.register_cue_bank(cue_bank).map_err(js_error)?;
        let pad_sample = Sample::from_mp3_bytes(warm_pad_mp3).map_err(js_error)?;
        let warm_pad_config = browser_pad_config(0)?;
        let warm_pad = sampler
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
            pads: std::iter::once(Some(warm_pad))
                .chain(std::iter::repeat_n(None, PAD_COUNT - 1))
                .collect(),
            selected_pad: 0,
            tracks: HashMap::new(),
            pad_active: false,
            track_active: false,
            active_track_id: None,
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
    ) -> Result<(), JsValue> {
        self.song_id = song_id;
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
        if let Some(pad) = self.pads[self.selected_pad] {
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
        let pad = self
            .sampler
            .register_pad(browser_pad_config(index)?, sample)
            .map_err(js_error)?;
        self.pads[index] = Some(pad);
        Ok(())
    }

    #[wasm_bindgen(js_name = setPad)]
    pub fn set_pad(&mut self, index: usize, key_level: u8) -> Result<(), JsValue> {
        let pad = self
            .pads
            .get(index)
            .copied()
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

    #[wasm_bindgen(js_name = setClickMode)]
    pub fn set_click_mode(&self, mode: &str) -> Result<(), JsValue> {
        let mode = match mode {
            "soft" => Mode::Soft,
            "hard" => Mode::Hard,
            "weighted" => Mode::Weighted,
            _ => return Err(JsValue::from_str("Unsupported click mode")),
        };
        self.controller.set_mode(mode).map_err(js_error)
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
        let config = TrackConfig {
            id: id.clone(),
            path: PathBuf::from("browser-song-track.mp3"),
            bpm,
            key: musical_key(source_key_level),
            offset: offset as i64,
            offset_beats: first_section_offset_beats,
            sections: serde_json::from_str::<Vec<BrowserTrackSection>>(sections_json)
                .map_err(js_error)?
                .into_iter()
                .map(|section| TrackSection {
                    name: section.name,
                    bars: section.bars,
                })
                .collect(),
        };
        let bank = TrackBank::from_sample(config, sample).map_err(js_error)?;
        let bank = if section_count_in_before_start {
            bank.with_generated_track_count_in()
        } else {
            bank
        };
        let track_id = self
            .sampler
            .load_track_bank(bank)
            .map_err(js_error)?
            .into_iter()
            .next()
            .ok_or_else(|| JsValue::from_str("Sampler did not load the song track"))?;
        self.tracks.insert(id, track_id);
        Ok(())
    }

    pub fn toggle(&mut self, channel: &str, track_id: &str) -> Result<String, JsValue> {
        match channel {
            "click" => self.toggle_click()?,
            "guide" => self.toggle_guide(true)?,
            "guide_section" => self.toggle_guide(false)?,
            "pad" => self.toggle_pad()?,
            "track" => self.toggle_track(track_id, true)?,
            "track_silent" => self.toggle_track(track_id, false)?,
            _ => return Err(JsValue::from_str("Unsupported sampler channel")),
        }
        self.state_json()
    }

    #[wasm_bindgen(js_name = jumpToSection)]
    pub fn jump_to_section(&self, index: usize) -> Result<(), JsValue> {
        self.controller.jump_next(index).map_err(js_error)
    }

    #[wasm_bindgen(js_name = stopTrack)]
    pub fn stop_track(&mut self) -> Result<String, JsValue> {
        if self.track_is_playing()? {
            self.controller
                .set_muted(MixerChannel::Track, true)
                .map_err(js_error)?;
            if self.any_transport_channel_except_track()? {
                self.controller.toggle_track().map_err(js_error)?;
            } else {
                self.controller.set_track(None).map_err(js_error)?;
                self.controller.pause().map_err(js_error)?;
            }
        }
        self.track_active = false;
        self.active_track_id = None;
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
    ) -> Result<String, JsValue> {
        let track_id = self
            .tracks
            .get(track_key)
            .copied()
            .ok_or_else(|| JsValue::from_str("Song track has not been loaded"))?;
        self.controller
            .play_track_with_key_and_bpm(
                track_id,
                musical_key(key_level),
                bpm,
                if numerator == 6 && denominator == 8 {
                    Meter::SixEight
                } else {
                    Meter::FourFourEighths
                },
                audible,
                self.song_id != song_id && self.controller.guide_enabled().map_err(js_error)?,
            )
            .map_err(js_error)?;
        self.song_id = song_id;
        self.track_active = true;
        self.active_track_id = Some(track_id);
        self.state_json()
    }

    pub fn shutdown(&mut self) -> Result<(), JsValue> {
        self.controller.stop_guide().map_err(js_error)?;
        self.controller.stop_pad().map_err(js_error)?;
        self.controller.set_track(None).map_err(js_error)?;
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
        Ok(())
    }

    #[wasm_bindgen(js_name = stateJson)]
    pub fn state_json(&mut self) -> Result<String, JsValue> {
        let click = !self
            .controller
            .is_muted(MixerChannel::Click)
            .map_err(js_error)?;
        let guide = self.controller.guide_enabled().map_err(js_error)?;
        let pad = self.pad_active;
        let track = self.track_is_playing()?;
        let track_section_index = self
            .controller
            .track_status()
            .map_err(js_error)?
            .filter(|status| status.phase == TrackPhase::Section)
            .and_then(|status| status.section)
            .map_or_else(|| "null".to_owned(), |section| section.index.to_string());
        Ok(format!(
            "{{\"click\":{click},\"guide\":{guide},\"pad\":{pad},\"track\":{track},\"trackSectionIndex\":{track_section_index}}}"
        ))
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
        } else {
            self.controller.start_guide().map_err(js_error)?;
            if count_in_next_bar {
                self.controller.count_in_next_bar().map_err(js_error)?;
                self.controller.start().map_err(js_error)?;
            }
        }
        self.pause_if_transport_is_idle()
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
                self.controller.set_track(None).map_err(js_error)?;
                self.controller.pause().map_err(js_error)?;
            }
            self.track_active = false;
            self.active_track_id = None;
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
        self.controller.play_track(track).map_err(js_error)?;
        self.track_active = true;
        self.active_track_id = Some(track);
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
}

fn browser_pad_config(index: usize) -> Result<samplerlib::sampler::PadConfig, JsValue> {
    let mut config = PadSampleBank::bundled_configs("browser")
        .nth(index)
        .ok_or_else(|| JsValue::from_str("Unsupported pad preset"))?;
    config.source_sample_rate = SAMPLE_RATE;
    config.sample_end = scale_pad_frames(config.sample_end);
    config.loop_start = scale_pad_frames(config.loop_start);
    config.loop_end = scale_pad_frames(config.loop_end);
    config.loop_crossfade_frames = scale_pad_frames(config.loop_crossfade_frames);
    config.path = PathBuf::from(format!("browser-pad-{}.mp3", config.id));
    Ok(config)
}

fn scale_pad_frames(frames: usize) -> usize {
    const SOURCE_PAD_RATE: u64 = 44_100;
    ((frames as u64 * u64::from(SAMPLE_RATE) + SOURCE_PAD_RATE / 2) / SOURCE_PAD_RATE) as usize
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
