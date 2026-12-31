//! Asking GitHub's API for a repository's default branch, the folder its pictures are in, and the
//! pictures.

use axum::body::Bytes;
use reqwest::header::{ACCEPT, ETAG, IF_NONE_MATCH};
use reqwest::{RequestBuilder, Response, StatusCode};
use serde::Deserialize;
use serde::de::DeserializeOwned;

use super::{BIGGEST, Picture, Pictures, Which, folder, kind};

/// The file types people may use, in the order one is picked when there are several.
const EXTENSIONS: [&str; 5] = ["png", "jpg", "jpeg", "gif", "webp"];

/// What GitHub said.
pub(super) enum Answer<T> {
    /// It's unchanged.
    Same,
    /// It's this, with this tag.
    Found(T, Option<String>),
    /// There's no such thing.
    Missing,
    /// GitHub didn't answer.
    Failed,
}

/// GitHub didn't send a picture: ask again next time.
pub(super) struct Failed;

/// The part of GitHub's answer about a repository we use.
#[derive(Deserialize)]
struct Repo {
    default_branch: String,
}

/// A file in a repository's folder, as GitHub lists it.
#[derive(Debug, Deserialize)]
pub(super) struct File {
    name: String,
    #[serde(rename = "type")]
    kind: String,
    sha: String,
    size: u64,
}

impl Pictures {
    /// `repo`'s default branch, unless its tag is still `etag`.
    pub(super) async fn branch(&self, repo: &str, etag: Option<&str>) -> Answer<String> {
        let path = format!("repos/{repo}");
        let answer = self.json::<Repo>(&path, etag).await;
        match answer {
            Answer::Found(found, etag) => Answer::Found(found.default_branch, etag),
            Answer::Same => Answer::Same,
            Answer::Missing => Answer::Missing,
            Answer::Failed => Answer::Failed,
        }
    }

    /// The files in the folder of `repo`'s pictures on its default branch, unless its tag is
    /// still `etag`.
    pub(super) async fn folder(&self, repo: &str, etag: Option<&str>) -> Answer<Vec<File>> {
        let path = format!("repos/{repo}/contents{}", folder(repo));
        self.json::<Vec<File>>(&path, etag).await
    }

    /// The picture `which` among `files`, if there's a good one. `old` is what we have, kept
    /// if the file is unchanged.
    pub(super) async fn picture(
        &self,
        repo: &str,
        files: &[File],
        which: Which,
        old: Option<&Picture>,
    ) -> Result<Option<Picture>, Failed> {
        let Some(file) = pick(files, which) else {
            return Ok(None);
        };
        if let Some(old) = old.filter(|old| old.sha == file.sha) {
            return Ok(Some(old.clone()));
        }
        if usize::try_from(file.size).map_or(true, |size| size > BIGGEST) {
            return Ok(None);
        }
        let Some(request) = self.request(&format!("repos/{repo}/git/blobs/{}", file.sha)) else {
            return Ok(None);
        };
        let request = request.header(ACCEPT, "application/vnd.github.raw+json");
        let response = request.send().await.map_err(|error| {
            tracing::warn!(%error, "GitHub didn't answer for a picture");
            Failed
        })?;
        match response.status() {
            StatusCode::OK => {}
            StatusCode::NOT_FOUND => return Ok(None),
            status => {
                tracing::warn!(%status, "GitHub didn't give a picture");
                return Err(Failed);
            }
        }
        let bytes = capped(response).await?;
        Ok(bytes.and_then(|bytes| {
            let kind = kind::of(&bytes)?;
            Some(Picture {
                sha: file.sha.clone(),
                kind,
                bytes,
            })
        }))
    }

    /// GitHub's JSON at `path`, unless its tag is still `etag`.
    async fn json<T: DeserializeOwned>(&self, path: &str, etag: Option<&str>) -> Answer<T> {
        let Some(mut request) = self.request(path) else {
            return Answer::Missing;
        };
        if let Some(etag) = etag {
            request = request.header(IF_NONE_MATCH, etag);
        }
        match request.send().await {
            Ok(response) => read(response).await,
            Err(error) => {
                tracing::warn!(%error, "GitHub didn't answer for pictures");
                Answer::Failed
            }
        }
    }

    /// A request to GitHub's API for `path`, with our token if set.
    fn request(&self, path: &str) -> Option<RequestBuilder> {
        let mut request = self
            .client
            .as_ref()?
            .get(format!("{}/{path}", self.api))
            .header(ACCEPT, "application/vnd.github+json");
        if let Some(token) = &self.token {
            request = request.bearer_auth(token);
        }
        Some(request)
    }
}

/// What GitHub's JSON `response` says.
async fn read<T: DeserializeOwned>(response: Response) -> Answer<T> {
    match response.status() {
        StatusCode::NOT_MODIFIED => Answer::Same,
        StatusCode::NOT_FOUND => Answer::Missing,
        StatusCode::OK => {
            let etag = response
                .headers()
                .get(ETAG)
                .and_then(|v| v.to_str().ok())
                .map(str::to_owned);
            match response.json::<T>().await {
                Ok(found) => Answer::Found(found, etag),
                // A file where the folder should be, say: no pictures.
                Err(_) => Answer::Missing,
            }
        }
        status => {
            tracing::warn!(%status, "GitHub didn't say what pictures a project has");
            Answer::Failed
        }
    }
}

/// The file people mean as the picture `which`: `icon.png`, say, or `icon.jpg` if there's no
/// PNG. Names are matched without regard to case.
fn pick(files: &[File], which: Which) -> Option<&File> {
    EXTENSIONS.iter().find_map(|extension| {
        let name = format!("{}.{extension}", which.stem());
        files
            .iter()
            .find(|f| f.kind == "file" && f.name.eq_ignore_ascii_case(&name))
    })
}

/// The body of `response`, or `None` if it's bigger than [`BIGGEST`]: it stops reading there.
async fn capped(mut response: Response) -> Result<Option<Bytes>, Failed> {
    let most = u64::try_from(BIGGEST).unwrap_or(u64::MAX);
    if response.content_length().is_some_and(|n| n > most) {
        return Ok(None);
    }
    let mut body = Vec::new();
    loop {
        match response.chunk().await {
            Ok(Some(chunk)) if body.len() + chunk.len() > BIGGEST => return Ok(None),
            Ok(Some(chunk)) => body.extend_from_slice(&chunk),
            Ok(None) => return Ok(Some(body.into())),
            Err(error) => {
                tracing::warn!(%error, "a picture didn't arrive");
                return Err(Failed);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{File, Which, pick};

    fn file(name: &str, kind: &str) -> File {
        File {
            name: name.to_owned(),
            kind: kind.to_owned(),
            sha: name.to_owned(),
            size: 1,
        }
    }

    #[test]
    fn the_first_good_name_is_the_picture() {
        let files = [
            file("cover.webp", "file"),
            file("icon.gif", "file"),
            file("Cover.JPG", "file"),
            file("icon.svg", "file"),
            file("icon.png", "dir"),
            file("readme.md", "file"),
        ];
        let name = |which| pick(&files, which).map(|f| f.name.as_str());
        assert_eq!(name(Which::Cover), Some("Cover.JPG"));
        assert_eq!(name(Which::Icon), Some("icon.gif"));
        assert_eq!(pick(&files[3..], Which::Icon).map(|f| &f.name), None);
    }
}
