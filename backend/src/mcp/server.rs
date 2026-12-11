use std::{collections::VecDeque, convert::Infallible, sync::Arc};

use actix_web::{
    HttpRequest, HttpResponse, post,
    web::{self, Data},
};
use bytes::Bytes;
use chordlib::{
    inputs::{chord_pro, ultimate_guitar},
    outputs::FormatChordPro,
};
use futures_util::{StreamExt, TryStreamExt};
use http_body_util::{BodyExt, Full};
use rmcp::{
    ErrorData, RoleServer, ServerHandler,
    handler::server::wrapper::Parameters,
    model::{
        CallToolResult, ContentBlock, Implementation, ProtocolVersion, ServerCapabilities,
        ServerConfig,
    },
    service::RequestContext,
    tool, tool_handler, tool_router,
    transport::streamable_http_server::{
        StreamableHttpServerConfig, StreamableHttpService, session::never::NeverSessionManager,
    },
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use shared::api::{ListQuery, SongListQuery};
use shared::collection::{CreateCollection, PatchCollection, TransferCollectionSong};
use shared::patch::Patch;
use shared::setlist::{CreateSetlist, PatchSetlist, SetlistItem, SongLink as SetlistSongLink};
use shared::song::{CreateSong, Link as CollectionSongLink, PatchSong, PatchSongData};
use shared::team::{Team, TeamRole};

use crate::{
    auth::AuthorizationContext,
    error::AppError,
    resources::{
        collection::service::CollectionServiceHandle, setlist::service::SetlistServiceHandle,
        song::service::SongServiceHandle, team::service::TeamServiceHandle,
    },
};

#[derive(Clone)]
pub struct McpIdentity {
    pub authorization: AuthorizationContext,
    pub can_write: bool,
}

#[derive(Clone)]
struct McpServer {
    songs: SongServiceHandle,
    setlists: SetlistServiceHandle,
    collections: CollectionServiceHandle,
    teams: TeamServiceHandle,
}

#[derive(Debug, Deserialize, rmcp::schemars::JsonSchema)]
struct SearchArgs {
    #[serde(default)]
    q: Option<String>,
    #[serde(default)]
    team: Option<String>,
    #[serde(default)]
    page: Option<u32>,
    #[serde(default)]
    page_size: Option<u32>,
}

#[derive(Debug, Deserialize, rmcp::schemars::JsonSchema)]
struct SongSearchArgs {
    #[serde(default)]
    q: Option<String>,
    #[serde(default)]
    team: Option<String>,
    #[serde(default)]
    page: Option<u32>,
    #[serde(default)]
    page_size: Option<u32>,
    #[serde(default)]
    lang: Option<String>,
    #[serde(default)]
    tag: Option<String>,
    #[serde(default)]
    sort: Option<String>,
}

#[derive(Debug, Deserialize, rmcp::schemars::JsonSchema)]
struct WorshipProFormatArgs {
    /// Worship Pro song source to validate and format.
    source: String,
}

#[derive(Debug, Deserialize, rmcp::schemars::JsonSchema)]
struct UltimateGuitarHtmlArgs {
    /// Ultimate Guitar page HTML source to parse into Worship Pro.
    source: String,
}

#[derive(Debug, Deserialize, rmcp::schemars::JsonSchema)]
struct IdArgs {
    id: String,
}

#[derive(Debug, Deserialize, rmcp::schemars::JsonSchema)]
struct NestedSongsArgs {
    id: String,
    #[serde(default)]
    page: Option<u32>,
    #[serde(default)]
    page_size: Option<u32>,
}

#[derive(Debug, Deserialize, rmcp::schemars::JsonSchema)]
struct CreateSongArgs {
    collection_id: String,
    chordpro: String,
}

#[derive(Debug, Deserialize, rmcp::schemars::JsonSchema)]
struct SongMetadataPatchArgs {
    #[serde(default)]
    not_a_song: Option<bool>,
    #[serde(default)]
    titles: Option<Vec<String>>,
    #[serde(default)]
    subtitle: Option<String>,
    #[serde(default)]
    copyright: Option<String>,
    /// Pitch class from 0 (C) to 11 (B).
    #[serde(default)]
    key: Option<u8>,
    #[serde(default)]
    artists: Option<Vec<String>>,
    #[serde(default)]
    languages: Option<Vec<String>>,
    #[serde(default)]
    tempo: Option<u32>,
    /// Numerator and denominator, for example [4, 4].
    #[serde(default)]
    time: Option<[u32; 2]>,
    #[serde(default)]
    tags: Option<std::collections::BTreeMap<String, String>>,
}

#[derive(Debug, Deserialize, rmcp::schemars::JsonSchema)]
struct UpdateSongArgs {
    id: String,
    /// Supply this to replace the song's structured content. Do not combine with metadata.
    #[serde(default)]
    chordpro: Option<String>,
    /// Supply this to change selected metadata fields without replacing song content.
    #[serde(default)]
    metadata: Option<SongMetadataPatchArgs>,
}

#[derive(Debug, Deserialize, rmcp::schemars::JsonSchema)]
struct CreateSetlistArgs {
    title: String,
    /// Ordered song IDs. New slots use the song's default key, language, and flow.
    song_ids: Vec<String>,
    #[serde(default)]
    owner: Option<String>,
}

#[derive(Debug, Deserialize, rmcp::schemars::JsonSchema)]
struct UpdateSetlistArgs {
    id: String,
    #[serde(default)]
    title: Option<String>,
    /// Replaces only the song slots. Existing media slots remain in place.
    #[serde(default)]
    song_ids: Option<Vec<String>>,
}

#[derive(Debug, Deserialize, rmcp::schemars::JsonSchema)]
struct CreateCollectionArgs {
    title: String,
    #[serde(default)]
    song_ids: Vec<String>,
    #[serde(default)]
    owner: Option<String>,
}

#[derive(Debug, Deserialize, rmcp::schemars::JsonSchema)]
struct UpdateCollectionArgs {
    id: String,
    #[serde(default)]
    title: Option<String>,
    /// Songs to append. Existing links are retained; use transfer_song_between_collections to move a song.
    #[serde(default)]
    add_song_ids: Vec<String>,
}

#[derive(Debug, Deserialize, rmcp::schemars::JsonSchema)]
struct TransferCollectionSongArgs {
    source_collection_id: String,
    song_id: String,
    target_collection_id: String,
    #[serde(default)]
    nr: Option<String>,
}

#[derive(Debug, Serialize)]
struct TeamSummary {
    id: String,
    name: String,
    access: String,
    can_write_library: bool,
    personal: bool,
}

#[tool_router]
impl McpServer {
    #[tool(
        name = "ultimate_guitar_html_to_worship_pro",
        description = "Parse Ultimate Guitar page HTML and return the song as Worship Pro text. Invalid or unsupported HTML returns a parser error. Requires only music:read and does not modify database records.",
        annotations(
            read_only_hint = true,
            destructive_hint = false,
            open_world_hint = false
        )
    )]
    async fn ultimate_guitar_html_to_worship_pro(
        &self,
        Parameters(args): Parameters<UltimateGuitarHtmlArgs>,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResult, ErrorData> {
        request_authorization(&context)?;
        let song = ultimate_guitar::load_html(&args.source).map_err(|error| {
            ErrorData::invalid_params(format!("Invalid Ultimate Guitar HTML: {error}"), None)
        })?;
        let worship_pro = (&song).format_chord_pro(None, None, None, true);
        Ok(CallToolResult::success(vec![ContentBlock::text(
            worship_pro,
        )]))
    }

    #[tool(
        name = "format_worship_pro",
        description = "Validate and canonically format a Worship Pro song source. Returns the formatted Worship Pro string; invalid source returns a parser error. Requires only music:read and does not modify database records.",
        annotations(
            read_only_hint = true,
            destructive_hint = false,
            open_world_hint = false
        )
    )]
    async fn format_worship_pro(
        &self,
        Parameters(args): Parameters<WorshipProFormatArgs>,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResult, ErrorData> {
        request_authorization(&context)?;
        let song = chord_pro::load_string(&args.source).map_err(|error| {
            ErrorData::invalid_params(format!("Invalid Worship Pro content: {error}"), None)
        })?;
        let formatted = (&song).format_chord_pro(None, None, None, true);
        Ok(CallToolResult::success(vec![ContentBlock::text(formatted)]))
    }

    #[tool(
        name = "search_songs",
        description = "Search songs the signed-in user can read. Supports q, team, language, tag, sort, page, and page_size.",
        annotations(
            read_only_hint = true,
            destructive_hint = false,
            open_world_hint = false
        )
    )]
    async fn search_songs(
        &self,
        Parameters(args): Parameters<SongSearchArgs>,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResult, ErrorData> {
        let authorization = request_authorization(&context)?;
        let page = bounded_page_size(args.page_size)?;
        let query = SongListQuery {
            page: args.page,
            page_size: Some(page),
            q: bounded_query(args.q)?,
            team: args.team,
            lang: bounded_query(args.lang)?,
            tag: bounded_query(args.tag)?,
            sort: args.sort,
        };
        let query = query
            .validate()
            .map_err(|message| ErrorData::invalid_params(message, None))?;
        let songs = self
            .songs
            .list_songs_for_user(&authorization, query.clone())
            .await
            .map_err(tool_error)?;
        let total = self
            .songs
            .count_songs_for_user(&authorization, &query)
            .await
            .map_err(tool_error)?;
        structured(json!({ "items": songs, "total": total }))
    }

    #[tool(
        name = "get_song",
        description = "Get one song by id if the signed-in user can read it.",
        annotations(
            read_only_hint = true,
            destructive_hint = false,
            open_world_hint = false
        )
    )]
    async fn get_song(
        &self,
        Parameters(args): Parameters<IdArgs>,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResult, ErrorData> {
        let authorization = request_authorization(&context)?;
        let song = self
            .songs
            .get_song_for_user(&authorization, &args.id)
            .await
            .map_err(tool_error)?;
        structured(json!(song))
    }

    #[tool(
        name = "search_setlists",
        description = "Search setlists the signed-in user can read. Supports q, team, page, and page_size.",
        annotations(
            read_only_hint = true,
            destructive_hint = false,
            open_world_hint = false
        )
    )]
    async fn search_setlists(
        &self,
        Parameters(args): Parameters<SearchArgs>,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResult, ErrorData> {
        let authorization = request_authorization(&context)?;
        let query = list_query(args)?;
        let setlists = self
            .setlists
            .list_setlists_for_user(&authorization, query.clone())
            .await
            .map_err(tool_error)?;
        let total = self
            .setlists
            .count_setlists_for_user(&authorization, &query)
            .await
            .map_err(tool_error)?;
        structured(json!({ "items": setlists, "total": total }))
    }

    #[tool(
        name = "get_setlist",
        description = "Get one setlist by id if the signed-in user can read it.",
        annotations(
            read_only_hint = true,
            destructive_hint = false,
            open_world_hint = false
        )
    )]
    async fn get_setlist(
        &self,
        Parameters(args): Parameters<IdArgs>,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResult, ErrorData> {
        let authorization = request_authorization(&context)?;
        let setlist = self
            .setlists
            .get_setlist_for_user(&authorization, &args.id)
            .await
            .map_err(tool_error)?;
        structured(json!(setlist))
    }

    #[tool(
        name = "search_collections",
        description = "Search collections the signed-in user can read. Supports q, team, page, and page_size.",
        annotations(
            read_only_hint = true,
            destructive_hint = false,
            open_world_hint = false
        )
    )]
    async fn search_collections(
        &self,
        Parameters(args): Parameters<SearchArgs>,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResult, ErrorData> {
        let authorization = request_authorization(&context)?;
        let query = list_query(args)?;
        let collections = self
            .collections
            .list_collections_for_user(&authorization, query.clone())
            .await
            .map_err(tool_error)?;
        let total = self
            .collections
            .count_collections_for_user(&authorization, &query)
            .await
            .map_err(tool_error)?;
        structured(json!({ "items": collections, "total": total }))
    }

    #[tool(
        name = "get_collection",
        description = "Get one collection by id if the signed-in user can read it.",
        annotations(
            read_only_hint = true,
            destructive_hint = false,
            open_world_hint = false
        )
    )]
    async fn get_collection(
        &self,
        Parameters(args): Parameters<IdArgs>,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResult, ErrorData> {
        let authorization = request_authorization(&context)?;
        let collection = self
            .collections
            .get_collection_for_user(&authorization, &args.id)
            .await
            .map_err(tool_error)?;
        structured(json!(collection))
    }

    #[tool(
        name = "get_setlist_songs",
        description = "Get full song content in setlist order. Supports page and page_size.",
        annotations(
            read_only_hint = true,
            destructive_hint = false,
            open_world_hint = false
        )
    )]
    async fn get_setlist_songs(
        &self,
        Parameters(args): Parameters<NestedSongsArgs>,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResult, ErrorData> {
        let authorization = request_authorization(&context)?;
        let query = nested_query(args.page, args.page_size)?;
        let (songs, total) = self
            .setlists
            .setlist_songs_for_user(&authorization, &args.id, query)
            .await
            .map_err(tool_error)?;
        structured(json!({ "items": songs, "total": total }))
    }

    #[tool(
        name = "get_collection_songs",
        description = "Get full song content in collection order. Supports page and page_size.",
        annotations(
            read_only_hint = true,
            destructive_hint = false,
            open_world_hint = false
        )
    )]
    async fn get_collection_songs(
        &self,
        Parameters(args): Parameters<NestedSongsArgs>,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResult, ErrorData> {
        let authorization = request_authorization(&context)?;
        let query = nested_query(args.page, args.page_size)?;
        let (songs, total) = self
            .collections
            .collection_songs_for_user(&authorization, &args.id, query)
            .await
            .map_err(tool_error)?;
        structured(json!({ "items": songs, "total": total }))
    }

    #[tool(
        name = "list_my_teams",
        description = "List teams available to the signed-in user with the role needed to choose a library owner. Member email addresses are omitted.",
        annotations(
            read_only_hint = true,
            destructive_hint = false,
            open_world_hint = false
        )
    )]
    async fn list_my_teams(
        &self,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResult, ErrorData> {
        let authorization = request_authorization(&context)?;
        let user = authorization.acting_user();
        let teams = self
            .teams
            .list_teams_for_user(&user)
            .await
            .map_err(tool_error)?;
        let summaries: Vec<TeamSummary> = teams
            .into_iter()
            .map(|team| team_summary(team, &user.id))
            .collect();
        structured(json!({ "items": summaries }))
    }

    #[tool(
        name = "create_song",
        description = "Create a song from ChordPro text and append it to the required collection. Requires music:write.",
        annotations(
            read_only_hint = false,
            destructive_hint = false,
            open_world_hint = false
        )
    )]
    async fn create_song(
        &self,
        Parameters(args): Parameters<CreateSongArgs>,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResult, ErrorData> {
        require_write_access(&context)?;
        let authorization = request_authorization(&context)?;
        let mut song = CreateSong::try_from(args.chordpro.as_str()).map_err(|error| {
            ErrorData::invalid_params(format!("Invalid ChordPro content: {error}"), None)
        })?;
        song.collection = args.collection_id;
        song.validate()
            .map_err(|message| ErrorData::invalid_params(message, None))?;
        let song = self
            .songs
            .create_song_for_user(&authorization, song)
            .await
            .map_err(tool_error)?;
        structured(json!(song))
    }

    #[tool(
        name = "update_song",
        description = "Replace song content from ChordPro or patch selected metadata fields. Supply exactly one of chordpro or metadata. Requires music:write.",
        annotations(
            read_only_hint = false,
            destructive_hint = false,
            open_world_hint = false
        )
    )]
    async fn update_song(
        &self,
        Parameters(args): Parameters<UpdateSongArgs>,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResult, ErrorData> {
        require_write_access(&context)?;
        let authorization = request_authorization(&context)?;
        let patch = match (args.chordpro, args.metadata) {
            (Some(chordpro), None) => {
                let parsed = CreateSong::try_from(chordpro.as_str()).map_err(|error| {
                    ErrorData::invalid_params(format!("Invalid ChordPro content: {error}"), None)
                })?;
                PatchSong {
                    data: Some(chordpro_patch(parsed.data)),
                    ..PatchSong::default()
                }
            }
            (None, Some(metadata)) => PatchSong {
                not_a_song: metadata.not_a_song,
                data: Some(metadata_patch(metadata)?),
                ..PatchSong::default()
            },
            _ => {
                return Err(ErrorData::invalid_params(
                    "Supply exactly one of chordpro or metadata",
                    None,
                ));
            }
        };
        let song = self
            .songs
            .patch_song_for_user(&authorization, &args.id, patch)
            .await
            .map_err(tool_error)?;
        structured(json!(song))
    }

    #[tool(
        name = "create_setlist",
        description = "Create an ordered setlist from song IDs. New song slots use the song's defaults. Requires music:write.",
        annotations(
            read_only_hint = false,
            destructive_hint = false,
            open_world_hint = false
        )
    )]
    async fn create_setlist(
        &self,
        Parameters(args): Parameters<CreateSetlistArgs>,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResult, ErrorData> {
        require_write_access(&context)?;
        let authorization = request_authorization(&context)?;
        validate_title(&args.title)?;
        let song_ids = bounded_ids(args.song_ids)?;
        let setlist = self
            .setlists
            .create_setlist_for_user(
                &authorization,
                CreateSetlist {
                    owner: args.owner,
                    title: args.title,
                    items: song_ids.into_iter().map(setlist_song_item).collect(),
                },
            )
            .await
            .map_err(tool_error)?;
        structured(json!(setlist))
    }

    #[tool(
        name = "update_setlist",
        description = "Rename a setlist and/or replace its ordered song slots. Existing media slots are retained. Requires music:write.",
        annotations(
            read_only_hint = false,
            destructive_hint = false,
            open_world_hint = false
        )
    )]
    async fn update_setlist(
        &self,
        Parameters(args): Parameters<UpdateSetlistArgs>,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResult, ErrorData> {
        require_write_access(&context)?;
        if args.title.is_none() && args.song_ids.is_none() {
            return Err(ErrorData::invalid_params(
                "Provide title or song_ids to update",
                None,
            ));
        }
        if let Some(title) = &args.title {
            validate_title(title)?;
        }
        let authorization = request_authorization(&context)?;
        let items = if let Some(song_ids) = args.song_ids {
            let song_ids = bounded_ids(song_ids)?;
            let current = self
                .setlists
                .get_setlist_for_user(&authorization, &args.id)
                .await
                .map_err(tool_error)?;
            Some(replace_setlist_song_items(current.items, song_ids))
        } else {
            None
        };
        let setlist = self
            .setlists
            .patch_setlist_for_user(
                &authorization,
                &args.id,
                PatchSetlist {
                    title: args.title,
                    items,
                    owner: None,
                },
            )
            .await
            .map_err(tool_error)?;
        structured(json!(setlist))
    }

    #[tool(
        name = "create_collection",
        description = "Create a collection, optionally seeded with song IDs. Requires music:write.",
        annotations(
            read_only_hint = false,
            destructive_hint = false,
            open_world_hint = false
        )
    )]
    async fn create_collection(
        &self,
        Parameters(args): Parameters<CreateCollectionArgs>,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResult, ErrorData> {
        require_write_access(&context)?;
        let authorization = request_authorization(&context)?;
        validate_title(&args.title)?;
        let collection = self
            .collections
            .create_collection_for_user(
                &authorization,
                CreateCollection {
                    owner: args.owner,
                    title: args.title,
                    cover: String::new(),
                    songs: bounded_ids(args.song_ids)?
                        .into_iter()
                        .map(collection_song_link)
                        .collect(),
                },
            )
            .await
            .map_err(tool_error)?;
        structured(json!(collection))
    }

    #[tool(
        name = "update_collection",
        description = "Rename a collection and/or append songs. Existing song links are retained. Requires music:write.",
        annotations(
            read_only_hint = false,
            destructive_hint = false,
            open_world_hint = false
        )
    )]
    async fn update_collection(
        &self,
        Parameters(args): Parameters<UpdateCollectionArgs>,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResult, ErrorData> {
        require_write_access(&context)?;
        if args.title.is_none() && args.add_song_ids.is_empty() {
            return Err(ErrorData::invalid_params(
                "Provide title or add_song_ids to update",
                None,
            ));
        }
        if let Some(title) = &args.title {
            validate_title(title)?;
        }
        let authorization = request_authorization(&context)?;
        let mut song_links = if args.add_song_ids.is_empty() {
            None
        } else {
            let mut links = self
                .collections
                .get_collection_for_user(&authorization, &args.id)
                .await
                .map_err(tool_error)?
                .songs;
            links.extend(
                bounded_ids(args.add_song_ids)?
                    .into_iter()
                    .map(collection_song_link),
            );
            Some(std::mem::take(&mut links))
        };
        let collection = self
            .collections
            .patch_collection_for_user(
                &authorization,
                &args.id,
                PatchCollection {
                    title: args.title,
                    cover: None,
                    songs: song_links.take(),
                    owner: None,
                },
            )
            .await
            .map_err(tool_error)?;
        structured(json!(collection))
    }

    #[tool(
        name = "transfer_song_between_collections",
        description = "Move a song link atomically from one writable collection to another. Requires music:write.",
        annotations(
            read_only_hint = false,
            destructive_hint = false,
            open_world_hint = false
        )
    )]
    async fn transfer_song_between_collections(
        &self,
        Parameters(args): Parameters<TransferCollectionSongArgs>,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResult, ErrorData> {
        require_write_access(&context)?;
        let authorization = request_authorization(&context)?;
        let result = self
            .collections
            .transfer_song_between_collections_for_user(
                &authorization,
                &args.source_collection_id,
                &args.song_id,
                TransferCollectionSong {
                    target: args.target_collection_id,
                    key: None,
                    nr: args.nr,
                },
            )
            .await
            .map_err(tool_error)?;
        structured(json!(result))
    }
}

