//! The connection-scoped MCP view of the daemon's addressed inbox.

use std::borrow::Cow;
use std::future::Future;
use std::io;
use std::sync::{Arc, Weak};
use std::time::Duration;

use airc_api::api::{self, Request};
use airc_api::client;
use rmcp::model::{
    CacheScope, ClientNotification, ClientRequest, JsonRpcMessage, ListResourcesResult,
    ProtocolVersion, ReadResourceResult, Resource, ResourceContents, ResourceUpdatedNotification,
    ResourceUpdatedNotificationParam, ServerConfig, ServerNotification, ServerResult,
    SubscriptionFilter,
};
use rmcp::service::{
    NotificationContext, RequestContext, RxJsonRpcMessage, Service, SubscriptionContext,
    TxJsonRpcMessage,
};
use rmcp::transport::{Transport, async_rw::AsyncRwTransport};
use rmcp::{ErrorData, RoleServer};
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncWrite, AsyncWriteExt, BufReader, DuplexStream};
use tokio::sync::{Mutex, OwnedSemaphorePermit, Semaphore, watch};
use tokio::task::JoinHandle;

use super::{Handler, Server};

const URI: &str = "airc://self/inbox";
const JSON: &str = "application/json";
const MAX_OBSERVERS: usize = 4;
const RETRY_DELAY: Duration = Duration::from_millis(250);
const ERROR_DRAIN_TIMEOUT: Duration = Duration::from_secs(1);

pub(super) struct Inbox {
    active: Mutex<Weak<Observation>>,
    slots: Arc<Semaphore>,
}

impl Default for Inbox {
    fn default() -> Self {
        Self {
            active: Mutex::default(),
            slots: Arc::new(Semaphore::new(MAX_OBSERVERS)),
        }
    }
}

#[derive(Default)]
pub(super) struct LegacyInbox(Mutex<Option<WatchTask>>);

struct WatchTask<T = ()>(JoinHandle<T>);

impl<T> Drop for WatchTask<T> {
    fn drop(&mut self) {
        self.0.abort();
    }
}

struct Observation {
    updates: watch::Receiver<bool>,
    ended: watch::Receiver<()>,
    _task: WatchTask,
}

#[derive(Clone)]
struct Observer {
    updates: watch::Receiver<bool>,
    observation: Arc<Observation>,
    _slot: Arc<OwnedSemaphorePermit>,
}

#[derive(Clone)]
struct PendingUpdate {
    subscription: watch::Receiver<()>,
    observation: watch::Receiver<()>,
    available: watch::Receiver<bool>,
}

impl PendingUpdate {
    fn active(&self) -> bool {
        self.subscription.has_changed().is_ok()
            && self.observation.has_changed().is_ok()
            && *self.available.borrow()
    }

    fn notification(&self) -> ServerNotification {
        let mut update =
            ResourceUpdatedNotification::new(ResourceUpdatedNotificationParam::new(URI));
        update.extensions.insert(self.clone());
        ServerNotification::ResourceUpdatedNotification(update)
    }
}

pub(super) fn stdio() -> impl Transport<RoleServer, Error = io::Error> {
    let (read, write) = rmcp::transport::stdio();
    InboxTransport::new(read, write)
}

struct InboxTransport<R: AsyncRead, W> {
    reader: AsyncRwTransport<RoleServer, R, DuplexStream>,
    output: Arc<Mutex<W>>,
    protocol_errors: WatchTask<io::Result<()>>,
}

impl<R, W> InboxTransport<R, W>
where
    R: AsyncRead + Send + Unpin,
    W: AsyncWrite + Send + Unpin + 'static,
{
    fn new(read: R, write: W) -> Self {
        let output = Arc::new(Mutex::new(write));
        // The SDK writes malformed-request responses from receive(). Route
        // those frames through the same writer as every typed outgoing message.
        let (errors, report) = tokio::io::duplex(8192);
        let writer = output.clone();
        let protocol_errors = WatchTask(tokio::spawn(async move {
            let mut report = BufReader::new(report);
            let mut frame = Vec::new();
            while report.read_until(b'\n', &mut frame).await? != 0 {
                let mut writer = writer.lock().await;
                write_frame(&mut *writer, &frame).await?;
                frame.clear();
            }
            Ok(())
        }));
        Self {
            reader: AsyncRwTransport::new(read, errors),
            output,
            protocol_errors,
        }
    }
}

