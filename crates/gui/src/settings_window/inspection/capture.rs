//! One bounded run of observations, independent of the visible page.
//! Store sequence numbers in the indexes so a rollover cannot alias a selection.
use airc_api::{
    api::{DaemonActivity, DaemonEvent, DaemonEventKind as Event, Request, op},
    client::Client,
};
use std::collections::{BTreeMap, VecDeque};

pub(super) const KEEP: usize = 32_768;

pub(super) fn read(
    client: &mut Client,
    run: &str,
    mut cursor: u64,
) -> Result<DaemonActivity, String> {
    client.check_version().map_err(|e| e.to_string())?;
    let page = |client: &mut Client, after| {
        client
            .call_as::<DaemonActivity>(&Request::DaemonActivity(op::DaemonActivity {
                after: Some(after),
            }))
            .map_err(|e| {
                if e.unknown_operation("daemon_activity") {
                    "Update the daemon to inspect activity.".into()
                } else {
                    e.to_string()
                }
            })
    };
    let mut batch = page(client, cursor)?;
    if batch.run != run && cursor != 0 {
        cursor = 0;
        batch = page(client, 0)?;
    }
    // Bound work even if the peer keeps producing while we read.
    let target = batch.latest;
    for _ in 1..32 {
        let Some(last) = batch.events.last() else {
            break;
        };
        if last.sequence >= target || last.sequence <= cursor || batch.events.len() >= KEEP {
            break;
        }
        cursor = last.sequence;
        let more = page(client, cursor)?;
        if more.run != batch.run {
            return Err("Daemon restarted while reading activity.".into());
        }
        if more.dropped_through > cursor {
            batch.events.clear();
        }
        batch.dropped_through = more.dropped_through;
        batch.latest = more.latest;
        batch.now_ms = more.now_ms;
        batch.events.extend(more.events);
    }
    Ok(batch)
}

#[derive(Default)]
pub(super) struct Capture {
    pub run: String,
    pub now: u64,
    events: VecDeque<DaemonEvent>,
}

#[derive(Default)]
pub(super) struct Peer {
    pub outgoing: Vec<u64>,
    pub incoming: Vec<u64>,
    pub pending: Vec<u64>,
}

#[derive(Default)]
pub(super) struct Index {
    pub messages: Vec<u64>,
    pub journal: Vec<u64>,
    pub peers: BTreeMap<String, Peer>,
    pub later: BTreeMap<u64, u64>,
    pub finished: BTreeMap<u64, (u64, bool)>,
    pub records: BTreeMap<u64, Vec<u64>>,
}

impl Capture {
    pub fn cursor(&self) -> u64 {
        self.events.back().map_or(0, |e| e.sequence)
    }
    pub fn first(&self) -> u64 {
        self.events.front().map_or(0, |e| e.sequence)
    }
    pub fn get(&self, seq: u64) -> Option<&DaemonEvent> {
        let offset = usize::try_from(seq.checked_sub(self.first())?).ok()?;
        self.events.get(offset).filter(|e| e.sequence == seq)
    }
    pub fn update(&mut self, page: DaemonActivity) {
        if page.run != self.run || self.cursor() < page.dropped_through {
            self.events.clear();
        }
        self.run = page.run;
        self.now = page.now_ms;
        for event in page.events {
            if event.sequence <= self.cursor() {
                continue;
            }
            if event.sequence != self.cursor() + 1 {
                self.events.clear();
            }
            if self.events.len() == KEEP {
                self.events.pop_front();
            }
            self.events.push_back(event);
        }
    }
    pub fn index(&self, at: u64, through: Option<u64>) -> Index {
        let mut index = Index::default();
        let included =
            |event: &DaemonEvent| through.map_or(event.at_ms <= at, |end| event.sequence <= end);
        for event in &self.events {
            if !included(event) {
                match &event.event {
                    // The peer picker spans the capture, even when a seek
                    // leaves both lanes empty for the selected endpoint.
                    Event::Received(info) | Event::Sending(info) => {
                        index.peers.entry(info.peer.clone()).or_default();
                    }
                    Event::Finished { sending, .. } => {
                        index.later.insert(*sending, event.sequence);
                    }
                    Event::Recorded { .. } => {}
                }
                continue;
            }
            let n = event.sequence;
            match &event.event {
                Event::Recorded { kind, received, .. } => {
                    index.journal.push(n);
                    if kind.is_some() {
                        index.messages.push(n);
                        if let Some(receive) = received {
                            index.records.entry(*receive).or_default().push(n);
                        }
                    }
                }
                Event::Received(info) => index
                    .peers
                    .entry(info.peer.clone())
                    .or_default()
                    .incoming
                    .push(n),
                Event::Sending(info) => {
                    index.peers.entry(info.peer.clone()).or_default();
                }
                Event::Finished { sending, success } => {
                    if let Some(DaemonEvent {
                        event: Event::Sending(info),
                        ..
                    }) = self.get(*sending)
                    {
                        index.finished.insert(*sending, (event.at_ms, *success));
                        index
                            .peers
                            .entry(info.peer.clone())
                            .or_default()
                            .outgoing
                            .push(*sending);
                    }
                }
            }
        }
        for event in &self.events {
            if included(event)
                && let Event::Sending(info) = &event.event
                && !index.finished.contains_key(&event.sequence)
            {
                index
                    .peers
                    .entry(info.peer.clone())
                    .or_default()
                    .pending
                    .push(event.sequence);
            }
        }
        index
    }
}

impl super::Inspector {
    /// The strip spans the full replay interval, including time beyond a pause.
    pub(super) fn volumes_for_view(&self) -> [usize; 31] {
        use super::View;
        let mut bars = [0; 31];
        for event in self.data.events.iter().rev() {
            let source = match (&event.event, self.view) {
                (Event::Recorded { kind: Some(_), .. }, View::Messages)
                | (Event::Recorded { .. }, View::Journal) => &event.event,
                (Event::Sending(p), View::Queue) if self.lane.is_none() || p.peer == self.peer => {
                    &event.event
                }
                (Event::Received(p), View::Exchange)
                    if self.lane != Some(false) && p.peer == self.peer =>
                {
                    &event.event
                }
                (Event::Finished { sending, .. }, View::Exchange) if self.lane != Some(true) => {
                    let Some(sent) = self.data.get(*sending) else {
                        continue;
                    };
                    if !matches!(&sent.event, Event::Sending(p) if p.peer == self.peer) {
                        continue;
                    }
                    &sent.event
                }
                _ => continue,
            };
            let age = self.data.now.saturating_sub(event.at_ms) / 1000;
            if age <= 30 && self.legend.matches(self.view, source) {
                bars[30 - age as usize] += 1;
            }
        }
        bars
    }
}
