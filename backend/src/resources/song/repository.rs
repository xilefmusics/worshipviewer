use std::collections::HashSet;

use async_trait::async_trait;
use surrealdb::types::RecordId;

use shared::api::SongListQuery;
use shared::song::{CreateSong, Song};

use super::model::SongTrackRecord;
use crate::error::AppError;

/// Result of [`SongRepository::update_song`] (PUT upsert).
#[derive(Debug)]
pub enum SongUpsertOutcome {
    Created(Song),
    Updated(Song),
}

impl SongUpsertOutcome {
    pub fn into_song(self) -> Song {
        match self {
            SongUpsertOutcome::Created(s) | SongUpsertOutcome::Updated(s) => s,
        }
    }
}

/// Pure song data access (no user ACL — callers pass pre-resolved team [`RecordId`]s).
#[async_trait]
pub trait SongRepository: Send + Sync {
    async fn get_songs(
        &self,
        read_teams: &[RecordId],
        query: SongListQuery,
    ) -> Result<Vec<Song>, AppError>;

    async fn get_song(&self, read_teams: &[RecordId], id: &str) -> Result<Song, AppError>;

    async fn get_song_track(
        &self,
        read_teams: &[RecordId],
        id: &str,
    ) -> Result<SongTrackRecord, AppError>;

    async fn replace_song_track(
        &self,
        write_teams: &[RecordId],
        id: &str,
        track: SongTrackRecord,
    ) -> Result<Option<SongTrackRecord>, AppError>;

    async fn patch_song_track_offset(
        &self,
        write_teams: &[RecordId],
        id: &str,
        offset_samples: i64,
        first_section_offset_beats: Option<i64>,
    ) -> Result<SongTrackRecord, AppError>;

    async fn delete_song_track(
        &self,
        write_teams: &[RecordId],
        id: &str,
    ) -> Result<Option<SongTrackRecord>, AppError>;

    async fn create_song(&self, owner: RecordId, song: CreateSong) -> Result<Song, AppError>;

    /// Update an existing song, or create it if it doesn't yet exist
    /// (upsert semantics). This supports import/sync workflows where the
    /// caller specifies the song ID.
    ///
    /// - If the song exists and `write_teams` includes its owner, updates
    ///   and returns the song.
    /// - If the song exists but the caller lacks write access, returns
    ///   [`AppError::NotFound`].
    /// - If the song does not exist and the actor's personal team is in
    ///   `write_teams`, creates it with the given `id` under that team.
    /// - Otherwise returns [`AppError::NotFound`].
    ///
    /// When `owner` is `Some`, the row's `owner` is set to that team (caller must
    /// already have write access to both the existing and new owner teams).
    async fn update_song(
        &self,
        write_teams: &[RecordId],
        actor_user_id: &str,
        id: &str,
        song: CreateSong,
        owner: Option<RecordId>,
    ) -> Result<SongUpsertOutcome, AppError>;

    async fn delete_song(&self, write_teams: &[RecordId], id: &str) -> Result<Song, AppError>;

    async fn move_song_owner(
        &self,
        write_teams: &[RecordId],
        id: &str,
        new_owner: RecordId,
    ) -> Result<Song, AppError>;

    /// Count songs matching the same filters as [`get_songs`](SongRepository::get_songs).
    async fn count_songs(
        &self,
        read_teams: &[RecordId],
        query: &SongListQuery,
    ) -> Result<u64, AppError>;

    async fn get_song_like(
        &self,
        read_teams: &[RecordId],
        user_id: &str,
        id: &str,
    ) -> Result<bool, AppError>;

    async fn set_song_like(
        &self,
        read_teams: &[RecordId],
        user_id: &str,
        id: &str,
        liked: bool,
    ) -> Result<bool, AppError>;

    async fn get_liked_set(&self, user_id: &str) -> Result<HashSet<String>, AppError>;
}