#[tool_handler]
impl ServerHandler for McpServer {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
            .with_protocol_version(ProtocolVersion::V_2026_07_28)
            .with_server_info(Implementation::new("worshipviewer", env!("CARGO_PKG_VERSION")))
            .with_instructions("Search and read songs, setlists, collections, and team summaries available to your Worship Viewer account. With music:write consent, create and edit songs, setlists, and collections. Existing team permissions still apply.")
    }

    fn supported_protocol_versions(&self) -> std::borrow::Cow<'static, [ProtocolVersion]> {
        std::borrow::Cow::Borrowed(&[
            ProtocolVersion::V_2026_07_28,
            ProtocolVersion::V_2025_11_25,
            ProtocolVersion::V_2025_06_18,
            ProtocolVersion::V_2025_03_26,
        ])
    }
}

fn request_authorization(
    context: &RequestContext<RoleServer>,
) -> Result<AuthorizationContext, ErrorData> {
    Ok(request_identity(context)?.authorization)
}

fn request_identity(context: &RequestContext<RoleServer>) -> Result<McpIdentity, ErrorData> {
    let parts = context
        .extensions
        .get::<http::request::Parts>()
        .ok_or_else(|| ErrorData::internal_error("Missing HTTP request context", None))?;
    let identity = parts
        .extensions
        .get::<McpIdentity>()
        .ok_or_else(|| ErrorData::internal_error("Missing authenticated MCP identity", None))?;
    Ok(identity.clone())
}