async fn write_frame(writer: &mut (impl AsyncWrite + Unpin), frame: &[u8]) -> io::Result<()> {
    writer.write_all(frame).await?;
    writer.flush().await
}

impl<R, W> Transport<RoleServer> for InboxTransport<R, W>
where
    R: AsyncRead + Send + Unpin,
    W: AsyncWrite + Send + Unpin + 'static,
{
    type Error = io::Error;

    fn send(
        &mut self,
        item: TxJsonRpcMessage<RoleServer>,
    ) -> impl Future<Output = Result<(), Self::Error>> + Send + 'static {
        let guard = match &item {
            JsonRpcMessage::Notification(message) => match &message.notification {
                ServerNotification::ResourceUpdatedNotification(update) => {
                    update.extensions.get::<PendingUpdate>().cloned()
                }
                _ => None,
            },
            _ => None,
        };
        let output = self.output.clone();
        async move {
            let mut writer = output.lock().await;
            let mut frame = serde_json::to_vec(&item)?;
            frame.push(b'\n');
            if guard.is_some_and(|update| !update.active()) {
                return Ok(());
            }
            write_frame(&mut *writer, &frame).await
        }
    }

    async fn receive(&mut self) -> Option<RxJsonRpcMessage<RoleServer>> {
        self.reader.receive().await
    }

    async fn close(&mut self) -> Result<(), Self::Error> {
        self.reader.close().await?;
        match tokio::time::timeout(ERROR_DRAIN_TIMEOUT, &mut self.protocol_errors.0).await {
            Ok(result) => result.map_err(io::Error::other)?,
            Err(_) => {
                self.protocol_errors.0.abort();
                Err(io::Error::new(
                    io::ErrorKind::TimedOut,
                    "timed out writing MCP protocol errors",
                ))
            }
        }
    }
}

fn requested_inbox(filter: &SubscriptionFilter) -> bool {
    filter
        .resource_subscriptions
        .as_ref()
        .is_some_and(|uris| uris.iter().any(|uri| uri == URI))
}

pub(super) fn subscription_filter(requested: &SubscriptionFilter) -> SubscriptionFilter {
    let mut accepted = SubscriptionFilter::new();
    if requested_inbox(requested) {
        accepted.resource_subscriptions = Some(vec![URI.to_owned()]);
    }
    accepted
}

fn require_inbox_uri(uri: &str) -> Result<(), ErrorData> {
    if uri == URI {
        Ok(())
    } else {
        Err(ErrorData::resource_not_found("unknown AiRC resource", None))
    }
}

fn snapshot_error(error: client::Error) -> ErrorData {
    if matches!(&error, client::Error::Api(error) if error.code == airc_api::api::code::UNKNOWN_IDENTITY)
    {
        ErrorData::resource_not_found("the acting identity has no available inbox", None)
    } else {
        ErrorData::internal_error("the inbox could not be read from the daemon", None)
    }
}

fn legacy(context: &RequestContext<RoleServer>) -> Result<&LegacyInbox, ErrorData> {
    context
        .extensions
        .get::<Arc<LegacyInbox>>()
        .map(Arc::as_ref)
        .ok_or_else(|| ErrorData::internal_error("subscription has no connection state", None))
}

fn inline_subscription(context: &RequestContext<RoleServer>) -> bool {
    context.meta.protocol_version().is_some_and(|version| {
        ProtocolVersion::KNOWN_VERSIONS.contains(&version)
            && (!version.has_initialize() || context.peer.peer_info().is_none())
            && context
                .meta
                .missing_required_keys(&ProtocolVersion::V_2026_07_28)
                .is_empty()
    })
}

