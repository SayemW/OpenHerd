//! `WebSocket`s (HTTP/1.1's upgrade). The upgrade request goes through the rules like any request;
//! after it, a model service's socket is read message by message (Codex sends its model requests
//! so), and any other is passed through as it comes.

use std::sync::Arc;

use futures_util::{SinkExt as _, StreamExt as _};
use http::{Response, StatusCode};
use hyper::upgrade::{OnUpgrade, Upgraded};
use hyper_util::rt::TokioIo;
use tokio_tungstenite::WebSocketStream;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::protocol::Role;

use super::body::{self, Body};
use super::forward::onward;
use super::upstream::{Outgoing, open};
use super::{Ctx, Target, plain};
use crate::gate::json::Json;
use crate::gate::net::Refusal;
use crate::gate::rules::answer;
use crate::gate::tls::Alpn;

/// Opens a WebSocket to `target` for the box: on a connection of its own, over HTTP/1.1.
pub(crate) async fn open_socket(
    ctx: Arc<Ctx>,
    target: &Target,
    out: &Outgoing,
    body: Body,
    on_client: OnUpgrade,
) -> Response<Body> {
    let model = crate::gate::rules::models::service(&target.host).is_some();
    let sent = async {
        let mut sender = open(&ctx, target, Alpn::H1).await?;
        let req = out.form(target, body, false)?;
        sender.send(req).await.map_err(|e| Refusal::Failed(e.why))
    };
    let mut response = match sent.await {
        Ok(response) => response,
        Err(Refusal::Local) => return super::blocked(crate::gate::net::LOCAL),
        Err(Refusal::Failed(why)) => {
            return plain(
                StatusCode::BAD_GATEWAY,
                &format!("The gate couldn't reach {}: {why}", target.host),
            );
        }
    };
    if response.status() != StatusCode::SWITCHING_PROTOCOLS {
        return onward(response, body::stream);
    }
    let on_server = hyper::upgrade::on(&mut response);
    let host = target.host.clone();
    tokio::spawn(async move {
        if let (Ok(client), Ok(server)) = tokio::join!(on_client, on_server) {
            if model {
                read_through(ctx, host, client, server).await;
            } else {
                let (mut client, mut server) = (TokioIo::new(client), TokioIo::new(server));
                let _ = tokio::io::copy_bidirectional(&mut client, &mut server).await;
            }
        }
    });
    onward(response, |_| body::empty())
}

/// A model service's socket, message by message both ways. A message from the box that asks for
/// the person's accounts cuts the socket, both sides.
async fn read_through(ctx: Arc<Ctx>, host: String, client: Upgraded, server: Upgraded) {
    let client = WebSocketStream::from_raw_socket(TokioIo::new(client), Role::Server, None).await;
    let server = WebSocketStream::from_raw_socket(TokioIo::new(server), Role::Client, None).await;
    let (mut to_client, mut from_client) = client.split();
    let (mut to_server, mut from_server) = server.split();
    let gate = ctx.gate.clone();
    let up = async {
        while let Some(Ok(message)) = from_client.next().await {
            let Some(message) = pass(&ctx, message, true).await else {
                continue;
            };
            let message = match message {
                Ok(message) => message,
                Err(problem) => {
                    gate.log.write(vec![
                        ("ok", Json::Bool(false)),
                        ("ws", Json::Bool(true)),
                        ("host", Json::Str(host.clone())),
                        ("why", Json::Str(problem)),
                    ]);
                    return;
                }
            };
            if to_server.send(message).await.is_err() {
                return;
            }
        }
    };
    let down = async {
        while let Some(Ok(message)) = from_server.next().await {
            if let Some(Ok(message)) = pass(&ctx, message, false).await
                && to_client.send(message).await.is_err()
            {
                return;
            }
        }
    };
    tokio::select! {
        () = up => {}
        () = down => {}
    }
}

/// A message as it goes on (`from_box`: the box's, to the service); None for one that doesn't
/// (pings and pongs, which each side's socket answers itself). Err: why the socket is cut.
async fn pass(ctx: &Arc<Ctx>, message: Message, from_box: bool) -> Option<Result<Message, String>> {
    let (data, text) = match message {
        Message::Text(t) => (t.as_bytes().to_vec(), true),
        Message::Binary(b) => (b.to_vec(), false),
        Message::Close(frame) => return Some(Ok(Message::Close(frame))),
        Message::Ping(_) | Message::Pong(_) | Message::Frame(_) => return None,
    };
    let gate = ctx.gate.clone();
    let checked = tokio::task::spawn_blocking(move || {
        if from_box {
            answer::from_box(&gate, &data, text)
        } else {
            Ok(answer::to_box(&gate, &data, text))
        }
    })
    .await
    .unwrap_or_else(|_| Err("the gate's check stopped".to_string()));
    Some(checked.map(|data| {
        if text {
            Message::text(String::from_utf8_lossy(&data).into_owned())
        } else {
            Message::binary(data)
        }
    }))
}