fn require_write_access(context: &RequestContext<RoleServer>) -> Result<(), ErrorData> {
    if request_identity(context)?.can_write {
        Ok(())
    } else {
        Err(ErrorData::invalid_params(
            "This tool requires an OAuth grant with music:write access",
            None,
        ))
    }
}

fn bounded_query(query: Option<String>) -> Result<Option<String>, ErrorData> {
    let Some(query) = query else {
        return Ok(None);
    };
    let query = query.trim();
    if query.len() > 200 {
        return Err(ErrorData::invalid_params(
            "q must be 200 characters or fewer",
            None,
        ));
    }
    Ok((!query.is_empty()).then(|| query.to_owned()))
}

fn bounded_page_size(page_size: Option<u32>) -> Result<u32, ErrorData> {
    let page_size = page_size.unwrap_or(20);
    if page_size == 0 || page_size > 100 {
        return Err(ErrorData::invalid_params(
            "page_size must be between 1 and 100",
            None,
        ));
    }
    Ok(page_size)
}

fn nested_query(page: Option<u32>, page_size: Option<u32>) -> Result<ListQuery, ErrorData> {
    let query = ListQuery {
        page,
        page_size: Some(bounded_page_size(page_size)?),
        ..ListQuery::default()
    };
    query
        .validate()
        .map_err(|message| ErrorData::invalid_params(message, None))
}

