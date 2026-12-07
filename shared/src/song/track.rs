use serde::{Deserialize, Serialize};

#[cfg(feature = "backend")]
use utoipa::ToSchema;

/// The audio container/codec currently supported for a song track.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "backend", derive(ToSchema))]
pub enum SongTrackFormat {
    Mp3,
}

/// Metadata for the optional audio track attached to a song.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "backend", derive(ToSchema))]
pub struct SongTrack {
    /// Opaque identifier for the stored audio file.
    pub id: String,
    pub format: SongTrackFormat,
    /// Decoded sample frames from the beginning of the file to the first beat.
    pub offset_samples: u64,
    /// Source audio sample rate used to interpret `offset_samples`.
    pub sample_rate_hz: u32,
    pub byte_length: u64,
}

/// Update the first-beat offset for an existing song track.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "backend", derive(ToSchema))]
pub struct PatchSongTrack {
    pub offset_samples: u64,
}
