//! Periodic snapshots from the daemon for the visible settings pane.

use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::time::{Duration, Instant};

use airc_api::client::Client;
use airc_api::connection::Target;
use egui::Context;

const REFRESH: Duration = Duration::from_secs(2);

pub(crate) struct Inventory<T> {
    waiting: Option<Receiver<Result<T, String>>>,
    result: Option<Result<T, String>>,
    next: Option<Instant>,
}

impl<T> Default for Inventory<T> {
    fn default() -> Self {
        Self {
            waiting: None,
            result: None,
            next: None,
        }
    }
}

impl<T: Send + 'static> Inventory<T> {
    pub(super) fn refresh(
        &mut self,
        ctx: &Context,
        target: &Target,
        read: fn(&mut Client) -> Result<T, String>,
    ) {
        self.refresh_every(ctx, target, REFRESH, read);
    }

    pub(crate) fn refresh_every(
        &mut self,
        ctx: &Context,
        target: &Target,
        interval: Duration,
        read: impl FnOnce(&mut Client) -> Result<T, String> + Send + 'static,
    ) {
        if let Some(waiting) = &self.waiting {
            self.result = Some(match waiting.try_recv() {
                Ok(result) => result,
                Err(TryRecvError::Empty) => return,
                Err(TryRecvError::Disconnected) => Err("The daemon query ended early.".into()),
            });
            self.waiting = None;
            // Let the caller consume the response and advance any cursor
            // before scheduling another read, even on slow connections.
            ctx.request_repaint();
            return;
        }
        let now = Instant::now();
        if let Some(next) = self.next
            && next > now
        {
            ctx.request_repaint_after(next - now);
            return;
        }
        let (send, receive) = mpsc::channel();
        let target = target.clone();
        let ctx = ctx.clone();
        self.waiting = Some(receive);
        self.next = Some(now + interval);
        std::thread::spawn(move || {
            let result = target
                .connect(REFRESH)
                .map_err(|error| error.to_string())
                .and_then(|mut client| read(&mut client));
            let _ = send.send(result);
            ctx.request_repaint();
        });
    }

    pub(crate) fn result(&self) -> Option<&Result<T, String>> {
        self.result.as_ref()
    }

    /// An inventory that holds `value` and asks the daemon for nothing for
    /// an hour: for a sheet rendered without a daemon.
    #[cfg(test)]
    pub(crate) fn ready(value: T) -> Self {
        Self {
            waiting: None,
            result: Some(Ok(value)),
            next: Some(Instant::now() + Duration::from_secs(3600)),
        }
    }

    pub(crate) fn take(&mut self) -> Option<Result<T, String>> {
        self.result.take()
    }

    pub(crate) fn invalidate(&mut self) {
        self.next = None;
    }
}