fn list_query(args: SearchArgs) -> Result<ListQuery, ErrorData> {
    let query = ListQuery {
        page: args.page,
        page_size: Some(bounded_page_size(args.page_size)?),
        q: bounded_query(args.q)?,
        team: args.team,
    };
    query
        .validate()
        .map_err(|message| ErrorData::invalid_params(message, None))
}

fn structured(value: Value) -> Result<CallToolResult, ErrorData> {
    Ok(CallToolResult::structured(value))
}

fn tool_error(error: AppError) -> ErrorData {
    match error {
        AppError::InvalidRequest(message)
        | AppError::InvalidPageSize(message)
        | AppError::Conflict(message) => ErrorData::invalid_params(message, None),
        AppError::NotFound(_) => ErrorData::resource_not_found(
            "The resource was not found or is not accessible to this user",
            None,
        ),
        AppError::Forbidden => ErrorData::invalid_params(
            "The signed-in user does not have permission to change this resource",
            None,
        ),
        _ => ErrorData::internal_error("Worship Viewer could not complete this request", None),
    }
}

fn validate_title(title: &str) -> Result<(), ErrorData> {
    if title.trim().is_empty() {
        return Err(ErrorData::invalid_params("title must not be empty", None));
    }
    Ok(())
}

fn bounded_ids(ids: Vec<String>) -> Result<Vec<String>, ErrorData> {
    if ids.len() > 500 {
        return Err(ErrorData::invalid_params(
            "song_ids must contain 500 items or fewer",
            None,
        ));
    }
    ids.into_iter()
        .map(|id| {
            let id = id.trim();
            if id.is_empty() {
                Err(ErrorData::invalid_params(
                    "song_ids must not contain empty IDs",
                    None,
                ))
            } else {
                Ok(id.to_owned())
            }
        })
        .collect()
}

