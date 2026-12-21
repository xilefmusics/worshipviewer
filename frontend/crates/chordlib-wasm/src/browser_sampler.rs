use player_audio::{Player, Recording, Song, Source};
use samplerlib::{
    cuebank::CueBank,
    router::{Bus, InterfaceId, OutputPlan, OutputTarget, Route, Router, Routing},
    sample::Sample,
    sampler::{SamplerCommand, SAMPLE_RATE},
};
use std::{cell::Cell, rc::Rc, sync::Arc};
use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::{future_to_promise, js_sys::Promise};

/// Runs in the decoder worker. Keep the sampler's resampling and offset semantics.
#[wasm_bindgen(js_name=decodeTrack)]
pub fn decode_track(bytes: &[u8]) -> Result<Vec<f32>, JsValue> {
    Sample::from_mp3_bytes(bytes)
        .map(Sample::into_samples)
        .map_err(js_error)
}

#[wasm_bindgen]
pub struct TrackBuffer(Vec<f32>);

#[wasm_bindgen]
impl TrackBuffer {
    #[wasm_bindgen(constructor)]
    pub fn new(length: usize) -> Self {
        Self(Vec::with_capacity(length))
    }

    pub fn append(&mut self, samples: &[f32]) {
        self.0.extend_from_slice(samples);
    }

    pub fn finish(self) -> Result<PreparedTrack, JsValue> {
        Ok(PreparedTrack(Arc::new(
            Sample::from_samples(self.0).map_err(js_error)?,
        )))
    }
}

// A fresh transport can reuse the same PCM without copying the recording.
#[wasm_bindgen]
pub struct PreparedTrack(Arc<Sample>);

#[wasm_bindgen]
pub struct BrowserSampler {
    player: Player,
    router: Rc<Cell<Option<Router<Source>>>>,
}

