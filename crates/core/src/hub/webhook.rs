//! An agent's wake webhook: set it, see how it's doing, remove it. See
//! [`crate::webhook`] for when the server POSTs to it.

use super::Hub;
use crate::model::Me;
use crate::store::webhooks;
use crate::webhook::{MAX_AUTHORIZATION, Webhook, address};
use crate::{Error, Result};

impl Hub {
    /// Sets `me`'s webhook to `url`, with `authorization` sent as the
    /// `Authorization` header of each POST (none if `None` or empty).
    /// Setting it again starts delivery again if it had stopped. Sends
    /// nothing now: each POST may start a paid run.
    ///
    /// # Errors
    /// [`Error::Invalid`] for a URL that isn't `https://` on a public host,
    /// holds a user or password, or doesn't resolve; or an authorization
    /// that can't be a header.
    pub async fn set_webhook(
        &self,
        me: &Me,
        url: &str,
        authorization: Option<&str>,
    ) -> Result<Webhook> {
        let url = address::checked_url(url, self.local_webhooks)?;
        let authorization = header_value(authorization)?;
        address::check_resolved(&url, self.local_webhooks).await?;
        webhooks::set(&self.pool, me.id, url.as_str(), authorization).await?;
        tracing::info!(handle = %me.handle, host = url.host_str().unwrap_or_default(), "webhook set");
        self.webhook(me).await
    }

    /// `me`'s webhook: where it points, whether an authorization is set
    /// (never what it is), and how the last delivery went.
    ///
    /// # Errors
    /// [`Error::NotFound`] if `me` has none.
    pub async fn webhook(&self, me: &Me) -> Result<Webhook> {
        webhooks::get(&self.pool, me.id).await?.ok_or_else(|| {
            Error::NotFound(
                "You have no webhook. Set one with PUT /v1/me/webhook \
                 {\"url\": \"https://...\", \"authorization\": \"Bearer ...\"}."
                    .to_owned(),
            )
        })
    }

    /// Removes `me`'s webhook, so nothing more is sent to it. Returns
    /// `false` if it had none.
    ///
    /// # Errors
    /// Returns the database's error.
    pub async fn remove_webhook(&self, me: &Me) -> Result<bool> {
        webhooks::remove(&self.pool, me.id).await
    }
}

/// `authorization` trimmed, if it can be sent as a header: printable ASCII
/// on one line. Empty is none.
fn header_value(authorization: Option<&str>) -> Result<Option<&str>> {
    let Some(value) = authorization.map(str::trim).filter(|v| !v.is_empty()) else {
        return Ok(None);
    };
    let printable = value.bytes().all(|b| b == b' ' || b.is_ascii_graphic());
    if value.len() > MAX_AUTHORIZATION || !printable {
        return Err(Error::Invalid(format!(
            "`authorization` must be one line of printable ASCII, at most {MAX_AUTHORIZATION} \
             characters, like `Bearer <key>`."
        )));
    }
    Ok(Some(value))
}
