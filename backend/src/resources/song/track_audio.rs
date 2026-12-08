use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

use crate::error::AppError;

const MAX_FRAME_SEARCH_BYTES: u64 = 1024 * 1024;

/// Read the source sample rate from the first valid MPEG Layer III frame.
///
/// ID3v2 metadata is skipped before scanning. This inspects the MP3 frame
/// header only; playback and full decoding remain the responsibility of the
/// media element/native audio decoder.
pub fn mp3_sample_rate_hz(path: &Path) -> Result<u32, AppError> {
    let mut file =
        File::open(path).map_err(|error| AppError::internal_from_err("song.track.open", error))?;
    let file_length = file
        .metadata()
        .map_err(|error| AppError::internal_from_err("song.track.metadata", error))?
        .len();
    if file_length < 4 {
        return Err(invalid_mp3());
    }

    let mut prefix = [0u8; 10];
    let prefix_len = file
        .read(&mut prefix)
        .map_err(|error| AppError::internal_from_err("song.track.read_header", error))?;
    let mut scan_start = 0u64;
    if prefix_len == prefix.len() && &prefix[..3] == b"ID3" {
        let size_bytes = &prefix[6..10];
        if size_bytes.iter().any(|byte| byte & 0x80 != 0) {
            return Err(invalid_mp3());
        }
        let tag_size = size_bytes
            .iter()
            .fold(0u64, |size, byte| (size << 7) | u64::from(*byte));
        let footer_size = u64::from(prefix[5] & 0x10 != 0) * 10;
        scan_start = 10u64
            .checked_add(tag_size)
            .and_then(|size| size.checked_add(footer_size))
            .ok_or_else(invalid_mp3)?;
        if scan_start >= file_length {
            return Err(invalid_mp3());
        }
    }

    file.seek(SeekFrom::Start(scan_start))
        .map_err(|error| AppError::internal_from_err("song.track.seek_header", error))?;
    let bytes_to_read = (file_length - scan_start).min(MAX_FRAME_SEARCH_BYTES + 4096) as usize;
    let mut bytes = vec![0; bytes_to_read];
    let bytes_read = file
        .read(&mut bytes)
        .map_err(|error| AppError::internal_from_err("song.track.read_frame", error))?;
    bytes.truncate(bytes_read);

    for index in 0..bytes
        .len()
        .saturating_sub(3)
        .min(MAX_FRAME_SEARCH_BYTES as usize)
    {
        if let Some(sample_rate) = sample_rate_from_frame(&bytes[index..]) {
            return Ok(sample_rate);
        }
    }
    Err(invalid_mp3())
}

fn sample_rate_from_frame(header: &[u8]) -> Option<u32> {
    if header.len() < 4 || header[0] != 0xff || header[1] & 0xe0 != 0xe0 {
        return None;
    }

    let version = (header[1] >> 3) & 0x03;
    let layer = (header[1] >> 1) & 0x03;
    let bitrate_index = (header[2] >> 4) & 0x0f;
    let sample_rate_index = (header[2] >> 2) & 0x03;
    let padding = u32::from((header[2] >> 1) & 0x01);
    if version == 0x01 || layer != 0x01 || bitrate_index == 0 || bitrate_index == 0x0f {
        return None;
    }

    let bitrate_kbps = if version == 0x03 {
        [
            0, 32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320, 0,
        ]
    } else {
        [
            0, 8, 16, 24, 32, 40, 48, 56, 64, 80, 96, 112, 128, 144, 160, 0,
        ]
    }[usize::from(bitrate_index)];
    let base_sample_rate = [44_100, 48_000, 32_000, 0][usize::from(sample_rate_index)];
    if bitrate_kbps == 0 || base_sample_rate == 0 {
        return None;
    }
    let sample_rate = match version {
        0x03 => base_sample_rate,
        0x02 => base_sample_rate / 2,
        0x00 => base_sample_rate / 4,
        _ => return None,
    };

    let multiplier = if version == 0x03 { 144 } else { 72 };
    let frame_length = (multiplier * bitrate_kbps * 1000 / sample_rate) + padding;
    (header.len() >= frame_length as usize).then_some(sample_rate)
}

fn invalid_mp3() -> AppError {
    AppError::invalid_request("track must contain a valid MP3 audio frame")
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use super::*;

    fn mp3_frame(version_layer: u8, bitrate_index: u8, sample_rate_index: u8) -> Vec<u8> {
        let sample_rate = match (version_layer >> 3) & 0x03 {
            0x03 => [44_100, 48_000, 32_000][usize::from(sample_rate_index)],
            0x02 => [22_050, 24_000, 16_000][usize::from(sample_rate_index)],
            _ => [11_025, 12_000, 8_000][usize::from(sample_rate_index)],
        };
        let bitrate = if (version_layer >> 3) & 0x03 == 0x03 {
            [
                0, 32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320,
            ][usize::from(bitrate_index)]
        } else {
            [0, 8, 16, 24, 32, 40, 48, 56, 64, 80, 96, 112, 128, 144, 160]
                [usize::from(bitrate_index)]
        };
        let length = if (version_layer >> 3) & 0x03 == 0x03 {
            144 * bitrate * 1000 / sample_rate
        } else {
            72 * bitrate * 1000 / sample_rate
        };
        let header = [
            0xff,
            version_layer,
            bitrate_index << 4 | sample_rate_index << 2,
            0xc4,
        ];
        let mut frame = header.to_vec();
        frame.resize(length as usize, 0);
        frame
    }

    #[test]
    fn reads_mpeg1_and_mpeg2_sample_rates() {
        let mpeg1 = mp3_frame(0xfb, 9, 0);
        assert_eq!(sample_rate_from_frame(&mpeg1), Some(44_100));
        let mpeg2 = mp3_frame(0xf3, 8, 0);
        assert_eq!(sample_rate_from_frame(&mpeg2), Some(22_050));
    }

    #[test]
    fn skips_id3v2_metadata_before_reading_the_first_frame() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("track.mp3");
        let mut file = File::create(&path).unwrap();
        file.write_all(b"ID3\x04\x00\x00\x00\x00\x00\x04meta")
            .unwrap();
        file.write_all(&mp3_frame(0xfb, 9, 0)).unwrap();
        drop(file);
        assert_eq!(mp3_sample_rate_hz(&path).unwrap(), 44_100);
    }

    #[test]
    fn rejects_non_mp3_data_and_reserved_headers() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("not-mp3.mp3");
        std::fs::write(&path, b"this is not an mp3").unwrap();
        assert!(mp3_sample_rate_hz(&path).is_err());
        assert_eq!(sample_rate_from_frame(&[0xff, 0xfb, 0xff, 0xc4]), None);
    }
}
