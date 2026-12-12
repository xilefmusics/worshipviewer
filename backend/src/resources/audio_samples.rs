use std::{io, path::PathBuf};

use actix_files::NamedFile;
use actix_web::{
    HttpRequest, HttpResponse, Scope, get,
    http::header,
    web::{self, Path, Query},
};
use serde::Deserialize;

#[allow(unused_imports)]
use crate::docs::Problem;
use crate::error::AppError;

pub struct AudioSamples {
    directory: PathBuf,
}

impl AudioSamples {
    pub fn new(directory: impl Into<PathBuf>) -> Self {
        Self {
            directory: directory.into(),
        }
    }

    async fn serve(
        &self,
        request: &HttpRequest,
        relative_path: PathBuf,
        content_type: &'static str,
    ) -> Result<HttpResponse, AppError> {
        let path = self.directory.join(relative_path);
        let file = web::block(move || NamedFile::open(path))
            .await
            .map_err(|error| AppError::internal_from_err("open audio sample", error))?
            .map_err(|error| match error.kind() {
                io::ErrorKind::NotFound => AppError::NotFound("audio sample not found".into()),
                _ => AppError::internal_from_err("open audio sample", error),
            })?;
        let mut response = file.disable_content_disposition().into_response(request);
        response.headers_mut().insert(
            header::CONTENT_TYPE,
            header::HeaderValue::from_static(content_type),
        );
        response.headers_mut().insert(
            header::CACHE_CONTROL,
            header::HeaderValue::from_static("private, max-age=3600"),
        );
        Ok(response)
    }
}

pub fn scope() -> Scope {
    web::scope("/audio-samples")
        .service(get_cue_bank)
        .service(get_audio_sample)
}

#[utoipa::path(
    get,
    path = "/api/v1/audio-samples/cue-bank",
    responses(
        (status = 200, description = "Encoded cue bank used by the sampler", content_type = "application/octet-stream"),
        (status = 401, description = "Authentication required", body = Problem, content_type = "application/problem+json"),
        (status = 404, description = "Cue bank not found", body = Problem, content_type = "application/problem+json"),
        (status = 429, description = "API rate limit exceeded", body = Problem, content_type = "application/problem+json")
    ),
    tag = "Audio samples",
    security(
        ("SessionCookie" = []),
        ("SessionToken" = [])
    )
)]
#[get("/cue-bank")]
pub async fn get_cue_bank(
    request: HttpRequest,
    samples: web::Data<AudioSamples>,
) -> Result<HttpResponse, AppError> {
    samples
        .serve(
            &request,
            PathBuf::from("cue/cues.cuebank"),
            "application/octet-stream",
        )
        .await
}

#[utoipa::path(
    get,
    path = "/api/v1/audio-samples/{category}/{id}",
    params(
        ("category" = String, Path, description = "Sample category: click or pad"),
        ("id" = String, Path, description = "Stable allowlisted sample name within the category"),
        ("format" = Option<String>, Query, description = "Sample format: wav (default), or mp3 for pad samples")
    ),
    responses(
        (status = 200, description = "Click or pad sample bytes; format determines audio/wav or audio/mpeg", content_type = "audio/*"),
        (status = 401, description = "Authentication required", body = Problem, content_type = "application/problem+json"),
        (status = 404, description = "Sample not found", body = Problem, content_type = "application/problem+json"),
        (status = 429, description = "API rate limit exceeded", body = Problem, content_type = "application/problem+json")
    ),
    tag = "Audio samples",
    security(
        ("SessionCookie" = []),
        ("SessionToken" = [])
    )
)]
#[get("/{category}/{id}")]
pub async fn get_audio_sample(
    request: HttpRequest,
    samples: web::Data<AudioSamples>,
    path: Path<(String, String)>,
    query: Query<AudioSampleQuery>,
) -> Result<HttpResponse, AppError> {
    let (category, id) = path.into_inner();
    let format = query.format.as_deref().unwrap_or("wav");
    let Some(content_type) = sample_content_type(&category, format) else {
        return Err(AppError::NotFound("audio sample not found".into()));
    };
    let Some(stem) = sample_stem(&category, &id) else {
        return Err(AppError::NotFound("audio sample not found".into()));
    };

    let path = PathBuf::from(category).join(format!("{stem}.{format}"));
    samples.serve(&request, path, content_type).await
}

#[derive(Deserialize)]
struct AudioSampleQuery {
    format: Option<String>,
}

fn sample_content_type(category: &str, format: &str) -> Option<&'static str> {
    match (category, format) {
        ("click", "wav") | ("pad", "wav") => Some("audio/wav"),
        ("pad", "mp3") => Some("audio/mpeg"),
        _ => None,
    }
}

fn sample_stem(category: &str, id: &str) -> Option<&'static str> {
    match (category, id) {
        ("click", "hard") => Some("click_hard"),
        ("click", "soft") => Some("click_soft"),
        ("pad", "warm") => Some("tonic_01_warm"),
        ("pad", "bright") => Some("tonic_02_bright"),
        ("pad", "dark") => Some("tonic_03_dark"),
        ("pad", "choir") => Some("tonic_04_choir"),
        ("pad", "organ") => Some("tonic_05_organ"),
        ("pad", "guitar") => Some("tonic_06_guitar"),
        ("pad", "strings") => Some("tonic_07_strings"),
        ("pad", "pure") => Some("tonic_08_pure"),
        ("pad", "evolving") => Some("tonic_09_evolving"),
        ("pad", "reverse-piano") => Some("tonic_10_rev_piano"),
        ("pad", "simple") => Some("tonic_11_simple"),
        ("pad", "classic") => Some("tonic_12_classic"),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sample_content_types_follow_sample_category() {
        assert_eq!(sample_content_type("click", "wav"), Some("audio/wav"));
        assert_eq!(sample_content_type("pad", "wav"), Some("audio/wav"));
        assert_eq!(sample_content_type("pad", "mp3"), Some("audio/mpeg"));
        assert_eq!(sample_content_type("click", "mp3"), None);
        assert_eq!(sample_content_type("unknown", "wav"), None);
    }
}
