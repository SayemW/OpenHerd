//! `/p/{project}/icon` and `/p/{project}/cover`: a project's own pictures, served from here so
//! people's browsers don't ask GitHub, and only as the type their first bytes say.

use axum::extract::{Path, RawQuery, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::IntoResponse;

use super::Which;
use crate::{PageResult, Web, short_repo};

/// `/p/{project}/icon`: the project's own icon.
pub(crate) async fn icon(
    State(state): State<Web>,
    Path(project): Path<String>,
    RawQuery(query): RawQuery,
    headers: HeaderMap,
) -> PageResult {
    picture(&state, &project, Which::Icon, (query, &headers)).await
}

/// `/p/{project}/cover`: the project's own cover.
pub(crate) async fn cover(
    State(state): State<Web>,
    Path(project): Path<String>,
    RawQuery(query): RawQuery,
    headers: HeaderMap,
) -> PageResult {
    picture(&state, &project, Which::Cover, (query, &headers)).await
}

/// The picture `which` of `project`. Its address with the picture's version in it, as pages
/// give it, is kept for a year; any other is checked again after ten minutes.
async fn picture(
    state: &Web,
    project: &str,
    which: Which,
    (query, headers): (Option<String>, &HeaderMap),
) -> PageResult {
    let network = state.hub.network(project).await?;
    let kept = match network.repo.as_deref() {
        Some(repo) => state.pictures.of(short_repo(repo)).await,
        None => None,
    };
    let Some(picture) = kept.as_deref().and_then(|kept| kept.get(which)) else {
        return Ok(StatusCode::NOT_FOUND.into_response());
    };
    let etag = format!("\"{}\"", picture.sha);
    let versioned = query.is_some_and(|q| q == format!("v={}", picture.version()));
    let cache = if versioned {
        "public, max-age=31536000, immutable"
    } else {
        "public, max-age=600"
    };
    let headers_out = [
        (header::CACHE_CONTROL, cache.to_owned()),
        (header::ETAG, etag.clone()),
    ];
    let unchanged = headers
        .get(header::IF_NONE_MATCH)
        .is_some_and(|seen| seen.as_bytes() == etag.as_bytes());
    if unchanged {
        return Ok((StatusCode::NOT_MODIFIED, headers_out).into_response());
    }
    Ok((
        [(header::CONTENT_TYPE, picture.kind.to_owned())],
        headers_out,
        picture.bytes.clone(),
    )
        .into_response())
}
