//! One bounded run of observations, independent of the visible page.
//! Store sequence numbers in the indexes so a rollover cannot alias a selection.
use airc_api::{
    api::{DaemonActivity, DaemonEvent, DaemonEventKind as Event, Request, op},
    client::Client,
};
use std::collections::{BTreeMap, BTreeSet, VecDeque};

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
                participants: None,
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
    rolled: BTreeMap<u64, [usize; 4]>,
    pub offline_gaps: BTreeMap<u64, u64>,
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
    pub reversals: BTreeSet<u64>,
    pub gaps: BTreeSet<u64>,
    pub completions: BTreeMap<u64, u64>,
    pub later: BTreeMap<u64, u64>,
    pub finished: BTreeMap<u64, (u64, bool)>,
    pub records: BTreeMap<u64, Vec<u64>>,
    pub attempts: BTreeMap<String, Vec<u64>>,
}

impl Capture {
    pub(super) fn events(&self) -> impl Iterator<Item = &DaemonEvent> {
        self.events.iter()
    }

    pub(super) fn included(&self, event: &DaemonEvent, at: u64, through: Option<u64>) -> bool {
        through.map_or(event.at_ms <= at, |end| event.sequence <= end)
    }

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
        if page.run != self.run {
            self.events.clear();
            self.rolled.clear();
        } else if self.cursor() < page.dropped_through {
            while let Some(event) = self.events.pop_front() {
                self.roll(&event);
            }
        }
        self.run = page.run;
        self.now = page.now_ms;
        for event in page.events {
            if event.sequence <= self.cursor() {
                continue;
            }
            if event.sequence != self.cursor() + 1 {
                while let Some(prior) = self.events.pop_front() {
                    self.roll(&prior);
                }
            }
            if self.events.len() == KEEP
                && let Some(prior) = self.events.pop_front()
            {
                self.roll(&prior);
            }
            self.events.push_back(event);
        }
        let horizon = (self.now / 1000).saturating_sub(299);
        self.rolled
            .retain(|&second, _| second >= horizon && second <= self.now / 1000);
    }

    fn roll(&mut self, event: &DaemonEvent) {
        let second = event.at_ms / 1000;
        if second < (self.now / 1000).saturating_sub(299) || second > self.now / 1000 {
            return;
        }
        let counts = self.rolled.entry(second).or_default();
        match &event.event {
            Event::Recorded { kind, .. } => {
                counts[0] += usize::from(kind.is_some());
                counts[1] += 1;
            }
            Event::Sending(_) => counts[2] += 1,
            Event::Received(_) | Event::Finished { .. } => counts[3] += 1,
        }
    }

    pub(super) fn quiet_before(&self, from: u64) -> bool {
        self.get(self.first())
            .is_some_and(|entry| entry.at_ms > from)
    }

    pub fn index(&self, at: u64, through: Option<u64>) -> Index {
        let mut index = Index {
            gaps: self.offline_gaps.keys().copied().collect(),
            ..Default::default()
        };
        let included = |event| self.included(event, at, through);
        let mut previous = None;
        for event in &self.events {
            if previous.is_some_and(|at| event.at_ms < at) {
                index.reversals.insert(event.sequence);
            }
            previous = Some(event.at_ms);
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
                    if let Some(receive) = received {
                        index.records.entry(*receive).or_default().push(n);
                    }
                    if kind.is_some() {
                        index.messages.push(n);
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
                    for message in &info.carried {
                        index.attempts.entry(message.clone()).or_default().push(n);
                    }
                }
                Event::Finished { sending, success } => {
                    index.completions.insert(*sending, event.sequence);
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
    pub(super) fn step(&mut self, forward: bool) {
        use super::View;
        let position = self
            .through
            .or(self.position.selected)
            .unwrap_or(self.data.cursor());
        let matches_peer = |peer: &str, incoming| {
            (self.peer.is_empty() || self.peer == peer)
                && (self.lane.is_none() || self.lane == Some(incoming))
        };
        let matching = self.data.events().filter_map(|entry| {
            if (forward && entry.sequence <= position) || (!forward && entry.sequence >= position) {
                return None;
            }
            let selected = match (&entry.event, self.view) {
                (Event::Recorded { kind: Some(_), .. }, View::Messages)
                | (Event::Recorded { .. }, View::Journal) => entry,
                (Event::Received(packet), View::Exchange)
                    if matches_peer(&packet.peer, true) && !self.problems =>
                {
                    entry
                }
                (Event::Sending(packet), View::Queue) if matches_peer(&packet.peer, false) => {
                    if self.problems && self.at().saturating_sub(entry.at_ms) < self.slow_after_ms {
                        return None;
                    }
                    entry
                }
                (Event::Finished { sending, success }, View::Exchange)
                    if !self.problems || !success =>
                {
                    let sent = self.data.get(*sending)?;
                    let Event::Sending(packet) = &sent.event else {
                        return None;
                    };
                    if !matches_peer(&packet.peer, false) {
                        return None;
                    }
                    sent
                }
                _ => return None,
            };
            self.legend
                .matches(self.view, &selected.event)
                .then_some((entry.sequence, selected.sequence))
        });
        let found = if forward {
            matching.into_iter().next()
        } else {
            matching.last()
        };
        if let Some((through, selected)) = found {
            self.seek_event(through);
            self.position.selected = Some(selected);
            self.position.first = Some(selected);
        }
    }

    /// The strip spans the full replay interval, including time beyond a pause.
    pub(super) fn volumes_for_view(&self) -> [usize; 31] {
        use super::View;
        let mut bars = [0; 31];
        let unit = self
            .data
            .now
            .saturating_sub(self.span.start(&self.data, self.data.now))
            .div_ceil(30)
            .max(1);
        if !self.legend.filtered() && self.peer.is_empty() && self.lane.is_none() && !self.problems
        {
            let column = match self.view {
                View::Messages => 0,
                View::Journal => 1,
                View::Queue => 2,
                View::Exchange => 3,
            };
            for (&second, counts) in &self.data.rolled {
                let age = self.data.now.saturating_sub(second * 1000) / unit;
                if age <= 30 {
                    bars[30 - age as usize] += counts[column];
                }
            }
        }
        for event in self.data.events.iter().rev() {
            let source = match (&event.event, self.view) {
                (Event::Recorded { kind: Some(_), .. }, View::Messages)
                | (Event::Recorded { .. }, View::Journal) => &event.event,
                (Event::Sending(p), View::Queue) if self.lane.is_none() || p.peer == self.peer => {
                    &event.event
                }
                (Event::Received(p), View::Exchange)
                    if self.lane != Some(false)
                        && (self.peer.is_empty() || p.peer == self.peer) =>
                {
                    &event.event
                }
                (Event::Finished { sending, .. }, View::Exchange) if self.lane != Some(true) => {
                    let Some(sent) = self.data.get(*sending) else {
                        continue;
                    };
                    if !matches!(&sent.event, Event::Sending(p) if self.peer.is_empty() || p.peer == self.peer)
                    {
                        continue;
                    }
                    &sent.event
                }
                _ => continue,
            };
            let age = self.data.now.saturating_sub(event.at_ms) / unit;
            if age <= 30 && self.legend.matches(self.view, source) {
                bars[30 - age as usize] += 1;
            }
        }
        bars
    }
}
