use actix_web::http::header;
use actix_web::{
    HttpRequest, HttpResponse, Scope, get,
    web::{self, Bytes, Data, Path, ReqData},
};

use crate::auth::AuthorizationContext;
#[allow(unused_imports)]
use crate::docs::Problem;
use crate::error::AppError;
use crate::http_cache::{if_none_match_matches, weak_etag_from_bytes};
use crate::resources::user::User;
use crate::resources::user::service::UserServiceHandle;
use crate::settings::ProfilePictureLimits;

use super::ProfilePicture;
use super::ProfilePictureServiceHandle;

pub fn scope(upload_max_bytes: usize) -> Scope {
    web::scope("/profile-pictures")
        .service(
            web::resource("/me")
                .app_data(web::PayloadConfig::new(upload_max_bytes))
                .route(web::put().to(put_profile_picture))
                .route(web::delete().to(delete_profile_picture)),
        )
        .service(get_profile_picture)
}

#[utoipa::path(
    get,
    path = "/api/v1/profile-pictures/{user_id}",
    params(("user_id" = String, Path, description = "User identifier")),
    responses(
        (status = 200, description = "Uploaded profile picture, or cached OAuth picture when no upload exists", content_type = "image/*", body = Vec<u8>),
        (status = 400, description = "Invalid user identifier", body = Problem, content_type = "application/problem+json"),
        (status = 401, description = "Authentication required", body = Problem, content_type = "application/problem+json"),
        (status = 404, description = "User or profile picture not found", body = Problem, content_type = "application/problem+json"),
        (status = 429, description = "API rate limit exceeded", body = Problem, content_type = "application/problem+json"),
        (status = 500, description = "Failed to read profile picture", body = Problem, content_type = "application/problem+json")
    ),
    tag = "Profile pictures",
    security(("SessionCookie" = []), ("SessionToken" = []))
)]
#[get("/{user_id}")]
async fn get_profile_picture(
    req: HttpRequest,
    svc: Data<ProfilePictureServiceHandle>,
    user_id: Path<String>,
) -> Result<HttpResponse, AppError> {
    let ProfilePicture {
        content_type,
        bytes,
    } = svc.get_for_user(&user_id).await?;
    let etag = weak_etag_from_bytes(&bytes);
    if if_none_match_matches(&req, &etag) {
        return Ok(HttpResponse::NotModified()
            .insert_header((header::ETAG, etag))
            .insert_header((header::CACHE_CONTROL, "private, no-cache"))
            .finish());
    }
    Ok(HttpResponse::Ok()
        .insert_header((header::ETAG, etag))
        .insert_header((header::CONTENT_TYPE, content_type))
        .insert_header((header::CACHE_CONTROL, "private, no-cache"))
        .insert_header((header::X_CONTENT_TYPE_OPTIONS, "nosniff"))
        .insert_header((header::CONTENT_LENGTH, bytes.len().to_string()))
        .body(bytes))
}

#[utoipa::path(
    put,
    path = "/api/v1/profile-pictures/me",
    request_body(
        content((Vec<u8> = "image/jpeg"), (Vec<u8> = "image/png")),
        description = "Raw JPEG or PNG bytes; Content-Type must match the image magic bytes"
    ),
    responses(
        (status = 200, description = "Uploaded; returns updated `User`", body = User),
        (status = 400, description = "Invalid Content-Type or image", body = Problem, content_type = "application/problem+json"),
        (status = 401, description = "Authentication required", body = Problem, content_type = "application/problem+json"),
        (status = 413, description = "Payload too large", body = Problem, content_type = "application/problem+json"),
        (status = 429, description = "API rate limit exceeded", body = Problem, content_type = "application/problem+json"),
        (status = 500, description = "Server error", body = Problem, content_type = "application/problem+json")
    ),
    tag = "Profile pictures",
    security(("SessionCookie" = []), ("SessionToken" = []))
)]
async fn put_profile_picture(
    ctx: ReqData<AuthorizationContext>,
    svc: Data<UserServiceHandle>,
    picture_svc: Data<ProfilePictureServiceHandle>,
    limits: Data<ProfilePictureLimits>,
    req: HttpRequest,
    body: Bytes,
) -> Result<HttpResponse, AppError> {
    let content_type = req
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|header| header.to_str().ok())
        .ok_or_else(|| AppError::invalid_request("missing Content-Type"))?;
    let user = svc
        .upload_profile_picture(
            picture_svc.get_ref(),
            &ctx,
            content_type,
            body.as_ref(),
            limits.max_bytes,
        )
        .await?;
    Ok(HttpResponse::Ok().json(user))
}

#[utoipa::path(
    delete,
    path = "/api/v1/profile-pictures/me",
    responses(
        (status = 200, description = "Removed uploaded picture if any; returns updated `User`", body = User),
        (status = 401, description = "Authentication required", body = Problem, content_type = "application/problem+json"),
        (status = 429, description = "API rate limit exceeded", body = Problem, content_type = "application/problem+json"),
        (status = 500, description = "Server error", body = Problem, content_type = "application/problem+json")
    ),
    tag = "Profile pictures",
    security(("SessionCookie" = []), ("SessionToken" = []))
)]
async fn delete_profile_picture(
    ctx: ReqData<AuthorizationContext>,
    svc: Data<UserServiceHandle>,
    picture_svc: Data<ProfilePictureServiceHandle>,
) -> Result<HttpResponse, AppError> {
    let user = svc
        .clear_uploaded_profile_picture(picture_svc.get_ref(), &ctx)
        .await?;
    Ok(HttpResponse::Ok().json(user))
}
