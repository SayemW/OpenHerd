//! A project's own pictures: its icon and its cover, from the `.openherd` folder of its
//! repository on GitHub (`icon.png` and `cover.png`, or `.jpg`, `.jpeg`, `.gif`, `.webp`), or for
//! an organization from its repository of that name ([`crate::code::Code::pictures`]). Only people
//! who can write to the repository can change them, like the README. A project without good ones
//! keeps the pictures made from its name ([`crate::art`]).
//!
//! The site asks GitHub's API for the folder on the default branch, fetches each file it uses by
//! its blob, keeps it only if its first bytes say PNG, JPEG, GIF or WebP and it's at most 1 MB,
//! and serves it from here ([`serve`]). Like READMEs, each repository's are kept for 10 minutes,
//! then asked for again with their `ETag`s, and only while people look. Each repository is asked
//! about once at a time, and a full cache lets its oldest go ([`crate::asking`]).

mod ask;
mod edit;
mod kind;
mod serve;

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use axum::body::Bytes;

use crate::asking::{Asking, Room, make_room};
pub(crate) use edit::Edit;
pub(crate) use serve::{cover, icon};

/// How long pictures are shown before GitHub is asked again.
const FRESH: Duration = Duration::from_mins(10);
/// The most kept at once: repositories, and bytes of pictures. Past either, the oldest go.
const ROOM: Room = Room {
    most: 1_000,
    budget: 256 << 20,
};
/// The largest picture kept, in bytes. A bigger one isn't shown.
const BIGGEST: usize = 1 << 20;
/// How long a list of projects waits for pictures nobody has asked GitHub for yet. The rest
/// show next time.
const WAIT: Duration = Duration::from_secs(2);

/// The folder `repo`'s (`owner/name`) pictures are in, as the end of a path: `.openherd`, or the
/// top of a repository with that name.
fn folder(repo: &str) -> &'static str {
    if repo.ends_with("/.openherd") {
        ""
    } else {
        "/.openherd"
    }
}

/// One of a project's pictures.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Which {
    /// The square one, beside its name.
    Icon,
    /// The wide one, on its tile and at the top of its page.
    Cover,
}

impl Which {
    /// The file's name, without its extension, and the end of its address here.
    fn stem(self) -> &'static str {
        match self {
            Self::Icon => "icon",
            Self::Cover => "cover",
        }
    }
}

/// A picture from a repository, checked.
#[derive(Debug, Clone)]
pub(crate) struct Picture {
    /// Git's id for the file: it changes when the file does.
    sha: String,
    /// Its type, from its first bytes, like `image/png`.
    kind: &'static str,
    bytes: Bytes,
}

impl Picture {
    /// The version in its address, so a new picture gets a new one.
    fn version(&self) -> &str {
        self.sha.get(..12).unwrap_or(&self.sha)
    }
}

/// What we know of one repository's pictures.
#[derive(Debug, Clone)]
pub(crate) struct Kept {
    /// When GitHub was last asked.
    at: Instant,
    /// GitHub's tag for the repository, to ask whether it changed.
    repo_etag: Option<String>,
    /// GitHub's tag for the folder the pictures are in.
    folder_etag: Option<String>,
    /// The repository's default branch, once GitHub said.
    branch: Option<String>,
    icon: Option<Picture>,
    cover: Option<Picture>,
}

impl Kept {
    /// Nothing yet.
    fn none() -> Self {
        Self {
            at: Instant::now(),
            repo_etag: None,
            folder_etag: None,
            branch: None,
            icon: None,
            cover: None,
        }
    }

    /// The picture `which`, if the repository has a good one.
    fn get(&self, which: Which) -> Option<&Picture> {
        match which {
            Which::Icon => self.icon.as_ref(),
            Which::Cover => self.cover.as_ref(),
        }
    }

    fn set(&mut self, which: Which, picture: Option<Picture>) {
        match which {
            Which::Icon => self.icon = picture,
            Which::Cover => self.cover = picture,
        }
    }

    /// The address of the picture `which` of `project` on this site, if it has one.
    pub(crate) fn address(&self, project: &str, which: Which) -> Option<String> {
        let picture = self.get(which)?;
        Some(format!(
            "/p/{project}/{}?v={}",
            which.stem(),
            picture.version()
        ))
    }

    /// The repository's default branch, if GitHub said.
    fn branch(&self) -> Option<&str> {
        self.branch.as_deref()
    }

    /// How many bytes its pictures take.
    fn size(&self) -> usize {
        [&self.icon, &self.cover]
            .into_iter()
            .flatten()
            .map(|p| p.bytes.len())
            .sum()
    }
}

