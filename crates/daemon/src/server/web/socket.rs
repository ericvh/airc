//! Dedicated loopback transport. TLS terminates at the same-origin proxy.
use airc_crypto::{Entropy, OsEntropy};
use airc_web::{Challenge, Event, INPUT, OUTPUT, Operation, Request as Frame, Response};
use futures_util::{SinkExt, StreamExt};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::Semaphore;
use tokio::task::{JoinHandle, JoinSet};
use tokio::time::{Instant, timeout_at};
use tokio_tungstenite::tungstenite::{
    Message,
    handshake::server::{ErrorResponse, Request},
    protocol::WebSocketConfig,
};
use tokio_tungstenite::{WebSocketStream, accept_hdr_async_with_config};

use super::{LoginId, Shared, Status, idem, now, origin_ok};

type Socket = WebSocketStream<TcpStream>;
const AUTH: Duration = Duration::from_secs(10);

#[derive(Default)]
struct Count(Mutex<Vec<LoginId>>);
struct Slot(Arc<Count>, LoginId);

impl Count {
    fn claim(self: &Arc<Self>, id: LoginId, each: usize, total: usize) -> Option<Slot> {
        let mut ids = self.0.lock().ok()?;
        if ids.len() >= total || ids.iter().filter(|i| **i == id).count() >= each {
            return None;
        }
        ids.push(id);
        Some(Slot(self.clone(), id))
    }
}
impl Drop for Slot {
    fn drop(&mut self) {
        let mut ids = self.0.0.lock().expect("browser slots");
        let index = ids.iter().position(|i| *i == self.1).expect("occupied");
        ids.swap_remove(index);
    }
}

struct Limits {
    proofs: Arc<Semaphore>,
    starts: Mutex<Vec<Instant>>,
    reservations: Arc<Count>,
    sessions: Arc<Count>,
}

impl Limits {
    async fn verify(
        &self,
        c: Challenge,
        origin: String,
        key: String,
        signature: String,
    ) -> Option<()> {
        let permit = self.proofs.clone().try_acquire_owned().ok()?;
        {
            let mut starts = self.starts.lock().ok()?;
            let at = Instant::now();
            starts.retain(|t| at.duration_since(*t) < Duration::from_secs(1));
            if starts.len() >= 16 {
                return None;
            }
            starts.push(at);
        }
        tokio::task::spawn_blocking(move || {
            let _permit = permit;
            c.verify(&origin, &key, &signature)
        })
        .await
        .ok()?
        .then_some(())
    }
}

// A failed accept belongs to this attempt. Dropping the listener task
// would also drop its JoinSet and abort every authenticated tab.
async fn accept_with_retry<T, F: Future<Output = std::io::Result<T>>>(
    clients: &mut JoinSet<()>,
    mut accept: impl FnMut() -> F,
) -> T {
    loop {
        let result = tokio::select! {
            biased;
            Some(_) = clients.join_next(), if !clients.is_empty() => continue,
            result = accept() => result,
        };
        // A completed session cannot cancel the delay after a failed accept.
        match result {
            Ok(client) => return client,
            Err(error) => {
                tracing::warn!(%error, "browser accept failed, retrying");
                tokio::time::sleep(Duration::from_millis(250)).await;
            }
        }
    }
}

pub(in crate::server) async fn start(
    options: Option<(u16, String)>,
    shared: &Arc<Shared>,
) -> std::io::Result<Option<JoinHandle<()>>> {
    shared
        .sweep_web(&mut shared.core())
        .map_err(|_| std::io::Error::other("browser recovery failed"))?;
    let Some((port, origin)) = options else {
        return Ok(None);
    };
    if !origin_ok(&origin) || port == 0 {
        return Err(std::io::Error::other(
            "expected a canonical HTTPS origin and nonzero port",
        ));
    }
    let listener = TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, port)).await?;
    let shared = shared.clone();
    Ok(Some(tokio::spawn(async move {
        let pending = Arc::new(Semaphore::new(16));
        let limits = Arc::new(Limits {
            proofs: Arc::new(Semaphore::new(2)),
            starts: Mutex::default(),
            reservations: Arc::default(),
            sessions: Arc::default(),
        });
        let mut clients = JoinSet::new();
        loop {
            let (stream, _) = accept_with_retry(&mut clients, || listener.accept()).await;
            let Ok(slot) = pending.clone().try_acquire_owned() else {
                continue;
            };
            let shared = shared.clone();
            let origin = origin.clone();
            let limits = limits.clone();
            clients.spawn(async move {
                let deadline = Instant::now() + AUTH;
                let Ok(Some((mut socket, id, _active))) = timeout_at(
                    deadline,
                    authenticate(stream, &shared, &origin, &limits, deadline),
                )
                .await
                else {
                    return;
                };
                drop(slot);
                serve(&mut socket, &shared, id).await;
            });
        }
    })))
}