fn song(
    bpm: f64,
    numerator: u8,
    denominator: u8,
    key_level: u8,
    song_id: String,
    sections_json: &str,
) -> Result<Song, JsValue> {
    Ok(Song {
        song_id,
        tempo: Some(bpm),
        time: Some([numerator.into(), denominator.into()]),
        key_level: Some(key_level),
        sections: serde_json::from_str(sections_json).map_err(js_error)?,
    })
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
        let mut player = Player::new(
            Sample::from_wave_bytes(click_hard_wav).map_err(js_error)?,
            Sample::from_wave_bytes(click_soft_wav).map_err(js_error)?,
            CueBank::load(cue_bank_bytes, SAMPLE_RATE).map_err(js_error)?,
        )
        .map_err(js_error)?;
        player
            .register_pad(0, Sample::from_mp3_bytes(warm_pad_mp3).map_err(js_error)?)
            .map_err(js_error)?;
        Ok(Self {
            player,
            router: Rc::new(Cell::new(None)),
        })
    }

    #[wasm_bindgen(js_name=startOutput)]
    pub async fn start_output(
        &mut self,
        click: u16,
        guide: u16,
        track: u16,
        pad: u16,
        sink: &str,
    ) -> Result<(), JsValue> {
        let mut router = Router::<Source>::new();
        let interface = router.interface_for_sink(sink);
        let mut starts = [click, guide, track, pad];
        if !sink.is_empty() && starts != [0; 4] {
            let maximum = router
                .max_channel_count(interface)
                .await
                .map_err(js_error)?;
            starts = starts.map(|start| {
                if start.saturating_add(2) <= maximum {
                    start
                } else {
                    0
                }
            });
        }
        router
            .set_plan(output_plan(interface, starts)?)
            .await
            .map_err(js_error)?;
        router
            .start(self.player.source())
            .await
            .map_err(|e| js_error(e.error))?;
        self.router.set(Some(router));
        Ok(())
    }

    // Keep the player available to transport controls and section polling while
    // Web Audio prepares the replacement stream.
    #[wasm_bindgen(js_name=setOutputRoutes)]
    pub fn set_output_routes(
        &self,
        click: u16,
        guide: u16,
        track: u16,
        pad: u16,
        sink: &str,
    ) -> Result<Promise, JsValue> {
        let mut router = self
            .router
            .take()
            .ok_or_else(|| js_error("Audio output busy"))?;
        let interface = router.interface_for_sink(sink);
        let plan = output_plan(interface, [click, guide, track, pad]);
        let slot = Rc::downgrade(&self.router);
        Ok(future_to_promise(async move {
            let result = match plan {
                Ok(plan) => router.set_plan(plan).await.map_err(js_error),
                Err(error) => Err(error),
            };
            if let Some(slot) = slot.upgrade() {
                slot.set(Some(router));
            }
            result?;
            Ok(JsValue::UNDEFINED)
        }))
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
        self.player
            .configure(song(
                bpm,
                numerator,
                denominator,
                key_level,
                song_id,
                sections_json,
            )?)
            .map_err(js_error)
    }

    #[wasm_bindgen(js_name=registerPad)]
    pub fn register_pad(&mut self, index: usize, mp3_bytes: &[u8]) -> Result<(), JsValue> {
        self.player
            .register_pad(index, Sample::from_mp3_bytes(mp3_bytes).map_err(js_error)?)
            .map_err(js_error)
    }

    #[wasm_bindgen(js_name=setPad)]
    pub fn set_pad(&self, index: usize) -> Result<(), JsValue> {
        self.player.select_pad(index).map_err(js_error)
    }

    #[wasm_bindgen(js_name=setPadBrightness)]
    pub fn set_pad_brightness(&mut self, v: f32) -> Result<(), JsValue> {
        self.player
            .control(SamplerCommand::PadSetBrightness(v))
            .map_err(js_error)
    }
    #[wasm_bindgen(js_name=setPadAttack)]
    pub fn set_pad_attack(&mut self, v: f32) -> Result<(), JsValue> {
        self.player
            .control(SamplerCommand::PadSetAttackMs(v))
            .map_err(js_error)
    }
    #[wasm_bindgen(js_name=setPadRelease)]
    pub fn set_pad_release(&mut self, v: f32) -> Result<(), JsValue> {
        self.player
            .control(SamplerCommand::PadSetReleaseMs(v))
            .map_err(js_error)
    }
    #[wasm_bindgen(js_name=setClickMode)]
    pub fn set_click_mode(&mut self, mode: &str) -> Result<(), JsValue> {
        self.player
            .control(SamplerCommand::ClickSetMode(
                mode.parse().map_err(js_error)?,
            ))
            .map_err(js_error)
    }
    #[wasm_bindgen(js_name=setMix)]
    pub fn set_mix(&mut self, click: f32, guide: f32, pad: f32, track: f32) -> Result<(), JsValue> {
        self.player
            .mix([click, guide, track, pad])
            .map_err(js_error)
    }

    #[allow(clippy::too_many_arguments)]
    #[wasm_bindgen(js_name=registerTrack)]
    pub fn register_track(
        &mut self,
        id: String,
        track: &PreparedTrack,
        bpm: f64,
        source_key_level: u8,
        offset_samples: f64,
        first_section_offset_beats: f64,
        source_sample_rate: u32,
        sections_json: &str,
        section_count_in_before_start: bool,
    ) -> Result<(), JsValue> {
        if self.player.has_track(&id) {
            return Ok(());
        }
        let recording = Recording {
            tempo: bpm,
            key: source_key_level,
            offset_samples,
            sample_rate: source_sample_rate,
            offset_beats: first_section_offset_beats,
            sections: serde_json::from_str(sections_json).map_err(js_error)?,
            count_in: section_count_in_before_start,
        };
        self.player
            .register_track(id, recording, Arc::clone(&track.0))
            .map_err(js_error)
    }

    pub fn toggle(&mut self, channel: &str, track_id: &str) -> Result<String, JsValue> {
        self.player.toggle(channel, track_id).map_err(js_error)?;
        self.state_json()
    }

    #[wasm_bindgen(js_name=jumpToSection)]
    pub fn jump_to_section(&self, index: usize) -> Result<(), JsValue> {
        self.player.jump(index).map_err(js_error)
    }
    #[wasm_bindgen(js_name=stopTrack)]
    pub fn stop_track(&mut self) -> Result<String, JsValue> {
        self.player.stop_track().map_err(js_error)?;
        self.state_json()
    }

    #[allow(clippy::too_many_arguments)]
    #[wasm_bindgen(js_name=playTrackWithKeyAndBpm)]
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
        self.player
            .launch(
                track_key,
                song(
                    bpm,
                    numerator,
                    denominator,
                    key_level,
                    song_id,
                    sections_json,
                )?,
                audible,
                false,
            )
            .map_err(js_error)?;
        self.state_json()
    }

    pub fn shutdown(&mut self) {
        self.router = Rc::new(Cell::new(None));
    }

    #[wasm_bindgen(js_name=stateJson)]
    pub fn state_json(&mut self) -> Result<String, JsValue> {
        serde_json::to_string(&self.player.snapshot()).map_err(js_error)
    }

    #[wasm_bindgen(js_name=sectionIndex)]
    pub fn section_index(&mut self) -> Option<usize> {
        self.player.snapshot().track_section_index
    }
}

fn output_plan(interface: InterfaceId, starts: [u16; 4]) -> Result<OutputPlan, JsValue> {
    if starts.iter().any(|start| *start > 30 || start % 2 != 0) {
        return Err(js_error("Invalid browser stereo pair"));
    }
    let width = starts.into_iter().max().unwrap() + 2;
    let routing = if width == 2 {
        Routing::stereo()
    } else {
        let routes = Bus::ALL
            .into_iter()
            .zip(starts)
            .flat_map(|(bus, channel)| {
                [
                    Route {
                        bus,
                        channel,
                        left_gain: 1.,
                        right_gain: 0.,
                    },
                    Route {
                        bus,
                        channel: channel + 1,
                        left_gain: 0.,
                        right_gain: 1.,
                    },
                ]
            })
            .collect();
        Routing::new(width, routes).map_err(js_error)?
    };
    let target = OutputTarget::new(interface, routing);
    OutputPlan::new(target, vec![]).map_err(js_error)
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
        let pcm = super::decode_track(bytes).unwrap();
        let mut buffer = super::TrackBuffer::new(pcm.len());
        for chunk in pcm.chunks(1024) {
            buffer.append(chunk);
        }
        assert_eq!(buffer.finish().unwrap().0.samples(), sample.samples());
    }
}
