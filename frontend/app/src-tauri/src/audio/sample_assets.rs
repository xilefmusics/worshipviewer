use std::{
    fs::{self, File},
    io::{self, Read, Write},
    path::{Path, PathBuf},
    time::Duration,
};

use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use reqwest::{Client, header, redirect::Policy};
use samplerlib::sampler::{LoopCrossfade, MusicalKey, PadConfig};
use tauri::{Manager, WebviewWindow, async_runtime::spawn_blocking};

use super::cookie_applies_to_url_for_host;
const CACHE_DIRECTORY: &str = "audio-samples/v4";
pub(super) const CLICK_ASSETS: [(&str, &str); 2] =
    [("hard", "click_hard.wav"), ("soft", "click_soft.wav")];

pub(super) fn pad_configs(
    directory: &Path,
) -> impl ExactSizeIterator<Item = (PadConfig, PathBuf)> + '_ {
    [
        ("warm", "tonic_01_warm.wav"),
        ("bright", "tonic_02_bright.wav"),
        ("dark", "tonic_03_dark.wav"),
        ("choir", "tonic_04_choir.wav"),
        ("organ", "tonic_05_organ.wav"),
        ("guitar", "tonic_06_guitar.wav"),
        ("strings", "tonic_07_strings.wav"),
        ("pure", "tonic_08_pure.wav"),
        ("evolving", "tonic_09_evolving.wav"),
        ("reverse-piano", "tonic_10_rev_piano.wav"),
        ("simple", "tonic_11_simple.wav"),
        ("classic", "tonic_12_classic.wav"),
    ]
    .into_iter()
    .map(move |(id, filename)| {
        let config = PadConfig {
            id: id.into(),
            key: MusicalKey::FSharp,
            loop_crossfade_frames: 54_384,
            crossfade: LoopCrossfade::EqualPower,
            gain_db: if id == "warm" { 7.0 } else { 0.0 },
        };
        (config, directory.join(filename))
    })
}

#[derive(Clone)]
struct SampleAsset {
    endpoint: SampleEndpoint,
    path: PathBuf,
}

#[derive(Clone)]
enum SampleEndpoint {
    Sample { category: &'static str, id: String },
    CueBank,
}

impl SampleEndpoint {
    fn has_sample_header(&self, bytes: &[u8]) -> bool {
        match self {
            Self::Sample { .. } => bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WAVE"),
            Self::CueBank => bytes.len() >= 12 && bytes.starts_with(b"CUEB"),
        }
    }

    fn description(&self) -> String {
        match self {
            Self::Sample { category, id } => format!("{category}/{id}"),
            Self::CueBank => "cue bank".into(),
        }
    }
}

fn sample_asset(category: &'static str, id: &str, path: impl Into<PathBuf>) -> SampleAsset {
    SampleAsset {
        endpoint: SampleEndpoint::Sample {
            category,
            id: id.into(),
        },
        path: path.into(),
    }
}

fn sample_assets() -> impl Iterator<Item = SampleAsset> {
    CLICK_ASSETS
        .into_iter()
        .map(|(id, filename)| sample_asset("click", id, Path::new("click").join(filename)))
        .chain(std::iter::once(SampleAsset {
            endpoint: SampleEndpoint::CueBank,
            path: Path::new("cue/cues.cuebank").into(),
        }))
        .chain(
            pad_configs(Path::new("pad"))
                .map(|(config, path)| sample_asset("pad", &config.id, path)),
        )
}

pub(super) async fn ensure_sample_cache(window: &WebviewWindow) -> Result<PathBuf, String> {
    let origin = crate::app_origin(window)?;
    let server = URL_SAFE_NO_PAD.encode(ring::digest::digest(
        &ring::digest::SHA256,
        origin.as_str().as_bytes(),
    ));
    let cache = window
        .app_handle()
        .path()
        .app_local_data_dir()
        .map_err(|error| error.to_string())?
        .join(CACHE_DIRECTORY)
        .join(server);
    let missing = spawn_blocking({
        let cache = cache.clone();
        move || missing_samples(&cache)
    })
    .await
    .map_err(|error| error.to_string())?;
    if missing.is_empty() {
        return Ok(cache);
    }

    let webview_host = window
        .url()
        .ok()
        .and_then(|current| current.host_str().map(str::to_owned));
    let cookies = window.cookies().map_err(|error| error.to_string())?;
    let client = Client::builder()
        .redirect(Policy::none())
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_secs(120))
        .build()
        .map_err(|error| error.to_string())?;

