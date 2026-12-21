use std::{
    collections::VecDeque,
    fs::{self, File},
    io::Write,
    net::IpAddr,
    path::PathBuf,
    str::FromStr,
    sync::{Arc, Mutex},
    thread,
    time::Duration,
};

use cpal::{
    Device, FromSample, SampleFormat, SizedSample, Stream, StreamConfig, SupportedStreamConfig,
    traits::{DeviceTrait, HostTrait, StreamTrait},
};
use rubato::{
    Resampler, SincFixedIn, SincInterpolationParameters, SincInterpolationType, WindowFunction,
};
use serde::{Deserialize, Serialize};
use symphonia::{
    core::{
        audio::SampleBuffer,
        codecs::DecoderOptions,
        errors::Error as DecodeError,
        formats::{FormatOptions, SeekMode, SeekTo},
        io::{MediaSourceStream, MediaSourceStreamOptions},
        meta::MetadataOptions,
        probe::Hint,
        units::Time,
    },
    default::{get_codecs, get_probe},
};
use tauri::{
    AppHandle, Manager, WebviewWindow,
    async_runtime::{self, spawn_blocking},
};
use uuid::Uuid;

mod sample_assets;
mod sample_output;
pub mod sample_sampler;
mod sampler_buffer;

use sampler_buffer::{SamplerBufferPreference, SamplerBufferSettings};

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AudioOutputDevice {
    id: String,
    name: String,
    max_channels: u16,
    is_default: bool,
}

pub struct AudioManager {
    media: Mutex<Option<AudioEngine>>,
    timer: Mutex<Option<AudioEngine>>,
    sampler: Mutex<sample_sampler::SamplerManager>,
    sampler_preparation: async_runtime::Mutex<()>,
    sampler_buffer: Mutex<SamplerBufferPreference>,
}

impl AudioManager {
    pub fn new(app: &AppHandle) -> Self {
        let buffer_path = app
            .path()
            .app_config_dir()
            .ok()
            .map(|path| path.join("sampler-buffer-frames"));
        Self {
            media: Mutex::default(),
            timer: Mutex::default(),
            sampler: Mutex::default(),
            sampler_preparation: async_runtime::Mutex::default(),
            sampler_buffer: Mutex::new(SamplerBufferPreference::load(buffer_path)),
        }
    }

    fn sampler_buffer_settings(
        &self,
        save_frames: Option<u32>,
    ) -> Result<SamplerBufferSettings, String> {
        let mut preference = self
            .sampler_buffer
            .lock()
            .map_err(|error| error.to_string())?;
        let active_frames = self
            .sampler
            .lock()
            .map_err(|error| error.to_string())?
            .active_buffer_frames();
        if let Some(frames) = save_frames {
            preference.save(frames)?;
        }
        Ok(preference.settings(active_frames))
    }

    async fn prepare_sampler(&self, window: &WebviewWindow) -> Result<(), String> {
        if self
            .sampler
            .lock()
            .map_err(|error| error.to_string())?
            .is_ready()
        {
            return Ok(());
        }

        let _preparation = self.sampler_preparation.lock().await;
        let routes = {
            let sampler = self.sampler.lock().map_err(|error| error.to_string())?;
            if sampler.is_ready() {
                return Ok(());
            }
            sampler.output_routes()
        };
        let cache = sample_assets::ensure_sample_cache(window).await?;
        let initial_routes = routes.clone();
        let buffer_frames = self
            .sampler_buffer
            .lock()
            .map_err(|error| error.to_string())?
            .startup_frames();
        let event_window = window.clone();
        let runtime = spawn_blocking(move || {
            sample_sampler::SamplerRuntime::new(
                &cache,
                &initial_routes,
                buffer_frames,
                event_window,
            )
        })
        .await
        .map_err(|error| error.to_string())??;

        self.sampler
            .lock()
            .map_err(|error| error.to_string())?
            .finish_preparing(runtime, &routes)
    }
}

struct AudioEngine {
    media_key: String,
    device_id: String,
    channel_start: u16,
    looped: bool,
    control: Arc<PlaybackControl>,
    _stream: Stream,
    _decoder_thread: thread::JoinHandle<()>,
}

struct PlaybackControl {
    state: Mutex<PlaybackState>,
}

struct PlaybackState {
    samples: VecDeque<[f32; 2]>,
    sample_rate: u32,
    channel_start: usize,
    looped: bool,
    position_frames: u64,
    paused: bool,
    muted: bool,
    volume: f32,
    seek_to: Option<f64>,
    ended: bool,
    decoder_eof: bool,
    stopped: bool,
    failed: bool,
}

const RESAMPLER_CHUNK_FRAMES: usize = 1024;
const MAX_QUEUE_TRANSFER_FRAMES: usize = 2048;

/// Adapts decoded stereo frames to the selected output rate off the audio
/// callback thread.
struct StreamingResampler {
    source_rate: u32,
    output_rate: u32,
    resampler: Option<SincFixedIn<f32>>,
    input: [Vec<f32>; 2],
    delay_remaining: usize,
    total_input_frames: u64,
    emitted_frames: u64,
}

impl StreamingResampler {
    fn new(source_rate: u32, output_rate: u32) -> Result<Self, String> {
        let source_rate = source_rate.max(1);
        let output_rate = output_rate.max(1);
        let resampler = if source_rate == output_rate {
            None
        } else {
            Some(
                SincFixedIn::<f32>::new(
                    f64::from(output_rate) / f64::from(source_rate),
                    1.0,
                    SincInterpolationParameters {
                        sinc_len: 256,
                        f_cutoff: 0.95,
                        interpolation: SincInterpolationType::Cubic,
                        oversampling_factor: 256,
                        window: WindowFunction::BlackmanHarris2,
                    },
                    RESAMPLER_CHUNK_FRAMES,
                    2,
                )
                .map_err(|error| error.to_string())?,
            )
        };
        let delay_remaining = resampler.as_ref().map(Resampler::output_delay).unwrap_or(0);
        Ok(Self {
            source_rate,
            output_rate,
            resampler,
            input: [
                Vec::with_capacity(RESAMPLER_CHUNK_FRAMES),
                Vec::with_capacity(RESAMPLER_CHUNK_FRAMES),
            ],
            delay_remaining,
            total_input_frames: 0,
            emitted_frames: 0,
        })
    }