fn transient(error: &client::Error) -> bool {
    match error {
        client::Error::NotRunning(_) | client::Error::Io(_) => true,
        client::Error::Api(error) => error.retryable && error.code == "connection_limit",
        _ => false,
    }
}

// The SDK performs the protocol dispatch and sends the modern acknowledgment
// before ServerHandler::listen. Authorize and capture the baseline first.
impl Service<RoleServer> for Server {
    async fn handle_request(
        &self,
        request: ClientRequest,
        mut context: RequestContext<RoleServer>,
    ) -> Result<ServerResult, ErrorData> {
        match &request {
            ClientRequest::SubscriptionsListenRequest(listen)
                if inline_subscription(&context)
                    && requested_inbox(&listen.params.notifications) =>
            {
                let observer = self.handler.observe_inbox().await.map_err(|mut error| {
                    if error.code == rmcp::model::ErrorCode::RESOURCE_NOT_FOUND
                        && context
                            .protocol_version()
                            .is_some_and(|version| !version.has_initialize())
                    {
                        error.code = rmcp::model::ErrorCode::INVALID_PARAMS;
                    }
                    error
                })?;
                context.extensions.insert(observer);
            }
            ClientRequest::SubscribeRequest(_) | ClientRequest::UnsubscribeRequest(_) => {
                context.extensions.insert(self.legacy_inbox.clone());
            }
            _ => {}
        }
        self.handler.handle_request(request, context).await
    }

    async fn handle_notification(
        &self,
        notification: ClientNotification,
        context: NotificationContext<RoleServer>,
    ) -> Result<(), ErrorData> {
        self.handler
            .handle_notification(notification, context)
            .await
    }

    fn get_info(&self) -> ServerConfig {
        Service::get_info(&self.handler)
    }

    fn supported_protocol_versions(&self) -> Cow<'static, [ProtocolVersion]> {
        Service::supported_protocol_versions(&self.handler)
    }
}

impl Handler {
    async fn read_inbox(&self, limit: Option<usize>) -> Result<api::Inbox, client::Error> {
        let value = self
            .request(&Request::InboxRead(api::op::InboxRead { limit }))
            .await?;
        serde_json::from_value(value).map_err(|_| client::Error::Protocol)
    }

    pub(super) async fn list_inbox_resource(&self) -> ListResourcesResult {
        let mut listed = ListResourcesResult::default()
            .with_ttl_ms(0)
            .with_cache_scope(CacheScope::Private);
        if self.read_inbox(Some(1)).await.is_ok() {
            listed.resources.push(
                Resource::new(URI, "inbox")
                    .with_title("AiRC inbox")
                    .with_description(
                        "Unread addressed message references for the acting identity.",
                    )
                    .with_mime_type(JSON),
            );
        }
        listed
    }

    pub(super) async fn read_inbox_resource(
        &self,
        uri: &str,
    ) -> Result<ReadResourceResult, ErrorData> {
        require_inbox_uri(uri)?;
        let snapshot = self.read_inbox(None).await.map_err(snapshot_error)?;
        let json = serde_json::to_string(&snapshot)
            .map_err(|_| ErrorData::internal_error("the inbox could not be encoded", None))?;
        Ok(
            ReadResourceResult::new(vec![ResourceContents::text(json, URI).with_mime_type(JSON)])
                .with_ttl_ms(0)
                .with_cache_scope(CacheScope::Private),
        )
    }

