use std::{
    fs::{self, File},
    io::{self, Write},
    path::{Path, PathBuf},
};

use serde::Serialize;
use uuid::Uuid;

const DEFAULT_BUFFER_FRAMES: u32 = 1024;
const BUFFER_FRAME_OPTIONS: [u32; 6] = [128, 256, 512, 1024, 2048, 4096];

pub(super) struct SamplerBufferPreference {
    path: Option<PathBuf>,
    startup_frames: u32,
    saved_frames: u32,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SamplerBufferSettings {
    saved_frames: u32,
    startup_frames: u32,
    active_frames: Option<u32>,
}

impl SamplerBufferPreference {
    pub(super) fn load(path: Option<PathBuf>) -> Self {
        let startup_frames = path
            .as_ref()
            .and_then(|path| fs::read_to_string(path).ok())
            .and_then(|value| value.trim().parse::<u32>().ok())
            .filter(|value| BUFFER_FRAME_OPTIONS.contains(value))
            .unwrap_or(DEFAULT_BUFFER_FRAMES);
        Self {
            path,
            startup_frames,
            saved_frames: startup_frames,
        }
    }

    pub(super) fn startup_frames(&self) -> u32 {
        self.startup_frames
    }

    pub(super) fn settings(&self, active_frames: Option<u32>) -> SamplerBufferSettings {
        SamplerBufferSettings {
            saved_frames: self.saved_frames,
            startup_frames: self.startup_frames,
            active_frames,
        }
    }

    pub(super) fn save(&mut self, frames: u32) -> Result<(), String> {
        if !BUFFER_FRAME_OPTIONS.contains(&frames) {
            return Err("Unsupported sampler buffer size".into());
        }
        if frames == self.saved_frames {
            return Ok(());
        }
        let path = self
            .path
            .as_deref()
            .ok_or("Sampler settings folder is unavailable")?;
        write_buffer_frames(path, frames).map_err(|error| error.to_string())?;
        self.saved_frames = frames;
        Ok(())
    }
}

fn write_buffer_frames(path: &Path, frames: u32) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let staging = path.with_extension(format!("{}.tmp", Uuid::new_v4()));
    let mut file = File::create_new(&staging)?;
    let written = writeln!(file, "{frames}").and_then(|()| file.sync_all());
    drop(file);
    let result = written.and_then(|()| fs::rename(&staging, path));
    if result.is_err() {
        let _ = fs::remove_file(staging);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saves_supported_sizes_for_the_next_process() {
        let root = std::env::temp_dir().join(Uuid::new_v4().to_string());
        let path = root.join("sampler-buffer-frames");
        let mut preference = SamplerBufferPreference::load(Some(path.clone()));
        assert_eq!(preference.startup_frames(), 1024);
        preference.save(512).unwrap();
        preference.save(2048).unwrap();
        assert_eq!(preference.settings(Some(1024)).saved_frames, 2048);
        assert_eq!(preference.startup_frames(), 1024);
        assert!(preference.save(1000).is_err());
        assert_eq!(preference.saved_frames, 2048);
        assert_eq!(
            SamplerBufferPreference::load(Some(path.clone())).startup_frames(),
            2048,
        );
        fs::write(&path, "1000").unwrap();
        assert_eq!(
            SamplerBufferPreference::load(Some(path)).startup_frames(),
            1024,
        );
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn keeps_the_saved_value_when_writing_fails() {
        let mut preference = SamplerBufferPreference::load(None);
        assert!(preference.save(2048).is_err());
        assert_eq!(preference.saved_frames, 1024);
    }
}
