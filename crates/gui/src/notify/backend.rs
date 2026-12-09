//! Where notifications are shown: the system's notification service, a
//! recording for tests, or nowhere.
//!
//! No call blocks the frame or runs a nested event loop. The system is
//! reached from a thread of its own, and clicks come back on a channel that
//! the window reads on a later frame.

use super::Notice;

/// Shows notifications and reports clicks on them.
pub(crate) trait Notifier: Send {
    /// Asks the system for leave to show notifications. Returns at once;
    /// the system's prompt, if any, does not hold up the window.
    fn authorize(&mut self) {}

    /// Shows `notice`. Returns at once.
    fn show(&mut self, notice: Notice);

    /// Takes back the notification `id`, whose row was read. Returns at
    /// once.
    fn withdraw(&mut self, id: String) {
        let _ = id;
    }

    /// The ids of the notifications clicked since the last call.
    fn clicked(&mut self) -> Vec<String> {
        Vec::new()
    }
}

/// The notifier of this build: the system's under the `native` feature,
/// a recording in tests, else none.
pub(crate) fn platform(ctx: &egui::Context) -> Box<dyn Notifier> {
    #[cfg(test)]
    {
        Box::new(Recorder::install(ctx))
    }
    #[cfg(all(not(test), feature = "native"))]
    {
        native::start(ctx)
    }
    #[cfg(all(not(test), not(feature = "native")))]
    {
        let _ = ctx;
        Box::new(Silent)
    }
}