fn setlist_song_item(id: String) -> SetlistItem {
    SetlistItem::Song(SetlistSongLink {
        id,
        ..SetlistSongLink::default()
    })
}

fn collection_song_link(id: String) -> CollectionSongLink {
    CollectionSongLink {
        id,
        ..CollectionSongLink::default()
    }
}

fn replace_setlist_song_items(
    existing: Vec<SetlistItem>,
    song_ids: Vec<String>,
) -> Vec<SetlistItem> {
    let mut previous_by_id: std::collections::HashMap<String, VecDeque<SetlistSongLink>> =
        std::collections::HashMap::new();
    for item in &existing {
        if let SetlistItem::Song(link) = item {
            previous_by_id
                .entry(link.id.clone())
                .or_default()
                .push_back(link.clone());
        }
    }
    let mut songs: VecDeque<SetlistSongLink> = song_ids
        .into_iter()
        .map(|id| {
            previous_by_id
                .get_mut(&id)
                .and_then(VecDeque::pop_front)
                .unwrap_or_else(|| SetlistSongLink {
                    id,
                    ..SetlistSongLink::default()
                })
        })
        .collect();

    let mut result = Vec::with_capacity(existing.len().max(songs.len()));
    for item in existing {
        match item {
            SetlistItem::Media(_) => result.push(item),
            SetlistItem::Song(_) => {
                if let Some(song) = songs.pop_front() {
                    result.push(SetlistItem::Song(song));
                }
            }
        }
    }
    result.extend(songs.into_iter().map(SetlistItem::Song));
    result
}

