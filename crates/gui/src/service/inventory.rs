//! Periodic snapshots from the daemon for the visible settings pane.

use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::time::{Duration, Instant};

use airc_api::client::Client;
use airc_api::connection::Target;
use egui::Context;

const REFRESH: Duration = Duration::from_secs(2);

pub(super) struct Inventory<T> {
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
        if let Some(waiting) = &self.waiting {
            self.result = Some(match waiting.try_recv() {
                Ok(result) => result,
                Err(TryRecvError::Empty) => return,
                Err(TryRecvError::Disconnected) => Err("The daemon query ended early.".into()),
            });
            self.waiting = None;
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
        self.next = Some(now + REFRESH);
        std::thread::spawn(move || {
            let result = target
                .connect(REFRESH)
                .map_err(|error| error.to_string())
                .and_then(|mut client| read(&mut client));
            let _ = send.send(result);
            ctx.request_repaint();
        });
    }

    pub(super) fn result(&self) -> Option<&Result<T, String>> {
        self.result.as_ref()
    }

    pub(super) fn invalidate(&mut self) {
        self.next = None;
    }
}