    for asset in missing {
        let cache_path = cache.join(&asset.path);
        let mut url = origin.clone();
        {
            let mut segments = url
                .path_segments_mut()
                .map_err(|_| "Invalid audio samples URL".to_owned())?;
            match &asset.endpoint {
                SampleEndpoint::Sample { category, id } => {
                    segments.extend(["api", "v1", "audio-samples", category, id]);
                }
                SampleEndpoint::CueBank => {
                    segments.extend(["api", "v1", "audio-samples", "cue-bank"]);
                }
            }
        }
        let cookie_header = cookies
            .iter()
            .filter(|cookie| cookie_applies_to_url_for_host(cookie, &url, webview_host.as_deref()))
            .map(|cookie| format!("{}={}", cookie.name(), cookie.value()))
            .collect::<Vec<_>>()
            .join("; ");
        let response = client
            .get(url)
            .header(header::COOKIE, cookie_header)
            .send()
            .await
            .map_err(|error| error.to_string())?;
        if !response.status().is_success() {
            return Err(format!(
                "Could not download audio samples ({})",
                response.status()
            ));
        }

        let bytes = response.bytes().await.map_err(|error| error.to_string())?;
        if !asset.endpoint.has_sample_header(&bytes) {
            return Err(format!("Invalid sample {}", asset.endpoint.description()));
        }

        spawn_blocking(move || publish_sample(&cache_path, &bytes))
            .await
            .map_err(|error| error.to_string())?
            .map_err(|error| error.to_string())?;
    }
    Ok(cache)
}

fn missing_samples(cache: &Path) -> Vec<SampleAsset> {
    sample_assets()
        .filter(|asset| {
            let mut header = [0; 12];
            !File::open(cache.join(&asset.path))
                .and_then(|mut file| file.read_exact(&mut header))
                .is_ok_and(|()| asset.endpoint.has_sample_header(&header))
        })
        .collect()
}

fn publish_sample(path: &Path, bytes: &[u8]) -> io::Result<()> {
    fs::create_dir_all(path.parent().expect("sample has a parent directory"))?;
    let staging = path.with_extension("part");
    match fs::remove_file(&staging) {
        Ok(()) => {}
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(error),
    }

    let mut file = File::create_new(&staging)?;
    let written = file.write_all(bytes).and_then(|()| file.sync_all());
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
    use uuid::Uuid;

    #[test]
    fn cache_requires_every_sample_and_repairs_a_damaged_entry() {
        let cache = std::env::temp_dir().join(format!("worshipviewer-samples-{}", Uuid::new_v4()));
        assert_eq!(missing_samples(&cache).len(), 15);

        for asset in sample_assets() {
            let header = match asset.endpoint {
                SampleEndpoint::Sample { .. } => b"RIFF\0\0\0\0WAVE",
                SampleEndpoint::CueBank => b"CUEB\0\0\0\0\0\0\0\0",
            };
            publish_sample(&cache.join(asset.path), header).unwrap();
        }
        assert!(missing_samples(&cache).is_empty());

        let damaged = cache.join("click/click_hard.wav");
        fs::write(&damaged, b"junk").unwrap();
        fs::write(damaged.with_extension("part"), b"interrupted").unwrap();
        let missing = missing_samples(&cache);
        assert_eq!(missing.len(), 1);
        assert_eq!(cache.join(&missing[0].path), damaged);
        publish_sample(&damaged, b"RIFF\0\0\0\0WAVE").unwrap();
        assert!(missing_samples(&cache).is_empty());
        assert!(!damaged.with_extension("part").exists());
        fs::remove_dir_all(cache).unwrap();
    }
}