async fn receive(ws: &mut Socket) -> Option<Operation> {
    loop {
        match ws.next().await?.ok()? {
            Message::Text(bytes) if bytes.len() <= INPUT => {
                let Frame::V1(op) = serde_json::from_str(&bytes).ok()?;
                return Some(op);
            }
            Message::Ping(_) | Message::Pong(_) => continue,
            _ => return None,
        }
    }
}

fn frame(event: Event) -> Option<Message> {
    let encoded = serde_json::to_string(&Response::V1(event)).ok()?;
    (encoded.len() <= OUTPUT).then(|| Message::text(encoded))
}

async fn authenticate(
    stream: TcpStream,
    shared: &Shared,
    origin: &str,
    limits: &Limits,
    deadline: Instant,
) -> Option<(Socket, LoginId, Slot)> {
    let config = WebSocketConfig::default()
        .max_message_size(Some(INPUT))
        .max_frame_size(Some(INPUT))
        .write_buffer_size(0)
        .max_write_buffer_size(512 * 1024);
    let mut ws = accept_hdr_async_with_config(
        stream,
        |req: &Request, response| {
            let mut origins = req.headers().get_all("origin").iter();
            if req
                .uri()
                .path_and_query()
                .is_some_and(|path| path.as_str() == "/airc/v1")
                && origins
                    .next()
                    .is_some_and(|o| o.as_bytes() == origin.as_bytes())
                && origins.next().is_none()
            {
                Ok(response)
            } else {
                let mut denied = ErrorResponse::new(None);
                *denied.status_mut() = tokio_tungstenite::tungstenite::http::StatusCode::FORBIDDEN;
                Err(denied)
            }
        },
        Some(config),
    )
    .await
    .ok()?;
    let offers = shared.core().web.offers(origin);
    ws.send(frame(Event::Offers(offers))?).await.ok()?;
    let (id, guest, _reservation) = match receive(&mut ws).await? {
        Operation::Login { id } => (id, None, None),
        Operation::Guest { id } => {
            let offer = shared
                .core()
                .web
                .offers(origin)
                .into_iter()
                .find(|o| o.id == id)?;
            (
                idem(None).ok()?.0,
                Some(offer),
                Some(limits.reservations.claim(id, 4, 8)?),
            )
        }
        _ => return None,
    };
    let mut nonce = [0; 32];
    OsEntropy.fill(&mut nonce).ok()?;
    let challenge = Challenge {
        id,
        nonce,
        guest: guest.clone(),
    };
    ws.send(frame(Event::Challenge(challenge.clone()))?)
        .await
        .ok()?;
    let Operation::Proof { key, signature } = receive(&mut ws).await? else {
        return None;
    };
    let public = match (&guest, key) {
        (Some(_), Some(key)) => key,
        (None, None) => shared
            .core()
            .web
            .logins
            .get(&id)
            .filter(|l| l.origin == origin)?
            .key
            .clone(),
        _ => return None,
    };
    limits
        .verify(challenge, origin.to_owned(), public.clone(), signature)
        .await?;
    if Instant::now() >= deadline {
        return None;
    }
    let active = limits.sessions.claim(id, 2, 16)?;
    if let Some(offer) = guest {
        shared
            .register_guest(id, &offer, origin, public, deadline)
            .ok()?;
    }
    shared.core().browser_status(&id, now())?;
    Some((ws, id, active))
}

