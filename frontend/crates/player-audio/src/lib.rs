use samplerlib::{cuebank::CueBank, sample::Sample, sampler::*};
use serde::{Deserialize, Serialize};
use std::{
    cell::Cell,
    collections::HashMap,
    sync::{Arc, Mutex},
};
use typed_arena::Arena;

#[derive(Default)]
struct EngineState {
    pause_after_release: Cell<bool>,
    samples: Arena<Sample>,
    recordings: Arena<Arc<Sample>>,
    cues: Arena<Vec<StereoFrame>>,
    sections: Arena<Vec<GuideSection>>,
}

impl EngineState {
    fn start(&self, sampler: &mut Sampler<'_>) -> Result<(), SamplerError> {
        sampler.start()?;
        self.pause_after_release.set(false);
        Ok(())
    }

    fn pause_when_silent(&self, sampler: &mut Sampler<'_>) -> Result<(), SamplerError> {
        // Pausing freezes all buses. The pad can still have releasing voices
        // after its playback toggle is off.
        let releasing = sampler.snapshot().pad_active;
        self.pause_after_release.set(releasing);
        if !releasing {
            sampler.pause()?;
        }
        Ok(())
    }
}

self_cell::self_cell!(
    struct Engine {
        owner: EngineState,
        #[not_covariant]
        dependent: Sampler,
    }
);

/// The arena keeps PCM addresses stable across registrations and frees everything
/// after the last output and control handle have dropped the sampler.
#[derive(Clone)]
pub struct Source(Arc<Mutex<Engine>>);

impl Source {
    fn edit<T>(
        &self,
        f: impl for<'a> FnOnce(&'a EngineState, &mut Sampler<'a>) -> Result<T, SamplerError>,
    ) -> Result<T, String> {
        self.0
            .lock()
            .map_err(|_| "Sampler unavailable")?
            .with_dependent_mut(f)
            .map_err(|e| e.to_string())
    }
}

impl AudioSource for Source {
    fn render(&mut self, block: AudioBlock<'_>) {
        // Never block a device callback on asset registration.
        if let Ok(mut engine) = self.0.try_lock() {
            engine.with_dependent_mut(|state, sampler| {
                sampler.render(block);
                if state.pause_after_release.get() && !sampler.snapshot().pad_active {
                    state.pause_after_release.set(false);
                    let _ = sampler.pause();
                }
            });
        } else {
            for bus in block.into_slices() {
                bus.fill([0.; 2]);
            }
        }
    }
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "camelCase")]
pub struct Section {
    pub name: String,
    pub bars: u32,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Song {
    pub song_id: String,
    pub tempo: Option<f64>,
    pub time: Option<[u32; 2]>,
    pub key_level: Option<u8>,
    #[serde(default)]
    pub sections: Vec<Section>,
}

impl Song {
    fn bpm(&self) -> Result<Bpm, String> {
        bpm(self.tempo.unwrap_or(120.))
    }
    fn key(&self) -> Key {
        Key::from_int(self.key_level.unwrap_or(0).min(11))
    }
    fn meter(&self) -> Meter {
        if self.time == Some([6, 8]) {
            Meter::SixEight
        } else {
            Meter::FourFour
        }
    }
}

fn bpm(value: f64) -> Result<Bpm, String> {
    Bpm::new(value.clamp(20., 400.)).map_err(|e| e.to_string())
}

pub struct Recording {
    pub tempo: f64,
    pub key: u8,
    pub offset_samples: f64,
    pub sample_rate: u32,
    pub offset_beats: f64,
    pub sections: Vec<Section>,
    pub count_in: bool,
}

fn signed(value: f64) -> Result<i64, String> {
    if !(i64::MIN as f64..-(i64::MIN as f64)).contains(&value) {
        return Err("Invalid track offset".into());
    }
    Ok(value as i64)
}

struct Backing {
    id: Uuid,
    sections: Vec<Section>,
    count_in: bool,
}

#[derive(Clone, Copy, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlaybackSnapshot {
    pub click: bool,
    pub guide: bool,
    pub pad: bool,
    pub track: bool,
    pub track_section_index: Option<usize>,
}