/// `text` with `&`, `<`, and `>` written as entities. A freedesktop
/// notification server may read a body as markup; peer text stays text.
#[cfg_attr(not(all(unix, not(target_os = "macos"))), allow(dead_code))]
pub(crate) fn escape_markup(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

/// Shows nothing.
#[cfg_attr(test, allow(dead_code))]
pub(crate) struct Silent;

impl Notifier for Silent {
    fn show(&mut self, _: Notice) {}
}

/// What a [`Recorder`] was asked to do.
#[cfg(test)]
#[derive(Default)]
pub(crate) struct Recording {
    /// Notifications shown, oldest first.
    pub shown: Vec<Notice>,
    /// Ids of notifications to report as clicked.
    pub clicks: Vec<String>,
    /// Ids of notifications taken back, oldest first.
    pub withdrawn: Vec<String>,
    /// Times leave to notify was asked for.
    pub authorized: usize,
}

#[cfg(test)]
impl Recording {
    fn id() -> egui::Id {
        egui::Id::unique("notify-recording")
    }

    /// The recording of the notifier the window of `ctx` uses.
    pub fn of(ctx: &egui::Context) -> std::sync::Arc<std::sync::Mutex<Self>> {
        ctx.data(|data| data.get_temp(Self::id()))
            .expect("a window records its notifications in tests")
    }
}

/// Records notifications in place of showing them.
#[cfg(test)]
pub(crate) struct Recorder(std::sync::Arc<std::sync::Mutex<Recording>>);

#[cfg(test)]
impl Recorder {
    /// A recorder whose recording [`Recording::of`] finds through `ctx`.
    /// A window that connects again keeps the recording.
    fn install(ctx: &egui::Context) -> Self {
        let recording = ctx.data_mut(|data| {
            data.get_temp_mut_or_default::<std::sync::Arc<std::sync::Mutex<Recording>>>(
                Recording::id(),
            )
            .clone()
        });
        Self(recording)
    }
}

#[cfg(test)]
impl Notifier for Recorder {
    fn authorize(&mut self) {
        self.0.lock().unwrap().authorized += 1;
    }

    fn show(&mut self, notice: Notice) {
        self.0.lock().unwrap().shown.push(notice);
    }

    fn withdraw(&mut self, id: String) {
        self.0.lock().unwrap().withdrawn.push(id);
    }

    fn clicked(&mut self) -> Vec<String> {
        std::mem::take(&mut self.0.lock().unwrap().clicks)
    }
}

#[cfg(all(not(test), feature = "native"))]
mod native {
    use std::sync::Arc;
    use std::sync::mpsc::{self, Receiver, Sender};

    use super::{Notice, Notifier, Silent};

    /// Reports the id of a clicked notification to the window.
    type Clicked = Arc<dyn Fn(String) + Send + Sync>;

    /// The system's notifications, reached from a thread of their own.
    struct System {
        requests: Sender<Request>,
        clicks: Receiver<String>,
    }

    enum Request {
        Authorize,
        Show(Notice),
        Withdraw(String),
    }

    impl Notifier for System {
        fn authorize(&mut self) {
            let _ = self.requests.send(Request::Authorize);
        }

        fn show(&mut self, notice: Notice) {
            let _ = self.requests.send(Request::Show(notice));
        }

        fn withdraw(&mut self, id: String) {
            let _ = self.requests.send(Request::Withdraw(id));
        }

        fn clicked(&mut self) -> Vec<String> {
            self.clicks.try_iter().collect()
        }
    }

    /// Starts the thread that talks to the system. Without a system
    /// service, as for a macOS client run outside `AiRC.app`, nothing is
    /// shown.
    pub(super) fn start(ctx: &egui::Context) -> Box<dyn Notifier> {
        if !platform::available() {
            return Box::new(Silent);
        }
        let (requests, queue) = mpsc::channel();
        let (clicked, clicks) = mpsc::channel();
        let ctx = ctx.clone();
        let started = std::thread::Builder::new()
            .name("airc-gui notifications".into())
            .spawn(move || {
                let report: Clicked = Arc::new(move |id| {
                    if clicked.send(id).is_ok() {
                        ctx.request_repaint();
                    }
                });
                platform::serve(queue, &report);
            });
        match started {
            Ok(_) => Box::new(System { requests, clicks }),
            Err(_) => Box::new(Silent),
        }
    }

    /// One thread follows every notification: it waits for a click, for
    /// the window to withdraw it, or for [`follow::WAIT`] to pass, which
    /// ends the wait and leaves the notification in the system's list. No
    /// wait blocks a thread of its own.
    #[cfg(not(windows))]
    mod follow {
        use std::future::Future;
        use std::pin::Pin;
        use std::sync::mpsc::Receiver;
        use std::task::Poll;
        use std::time::Duration;

        use futures_channel::mpsc::{UnboundedReceiver, unbounded};
        use futures_channel::oneshot;
        use futures_lite::{StreamExt, future};

        use super::{Clicked, Notice, Request};

        /// Longest wait for a click on one notification. A later click
        /// brings the window forward and opens nothing.
        pub(super) const WAIT: Duration = Duration::from_secs(30 * 60);
        /// Most notifications whose click is awaited; past it the oldest
        /// wait ends.
        const FOLLOWED: usize = 64;

        /// A future that ends with the id of a clicked notification, or
        /// with `None`.
        pub(super) type Pending = Pin<Box<dyn Future<Output = Option<String>> + Send>>;

        /// What one platform does with requests.
        pub(super) trait Platform {
            /// Asks for leave to show notifications.
            fn authorize() -> Pending;
            /// Shows `notice` and waits for a click on it until
            /// `withdrawn` fires, when it takes the notification back.
            fn show(notice: Notice, withdrawn: oneshot::Receiver<()>) -> Pending;
            /// Takes back a notification that is no longer followed.
            fn withdraw(id: String) -> Pending;
        }

        struct Followed {
            /// The id of a shown notification; `None` for other requests.
            id: Option<String>,
            /// Fires to take the notification back.
            withdraw: Option<oneshot::Sender<()>>,
            future: Pending,
        }

        /// Ends after [`WAIT`] with `None`.
        pub(super) async fn timeout() -> Option<String> {
            futures_timer::Delay::new(WAIT).await;
            None
        }

        /// Ends when `withdrawn` fires, after `close`; never when the
        /// window stops following the notification without withdrawing it.
        pub(super) async fn withdrawn<F: Future<Output = ()>>(
            withdrawn: oneshot::Receiver<()>,
            close: impl FnOnce() -> F,
        ) -> Option<String> {
            if withdrawn.await.is_ok() {
                close().await;
                None
            } else {
                future::pending().await
            }
        }

        /// Forwards requests to `P` and reports clicks, until the window
        /// is gone.
        pub(super) fn serve<P: Platform>(queue: Receiver<Request>, clicked: &Clicked) {
            // The system answers on futures: requests are moved onto a
            // channel those futures can wait beside.
            let (forward, mut requests) = unbounded();
            let bridge = std::thread::Builder::new()
                .name("airc-gui notification requests".into())
                .spawn(move || {
                    for request in queue {
                        if forward.unbounded_send(request).is_err() {
                            return;
                        }
                    }
                });
            if bridge.is_ok() {
                future::block_on(follow::<P>(&mut requests, clicked));
            }
        }

        async fn follow<P: Platform>(requests: &mut UnboundedReceiver<Request>, clicked: &Clicked) {
            let mut pending: Vec<Followed> = Vec::new();
            loop {
                let next = future::poll_fn(|context| {
                    if let Poll::Ready(request) = requests.poll_next(context) {
                        return Poll::Ready(Ok(request));
                    }
                    for index in 0..pending.len() {
                        if let Poll::Ready(click) = pending[index].future.as_mut().poll(context) {
                            drop(pending.swap_remove(index));
                            return Poll::Ready(Err(click));
                        }
                    }
                    Poll::Pending
                })
                .await;
                match next {
                    Ok(Some(Request::Authorize)) => pending.push(Followed {
                        id: None,
                        withdraw: None,
                        future: P::authorize(),
                    }),
                    Ok(Some(Request::Show(notice))) => {
                        let followed = pending.iter().filter(|entry| entry.id.is_some());
                        if followed.count() >= FOLLOWED
                            && let Some(oldest) =
                                pending.iter().position(|entry| entry.id.is_some())
                        {
                            drop(pending.remove(oldest));
                        }
                        let (withdraw, withdrawn) = oneshot::channel();
                        pending.push(Followed {
                            id: Some(notice.id.clone()),
                            withdraw: Some(withdraw),
                            future: P::show(notice, withdrawn),
                        });
                    }
                    Ok(Some(Request::Withdraw(id))) => {
                        let entry = pending
                            .iter_mut()
                            .find(|entry| entry.id.as_deref() == Some(id.as_str()));
                        match entry.and_then(|entry| entry.withdraw.take()) {
                            Some(withdraw) => {
                                let _ = withdraw.send(());
                            }
                            None => pending.push(Followed {
                                id: None,
                                withdraw: None,
                                future: P::withdraw(id),
                            }),
                        }
                    }
                    // The window is gone.
                    Ok(None) => return,
                    Err(Some(id)) => clicked(id),
                    Err(None) => {}
                }
            }
        }
    }

    /// `UNUserNotificationCenter`, through `mac-usernotifications`. It
    /// needs a bundle identifier, which `AiRC.app` gives.
    #[cfg(target_os = "macos")]
    mod platform {
        use std::sync::mpsc::Receiver;

        use futures_channel::oneshot;
        use futures_lite::future;
        use mac_usernotifications::{Notification, close_delivered};

        use super::follow::{self, Pending, timeout, withdrawn};
        use super::{Clicked, Notice, Request};

        pub(super) fn available() -> bool {
            mac_usernotifications::check_bundle().is_ok()
        }

        pub(super) fn serve(queue: Receiver<Request>, clicked: &Clicked) {
            follow::serve::<User>(queue, clicked);
        }

        struct User;

        impl follow::Platform for User {
            fn authorize() -> Pending {
                Box::pin(async {
                    let _ = mac_usernotifications::request_auth().await;
                    None
                })
            }

            fn show(notice: Notice, removed: oneshot::Receiver<()>) -> Pending {
                Box::pin(async move {
                    let id = notice.id;
                    let handle = Notification::new()
                        .id(&id)
                        .title(&notice.title)
                        .message(&notice.body)
                        .send()
                        .await
                        .ok()?;
                    // Without action buttons the crate also polls the
                    // delivered list until the notification is dismissed;
                    // the wait is bounded so that the polling stops.
                    let click = async {
                        let response = handle.response().await.ok()?;
                        response.is_default_action().then(|| id.clone())
                    };
                    let close = withdrawn(removed, || close_delivered(&id));
                    future::or(future::or(click, close), timeout()).await
                })
            }

            fn withdraw(id: String) -> Pending {
                Box::pin(async move {
                    close_delivered(&id).await;
                    None
                })
            }
        }
    }

    /// The freedesktop notification service over D-Bus, through
    /// `notify-rust` and `zbus`.
    #[cfg(all(unix, not(target_os = "macos")))]
    mod platform {
        use std::sync::atomic::{AtomicBool, Ordering};
        use std::sync::mpsc::Receiver;

        use futures_channel::oneshot;
        use futures_lite::future;
        use notify_rust::NotificationResponse;

        use super::follow::{self, Pending, timeout, withdrawn};
        use super::{Clicked, Notice, Request};

        pub(super) fn available() -> bool {
            true
        }

        pub(super) fn serve(queue: Receiver<Request>, clicked: &Clicked) {
            follow::serve::<Freedesktop>(queue, clicked);
        }

        struct Freedesktop;

        impl follow::Platform for Freedesktop {
            fn authorize() -> Pending {
                Box::pin(async { None })
            }

            fn show(notice: Notice, removed: oneshot::Receiver<()>) -> Pending {
                Box::pin(async move {
                    let mut notification = notify_rust::Notification::new();
                    notification
                        .appname("AiRC")
                        .summary(&notice.title)
                        .body(&super::super::escape_markup(&notice.body))
                        .action("default", "Open");
                    let handle = notification.show_async().await.ok()?;
                    let id = notice.id;
                    let click = async {
                        let opened = AtomicBool::new(false);
                        handle
                            .wait_for_action_async(|response| {
                                let default = matches!(response, NotificationResponse::Default);
                                opened.store(default, Ordering::Relaxed);
                            })
                            .await;
                        opened.load(Ordering::Relaxed).then(|| id.clone())
                    };
                    let close = withdrawn(removed, || handle.close_async());
                    future::or(future::or(click, close), timeout()).await
                })
            }

            /// A notification whose handle is gone stays until the
            /// service removes it.
            fn withdraw(_: String) -> Pending {
                Box::pin(async { None })
            }
        }
    }

    /// Windows toasts, through `notify-rust`. Its toasts offer no
    /// asynchronous wait: one thread per toast waits for its click.
    #[cfg(windows)]
    mod platform {
        use std::sync::Arc;
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::sync::mpsc::Receiver;

        use super::{Clicked, Request};

        /// Most toasts whose click is awaited, each on a thread. Past it
        /// a toast is shown without following its click.
        const FOLLOWED: usize = 16;

        pub(super) fn available() -> bool {
            true
        }

        /// A toast is not withdrawn: the system keeps it until it expires
        /// or is dismissed.
        pub(super) fn serve(queue: Receiver<Request>, clicked: &Clicked) {
            let following = Arc::new(AtomicUsize::new(0));
            for request in queue {
                let Request::Show(notice) = request else {
                    continue;
                };
                let mut notification = notify_rust::Notification::new();
                notification
                    .appname("AiRC")
                    .summary(&notice.title)
                    .body(&notice.body)
                    .action("default", "Open");
                let Ok(handle) = notification.show() else {
                    continue;
                };
                if following.load(Ordering::Relaxed) >= FOLLOWED {
                    continue;
                }
                following.fetch_add(1, Ordering::Relaxed);
                let (following, clicked) = (following.clone(), clicked.clone());
                let id = notice.id;
                let _ = std::thread::Builder::new()
                    .name("airc-gui notification".into())
                    .spawn(move || {
                        handle.wait_for_action(|action| {
                            if action == "default" {
                                clicked(id.clone());
                            }
                        });
                        following.fetch_sub(1, Ordering::Relaxed);
                    });
            }
        }
    }
}