    async fn observe_inbox(&self) -> Result<Observer, ErrorData> {
        let slot = self
            .inbox
            .slots
            .clone()
            .try_acquire_owned()
            .map_err(|_| ErrorData::invalid_request("too many inbox subscriptions", None))?;
        let mut active = self.inbox.active.lock().await;
        let (observation, reusing) = if let Some(observation) = active.upgrade()
            && observation.updates.has_changed().is_ok()
        {
            (observation, true)
        } else {
            let snapshot = self.read_inbox(Some(1)).await.map_err(snapshot_error)?;
            let (sender, updates) = watch::channel(true);
            let (alive, ended) = watch::channel(());
            let handler = self.clone();
            let task = WatchTask(tokio::spawn(async move {
                handler.follow_inbox(snapshot.revision, sender).await;
                drop(alive);
            }));
            let observation = Arc::new(Observation {
                updates,
                ended,
                _task: task,
            });
            *active = Arc::downgrade(&observation);
            (observation, false)
        };
        let mut updates = observation.updates.clone();
        // Check at subscription time even when reusing an active observation.
        // Keep any concurrent update pending while the new subscription is established.
        if reusing {
            updates.borrow_and_update();
        }
        drop(active);
        if reusing {
            self.read_inbox(Some(1)).await.map_err(snapshot_error)?;
        }
        Ok(Observer {
            updates,
            observation,
            _slot: Arc::new(slot),
        })
    }

    async fn follow_inbox(&self, mut revision: String, updates: watch::Sender<bool>) {
        loop {
            let recovering = !*updates.borrow();
            let wait = Request::InboxWait(api::op::InboxWait {
                revision: revision.clone(),
                wait_ms: if recovering { 0 } else { api::MAX_WAIT_MS },
            });
            let answer = match self.request(&wait).await {
                Ok(answer) => answer,
                Err(error) if transient(&error) => {
                    updates.send_if_modified(std::mem::take);
                    tokio::time::sleep(RETRY_DELAY).await;
                    continue;
                }
                Err(_) => return,
            };
            let Ok(change) = serde_json::from_value::<api::InboxChange>(answer) else {
                return;
            };
            revision = change.revision;
            if change.changed || recovering {
                updates.send_replace(true);
            }
        }
    }

    async fn authorize_update(&self) -> bool {
        loop {
            match self.read_inbox(Some(1)).await {
                Ok(_) => return true,
                Err(error) if transient(&error) => tokio::time::sleep(RETRY_DELAY).await,
                Err(_) => return false,
            }
        }
    }

    async fn forward_inbox<F, Fut, E>(&self, mut observer: Observer, mut notify: F)
    where
        F: FnMut(ServerNotification) -> Fut,
        Fut: Future<Output = Result<(), E>>,
    {
        let mut ended = observer.observation.ended.clone();
        let (alive, subscription) = watch::channel(());
        let guard = PendingUpdate {
            subscription,
            observation: ended.clone(),
            available: observer.updates.clone(),
        };
        while observer.updates.changed().await.is_ok() {
            if !*observer.updates.borrow_and_update() {
                continue;
            }
            let forwarded = tokio::select! {
                biased;
                _ = ended.changed() => false,
                forwarded = async {
                    // Recheck admission before handing a potentially delayed
                    // invalidation to the transport, then coalesce queued changes.
                    if !self.authorize_update().await {
                        return false;
                    }
                    if !*guard.available.borrow() {
                        return true;
                    }
                    observer.updates.borrow_and_update();
                    notify(guard.notification()).await.is_ok()
                } => forwarded,
            };
            if !forwarded {
                break;
            }
        }
        drop(alive);
    }

    pub(super) async fn listen_to_inbox(
        &self,
        context: SubscriptionContext,
    ) -> Result<(), ErrorData> {
        if let Some(observer) = context
            .request_context()
            .extensions
            .get::<Observer>()
            .cloned()
        {
            tokio::select! {
                biased;
                () = context.cancelled() => {},
                () = self.forward_inbox(observer, |update| context.sink().send(update)) => {},
            }
        }
        Ok(())
    }

    pub(super) async fn subscribe_to_inbox(
        &self,
        uri: &str,
        context: RequestContext<RoleServer>,
    ) -> Result<(), ErrorData> {
        require_inbox_uri(uri)?;
        let mut legacy_slot = legacy(&context)?.0.lock().await;
        if legacy_slot
            .as_ref()
            .is_some_and(|task| !task.0.is_finished())
        {
            self.read_inbox(Some(1)).await.map_err(snapshot_error)?;
            return Ok(());
        }
        let observation = self.observe_inbox().await?;
        let handler = self.clone();
        let peer = context.peer.clone();
        *legacy_slot = Some(WatchTask(tokio::spawn(async move {
            handler
                .forward_inbox(observation, |update| peer.send_notification(update))
                .await;
        })));
        Ok(())
    }
}