    fn reset(&mut self) {
        for channel in &mut self.input {
            channel.clear();
        }
        if let Some(resampler) = self.resampler.as_mut() {
            resampler.reset();
            self.delay_remaining = resampler.output_delay();
        }
        self.total_input_frames = 0;
        self.emitted_frames = 0;
    }

    fn push(&mut self, frame: [f32; 2], output: &mut VecDeque<[f32; 2]>) -> Result<(), String> {
        self.total_input_frames += 1;
        let Some(resampler) = self.resampler.as_mut() else {
            output.push_back(frame);
            self.emitted_frames += 1;
            return Ok(());
        };

        self.input[0].push(frame[0]);
        self.input[1].push(frame[1]);
        if self.input[0].len() == RESAMPLER_CHUNK_FRAMES {
            let converted = resampler
                .process(&self.input, None)
                .map_err(|error| error.to_string())?;
            self.append_output(converted, None, output);
            for channel in &mut self.input {
                channel.clear();
            }
        }
        Ok(())
    }

    fn finish(&mut self, output: &mut VecDeque<[f32; 2]>) -> Result<(), String> {
        if self.resampler.is_none() {
            return Ok(());
        }
        let target_frames = (self.total_input_frames as f64 * f64::from(self.output_rate)
            / f64::from(self.source_rate))
        .round() as u64;

        if !self.input[0].is_empty() {
            let converted = self
                .resampler
                .as_mut()
                .expect("resampler is present")
                .process_partial(Some(&self.input[..]), None)
                .map_err(|error| error.to_string())?;
            self.append_output(converted, Some(target_frames), output);
            for channel in &mut self.input {
                channel.clear();
            }
        }

        for _ in 0..8 {
            if self.emitted_frames >= target_frames {
                break;
            }
            let converted = self
                .resampler
                .as_mut()
                .expect("resampler is present")
                .process_partial(None::<&[Vec<f32>]>, None)
                .map_err(|error| error.to_string())?;
            let frames_before = self.emitted_frames;
            self.append_output(converted, Some(target_frames), output);
            if self.emitted_frames == frames_before {
                break;
            }
        }
        Ok(())
    }