pub struct Player {
    source: Source,
    observer: Arc<Mutex<SamplerObserver>>,
    controller: SamplerController,
    pads: [Option<Uuid>; 12],
    tracks: HashMap<String, Backing>,
    guides: HashMap<(Option<Uuid>, Meter, Vec<Section>), Uuid>,
    song: Song,
    playback: PlaybackSnapshot,
    active: Option<Uuid>,
    levels: [Option<f32>; 4],
    audible: bool,
}

impl Player {
    pub fn new(hard: Sample, soft: Sample, mut bank: CueBank) -> Result<Self, String> {
        if !bank.contains("slowly-build")
            && let Some(swell) = bank.get("swell").cloned()
        {
            bank.insert("slowly-build", swell)
                .map_err(|e| e.to_string())?;
        }
        let source = Source(Arc::new(Mutex::new(Engine::new(
            EngineState::default(),
            |_| Sampler::new(),
        ))));
        let (observer, controller) = source.edit(|assets, s| {
            s.click_register_hard(assets.samples.alloc(hard).stereo_frames());
            s.click_register_soft(assets.samples.alloc(soft).stereo_frames());
            for (name, cue) in bank.iter() {
                let samples = assets
                    .cues
                    .alloc(cue.samples.iter().map(|&v| [v; 2]).collect());
                s.register_named_cue(
                    Cue {
                        id: Uuid::new_v4(),
                        samples,
                    },
                    name,
                    cue.anchor_sample,
                )?;
            }
            s.playback(PlaybackCommand::SetMuted(Bus::Click, true))?;
            s.playback(PlaybackCommand::SetGuideEnabled(false))?;
            Ok((s.observer().unwrap(), s.controller().unwrap()))
        })?;
        Ok(Self {
            source,
            observer: Arc::new(Mutex::new(observer)),
            controller,
            pads: [None; 12],
            tracks: HashMap::new(),
            guides: HashMap::new(),
            song: Song::default(),
            playback: PlaybackSnapshot::default(),
            active: None,
            levels: [None; 4],
            audible: true,
        })
    }

    pub fn source(&self) -> Source {
        self.source.clone()
    }

    pub fn control(&mut self, command: SamplerCommand) -> Result<(), String> {
        self.controller
            .try_send(command)
            .map(|_| ())
            .map_err(|e| e.to_string())
    }

    pub fn mix(&mut self, levels: [f32; 4]) -> Result<(), String> {
        for (bus, level) in Bus::ALL.into_iter().zip(levels) {
            let level = level.clamp(0., 1.);
            if self.levels[bus as usize] != Some(level) {
                self.control(SamplerCommand::Playback(PlaybackCommand::SetVolume(
                    bus, level,
                )))?;
                self.levels[bus as usize] = Some(level);
            }
        }
        Ok(())
    }

    pub fn register_pad(&mut self, index: usize, sample: Sample) -> Result<(), String> {
        let slot = self.pads.get_mut(index).ok_or("Unsupported pad preset")?;
        if slot.is_some() {
            return Ok(());
        }
        let id = Uuid::new_v4();
        self.source.edit(|a, s| {
            s.pad_register(Pad {
                id,
                key: Key::Fs,
                loop_crossfade_frames: 54384.min(sample.frames() / 2),
                gain_db: if index == 0 { 7. } else { 0. },
                samples: a.samples.alloc(sample).stereo_frames(),
                ..Default::default()
            })?;
            if index == 0 {
                s.pad_select(id)?;
            }
            Ok(())
        })?;
        *slot = Some(id);
        Ok(())
    }