pub(super) async fn unsubscribe_from_inbox(
    uri: &str,
    context: &RequestContext<RoleServer>,
) -> Result<(), ErrorData> {
    require_inbox_uri(uri)?;
    let mut legacy_slot = legacy(context)?.0.lock().await;
    if let Some(mut task) = legacy_slot.take() {
        task.0.abort();
        // End the subscriber's writer guard before acknowledging the request.
        let _ = (&mut task.0).await;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::io::ErrorKind;

    use tokio::io::{AsyncBufReadExt, AsyncReadExt, BufReader};

    use super::*;

    #[tokio::test]
    async fn the_writer_discards_an_update_queued_before_observation_end() {
        blocked_writer(false).await;
    }

    #[tokio::test]
    async fn a_queued_update_can_be_discarded_behind_an_sdk_protocol_error() {
        blocked_writer(true).await;
    }

    #[tokio::test]
    async fn closing_input_flushes_the_final_protocol_error() {
        tokio::time::timeout(Duration::from_secs(3), async {
            let (mut input, feed) = tokio::io::duplex(128);
            let (read, write) = tokio::io::duplex(16);
            let mut transport = InboxTransport::new(feed, write);
            input.write_all(b"true\n").await.unwrap();
            input.shutdown().await.unwrap();
            assert!(transport.receive().await.is_none());

            let finish = async {
                transport.close().await.unwrap();
                drop(transport);
            };
            let read = async {
                let mut response = String::new();
                BufReader::new(read)
                    .read_to_string(&mut response)
                    .await
                    .unwrap();
                let response: serde_json::Value = serde_json::from_str(&response).unwrap();
                assert_eq!(response["error"]["code"], -32600);
            };
            tokio::join!(finish, read);
        })
        .await
        .unwrap();
    }

    async fn blocked_writer(malformed_request: bool) {
        tokio::time::timeout(Duration::from_secs(3), async {
            let (mut input, feed) = tokio::io::duplex(128);
            let (read, write) = tokio::io::duplex(16);
            let mut transport = InboxTransport::new(feed, write);
            let mut read = BufReader::new(read);
            let first = if malformed_request {
                input
                    .write_all(b"true\n{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"ping\"}\n")
                    .await
                    .unwrap();
                assert!(transport.receive().await.is_some());
                None
            } else {
                Some(tokio::spawn(transport.send(
                    TxJsonRpcMessage::<RoleServer>::response(
                        ServerResult::empty(()),
                        rmcp::model::RequestId::Number(1),
                    ),
                )))
            };
            let mut byte = [0];
            read.read_exact(&mut byte).await.unwrap();

            let (_subscribed, subscription) = watch::channel(());
            let (observing, observation) = watch::channel(());
            let (_connected, available) = watch::channel(true);
            let pending = PendingUpdate {
                subscription,
                observation,
                available,
            };
            let mut update = std::pin::pin!(transport.send(
                TxJsonRpcMessage::<RoleServer>::notification(pending.notification()),
            ));
            // The first frame still holds the writer because the pipe is full.
            std::future::poll_fn(|context| {
                assert!(update.as_mut().poll(context).is_pending());
                std::task::Poll::Ready(())
            })
            .await;
            drop(observing);
            let mut line = String::new();
            read.read_line(&mut line).await.unwrap();
            if let Some(first) = first {
                first.await.unwrap().unwrap();
            } else {
                assert!(line.contains("-32600"), "{line}");
            }
            update.await.unwrap();
            transport.close().await.unwrap();
            drop(transport);
            let end = read.read_exact(&mut byte).await.unwrap_err();
            assert_eq!(end.kind(), ErrorKind::UnexpectedEof);
        })
        .await
        .unwrap();
    }
}