/// Projects' own pictures from GitHub, kept for [`FRESH`]. Off in tests, unless they set a
/// GitHub of their own.
#[derive(Debug, Clone)]
pub(crate) struct Pictures {
    client: Option<reqwest::Client>,
    api: Arc<str>,
    token: Option<Arc<str>>,
    kept: Arc<Mutex<HashMap<String, Arc<Kept>>>>,
    asking: Asking<Arc<Kept>>,
}

impl Pictures {
    /// Pictures from the GitHub API at `api`, with `token` if set (it lets the site ask more
    /// often), or none at all if `on` is false.
    pub(crate) fn new(on: bool, api: &str, token: Option<&str>) -> Self {
        Self {
            client: crate::github::client(on, Duration::from_secs(4)),
            api: api.trim_end_matches('/').into(),
            token: token.map(Into::into),
            kept: Arc::default(),
            asking: Asking::default(),
        }
    }

    /// What we know of `repo`'s (`owner/name`) pictures, or `None` if GitHub isn't asked. Ones
    /// kept too long are shown while they're asked for again.
    pub(crate) async fn of(&self, repo: &str) -> Option<Arc<Kept>> {
        self.client.as_ref()?;
        let kept = self.lock().get(repo).cloned();
        match kept {
            Some(kept) if kept.at.elapsed() < FRESH => Some(kept),
            Some(kept) => {
                // Fresh again for everyone else, while one request asks GitHub.
                let again = Kept {
                    at: Instant::now(),
                    ..(*kept).clone()
                };
                self.keep(repo, Arc::new(again));
                let (pictures, repo, old) = (self.clone(), repo.to_owned(), kept.clone());
                tokio::spawn(async move { pictures.refresh(&repo, Some(old)).await });
                Some(kept)
            }
            None => Some(self.asking.once(repo, || self.refresh(repo, None)).await),
        }
    }

    /// What we know of each of `repos`' pictures, in order (`None` for a project without a
    /// repository). Those nobody has asked GitHub for yet are asked for all at once, for up to
    /// [`WAIT`].
    pub(crate) async fn many(&self, repos: Vec<Option<String>>) -> Vec<Option<Arc<Kept>>> {
        if self.client.is_none() {
            return vec![None; repos.len()];
        }
        let mut asking = tokio::task::JoinSet::new();
        for repo in repos.iter().flatten() {
            let (pictures, repo) = (self.clone(), repo.clone());
            asking.spawn(async move { pictures.of(&repo).await });
        }
        let all = async { while asking.join_next().await.is_some() {} };
        if tokio::time::timeout(WAIT, all).await.is_err() {
            tracing::debug!("GitHub is slow with pictures; they show next time");
        }
        // Those still asking finish on their own, for next time.
        asking.detach_all();
        let kept = self.lock();
        repos
            .iter()
            .map(|repo| kept.get(repo.as_deref()?).cloned())
            .collect()
    }

    /// Asks GitHub for `repo`'s pictures, and keeps what it says. A picture GitHub couldn't
    /// send stays as it was, and is asked for again next time.
    async fn refresh(&self, repo: &str, old: Option<Arc<Kept>>) -> Arc<Kept> {
        let old = old.map_or_else(Kept::none, |old| (*old).clone());
        let mut kept = Kept {
            at: Instant::now(),
            ..old.clone()
        };
        match self.branch(repo, old.repo_etag.as_deref()).await {
            ask::Answer::Same | ask::Answer::Failed => {}
            ask::Answer::Found(branch, etag) => {
                kept.branch = Some(branch);
                kept.repo_etag = etag;
            }
            ask::Answer::Missing => return self.keep(repo, Arc::new(Kept::none())),
        }
        match self.folder(repo, old.folder_etag.as_deref()).await {
            ask::Answer::Same | ask::Answer::Failed => {}
            ask::Answer::Missing => {
                (kept.icon, kept.cover, kept.folder_etag) = (None, None, None);
            }
            ask::Answer::Found(files, etag) => {
                kept.folder_etag = etag;
                for which in [Which::Icon, Which::Cover] {
                    match self.picture(repo, &files, which, old.get(which)).await {
                        Ok(picture) => kept.set(which, picture),
                        Err(ask::Failed) => kept.folder_etag = None,
                    }
                }
            }
        }
        self.keep(repo, Arc::new(kept))
    }

    fn keep(&self, repo: &str, kept: Arc<Kept>) -> Arc<Kept> {
        let mut all = self.lock();
        all.remove(repo);
        make_room(&mut all, ROOM, kept.size(), |k| (k.at, k.size()));
        all.insert(repo.to_owned(), kept.clone());
        kept
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<String, Arc<Kept>>> {
        self.kept.lock().unwrap_or_else(PoisonError::into_inner)
    }
}