fn metadata_patch(args: SongMetadataPatchArgs) -> Result<PatchSongData, ErrorData> {
    let has_change = args.titles.is_some()
        || args.subtitle.is_some()
        || args.copyright.is_some()
        || args.key.is_some()
        || args.artists.is_some()
        || args.languages.is_some()
        || args.tempo.is_some()
        || args.time.is_some()
        || args.tags.is_some()
        || args.not_a_song.is_some();
    if !has_change {
        return Err(ErrorData::invalid_params(
            "metadata must include at least one field to update",
            None,
        ));
    }
    if args.key.is_some_and(|level| level > 11) {
        return Err(ErrorData::invalid_params(
            "key must be a pitch class from 0 to 11",
            None,
        ));
    }
    Ok(PatchSongData {
        titles: args.titles,
        subtitle: args.subtitle.map(Patch::Value).unwrap_or(Patch::Missing),
        copyright: args.copyright.map(Patch::Value).unwrap_or(Patch::Missing),
        key: args
            .key
            .map(|level| Patch::Value(chordlib::types::SimpleChord::new(level)))
            .unwrap_or(Patch::Missing),
        artists: args.artists,
        languages: args.languages,
        tempo: args.tempo.map(Patch::Value).unwrap_or(Patch::Missing),
        time: args
            .time
            .map(|[numerator, denominator]| Patch::Value((numerator, denominator)))
            .unwrap_or(Patch::Missing),
        tags: args.tags,
        sections: None,
    })
}