fn deadline(status: &Status) -> Instant {
    Instant::now() + Duration::from_millis(status.expires_ms.saturating_sub(now()).min(10_000))
}

async fn deliver(
    ws: &mut Socket,
    shared: &Shared,
    id: &LoginId,
    status: &Status,
    event: Event,
) -> Option<()> {
    let frame = frame(event)?;
    let mut changes = shared.changed.subscribe();
    if shared.core().browser_status(id, now())?.ne(status) {
        return None;
    }
    let send = ws.send(frame);
    tokio::pin!(send);
    let until = deadline(status);
    loop {
        tokio::select! {
            biased;
            _=tokio::time::sleep_until(until)=>return None,
            _=changes.changed()=>{
                if shared.core().browser_status(id,now())?.ne(status) {return None;}
            }
            sent=&mut send=>return sent.ok(),
        }
    }
}

async fn serve(ws: &mut Socket, shared: &Shared, id: LoginId) -> Option<()> {
    let mut changes = shared.changed.subscribe();
    let mut status = shared.core().browser_status(&id, now())?;
    deliver(ws, shared, &id, &status, Event::Status(status.clone())).await?;
    let mut follow = None;
    loop {
        let op = tokio::select! {
            biased;
            _=tokio::time::sleep_until(deadline(&status))=>None,
            _=changes.changed()=>None,
            op=receive(ws)=>Some(op?),
        };
        let latest = shared.core().browser_status(&id, now())?;
        if latest != status {
            status = latest;
            follow = None;
            deliver(ws, shared, &id, &status, Event::Status(status.clone())).await?;
            continue;
        }
        let op = match op {
            Some(op) => {
                if !matches!(op, Operation::Status {}) {
                    follow = None;
                }
                op
            }
            None => match follow.take() {
                Some(op) => op,
                None => continue,
            },
        };
        let event = match op {
            Operation::Status {} => Event::Status(status.clone()),
            Operation::Logout {} => return None,
            Operation::Read { before, sub } => shared
                .core()
                .page(&id, before.as_deref(), sub.as_deref())
                .map_or(Event::Refused, Event::Page),
            Operation::Follow {
                cursor,
                before,
                sub,
            } => match shared.core().page(&id, before.as_deref(), sub.as_deref()) {
                None => Event::Refused,
                Some(page) if page.cursor == cursor => {
                    follow = Some(Operation::Follow {
                        cursor,
                        before,
                        sub,
                    });
                    continue;
                }
                Some(page) => Event::Page(page),
            },
            Operation::Send {
                text,
                idem,
                reply,
                sub,
            } if status.writer => shared
                .post(&id, text, idem, reply, sub)
                .map_or(Event::Refused, |()| Event::Sent),
            _ => Event::Refused,
        };
        deliver(ws, shared, &id, &status, event).await?;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn aborted_accept_retries_on_the_same_listener() {
        let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let address = listener.local_addr().unwrap();
        let client = TcpStream::connect(address).await.unwrap();
        let mut abort = true;
        let mut clients = JoinSet::new();
        // On this single-thread runtime the client finishes during the delay.
        clients.spawn(async {});
        let start = Instant::now();
        let (_, peer) = accept_with_retry(&mut clients, || {
            let fail = std::mem::take(&mut abort);
            let listener = &listener;
            async move {
                if fail {
                    return Err(std::io::ErrorKind::ConnectionAborted.into());
                }
                listener.accept().await
            }
        })
        .await;
        assert!(start.elapsed() >= Duration::from_millis(250));
        assert!(clients.is_empty());
        assert_eq!(peer, client.local_addr().unwrap());
    }

    #[test]
    fn slots_release_on_task_cancellation() {
        let sessions = Arc::new(Count::default());
        let mut guards = Vec::new();
        for i in 0..8 {
            for _ in 0..2 {
                guards.push(sessions.claim([i; 16], 2, 16).unwrap());
            }
            assert!(sessions.claim([i; 16], 2, 16).is_none());
        }
        assert!(sessions.claim([9; 16], 2, 16).is_none());
        guards.pop();
        assert!(sessions.claim([9; 16], 2, 16).is_some());
    }
}