    pub fn select_pad(&self, index: usize) -> Result<(), String> {
        let id = self
            .pads
            .get(index)
            .copied()
            .flatten()
            .ok_or("Pad preset unavailable")?;
        self.source.edit(|_, s| s.pad_select(id))
    }

    pub fn has_track(&self, id: &str) -> bool {
        self.tracks.contains_key(id)
    }

    pub fn register_track(
        &mut self,
        key: String,
        recording: Recording,
        sample: impl Into<Arc<Sample>>,
    ) -> Result<(), String> {
        if self.has_track(&key) {
            return Ok(());
        }
        let id = Uuid::new_v4();
        let offset = signed(
            (recording.offset_samples * f64::from(SAMPLE_RATE) / f64::from(recording.sample_rate))
                .round(),
        )?;
        let beats = signed(recording.offset_beats)?;
        let bpm = bpm(recording.tempo)?;
        let sample = sample.into();
        self.source.edit(|a, s| {
            s.track_register(Track {
                id,
                bpm,
                key: Key::from_int(recording.key.min(11)),
                meter: self.song.meter(),
                offset_frames_till_first_beat: offset,
                offset_beats_till_first_bar: beats,
                samples: a.recordings.alloc(sample).stereo_frames(),
            })
        })?;
        self.tracks.insert(
            key,
            Backing {
                id,
                sections: recording.sections,
                count_in: recording.count_in,
            },
        );
        Ok(())
    }

    fn guide(
        &mut self,
        track: Option<Uuid>,
        meter: Meter,
        sections: Vec<Section>,
    ) -> Result<Option<Uuid>, String> {
        if sections.is_empty() {
            return Ok(None);
        }
        let key = (track, meter, sections);
        if let Some(id) = self.guides.get(&key) {
            return Ok(Some(*id));
        }
        let sections = key
            .2
            .iter()
            .map(|section| {
                i32::try_from(section.bars)
                    .ok()
                    .filter(|n| *n > 0)
                    .and_then(|n| n.checked_mul(i32::from(meter.beats_per_bar())))
                    .map(GuideSection::new)
                    .ok_or("Invalid guide section length")
            })
            .collect::<Result<Vec<_>, _>>()?;
        let id = Uuid::new_v4();
        self.source.edit(|a, s| {
            let sections = a.sections.alloc(sections);
            s.guide_register(Guide {
                id,
                track_id: track,
                sections,
            })?;
            for (section, label) in sections.iter().zip(&key.2) {
                s.set_section_name(section.id, &label.name)?;
            }
            Ok(())
        })?;
        self.guides.insert(key, id);
        Ok(Some(id))
    }

    fn standalone(&mut self) -> Result<Option<Uuid>, String> {
        self.guide(None, self.song.meter(), self.song.sections.clone())
    }

    pub fn configure(&mut self, song: Song) -> Result<(), String> {
        if self.song == song {
            return Ok(());
        }
        let bpm = song.bpm()?;
        let changed = self.song.song_id != song.song_id;
        let switch = self.playback.guide
            && !self.playback.track
            && (changed
                || self.song.sections != song.sections
                || self.song.meter() != song.meter());
        let guide = if switch {
            self.guide(None, song.meter(), song.sections.clone())?
        } else {
            None
        };
        self.source.edit(|_, s| {
            s.set_bpm(bpm);
            s.set_meter(song.meter());
            s.set_key(song.key());
            if switch {
                s.guide_switch(guide)?;
                if changed && guide.is_none() {
                    s.playback(PlaybackCommand::CountIn(None))?;
                }
            }
            Ok(())
        })?;
        self.song = song;
        Ok(())
    }