fn chordpro_patch(data: chordlib::types::Song) -> PatchSongData {
    PatchSongData {
        titles: Some(data.titles),
        subtitle: data.subtitle.map(Patch::Value).unwrap_or(Patch::Null),
        copyright: data.copyright.map(Patch::Value).unwrap_or(Patch::Null),
        key: data.key.map(Patch::Value).unwrap_or(Patch::Null),
        artists: Some(data.artists),
        languages: Some(data.languages),
        tempo: data.tempo.map(Patch::Value).unwrap_or(Patch::Null),
        time: data.time.map(Patch::Value).unwrap_or(Patch::Null),
        tags: Some(data.tags),
        sections: Some(data.sections),
    }
}

fn team_summary(team: Team, user_id: &str) -> TeamSummary {
    let personal = team.owner.as_ref().is_some_and(|owner| owner.id == user_id);
    let role = if personal {
        "admin"
    } else {
        team.members
            .iter()
            .find(|member| member.user.id == user_id)
            .map(|member| match &member.role {
                TeamRole::Admin => "admin",
                TeamRole::ContentMaintainer => "content_maintainer",
                TeamRole::Guest => "guest",
            })
            .unwrap_or("read_only")
    };
    TeamSummary {
        id: team.id,
        name: team.name,
        access: role.to_owned(),
        can_write_library: matches!(role, "admin" | "content_maintainer"),
        personal,
    }
}

#[derive(Clone)]
pub struct McpGateway {
    service: StreamableHttpService<McpServer, NeverSessionManager>,
}

impl McpGateway {
    pub fn new(
        songs: SongServiceHandle,
        setlists: SetlistServiceHandle,
        collections: CollectionServiceHandle,
        teams: TeamServiceHandle,
        public_base_url: &str,
    ) -> Self {
        let authority = url::Url::parse(public_base_url)
            .ok()
            .and_then(|url| {
                url.host_str().map(|host| match url.port() {
                    Some(port) => format!("{host}:{port}"),
                    None => host.to_owned(),
                })
            })
            .unwrap_or_else(|| "localhost".to_owned());
        let config = StreamableHttpServerConfig::default()
            .with_legacy_session_mode(false)
            .with_json_response(true)
            .with_stateless_protocol_metadata_required(false)
            .with_allowed_hosts([authority, "localhost".to_owned(), "127.0.0.1".to_owned()]);
        let server = McpServer {
            songs,
            setlists,
            collections,
            teams,
        };
        let manager = Arc::new(NeverSessionManager::default());
        let service = StreamableHttpService::new(move || Ok(server.clone()), manager, config);
        Self { service }
    }
}

