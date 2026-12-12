use super::{
    blob, collection, media, monitoring, profile_picture, room, setlist, song, team, user,
};
use crate::about;
use crate::auth::middleware::RequireUser;
use crate::governor_audit::AuditRateLimit429;
use crate::governor_peer::PeerOrFallbackIpKeyExtractor;
use crate::settings::MediaAssetUploadLimits;
use actix_governor::{Governor, GovernorConfigBuilder};
use actix_web::{dev::HttpServiceFactory, web};

pub fn scope(
    blob_upload_max_bytes: usize,
    avatar_upload_max_bytes: usize,
    media_asset_upload_limits: MediaAssetUploadLimits,
    api_rate_limit_rps: u64,
    api_rate_limit_burst: u32,
) -> impl HttpServiceFactory {
    let api_governor = GovernorConfigBuilder::default()
        .requests_per_second(api_rate_limit_rps)
        .burst_size(api_rate_limit_burst)
        .key_extractor(PeerOrFallbackIpKeyExtractor)
        .use_headers()
        .finish()
        .expect("API rate-limit configuration");
    web::scope("/api/v1")
        .wrap(Governor::new(&api_governor))
        .wrap(AuditRateLimit429)
        .service(about::get_about)
        .service(crate::installers::list_installers)
        .service(crate::installers::list_installer_releases)
        .service(crate::installers::download_installer)
        .service(room::message_rest::scope())
        .service(
            web::scope("")
                .wrap(RequireUser)
                .service(crate::resources::audio_samples::scope())
                .service(blob::rest::scope(blob_upload_max_bytes))
                .service(profile_picture::scope(avatar_upload_max_bytes))
                .service(collection::rest::scope(blob_upload_max_bytes))
                .service(media::rest::scope(media_asset_upload_limits))
                .service(setlist::rest::scope())
                .service(song::rest::scope())
                .service(team::rest::scope(blob_upload_max_bytes))
                .service(team::invitations_accept_scope())
                .service(monitoring::rest::scope())
                .service(user::rest::scope()),
        )
}