    fn append_output(
        &mut self,
        converted: Vec<Vec<f32>>,
        target_frames: Option<u64>,
        output: &mut VecDeque<[f32; 2]>,
    ) {
        for (left, right) in converted[0].iter().zip(&converted[1]) {
            if self.delay_remaining > 0 {
                self.delay_remaining -= 1;
                continue;
            }
            if target_frames.is_some_and(|target| self.emitted_frames >= target) {
                break;
            }
            output.push_back([*left, *right]);
            self.emitted_frames += 1;
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlaybackSnapshot {
    position_seconds: f64,
    playing: bool,
    ended: bool,
    error: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AudioPlayRequest {
    media_id: String,
    asset_id: String,
    device_id: Option<String>,
    channel_start: u16,
    position_seconds: f64,
    volume: f32,
    muted: bool,
    playing: bool,
    #[serde(default)]
    looped: bool,
}

#[tauri::command]
pub fn audio_output_devices(window: WebviewWindow) -> Result<Vec<AudioOutputDevice>, String> {
    authorize(&window)?;
    output_devices()
}

#[tauri::command]
pub fn audio_sample_buffer_settings(
    window: WebviewWindow,
    state: tauri::State<'_, AudioManager>,
) -> Result<SamplerBufferSettings, String> {
    authorize_sampler_settings(&window)?;
    state.sampler_buffer_settings(None)
}

#[tauri::command]
pub fn audio_sample_set_buffer_frames(
    window: WebviewWindow,
    state: tauri::State<'_, AudioManager>,
    frames: u32,
) -> Result<SamplerBufferSettings, String> {
    authorize_sampler_settings(&window)?;
    state.sampler_buffer_settings(Some(frames))
}

fn authorize_sampler_settings(window: &WebviewWindow) -> Result<(), String> {
    if window.label() != "main" {
        return Err("Sampler settings are only available in the main window".into());
    }
    crate::trusted_app_origin(window)
}

#[tauri::command]
pub async fn audio_sample_prepare(
    window: WebviewWindow,
    state: tauri::State<'_, AudioManager>,
    routes: sample_sampler::SampleOutputRoutes,
) -> Result<(), String> {
    if window.label() != "main" {
        return Err("Sample preparation is only available in the main window".into());
    }
    crate::trusted_app_origin(&window)?;
    state
        .sampler
        .lock()
        .map_err(|error| error.to_string())?
        .set_initial_output_routes(routes);

    state.prepare_sampler(&window).await
}

#[tauri::command]
pub fn audio_sample_set_song(
    window: WebviewWindow,
    state: tauri::State<'_, AudioManager>,
    request: sample_sampler::SongConfig,
) -> Result<(), String> {
    authorize(&window)?;
    state
        .sampler
        .lock()
        .map_err(|error| error.to_string())?
        .set_song(request)
}

#[tauri::command]
pub fn audio_sample_set_output_routes(
    window: WebviewWindow,
    state: tauri::State<'_, AudioManager>,
    routes: sample_sampler::SampleOutputRoutes,
) -> Result<(), String> {
    authorize(&window)?;
    state
        .sampler
        .lock()
        .map_err(|error| error.to_string())?
        .set_output_routes(routes)
}

#[tauri::command]
pub fn audio_sample_set_mix(
    window: WebviewWindow,
    state: tauri::State<'_, AudioManager>,
    mix: sample_sampler::SampleMix,
) -> Result<(), String> {
    authorize(&window)?;
    state
        .sampler
        .lock()
        .map_err(|error| error.to_string())?
        .set_mix(mix)
}

#[tauri::command]
pub fn audio_sample_set_pad(
    window: WebviewWindow,
    state: tauri::State<'_, AudioManager>,
    index: usize,
) -> Result<(), String> {
    authorize(&window)?;
    state
        .sampler
        .lock()
        .map_err(|error| error.to_string())?
        .set_pad(index)
}

#[tauri::command]
pub fn audio_sample_set_pad_brightness(
    window: WebviewWindow,
    state: tauri::State<'_, AudioManager>,
    brightness: f32,
) -> Result<(), String> {
    authorize(&window)?;
    state
        .sampler
        .lock()
        .map_err(|error| error.to_string())?
        .set_pad_brightness(brightness)
}

#[tauri::command]
pub fn audio_sample_set_pad_attack(
    window: WebviewWindow,
    state: tauri::State<'_, AudioManager>,
    milliseconds: f32,
) -> Result<(), String> {
    authorize(&window)?;
    state
        .sampler
        .lock()
        .map_err(|error| error.to_string())?
        .set_pad_attack(milliseconds)
}

#[tauri::command]
pub fn audio_sample_set_pad_release(
    window: WebviewWindow,
    state: tauri::State<'_, AudioManager>,
    milliseconds: f32,
) -> Result<(), String> {
    authorize(&window)?;
    state
        .sampler
        .lock()
        .map_err(|error| error.to_string())?
        .set_pad_release(milliseconds)
}

#[tauri::command]
pub fn audio_sample_set_click_mode(
    window: WebviewWindow,
    state: tauri::State<'_, AudioManager>,
    mode: String,
) -> Result<(), String> {
    authorize(&window)?;
    state
        .sampler
        .lock()
        .map_err(|error| error.to_string())?
        .set_click_mode(&mode)
}

#[tauri::command]
pub async fn audio_sample_toggle(
    window: WebviewWindow,
    state: tauri::State<'_, AudioManager>,
    channel: String,
) -> Result<sample_sampler::PlaybackSnapshot, String> {
    authorize(&window)?;
    state.prepare_sampler(&window).await?;
    state
        .sampler
        .lock()
        .map_err(|error| error.to_string())?
        .toggle(&channel)
}

#[tauri::command]
pub fn audio_sample_stop_track(
    window: WebviewWindow,
    state: tauri::State<'_, AudioManager>,
) -> Result<sample_sampler::PlaybackSnapshot, String> {
    authorize(&window)?;
    state
        .sampler
        .lock()
        .map_err(|error| error.to_string())?
        .stop_track()
}

#[tauri::command]
pub fn audio_sample_play_track_with_key_and_bpm(
    window: WebviewWindow,
    state: tauri::State<'_, AudioManager>,
    request: sample_sampler::SongTrackStartRequest,
) -> Result<sample_sampler::PlaybackSnapshot, String> {
    authorize(&window)?;
    state
        .sampler
        .lock()
        .map_err(|error| error.to_string())?
        .play_track_with_key_and_bpm(request)
}

#[tauri::command]
pub fn audio_sample_jump_to_section(
    window: WebviewWindow,
    state: tauri::State<'_, AudioManager>,
    section_index: usize,
) -> Result<(), String> {
    authorize(&window)?;
    state
        .sampler
        .lock()
        .map_err(|error| error.to_string())?
        .jump_to_section(section_index)
}

#[tauri::command]
pub fn audio_sample_state(
    window: WebviewWindow,
    state: tauri::State<'_, AudioManager>,
) -> Result<sample_sampler::PlaybackSnapshot, String> {
    authorize(&window)?;
    let mut sampler = state.sampler.lock().map_err(|error| error.to_string())?;
    Ok(sampler.snapshot())
}

#[tauri::command]
pub async fn audio_sample_load_song_track(
    window: WebviewWindow,
    state: tauri::State<'_, AudioManager>,
    request: sample_sampler::SongTrackConfig,
) -> Result<(), String> {
    authorize(&window)?;
    if request.song_id.is_empty() || request.song_id.len() > 128 {
        return Err("Invalid song identifier".into());
    }
    if request.track_id.is_empty() || request.track_id.len() > 128 {
        return Err("Invalid song track identifier".into());
    }
    if request.sample_rate_hz == 0 {
        return Err("Invalid song track sample rate".into());
    }

    state.prepare_sampler(&window).await?;
    let is_loaded = state
        .sampler
        .lock()
        .map_err(|error| error.to_string())?
        .has_song_track(&request);
    let (request, track) = if is_loaded {
        (request, None)
    } else {
        let path = download_song_track(&window, &request.song_id).await?;
        spawn_blocking(move || {
            let result = request.load_track(&path);
            let _ = fs::remove_file(path);
            result.map(|track| (request, Some(track)))
        })
        .await
        .map_err(|error| error.to_string())??
    };
    state
        .sampler
        .lock()
        .map_err(|error| error.to_string())?
        .load_song_track(request, track)
}

#[tauri::command]
pub async fn audio_play_uploaded_media(
    window: WebviewWindow,
    state: tauri::State<'_, AudioManager>,
    request: AudioPlayRequest,
) -> Result<(), String> {
    authorize(&window)?;
    play_uploaded_media(&window, &state.media, request).await
}

#[tauri::command]
pub async fn audio_play_timer_media(
    window: WebviewWindow,
    state: tauri::State<'_, AudioManager>,
    mut request: AudioPlayRequest,
) -> Result<(), String> {
    authorize(&window)?;
    request.looped = true;
    play_uploaded_media(&window, &state.timer, request).await
}

async fn play_uploaded_media(
    window: &WebviewWindow,
    engine_slot: &Mutex<Option<AudioEngine>>,
    request: AudioPlayRequest,
) -> Result<(), String> {
    let AudioPlayRequest {
        media_id,
        asset_id,
        device_id,
        channel_start,
        position_seconds,
        volume,
        muted,
        playing,
        looped,
    } = request;
    if !position_seconds.is_finite() || position_seconds < 0.0 {
        return Err("Invalid playback position".into());
    }
    let key = format!("{media_id}/{asset_id}");
    let (device, config, channel_start) = select_output(device_id.as_deref(), channel_start)?;
    let resolved_device_id = device.id().map_err(|e| e.to_string())?.to_string();
    if let Some(engine) = engine_slot.lock().map_err(|e| e.to_string())?.as_ref()
        && engine.media_key == key
        && engine.device_id == resolved_device_id
        && engine.channel_start == channel_start
        && engine.looped == looped
        && !engine
            .control
            .state
            .lock()
            .map_err(|e| e.to_string())?
            .failed
    {
        update_control(
            &engine.control,
            Some(position_seconds),
            playing,
            volume,
            muted,
        )?;
        return Ok(());
    }

    let media_file = download_media(window, &media_id, &asset_id).await?;
    play_audio_file(
        engine_slot,
        key,
        device,
        config,
        resolved_device_id,
        channel_start,
        position_seconds,
        volume,
        muted,
        playing,
        looped,
        media_file,
    )
}

#[allow(clippy::too_many_arguments)]
fn play_audio_file(
    engine_slot: &Mutex<Option<AudioEngine>>,
    key: String,
    device: Device,
    config: SupportedStreamConfig,
    resolved_device_id: String,
    channel_start: u16,
    position_seconds: f64,
    volume: f32,
    muted: bool,
    playing: bool,
    looped: bool,
    media_file: PathBuf,
) -> Result<(), String> {
    let control = Arc::new(PlaybackControl {
        state: Mutex::new(PlaybackState {
            samples: VecDeque::with_capacity(config.sample_rate() as usize * 3),
            sample_rate: config.sample_rate(),
            channel_start: usize::from(channel_start),
            looped,
            position_frames: (position_seconds * f64::from(config.sample_rate())) as u64,
            paused: !playing,
            muted,
            volume: volume.clamp(0.0, 1.0),
            seek_to: Some(position_seconds),
            ended: false,
            decoder_eof: false,
            stopped: false,
            failed: false,
        }),
    });

    let stream = build_stream(&device, config, control.clone())?;
    let decoder_control = control.clone();
    let decoder_thread = thread::Builder::new()
        .name("worshipviewer-audio-decoder".into())
        .spawn(move || decode_loop(media_file, decoder_control))
        .map_err(|e| e.to_string())?;
    for _ in 0..100 {
        let state = control.state.lock().map_err(|e| e.to_string())?;
        let failed = state.failed;
        let ready =
            state.samples.len() >= (state.sample_rate / 8) as usize || state.ended || failed;
        drop(state);
        if failed {
            if let Ok(mut state) = control.state.lock() {
                state.stopped = true;
            }
            let _ = decoder_thread.join();
            return Err("Uploaded media has no supported audio track".into());
        }
        if ready {
            break;
        }
        thread::sleep(Duration::from_millis(5));
    }
    let mut engine = engine_slot.lock().map_err(|e| e.to_string())?;
    stop_engine(engine.take());
    if let Err(error) = stream.play() {
        if let Ok(mut playback) = control.state.lock() {
            playback.stopped = true;
        }
        drop(engine);
        let _ = decoder_thread.join();
        return Err(error.to_string());
    }
    *engine = Some(AudioEngine {
        media_key: key,
        device_id: resolved_device_id,
        channel_start,
        looped,
        control,
        _stream: stream,
        _decoder_thread: decoder_thread,
    });
    Ok(())
}

#[tauri::command]
pub fn audio_control(
    window: WebviewWindow,
    state: tauri::State<'_, AudioManager>,
    position_seconds: Option<f64>,
    playing: bool,
    volume: f32,
    muted: bool,
) -> Result<(), String> {
    authorize(&window)?;
    let engine = state.media.lock().map_err(|e| e.to_string())?;
    if let Some(engine) = engine.as_ref() {
        update_control(&engine.control, position_seconds, playing, volume, muted)?;
    }
    Ok(())
}

#[tauri::command]
pub fn audio_stop(
    window: WebviewWindow,
    state: tauri::State<'_, AudioManager>,
) -> Result<(), String> {
    authorize(&window)?;
    let engine = state.media.lock().map_err(|e| e.to_string())?.take();
    stop_engine(engine);
    Ok(())
}

#[tauri::command]
pub fn audio_stop_timer(
    window: WebviewWindow,
    state: tauri::State<'_, AudioManager>,
) -> Result<(), String> {
    authorize(&window)?;
    let engine = state.timer.lock().map_err(|e| e.to_string())?.take();
    stop_engine(engine);
    Ok(())
}

#[tauri::command]
pub fn audio_playback_state(
    window: WebviewWindow,
    state: tauri::State<'_, AudioManager>,
) -> Result<Option<PlaybackSnapshot>, String> {
    authorize(&window)?;
    let engine = state.media.lock().map_err(|e| e.to_string())?;
    Ok(engine.as_ref().map(|engine| {
        let state = engine
            .control
            .state
            .lock()
            .expect("audio control mutex poisoned");
        PlaybackSnapshot {
            position_seconds: state.position_frames as f64 / f64::from(state.sample_rate),
            playing: !state.paused && !state.ended,
            ended: state.ended,
            error: state.failed,
        }
    }))
}

fn authorize(window: &WebviewWindow) -> Result<(), String> {
    if !window.label().starts_with("presentation-") && window.label() != "main" {
        return Err("Audio controls are unavailable in this window".into());
    }
    Ok(())
}

fn output_devices() -> Result<Vec<AudioOutputDevice>, String> {
    let host = cpal::default_host();
    let default_device = host.default_output_device();
    let default_id = default_device.as_ref().and_then(|device| device.id().ok());
    let default_fallback = default_device.clone();
    let mut devices = match host.output_devices() {
        Ok(devices) => devices.collect::<Vec<_>>(),
        Err(error) => match default_device {
            Some(device) => vec![device],
            None => return Err(error.to_string()),
        },
    };
    if devices.is_empty()
        && let Some(device) = default_fallback
    {
        devices.push(device);
    }
    Ok(devices
        .into_iter()
        .filter_map(|device| {
            let id = device.id().ok()?;
            let max_channels = device
                .supported_output_configs()
                .ok()?
                .filter(|config| !config.sample_format().is_dsd() && config.channels() >= 2)
                .filter_map(|config| config.try_with_sample_rate(samplerlib::shared::SAMPLE_RATE))
                .map(|config| config.channels())
                .max()?;
            Some(AudioOutputDevice {
                id: id.to_string(),
                name: device.to_string(),
                max_channels,
                is_default: default_id.as_ref() == Some(&id),
            })
        })
        .collect())
}

fn select_output(
    device_id: Option<&str>,
    channel_start: u16,
) -> Result<(Device, SupportedStreamConfig, u16), String> {
    let host = cpal::default_host();
    let device = match device_id {
        Some(id) if !id.is_empty() => {
            let id = cpal::DeviceId::from_str(id).map_err(|e| e.to_string())?;
            host.device_by_id(&id)
                .ok_or_else(|| "Selected audio interface is unavailable".to_owned())?
        }
        _ => host
            .default_output_device()
            .ok_or_else(|| "No audio output is available".to_owned())?,
    };
    let required_channels = channel_start
        .checked_add(2)
        .ok_or("Invalid output channel pair")?;
    let configs = device
        .supported_output_configs()
        .map_err(|e| e.to_string())?;
    let config = configs
        .filter(|config| {
            config.channels() >= required_channels
                && matches!(
                    config.sample_format(),
                    SampleFormat::F32 | SampleFormat::I16 | SampleFormat::U16
                )
        })
        .min_by_key(|config| {
            let format_rank = match config.sample_format() {
                SampleFormat::F32 => 0,
                SampleFormat::I16 => 1,
                SampleFormat::U16 => 2,
                _ => 3,
            };
            (config.channels(), format_rank)
        })
        .ok_or_else(|| {
            "The selected interface does not support this stereo channel pair".to_owned()
        })?;
    let sample_rate = if config.min_sample_rate() <= 48_000 && config.max_sample_rate() >= 48_000 {
        48_000
    } else {
        config.max_sample_rate()
    };
    Ok((device, config.with_sample_rate(sample_rate), channel_start))
}

fn build_stream(
    device: &Device,
    config: SupportedStreamConfig,
    control: Arc<PlaybackControl>,
) -> Result<Stream, String> {
    let stream_config = config.config();
    let channels = usize::from(stream_config.channels);
    let channel_start = control
        .state
        .lock()
        .map_err(|e| e.to_string())?
        .channel_start;
    let error_control = control.clone();
    let on_error = move |error| {
        if let Ok(mut state) = error_control.state.lock() {
            state.failed = true;
            state.paused = true;
        }
        eprintln!("Native audio output failed: {error}");
    };
    let stream = match config.sample_format() {
        SampleFormat::F32 => build_typed_stream::<f32>(
            device,
            stream_config,
            channels,
            channel_start,
            control,
            on_error,
        ),
        SampleFormat::I16 => build_typed_stream::<i16>(
            device,
            stream_config,
            channels,
            channel_start,
            control,
            on_error,
        ),
        SampleFormat::U16 => build_typed_stream::<u16>(
            device,
            stream_config,
            channels,
            channel_start,
            control,
            on_error,
        ),
        _ => Err("The selected audio output uses an unsupported sample format".into()),
    }?;
    Ok(stream)
}

fn build_typed_stream<T>(
    device: &Device,
    config: StreamConfig,
    channels: usize,
    channel_start: usize,
    control: Arc<PlaybackControl>,
    on_error: impl FnMut(cpal::Error) + Send + 'static,
) -> Result<Stream, String>
where
    T: SizedSample + FromSample<f32>,
{
    device
        .build_output_stream::<T, _, _>(
            config,
            move |output: &mut [T], _| {
                output.fill(T::from_sample(0.0));
                let Ok(mut state) = control.state.lock() else {
                    return;
                };
                if state.paused || state.ended || state.stopped {
                    return;
                }
                for frame in output.chunks_mut(channels) {
                    let Some(samples) = state.samples.pop_front() else {
                        if state.decoder_eof {
                            state.ended = true;
                        }
                        break;
                    };
                    if channel_start + 1 < frame.len() && !state.muted {
                        frame[channel_start] = T::from_sample(samples[0] * state.volume);
                        frame[channel_start + 1] = T::from_sample(samples[1] * state.volume);
                    }
                    state.position_frames += 1;
                }
            },
            on_error,
            None,
        )
        .map_err(|e| e.to_string())
}

fn update_control(
    control: &PlaybackControl,
    position_seconds: Option<f64>,
    playing: bool,
    volume: f32,
    muted: bool,
) -> Result<(), String> {
    let mut state = control.state.lock().map_err(|e| e.to_string())?;
    state.paused = !playing;
    state.volume = volume.clamp(0.0, 1.0);
    state.muted = muted;
    if let Some(position) = position_seconds {
        if !position.is_finite() || position < 0.0 {
            return Err("Invalid playback position".into());
        }
        state.seek_to = Some(position);
        state.position_frames = (position * f64::from(state.sample_rate)) as u64;
        state.samples.clear();
        state.ended = false;
        state.decoder_eof = false;
    }
    Ok(())
}

async fn download_media(
    window: &WebviewWindow,
    media_id: &str,
    asset_id: &str,
) -> Result<PathBuf, String> {
    if media_id.is_empty() || asset_id.is_empty() || media_id.len() > 128 || asset_id.len() > 128 {
        return Err("Invalid uploaded media identifier".into());
    }
    if let Some(cached_path) =
        super::offline_media::find_cached_media_asset_path(window.app_handle(), asset_id)?
    {
        let temporary_path =
            std::env::temp_dir().join(format!("worshipviewer-audio-{}.media", Uuid::new_v4()));
        if let Err(error) = fs::copy(cached_path, &temporary_path) {
            let _ = fs::remove_file(&temporary_path);
            return Err(error.to_string());
        }
        return Ok(temporary_path);
    }
    let mut url = super::app_origin(window)?;
    url.path_segments_mut()
        .map_err(|_| "Invalid media service URL".to_owned())?
        .extend(["api", "v1", "media", media_id, "assets", asset_id, "data"]);
    let webview_host = window
        .url()
        .ok()
        .and_then(|current| current.host_str().map(str::to_owned));
    let cookies = window.cookies().map_err(|e| e.to_string())?;
    let cookie_header = cookies
        .iter()
        .filter(|cookie| cookie_applies_to_url_for_host(cookie, &url, webview_host.as_deref()))
        .map(|cookie| format!("{}={}", cookie.name(), cookie.value()))
        .collect::<Vec<_>>()
        .join("; ");
    let client = reqwest::Client::builder()
        .build()
        .map_err(|e| e.to_string())?;
    let mut response = client
        .get(url)
        .header(reqwest::header::COOKIE, cookie_header)
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if !response.status().is_success() {
        return Err(format!(
            "Could not load uploaded media ({})",
            response.status()
        ));
    }
    let path = std::env::temp_dir().join(format!("worshipviewer-audio-{}.media", Uuid::new_v4()));
    let mut file = File::create(&path).map_err(|e| e.to_string())?;
    let result = async {
        while let Some(chunk) = response.chunk().await.map_err(|e| e.to_string())? {
            file.write_all(&chunk).map_err(|e| e.to_string())?;
        }
        file.flush().map_err(|e| e.to_string())
    }
    .await;
    if result.is_err() {
        let _ = fs::remove_file(&path);
    }
    result?;
    Ok(path)
}

async fn download_song_track(window: &WebviewWindow, song_id: &str) -> Result<PathBuf, String> {
    let mut url = super::app_origin(window)?;
    url.path_segments_mut()
        .map_err(|_| "Invalid song track URL".to_owned())?
        .extend(["api", "v1", "songs", song_id, "track", "data"]);
    let webview_host = window
        .url()
        .ok()
        .and_then(|current| current.host_str().map(str::to_owned));
    let cookies = window.cookies().map_err(|e| e.to_string())?;
    let cookie_header = cookies
        .iter()
        .filter(|cookie| cookie_applies_to_url_for_host(cookie, &url, webview_host.as_deref()))
        .map(|cookie| format!("{}={}", cookie.name(), cookie.value()))
        .collect::<Vec<_>>()
        .join("; ");
    let client = reqwest::Client::builder()
        .build()
        .map_err(|e| e.to_string())?;
    let mut response = client
        .get(url)
        .header(reqwest::header::COOKIE, cookie_header)
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if !response.status().is_success() {
        return Err(format!("Could not load song track ({})", response.status()));
    }
    let path = std::env::temp_dir().join(format!("worshipviewer-track-{}.mp3", Uuid::new_v4()));
    let mut file = File::create(&path).map_err(|e| e.to_string())?;
    let result = async {
        while let Some(chunk) = response.chunk().await.map_err(|e| e.to_string())? {
            file.write_all(&chunk).map_err(|e| e.to_string())?;
        }
        file.flush().map_err(|e| e.to_string())
    }
    .await;
    if result.is_err() {
        let _ = fs::remove_file(&path);
    }
    result?;
    Ok(path)
}

#[cfg(test)]
fn cookie_applies_to_url(cookie: &cookie::Cookie<'_>, url: &url::Url) -> bool {
    cookie_applies_to_url_for_host(cookie, url, url.host_str())
}

pub(super) fn cookie_applies_to_url_for_host(
    cookie: &cookie::Cookie<'_>,
    url: &url::Url,
    webview_host: Option<&str>,
) -> bool {
    let Some(host) = url.host_str() else {
        return false;
    };
    let host_matches = match cookie.domain() {
        Some(raw_domain) => {
            let domain = raw_domain.trim_start_matches('.');
            host.eq_ignore_ascii_case(domain)
                || (raw_domain.starts_with('.')
                    && host
                        .to_ascii_lowercase()
                        .ends_with(&format!(".{}", domain.to_ascii_lowercase())))
        }
        // A host-only cookie applies to the host that served the current webview.
        None => webview_host.is_some_and(|webview_host| host.eq_ignore_ascii_case(webview_host)),
    };
    if !host_matches {
        return false;
    }

    let request_path = url.path();
    let cookie_path = cookie
        .path()
        .filter(|path| path.starts_with('/'))
        .unwrap_or("/");
    let path_matches = request_path == cookie_path
        || request_path
            .strip_prefix(cookie_path)
            .is_some_and(|suffix| cookie_path.ends_with('/') || suffix.starts_with('/'));
    if !path_matches {
        return false;
    }

    if !cookie.secure().unwrap_or(false) || url.scheme() == "https" {
        return true;
    }

    let local_host = host.trim_start_matches('[').trim_end_matches(']');
    host.eq_ignore_ascii_case("localhost")
        || local_host
            .parse::<IpAddr>()
            .is_ok_and(|address| address.is_loopback())
}

fn decode_loop(path: PathBuf, control: Arc<PlaybackControl>) {
    let file = match File::open(&path) {
        Ok(file) => file,
        Err(error) => {
            eprintln!("Could not open uploaded media: {error}");
            mark_failed(&control);
            let _ = fs::remove_file(path);
            return;
        }
    };
    let stream = MediaSourceStream::new(Box::new(file), MediaSourceStreamOptions::default());
    let probed = match get_probe().format(
        &Hint::new(),
        stream,
        &FormatOptions::default(),
        &MetadataOptions::default(),
    ) {
        Ok(probed) => probed,
        Err(error) => {
            eprintln!("Could not read uploaded media: {error}");
            mark_failed(&control);
            let _ = fs::remove_file(path);
            return;
        }
    };
    let mut format = probed.format;
    let Some(track) = format
        .tracks()
        .iter()
        .find(|track| track.codec_params.channels.is_some())
    else {
        eprintln!("Uploaded media has no audio track");
        mark_failed(&control);
        let _ = fs::remove_file(path);
        return;
    };
    let track_id = track.id;
    let source_rate = track.codec_params.sample_rate.unwrap_or(48_000);
    let output_rate = control
        .state
        .lock()
        .map(|state| state.sample_rate)
        .unwrap_or(48_000);
    let mut resampler = match StreamingResampler::new(source_rate, output_rate) {
        Ok(resampler) => resampler,
        Err(error) => {
            eprintln!("Could not initialize uploaded media resampler: {error}");
            mark_failed(&control);
            let _ = fs::remove_file(path);
            return;
        }
    };
    let decoder = get_codecs().make(&track.codec_params, &DecoderOptions::default());
    let mut decoder = match decoder {
        Ok(decoder) => decoder,
        Err(error) => {
            eprintln!("Could not decode uploaded media: {error}");
            mark_failed(&control);
            let _ = fs::remove_file(path);
            return;
        }
    };
    let mut sample_buffer: Option<SampleBuffer<f32>> = None;
    let mut packet_samples: VecDeque<[f32; 2]> = VecDeque::new();
    'decode: loop {
        let (seek_to, paused, stopped, buffered, decoder_eof, looped) = match control.state.lock() {
            Ok(mut state) => (
                state.seek_to.take(),
                state.paused,
                state.stopped,
                state.samples.len(),
                state.decoder_eof,
                state.looped,
            ),
            Err(_) => break,
        };
        if stopped {
            break;
        }
        if let Some(position) = seek_to {
            if format
                .seek(
                    SeekMode::Accurate,
                    SeekTo::Time {
                        time: Time::from(position),
                        track_id: Some(track_id),
                    },
                )
                .is_err()
            {
                mark_failed(&control);
                continue;
            }
            decoder.reset();
            packet_samples.clear();
            sample_buffer = None;
            resampler.reset();
            if let Ok(mut state) = control.state.lock() {
                state.decoder_eof = false;
            }
        }
        if paused || buffered >= output_rate as usize * 3 {
            thread::sleep(Duration::from_millis(8));
            continue;
        }
        if !packet_samples.is_empty() {
            if let Ok(mut state) = control.state.lock() {
                let queue_capacity = state.sample_rate as usize * 3;
                let transfer_count = packet_samples
                    .len()
                    .min(queue_capacity.saturating_sub(state.samples.len()))
                    .min(MAX_QUEUE_TRANSFER_FRAMES);
                for _ in 0..transfer_count {
                    if let Some(sample) = packet_samples.pop_front() {
                        state.samples.push_back(sample);
                    }
                }
            }
            continue;
        }
        if decoder_eof {
            thread::sleep(Duration::from_millis(10));
            continue;
        }
        let packet = match format.next_packet() {
            Ok(packet) => packet,
            Err(error) => {
                let end_of_stream = is_end_of_stream(&error);
                if end_of_stream
                    && looped
                    && let Err(error) = resampler.finish(&mut packet_samples)
                {
                    eprintln!("Could not flush uploaded media resampler: {error}");
                    mark_failed(&control);
                    break 'decode;
                }
                if end_of_stream
                    && looped
                    && format
                        .seek(
                            SeekMode::Accurate,
                            SeekTo::Time {
                                time: Time::from(0.0),
                                track_id: Some(track_id),
                            },
                        )
                        .is_ok()
                {
                    decoder.reset();
                    sample_buffer = None;
                    resampler.reset();
                    if let Ok(mut state) = control.state.lock() {
                        state.decoder_eof = false;
                        state.ended = false;
                    }
                    continue;
                }
                if end_of_stream && let Err(error) = resampler.finish(&mut packet_samples) {
                    eprintln!("Could not flush uploaded media resampler: {error}");
                    mark_failed(&control);
                    break 'decode;
                }
                if let Ok(mut state) = control.state.lock() {
                    state.decoder_eof = true;
                    state.failed = !end_of_stream || looped;
                }
                thread::sleep(Duration::from_millis(15));
                continue;
            }
        };
        if packet.track_id() != track_id {
            continue;
        }
        let decoded = match decoder.decode(&packet) {
            Ok(decoded) => decoded,
            Err(DecodeError::DecodeError(_)) => continue,
            Err(_) => {
                if let Ok(mut state) = control.state.lock() {
                    state.decoder_eof = true;
                }
                continue;
            }
        };
        let channels = decoded.spec().channels.count();
        let duration = decoded.capacity() as u64;
        let buffer = sample_buffer
            .get_or_insert_with(|| SampleBuffer::<f32>::new(duration, *decoded.spec()));
        buffer.copy_interleaved_ref(decoded);
        let samples = buffer.samples();
        let frames = samples.len() / channels;
        for frame in 0..frames {
            let left = samples[frame * channels];
            let right = if channels > 1 {
                samples[frame * channels + 1]
            } else {
                left
            };
            if let Err(error) = resampler.push([left, right], &mut packet_samples) {
                eprintln!("Could not resample uploaded media: {error}");
                mark_failed(&control);
                break 'decode;
            }
        }
    }
    let _ = fs::remove_file(path);
}

fn is_end_of_stream(error: &DecodeError) -> bool {
    matches!(
        error,
        DecodeError::IoError(error) if error.kind() == std::io::ErrorKind::UnexpectedEof
    )
}

fn stop_engine(engine: Option<AudioEngine>) {
    if let Some(engine) = engine
        && let Ok(mut state) = engine.control.state.lock()
    {
        state.stopped = true;
    }
}

fn mark_failed(control: &PlaybackControl) {
    if let Ok(mut state) = control.state.lock() {
        state.failed = true;
        state.paused = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cookie::Cookie;

    #[test]
    fn distinguishes_end_of_stream_from_decode_errors() {
        assert!(is_end_of_stream(&DecodeError::IoError(
            std::io::Error::from(std::io::ErrorKind::UnexpectedEof)
        )));
        assert!(!is_end_of_stream(&DecodeError::IoError(
            std::io::Error::other("file read failed")
        )));
        assert!(!is_end_of_stream(&DecodeError::DecodeError(
            "malformed data"
        )));
    }

    #[test]
    fn cookie_scope_matches_webkit_domains_with_a_leading_dot() {
        let cookie = Cookie::build(("sso_session", "opaque"))
            .domain(".app.worshipviewer.com")
            .path("/")
            .secure(true)
            .build();
        let url = url::Url::parse("https://app.worshipviewer.com/api/v1/media").unwrap();

        assert!(cookie_applies_to_url(&cookie, &url));
    }

    #[test]
    fn cookie_scope_rejects_other_hosts_and_paths() {
        let cookie = Cookie::build(("sso_session", "opaque"))
            .domain(".app.worshipviewer.com")
            .path("/api/v1")
            .secure(true)
            .build();
        let other_host = url::Url::parse("https://example.com/api/v1/media").unwrap();
        let other_path = url::Url::parse("https://app.worshipviewer.com/auth/native").unwrap();

        assert!(!cookie_applies_to_url(&cookie, &other_host));
        assert!(!cookie_applies_to_url(&cookie, &other_path));
    }

    fn wav_mono_48khz(duration_ms: usize) -> Vec<u8> {
        let frame_count = duration_ms * 48;
        let data_len = (frame_count * 2) as u32;
        let mut wav = Vec::with_capacity(44 + data_len as usize);
        wav.extend_from_slice(b"RIFF");
        wav.extend_from_slice(&(36 + data_len).to_le_bytes());
        wav.extend_from_slice(b"WAVEfmt ");
        wav.extend_from_slice(&16u32.to_le_bytes());
        wav.extend_from_slice(&1u16.to_le_bytes());
        wav.extend_from_slice(&1u16.to_le_bytes());
        wav.extend_from_slice(&48_000u32.to_le_bytes());
        wav.extend_from_slice(&96_000u32.to_le_bytes());
        wav.extend_from_slice(&2u16.to_le_bytes());
        wav.extend_from_slice(&16u16.to_le_bytes());
        wav.extend_from_slice(b"data");
        wav.extend_from_slice(&data_len.to_le_bytes());
        for frame in 0..frame_count {
            let sample = (i16::MAX as f32
                * 0.5
                * (frame as f32 * 440.0 * std::f32::consts::TAU / 48_000.0).sin())
                as i16;
            wav.extend_from_slice(&sample.to_le_bytes());
        }
        wav
    }

    #[test]
    fn resamples_44100_hz_audio_to_48000_hz_without_changing_pitch_or_duration() {
        const SOURCE_RATE: u32 = 44_100;
        const OUTPUT_RATE: u32 = 48_000;
        const FREQUENCY_HZ: f32 = 440.0;

        let mut resampler = StreamingResampler::new(SOURCE_RATE, OUTPUT_RATE).unwrap();
        let mut output = VecDeque::new();
        for frame in 0..SOURCE_RATE {
            let sample = 0.5
                * (frame as f32 * FREQUENCY_HZ * std::f32::consts::TAU / SOURCE_RATE as f32).sin();
            resampler.push([sample, sample], &mut output).unwrap();
        }
        resampler.finish(&mut output).unwrap();

        assert_eq!(output.len(), OUTPUT_RATE as usize);
        let stable_output = output.iter().skip(1_000).take(output.len() - 2_000);
        let rms = (stable_output
            .map(|frame| f64::from(frame[0]).powi(2))
            .sum::<f64>()
            / (OUTPUT_RATE - 2_000) as f64)
            .sqrt();
        assert!((0.34..0.36).contains(&rms));

        let positive_crossings = output
            .iter()
            .skip(1_000)
            .zip(output.iter().skip(1_001))
            .take(OUTPUT_RATE as usize - 2_001)
            .filter(|(before, after)| before[0] <= 0.0 && after[0] > 0.0)
            .count();
        assert!(
            (421..=423).contains(&positive_crossings),
            "expected about 422 crossings in the stable signal region, got {positive_crossings}"
        );
    }

    #[test]
    fn decodes_uploaded_wav_to_stereo_output_frames() {
        let path =
            std::env::temp_dir().join(format!("worshipviewer-audio-test-{}.wav", Uuid::new_v4()));
        fs::write(&path, wav_mono_48khz(500)).unwrap();
        let control = Arc::new(PlaybackControl {
            state: Mutex::new(PlaybackState {
                samples: VecDeque::new(),
                sample_rate: 48_000,
                channel_start: 0,
                looped: false,
                position_frames: 0,
                paused: false,
                muted: false,
                volume: 1.0,
                seek_to: None,
                ended: false,
                decoder_eof: false,
                stopped: false,
                failed: false,
            }),
        });
        let decoder_control = control.clone();
        let decoder = thread::spawn(move || decode_loop(path, decoder_control));
        for _ in 0..100 {
            if control.state.lock().unwrap().samples.len() >= 1024 {
                break;
            }
            thread::sleep(Duration::from_millis(5));
        }
        let state = control.state.lock().unwrap();
        assert!(state.samples.len() >= 1024);
        assert!(
            state
                .samples
                .iter()
                .any(|frame| frame[0].abs() > 0.1 && frame[0] == frame[1])
        );
        drop(state);
        control.state.lock().unwrap().stopped = true;
        decoder.join().unwrap();
    }
}