#[utoipa::path(
    post,
    path = "/mcp",
    responses(
        (status = 200, description = "MCP Streamable HTTP response"),
        (status = 401, description = "A valid OAuth bearer token is required", headers(("WWW-Authenticate" = String, description = "Protected resource metadata URL"))),
        (status = 413, description = "MCP request exceeds the 4 MiB body limit")
    ),
    security(("McpAccessToken" = [])),
    tag = "MCP"
)]
#[post("")]
pub(crate) async fn handle(
    request: HttpRequest,
    payload: web::Payload,
    gateway: Data<McpGateway>,
    db: Data<crate::database::Database>,
    oauth_config: Data<super::oauth::McpOauthConfig>,
) -> HttpResponse {
    let Some((scheme, token)) = request
        .headers()
        .get(actix_web::http::header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.split_once(' '))
    else {
        return oauth_challenge(&oauth_config, "invalid_token");
    };
    if !scheme.eq_ignore_ascii_case("Bearer") || token.trim().is_empty() {
        return oauth_challenge(&oauth_config, "invalid_token");
    }
    let Some(identity) = super::oauth::authenticate_access_token(
        db.get_ref(),
        token.trim(),
        oauth_config.resource(),
    )
    .await
    else {
        return oauth_challenge(&oauth_config, "invalid_token");
    };

    let mut payload = payload;
    let mut body = bytes::BytesMut::new();
    while let Some(chunk) = payload.next().await {
        let Ok(chunk) = chunk else {
            return HttpResponse::BadRequest().finish();
        };
        if body.len().saturating_add(chunk.len()) > 4 * 1024 * 1024 {
            return HttpResponse::PayloadTooLarge().finish();
        }
        body.extend_from_slice(&chunk);
    }

    let mut builder = http::Request::builder()
        .method(request.method().as_str())
        .uri(request.uri().to_string());
    if let Some(headers) = builder.headers_mut() {
        for (name, value) in request.headers() {
            if name != actix_web::http::header::AUTHORIZATION
                && let (Ok(name), Ok(value)) = (
                    http::header::HeaderName::from_bytes(name.as_str().as_bytes()),
                    http::header::HeaderValue::from_bytes(value.as_bytes()),
                )
            {
                headers.append(name, value);
            }
        }
    }
    let mut http_request = match builder.body(Full::new(Bytes::from(body))) {
        Ok(request) => request,
        Err(_) => return HttpResponse::BadRequest().finish(),
    };
    http_request.extensions_mut().insert(identity);

    let mut service = gateway.service.clone();
    let response = match tower_service::Service::call(&mut service, http_request).await {
        Ok(response) => response,
        Err(never) => match never {},
    };
    let (parts, body) = response.into_parts();
    let mut response_builder = HttpResponse::build(
        actix_web::http::StatusCode::from_u16(parts.status.as_u16())
            .unwrap_or(actix_web::http::StatusCode::INTERNAL_SERVER_ERROR),
    );
    for (name, value) in &parts.headers {
        if let (Ok(name), Ok(value)) = (
            actix_web::http::header::HeaderName::from_bytes(name.as_str().as_bytes()),
            actix_web::http::header::HeaderValue::from_bytes(value.as_bytes()),
        ) {
            response_builder.insert_header((name, value));
        }
    }
    let stream = body
        .into_data_stream()
        .map_err(|never: Infallible| match never {});
    response_builder.streaming(stream)
}

fn oauth_challenge(config: &super::oauth::McpOauthConfig, error: &str) -> HttpResponse {
    let resource_metadata = config.endpoint("/.well-known/oauth-protected-resource/mcp");
    HttpResponse::Unauthorized()
        .insert_header((
            actix_web::http::header::WWW_AUTHENTICATE,
            format!("Bearer resource_metadata=\"{resource_metadata}\", error=\"{error}\""),
        ))
        .finish()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replacing_setlist_song_ids_keeps_media_slots_and_matching_song_settings() {
        let mut chorus = SetlistSongLink {
            id: "chorus".into(),
            nr: Some("2".into()),
            ..SetlistSongLink::default()
        };
        chorus.tempo = Some(92);
        let existing = vec![
            setlist_song_item("opening".into()),
            SetlistItem::media("video"),
            SetlistItem::Song(chorus),
        ];

        let updated =
            replace_setlist_song_items(existing, vec!["chorus".into(), "new-song".into()]);

        assert_eq!(updated.len(), 3);
        assert_eq!(updated[0].as_song().unwrap().id, "chorus");
        assert_eq!(updated[0].as_song().unwrap().nr.as_deref(), Some("2"));
        assert_eq!(updated[0].as_song().unwrap().tempo, Some(92));
        assert_eq!(updated[1].as_media_id(), Some("video"));
        assert_eq!(updated[2].as_song().unwrap().id, "new-song");
    }

    #[test]
    fn metadata_patch_requires_a_change_and_valid_key() {
        assert!(
            metadata_patch(SongMetadataPatchArgs {
                not_a_song: None,
                titles: None,
                subtitle: None,
                copyright: None,
                key: None,
                artists: None,
                languages: None,
                tempo: None,
                time: None,
                tags: None,
            })
            .is_err()
        );
        assert!(
            metadata_patch(SongMetadataPatchArgs {
                not_a_song: None,
                titles: None,
                subtitle: None,
                copyright: None,
                key: Some(12),
                artists: None,
                languages: None,
                tempo: None,
                time: None,
                tags: None,
            })
            .is_err()
        );
    }
}