    pub fn launch(
        &mut self,
        key: &str,
        song: Song,
        audible: bool,
        linked: bool,
    ) -> Result<(), String> {
        let t = self.tracks.get(key).ok_or("Song track is not registered")?;
        let track = t.id;
        let guide_count_in =
            t.count_in || (self.playback.guide && self.song.song_id != song.song_id);
        let guide = self.guide(Some(track), song.meter(), t.sections.clone())?;
        let launch = Launch {
            track,
            guide,
            key: song.key(),
            bpm: song.bpm()?,
            meter: song.meter(),
            audible,
            guide_count_in,
        };
        self.source.edit(|state, s| {
            // A plain selection can be cancelled by Stop before the next downbeat.
            // Reserve a coordinated launch only for a song change during playback.
            if self.playback.track && self.song.song_id != song.song_id {
                s.playback(PlaybackCommand::Launch(launch))?;
            } else {
                s.schedule_transition(Transition {
                    track: PendingSwitch::Start(track),
                    guide: guide.into(),
                    ..Default::default()
                })?;
                s.set_key(launch.key);
                s.set_bpm(launch.bpm);
                s.set_meter(launch.meter);
                s.playback(PlaybackCommand::SetMuted(Bus::Track, !audible))?;
                if guide_count_in && guide.is_none() && !linked && !self.playback.guide {
                    s.playback(PlaybackCommand::CountIn(None))?;
                }
                state.start(s)?;
            }
            if linked {
                s.playback(PlaybackCommand::SetGuideEnabled(true))?;
            }
            Ok(())
        })?;
        self.song = song;
        self.playback.guide |= linked;
        self.playback.track = true;
        self.playback.track_section_index = None;
        self.active = Some(track);
        self.audible = audible;
        Ok(())
    }

    pub fn switch_track(&mut self, key: &str) -> Result<(), String> {
        if self.snapshot().track && !self.is_active(key) {
            self.launch(key, self.song.clone(), self.audible, false)?;
        }
        Ok(())
    }

    fn is_active(&self, key: &str) -> bool {
        self.tracks
            .get(key)
            .is_some_and(|t| Some(t.id) == self.active)
    }

    pub fn stop_track(&mut self) -> Result<(), String> {
        if !self.playback.track {
            return Ok(());
        }
        let guide = if self.playback.guide {
            self.standalone()?
        } else {
            None
        };
        self.source.edit(|state, s| {
            s.playback(PlaybackCommand::SetMuted(Bus::Track, true))?;
            s.track_switch(None)?;
            s.guide_switch(guide)?;
            if !self.playback.guide && !self.playback.click && !self.playback.pad {
                state.pause_when_silent(s)?;
            }
            Ok(())
        })?;
        self.playback.track = false;
        self.active = None;
        self.playback.track_section_index = None;
        Ok(())
    }

    pub fn toggle(&mut self, channel: &str, key: &str) -> Result<(), String> {
        let mut next = self.playback;
        match channel {
            "linked" if next.track && next.guide => {
                self.toggle("guide", "")?;
                return self.stop_track();
            }
            "linked" if next.track && self.audible && self.is_active(key) => {
                return self.toggle("guide_section", "");
            }
            "track" | "track_silent" if next.track => return self.stop_track(),
            "track" | "track_silent" | "linked" => {
                return self.launch(
                    key,
                    self.song.clone(),
                    channel != "track_silent",
                    channel == "linked",
                );
            }
            "click" => next.click = !next.click,
            "guide" | "guide_section" => next.guide = !next.guide,
            "pad" => next.pad = !next.pad,
            _ => return Err("Unsupported sampler channel".into()),
        }
        let guide = if next.guide && !next.track && !self.playback.guide {
            self.standalone()?
        } else {
            None
        };
        self.source.edit(|state, s| {
            if next.click != self.playback.click {
                s.playback(PlaybackCommand::SetMuted(Bus::Click, !next.click))?;
            }
            if next.pad != self.playback.pad {
                s.pad_set_active(next.pad);
            }
            if next.guide != self.playback.guide {
                if !next.track {
                    s.guide_switch(guide)?;
                }
                s.playback(PlaybackCommand::SetGuideEnabled(next.guide))?;
                if next.guide && channel == "guide" && guide.is_none() {
                    s.playback(PlaybackCommand::CountIn(None))?;
                }
            }
            if !next.click
                && !next.guide
                && !next.track
                && s.snapshot().transport == TransportState::Idle
            {
                return Ok(());
            }
            if next.click || next.guide || next.track || next.pad {
                state.start(s)
            } else {
                state.pause_when_silent(s)
            }
        })?;
        self.playback = next;
        Ok(())
    }

