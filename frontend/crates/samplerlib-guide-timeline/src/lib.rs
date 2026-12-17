use std::io;

use samplerlib::sampler::{Meter, MusicalKey, TrackConfig, TrackSection};

const SOURCE_BPM: f64 = 400.0;

/// Build a silent track configuration that lets the sampler report section timing for a guide.
pub fn guide_timeline_config(
    id: &str,
    sections: &[TrackSection],
    _meter: Meter,
) -> io::Result<TrackConfig> {
    if sections
        .iter()
        .try_fold(0_u64, |total, section| {
            total.checked_add(u64::from(section.bars))
        })
        .is_none()
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "guide timeline is too long",
        ));
    }

    Ok(TrackConfig::new(id)
        .with_bpm(SOURCE_BPM)
        .with_key(MusicalKey::ALL[0])
        .with_offset(0, 0)
        .with_sections(sections.iter().cloned()))
}