    pub fn jump(&self, index: usize) -> Result<(), String> {
        if !self.playback.track && !self.playback.guide {
            return Err("No track or guide playing".into());
        }
        self.source.edit(|_, s| {
            s.playback(PlaybackCommand::Jump(SectionJump {
                index,
                looping: false,
            }))
        })
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn section_observer(&self) -> impl Fn() -> Option<Option<usize>> + Send + use<> {
        let observer = Arc::downgrade(&self.observer);
        move || {
            Some(
                observer
                    .upgrade()?
                    .lock()
                    .ok()?
                    .snapshot()
                    .section
                    .map(|s| s.index),
            )
        }
    }

    pub fn snapshot(&mut self) -> PlaybackSnapshot {
        let state = self.observer.lock().unwrap().snapshot();
        if self.playback.track
            && state.current_track == self.active
            && state.phase == Some(TrackPhase::Finished)
            && state.pending_track == PendingSwitch::None
        {
            let _ = self.stop_track();
        }
        self.playback.track_section_index = if self.playback.track || self.playback.guide {
            state.section.map(|s| s.index)
        } else {
            None
        };
        self.playback
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn player() -> Player {
        let click = || Sample::from_samples(vec![1., 0.5]).unwrap();
        Player::new(click(), click(), CueBank::new(SAMPLE_RATE)).unwrap()
    }

    fn render(player: &Player, frames: usize) -> [Vec<StereoFrame>; 4] {
        let mut buses = std::array::from_fn(|_| vec![[0.; 2]; frames]);
        let [click, guide, track, pad] = &mut buses;
        player
            .source()
            .render(AudioBlock::new(click, guide, track, pad).unwrap());
        buses
    }

    fn sections() -> Vec<Section> {
        ["Intro", "Verse", "Chorus"]
            .into_iter()
            .map(|name| Section {
                name: name.into(),
                bars: 1,
            })
            .collect()
    }

    fn recording() -> Recording {
        Recording {
            tempo: 120.,
            key: 0,
            offset_samples: 441.,
            sample_rate: 44100,
            offset_beats: 0.,
            sections: sections(),
            count_in: false,
        }
    }

    #[test]
    fn click_uses_linear_mix_and_stays_on_its_bus() {
        let mut player = player();
        player.mix([0.5, 1., 1., 1.]).unwrap();
        player.toggle("click", "").unwrap();
        let buses = render(&player, 128);
        assert_eq!(buses[0][0], [0.5, 0.25]);
        for bus in &buses[1..] {
            assert!(bus.iter().all(|v| *v == [0.; 2]));
        }
    }

    fn releasing_pad() -> Player {
        let mut player = player();
        player
            .register_pad(
                0,
                Sample::from_samples((0..96000).map(|i| 0.1 * (i as f32 * 0.03).sin()).collect())
                    .unwrap(),
            )
            .unwrap();
        player.control(SamplerCommand::PadSetAttackMs(5.)).unwrap();
        player
            .control(SamplerCommand::PadSetReleaseMs(1000.))
            .unwrap();
        player.toggle("click", "").unwrap();
        player.toggle("pad", "").unwrap();
        render(&player, 4800);
        player.toggle("pad", "").unwrap();
        render(&player, 24000);
        player
    }

    #[test]
    fn muting_click_preserves_the_remaining_pad_release() {
        let reference = releasing_pad();
        let mut player = releasing_pad();
        player.toggle("click", "").unwrap();
        let expected = render(&reference, 30000);
        let actual = render(&player, 30000);
        assert!(expected[0].iter().any(|frame| frame[0] != 0.));
        assert!(actual[0].iter().all(|frame| *frame == [0.; 2]));
        assert!(actual[3][23000..24000].iter().any(|v| v[0].abs() > 0.0001));
        assert!(actual[3] == expected[3]);
        assert!(actual[3][29000..].iter().all(|v| v[0].abs() < 0.00001));
        render(&player, 128);
        assert_eq!(
            player.observer.lock().unwrap().snapshot().transport,
            TransportState::Paused
        );
    }

    #[test]
    fn restarting_click_during_release_keeps_transport_running() {
        let mut player = releasing_pad();
        player.toggle("click", "").unwrap();
        render(&player, 4800);
        player.toggle("click", "").unwrap();
        render(&player, 30000);
        assert!(render(&player, 24000)[0].iter().any(|frame| frame[0] != 0.));
    }

    #[test]
    fn standalone_guides_keep_bar_lengths_and_follow_jumps() {
        for (time, bar) in [([4, 4], 96000), ([6, 8], 72000)] {
            let mut player = player();
            player
                .configure(Song {
                    time: Some(time),
                    tempo: Some(120.),
                    sections: sections(),
                    ..Song::default()
                })
                .unwrap();
            player.toggle("guide_section", "").unwrap();
            render(&player, bar);
            assert_eq!(player.snapshot().track_section_index, None);
            render(&player, 1);
            assert_eq!(player.snapshot().track_section_index, Some(0));
            player.jump(2).unwrap();
            render(&player, bar);
            assert_eq!(player.snapshot().track_section_index, Some(2));
            assert!(!player.snapshot().track);
        }
    }

    #[test]
    fn linked_track_rescales_offsets_and_keeps_playing_when_speech_is_disabled() {
        let mut player = player();
        player
            .register_track(
                "a".into(),
                recording(),
                Sample::from_samples(vec![0.4; 400_000]).unwrap(),
            )
            .unwrap();
        player.toggle("linked", "a").unwrap();
        render(&player, 96001);
        let state = player.snapshot();
        assert!(state.track && state.guide);
        assert_eq!(state.track_section_index, Some(0));
        player
            .source
            .edit(|_, sampler| {
                let track = sampler.track_current().unwrap();
                assert_eq!(track.offset_frames_till_first_beat, 480);
                assert_eq!(sampler.guide_current().unwrap().track_id, Some(track.id));
                Ok(())
            })
            .unwrap();
        player.toggle("guide", "").unwrap();
        let buses = render(&player, 4096);
        assert!(buses[2].iter().any(|frame| frame[0].abs() > 0.01));
        assert!(player.snapshot().track);
        player.stop_track().unwrap();
        assert!(!player.snapshot().track);
    }

    #[test]
    fn cancelled_start_does_not_play_when_click_resumes() {
        let mut player = player();
        player
            .register_track(
                "a".into(),
                recording(),
                Sample::from_samples(vec![0.4; 400_000]).unwrap(),
            )
            .unwrap();
        player.toggle("track", "a").unwrap();
        player.stop_track().unwrap();
        player.toggle("click", "").unwrap();
        render(&player, 128);
        assert!(
            player
                .observer
                .lock()
                .unwrap()
                .snapshot()
                .current_track
                .is_none()
        );
    }

    #[test]
    fn rejects_invalid_offsets_and_oversized_sections() {
        let mut player = player();
        let recording = Recording {
            sample_rate: 0,
            ..recording()
        };
        assert!(
            player
                .register_track(
                    "a".into(),
                    recording,
                    Sample::from_samples(vec![0.; 8]).unwrap()
                )
                .is_err()
        );
        assert!(!player.has_track("a"));
        assert!(
            player
                .guide(
                    None,
                    Meter::FourFour,
                    vec![Section {
                        name: "Verse".into(),
                        bars: u32::MAX
                    }]
                )
                .is_err()
        );
    }
}
