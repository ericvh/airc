//! Countdowns: the argument of `/countdown`, the line a countdown message
//! starts with, and the countdowns this client notifies its user of.
//!
//! A countdown that addresses members is one message, written when the
//! countdown starts: `⏳`, a space, and the time it ends, in RFC 3339, then
//! the text. Nothing is written when it ends. Each desktop client counts
//! down to the time in the message, and notifies its user when the message
//! addresses them. A countdown that addresses nobody is not sent: it is
//! kept in `gui.yaml`.

use airc_api::api::{ActivityKind, ActivityPage, Message};
use jiff::civil::{Date, DateTime, Time};
use jiff::{Timestamp, ZonedDateTime as Zoned};

pub(crate) use crate::settings::Countdown;

/// What a countdown message starts with, before the time it ends.
const MARK: &str = "⏳ ";
/// The word that addresses every member of the channel.
const CHANNEL: &str = "@channel";
/// Hour of the day a date without a time stands for, as the reminder
/// presets of a saved message use.
const MORNING: i8 = 9;
/// Most countdowns of other participants counted at once. Further ones
/// raise no notification when they end.
const RECEIVED: usize = 64;
/// What the composer shows for an argument it cannot read.
pub(crate) const USAGE: &str = "Start with a duration (90s, 10m, 1h30m, 2d) or a time \
     (18:00, 2026-12-24, 2026-12-24 18:00), then the text.";

/// The argument of `/countdown` as read: when the countdown ends, and the
/// text after the time.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Start {
    pub(crate) at_ms: u64,
    pub(crate) text: String,
}

/// The first word of `text` and what follows it.
fn word(text: &str) -> (&str, &str) {
    let text = text.trim_start();
    let end = text.find(char::is_whitespace).unwrap_or(text.len());
    (&text[..end], &text[end..])
}

/// The seconds of a duration: one or more integers, each followed by `s`,
/// `m`, `h`, `d`, or `w`.
fn seconds(word: &str) -> Option<u64> {
    let mut total = 0_u64;
    let mut rest = word;
    while !rest.is_empty() {
        let digits = rest.find(|c: char| !c.is_ascii_digit())?;
        let count: u64 = rest[..digits].parse().ok()?;
        let unit = match rest[digits..].chars().next()? {
            's' => 1,
            'm' => 60,
            'h' => 3600,
            'd' => 86_400,
            'w' => 604_800,
            _ => return None,
        };
        total = total.checked_add(count.checked_mul(unit)?)?;
        rest = &rest[digits + 1..];
    }
    (!word.is_empty()).then_some(total)
}

/// A date alone: year, month, and day.
fn date(word: &str) -> Option<Date> {
    (!word.contains(['T', 't', ':'])).then(|| word.parse().ok())?
}

/// A time of day: hours and minutes, with seconds or without.
fn time(word: &str) -> Option<Time> {
    word.contains(':').then(|| word.parse().ok())?
}

/// Reads the argument of `/countdown` at `now`. A time without an offset
/// is in the zone of `now`. A time of day is its next occurrence, and a
/// date alone is that date at nine.
pub(crate) fn parse(argument: &str, now: &Zoned) -> Result<Start, String> {
    let (first, after_first) = word(argument);
    let (second, after_second) = word(after_first);
    let local = |at: DateTime| at.to_zoned_datetime(now.time_zone().clone()).ok();
    let (at, text) = if let Some(seconds) = seconds(first) {
        let span = jiff::SignedDuration::from_secs(i64::try_from(seconds).map_err(|_| USAGE)?);
        let at = now.timestamp().checked_add(span).map_err(|_| USAGE)?;
        (at, after_first)
    } else if let (Some(date), Some(time)) = (date(first), time(second)) {
        let at = local(date.to_datetime(time)).ok_or(USAGE)?;
        (at.timestamp(), after_second)
    } else if let Some(date) = date(first) {
        let at = local(date.at(MORNING, 0, 0, 0)).ok_or(USAGE)?;
        (at.timestamp(), after_first)
    } else if let Ok(at) = first.parse::<Timestamp>() {
        (at, after_first)
    } else if let Ok(at) = first.parse::<DateTime>() {
        (local(at).ok_or(USAGE)?.timestamp(), after_first)
    } else if let Some(time) = time(first) {
        let today = local(now.date().to_datetime(time)).ok_or(USAGE)?;
        let at = if today.timestamp() > now.timestamp() {
            today
        } else {
            let tomorrow = now.date().tomorrow().map_err(|_| USAGE)?;
            local(tomorrow.to_datetime(time)).ok_or(USAGE)?
        };
        (at.timestamp(), after_first)
    } else {
        return Err(USAGE.to_owned());
    };
    if at <= now.timestamp() {
        return Err("That time has passed.".to_owned());
    }
    let at_ms = u64::try_from(at.as_millisecond()).map_err(|_| USAGE)?;
    Ok(Start {
        at_ms,
        text: text.trim().to_owned(),
    })
}

/// The text of the message of a countdown that ends at `at_ms`: the mark
/// and the time to the second in UTC, then `text` on its own lines.
pub(crate) fn message(at_ms: u64, text: &str) -> String {
    let at = crate::theme::timestamp(at_ms / 1000 * 1000).unwrap_or(Timestamp::UNIX_EPOCH);
    if text.is_empty() {
        format!("{MARK}{at}")
    } else {
        format!("{MARK}{at}\n{text}")
    }
}

/// When the countdown of a message ends, Unix milliseconds, and the text
/// after the time. `text` is a message or the start of one.
pub(crate) fn read(text: &str) -> Option<(u64, &str)> {
    let (at, rest) = word(text.strip_prefix(MARK)?);
    let at = u64::try_from(at.parse::<Timestamp>().ok()?.as_millisecond()).ok()?;
    Some((at, rest.trim()))
}

/// Whether `text` addresses every member of the channel.
pub(crate) fn addresses_channel(text: &str) -> bool {
    crate::mention::first(text, &[CHANNEL.to_owned()]).is_some()
}

/// How long is left at `now_ms` of a countdown that ends at `at_ms`, in
/// its two largest units, or that it ended.
pub(crate) fn left(at_ms: u64, now_ms: u64) -> String {
    let Some(left) = at_ms.checked_sub(now_ms).filter(|left| *left > 0) else {
        return "ended".to_owned();
    };
    // A second that has started counts, so that zero is never shown.
    let seconds = left.div_ceil(1000);
    let (days, hours, minutes) = (seconds / 86_400, seconds / 3600 % 24, seconds / 60 % 60);
    if days > 0 {
        format!("in {days} d {hours} h")
    } else if hours > 0 {
        format!("in {hours} h {minutes} min")
    } else if minutes > 0 {
        format!("in {minutes} min {} s", seconds % 60)
    } else {
        format!("in {seconds} s")
    }
}

/// The line under a countdown message: the time left, and the time it
/// ends by the reader's clock.
pub(crate) fn line(ctx: &egui::Context, at_ms: u64, now_ms: u64) -> String {
    let ends = crate::time::Local::of(ctx)
        .date_time(at_ms)
        .unwrap_or_default();
    format!("{} · {ends}", left(at_ms, now_ms))
}

/// The countdown a message carries now: when it ends and its text. A
/// retracted message carries none.
fn carried(message: &Message) -> Option<(u64, &str)> {
    (!message.ignored && message.retraction.is_none())
        .then(|| read(&message.text))
        .flatten()
}

/// The countdowns this client notifies its user of: those started here,
/// which `gui.yaml` keeps, and those of messages that address this
/// identity.
#[derive(Default)]
pub(crate) struct Watch {
    /// Each countdown that has not ended, and whether `gui.yaml` keeps it.
    counted: Vec<(Countdown, bool)>,
    /// Countdowns that ended and whose message is being read again.
    ending: Vec<(Countdown, bool)>,
}

impl Watch {
    /// The countdowns `gui.yaml` keeps.
    pub(crate) fn kept(countdowns: &[Countdown]) -> Self {
        Self {
            counted: countdowns.iter().map(|kept| (kept.clone(), true)).collect(),
            ..Self::default()
        }
    }

    /// What `gui.yaml` is to keep: the countdowns started here that this
    /// client has not notified of.
    pub(crate) fn to_keep(&self) -> Vec<Countdown> {
        let all = self.counted.iter().chain(&self.ending);
        all.filter(|(_, kept)| *kept)
            .map(|(countdown, _)| countdown.clone())
            .collect()
    }

    /// The countdowns that have not ended, the first to end first, each
    /// with whether it was started here.
    pub(crate) fn running(&self) -> Vec<(Countdown, bool)> {
        let mut running = self.counted.clone();
        running.sort_by_key(|(countdown, _)| countdown.at_ms);
        running
    }

    /// Counts a countdown started here.
    pub(crate) fn start(&mut self, countdown: Countdown) {
        self.counted.push((countdown, true));
    }

    /// Stops counting `countdown`. Its message, if it has one, is
    /// unchanged.
    pub(crate) fn cancel(&mut self, countdown: &Countdown) {
        self.counted.retain(|(counted, _)| counted != countdown);
    }

    pub(crate) fn channels(&self) -> impl Iterator<Item = &str> {
        self.counted
            .iter()
            .chain(&self.ending)
            .filter_map(|(item, _)| item.channel.as_deref())
    }

    /// Forgets live and ending countdowns of the retired groups.
    pub(crate) fn forget_channels(&mut self, is_deleted: impl Fn(&str) -> bool) {
        let keep = |(countdown, _): &(Countdown, bool)| {
            !countdown.channel.as_deref().is_some_and(&is_deleted)
        };
        self.counted.retain(keep);
        self.ending.retain(keep);
    }

    /// The channel and message of each countdown started here that has a
    /// message.
    pub(crate) fn sent(&self) -> Vec<(String, String)> {
        let mine = self.counted.iter().filter(|(_, kept)| *kept);
        mine.filter_map(|(countdown, _)| countdown.channel.clone().zip(countdown.message.clone()))
            .collect()
    }

    /// Counts the countdowns of the unread messages of `page` that address
    /// this identity and end after `now_ms`. Text of another participant
    /// decides one thing: when one notification of a message the daemon
    /// already counts as addressing this identity is shown.
    pub(crate) fn receive(&mut self, page: &ActivityPage, now_ms: u64) {
        for item in &page.items {
            if !matches!(item.kind, ActivityKind::Direct | ActivityKind::Mention) {
                continue;
            }
            let Some((at_ms, text)) = read(&item.target.preview) else {
                continue;
            };
            let known = self
                .counted
                .iter()
                .chain(&self.ending)
                .any(|(known, _)| known.message.as_ref() == Some(&item.target.message));
            let received = self.counted.iter().filter(|(_, kept)| !kept).count();
            if at_ms > now_ms && !known && received < RECEIVED {
                self.counted.push((
                    Countdown {
                        at_ms,
                        text: text.to_owned(),
                        channel: Some(item.target.channel.clone()),
                        message: Some(item.target.message.clone()),
                    },
                    false,
                ));
            }
        }
    }

    /// Follows the messages of counted countdowns among `messages`, as a
    /// conversation shows them: a countdown whose message was retracted,
    /// or edited so that it carries none, is no longer counted, and one
    /// whose time or text was edited is counted as edited. Returns whether
    /// a countdown started here changed.
    pub(crate) fn follow(&mut self, messages: &[Message]) -> bool {
        let mut changed = false;
        self.counted.retain_mut(|(countdown, kept)| {
            let Some(message) = messages
                .iter()
                .find(|message| countdown.message.as_ref() == Some(&message.id))
            else {
                return true;
            };
            let carried = carried(message);
            let same = carried == Some((countdown.at_ms, countdown.text.as_str()));
            changed |= *kept && !same;
            if let Some((at_ms, text)) = carried {
                countdown.at_ms = at_ms;
                text.clone_into(&mut countdown.text);
            }
            carried.is_some()
        });
        changed
    }

    /// Takes the countdowns that ended by `now_ms`. Those without a
    /// message are returned: the user is notified of them. Those with one
    /// wait for [`Watch::ended`], and their channel and message are
    /// returned to be read again.
    pub(crate) fn take_ended(&mut self, now_ms: u64) -> (Vec<Countdown>, Vec<(String, String)>) {
        let (ended, counted): (Vec<_>, _) = std::mem::take(&mut self.counted)
            .into_iter()
            .partition(|(countdown, _)| countdown.at_ms <= now_ms);
        self.counted = counted;
        let (mut notify, mut read) = (Vec::new(), Vec::new());
        for (countdown, kept) in ended {
            match (&countdown.channel, &countdown.message) {
                (Some(channel), Some(message)) => {
                    read.push((channel.clone(), message.clone()));
                    self.ending.push((countdown, kept));
                }
                _ => notify.push(countdown),
            }
        }
        (notify, read)
    }

    /// Decides for a countdown that ended, from its message as read now.
    /// Returns the countdown to notify of. A message that was retracted,
    /// or that carries no countdown any more, ends it without one. A
    /// message whose time was moved past `now_ms` is counted again. A
    /// message that cannot be read (`None`) does not hold the
    /// notification back.
    pub(crate) fn ended(
        &mut self,
        channel: &str,
        message: &str,
        read: Option<&Message>,
        now_ms: u64,
    ) -> Option<Countdown> {
        let at = self.ending.iter().position(|(ending, _)| {
            ending.channel.as_deref() == Some(channel) && ending.message.as_deref() == Some(message)
        })?;
        let (mut countdown, kept) = self.ending.swap_remove(at);
        let Some(read) = read else {
            return Some(countdown);
        };
        let (at_ms, text) = carried(read)?;
        countdown.at_ms = at_ms;
        text.clone_into(&mut countdown.text);
        if at_ms > now_ms {
            self.counted.push((countdown, kept));
            return None;
        }
        Some(countdown)
    }

    /// When the next countdown ends.
    pub(crate) fn next_ms(&self) -> Option<u64> {
        let counted = self.counted.iter();
        counted.map(|(countdown, _)| countdown.at_ms).min()
    }
}

/// What the list of running countdowns asks for.
pub(crate) enum ListAction {
    /// Stop a countdown that has no message.
    Cancel(Countdown),
    /// Ask to retract the message of a countdown started here, which ends
    /// it for everyone: its channel and message.
    Retract(String, String),
    /// Stop counting the countdown of another participant's message, in
    /// this client only.
    Mute(Countdown),
    /// Open the message of a countdown: its channel and message.
    Open(String, String),
}

/// The running countdowns as a window lists them.
pub(crate) struct List {
    /// Each countdown, whether it was started here, and the name of its
    /// conversation if it has a message.
    rows: Vec<(Countdown, bool, Option<String>)>,
    /// What a row's control asked for in this frame.
    pub(crate) chosen: Option<ListAction>,
}

impl List {
    /// A list of `running`, each with the name `place` gives its channel.
    pub(crate) fn new(running: Vec<(Countdown, bool)>, place: impl Fn(&str) -> String) -> Self {
        let rows = running.into_iter().map(|(countdown, mine)| {
            let place = countdown.channel.as_deref().map(&place);
            (countdown, mine, place)
        });
        Self {
            rows: rows.collect(),
            chosen: None,
        }
    }

    pub(crate) fn forget_channels(&mut self, deleted: impl Fn(&str) -> bool) {
        let count = self.rows.len();
        self.rows
            .retain(|(item, _, _)| !item.channel.as_deref().is_some_and(&deleted));
        if self.rows.len() != count {
            self.chosen = None;
        }
    }

    /// Draws the rows. Text of a countdown is shown as literal text.
    pub(crate) fn show(&mut self, ui: &mut egui::Ui) {
        use crate::theme::{caption, literal};
        if self.rows.is_empty() {
            ui.label(caption("No countdown is running."));
        }
        let now_ms = airc_api::text::now_ms();
        for (index, (countdown, mine, place)) in self.rows.iter().enumerate() {
            if index > 0 {
                ui.separator();
            }
            ui.horizontal(|ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    match (&countdown.channel, &countdown.message) {
                        (Some(channel), Some(message)) => {
                            let target = || (channel.clone(), message.clone());
                            if ui.button("Open").clicked() {
                                let (channel, message) = target();
                                self.chosen = Some(ListAction::Open(channel, message));
                            }
                            if *mine {
                                if ui
                                    .button("Retract…")
                                    .on_hover_text("Retracts the message. The countdown ends for everyone.")
                                    .clicked()
                                {
                                    let (channel, message) = target();
                                    self.chosen = Some(ListAction::Retract(channel, message));
                                }
                            } else if ui
                                .button("Mute")
                                .on_hover_text("This client no longer notifies of it. The countdown runs on for everyone else.")
                                .clicked()
                            {
                                self.chosen = Some(ListAction::Mute(countdown.clone()));
                            }
                        }
                        _ => {
                            if ui.button("Cancel countdown").clicked() {
                                self.chosen = Some(ListAction::Cancel(countdown.clone()));
                            }
                        }
                    }
                    ui.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
                        let text = literal(countdown.text.trim(), false);
                        let text = if text.is_empty() { "Countdown" } else { &text };
                        ui.add(egui::Label::new(text).truncate());
                        let whose = match (place, mine) {
                            (Some(place), true) => format!(" · sent in {place}"),
                            (Some(place), false) => format!(" · received in {place}"),
                            (None, _) => " · for you".to_owned(),
                        };
                        ui.label(caption(format!(
                            "{}{whose}",
                            line(ui.ctx(), countdown.at_ms, now_ms)
                        )));
                    });
                });
            });
        }
        if !self.rows.is_empty() {
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_secs(1));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn now() -> Zoned {
        "2026-12-10T16:00:00+00:00[Europe/Lisbon]".parse().unwrap()
    }

    fn at(argument: &str) -> (String, String) {
        let start = parse(argument, &now()).unwrap();
        (message(start.at_ms, ""), start.text)
    }

    #[test]
    fn a_duration_counts_from_now() {
        let now_ms = u64::try_from(now().timestamp().as_millisecond()).unwrap();
        for (argument, seconds) in [("90s", 90), ("10m", 600), ("1h30m", 5400), ("2d", 172_800)] {
            assert_eq!(
                parse(argument, &now()).unwrap().at_ms,
                now_ms + seconds * 1000
            );
        }
        assert_eq!(
            parse("  10m  @Ann stand-up\nroom 2 ", &now()).unwrap().text,
            "@Ann stand-up\nroom 2"
        );
    }

    #[test]
    fn a_time_is_read_in_the_zone_of_the_clock() {
        // Lisbon is at UTC in December.
        assert_eq!(
            at("18:00 tea"),
            ("⏳ 2026-12-10T18:00:00Z".into(), "tea".into())
        );
        // A time of day that has passed is tomorrow's.
        assert_eq!(at("09:30").0, "⏳ 2026-12-11T09:30:00Z");
        assert_eq!(at("2026-12-24").0, "⏳ 2026-12-24T09:00:00Z");
        assert_eq!(
            at("2026-12-24 18:00 dinner"),
            ("⏳ 2026-12-24T18:00:00Z".into(), "dinner".into())
        );
        assert_eq!(at("2026-12-24T18:00").0, "⏳ 2026-12-24T18:00:00Z");
        assert_eq!(at("2026-12-24T18:00:00+02:00").0, "⏳ 2026-12-24T16:00:00Z");
        // A date followed by text that is no time.
        assert_eq!(
            at("2026-12-24 dinner"),
            ("⏳ 2026-12-24T09:00:00Z".into(), "dinner".into())
        );
    }

    #[test]
    fn an_argument_without_a_time_to_come_is_refused() {
        for argument in ["", "soon", "10", "10x", "m", "@Ann 10m"] {
            assert_eq!(parse(argument, &now()), Err(USAGE.to_owned()), "{argument}");
        }
        for argument in ["0s", "2026-12-10 16:00", "2020-01-01"] {
            assert!(parse(argument, &now()).is_err_and(|reason| reason != USAGE));
        }
    }

    #[test]
    fn a_message_states_when_its_countdown_ends() {
        let text = message(1_797_000_000_999, "@Ann stand-up");
        assert_eq!(text, "⏳ 2026-12-11T14:40:00Z\n@Ann stand-up");
        assert_eq!(read(&text), Some((1_797_000_000_000, "@Ann stand-up")));
        // The daemon's excerpt of a message has spaces for line ends.
        assert_eq!(
            read("⏳ 2026-12-11T14:40:00Z @Ann stand-up"),
            Some((1_797_000_000_000, "@Ann stand-up"))
        );
        assert_eq!(
            read("⏳ 2026-12-11T14:40:00Z"),
            Some((1_797_000_000_000, ""))
        );
        for text in [
            "⏳ soon",
            "⏳2026-12-11T16:00:00Z",
            "at ⏳ 2026-12-11T16:00:00Z",
            "⏳ 2026-12-11",
        ] {
            assert_eq!(read(text), None, "{text}");
        }
    }

    #[test]
    fn the_time_left_is_shown_in_two_units() {
        assert_eq!(left(200_000_000, 0), "in 2 d 7 h");
        assert_eq!(left(5_400_000, 0), "in 1 h 30 min");
        assert_eq!(left(125_000, 0), "in 2 min 5 s");
        assert_eq!(left(1_001, 0), "in 2 s");
        assert_eq!(left(1, 0), "in 1 s");
        assert_eq!(left(5, 5), "ended");
        assert_eq!(left(5, 9), "ended");
    }

    #[test]
    fn the_channel_is_addressed_by_a_word() {
        assert!(addresses_channel("@channel release at six"));
        assert!(addresses_channel("release, @channel."));
        assert!(!addresses_channel("the @channels"));
        assert!(!addresses_channel("mail@channel"));
    }

    fn countdown(at_ms: u64, message: Option<&str>) -> Countdown {
        Countdown {
            at_ms,
            text: "tea".to_owned(),
            channel: message.map(|_| "ch:a".to_owned()),
            message: message.map(str::to_owned),
        }
    }

    fn sent(id: &str, text: &str, retracted: bool) -> Message {
        let mut message = crate::message::chat_message(id, "id:a");
        message.text = text.to_owned();
        message.retraction = retracted.then(|| airc_api::api::Retraction {
            id: "msg:r".to_owned(),
            by: "id:a".to_owned(),
            kind: airc_api::api::RetractionKind::SelfRetraction,
            visibility: airc_api::api::Visibility::Shown,
            reason: None,
        });
        message
    }

    #[test]
    fn ended_countdowns_are_taken_once() {
        let mut watch = Watch::kept(&[countdown(30, None)]);
        watch.start(countdown(10, None));
        watch.start(countdown(20, None));
        assert_eq!(watch.next_ms(), Some(10));
        let (ended, read) = watch.take_ended(20);
        assert_eq!(ended.iter().map(|c| c.at_ms).collect::<Vec<_>>(), [10, 20]);
        assert!(read.is_empty());
        assert_eq!(watch.next_ms(), Some(30));
        assert_eq!(watch.take_ended(20), (Vec::new(), Vec::new()));
        watch.cancel(&countdown(30, None));
        assert!(watch.to_keep().is_empty());
    }

    #[test]
    fn a_countdown_ends_as_its_message_reads_then() {
        let end = "⏳ 1970-01-01T00:00:10Z";
        let mut watch = Watch::default();
        let take = |watch: &mut Watch, id: &str| {
            watch.start(countdown(10_000, Some(id)));
            let (ended, read) = watch.take_ended(10_000);
            assert!(ended.is_empty());
            assert_eq!(read, [("ch:a".to_owned(), id.to_owned())]);
            // Kept until its message is read.
            assert_eq!(watch.to_keep().len(), 1);
        };
        // The message as sent, and one that cannot be read: notified.
        take(&mut watch, "msg:1");
        let read = sent("msg:1", &format!("{end}\nbiscuits"), false);
        let ended = watch.ended("ch:a", "msg:1", Some(&read), 10_000).unwrap();
        assert_eq!(ended.text, "biscuits");
        take(&mut watch, "msg:2");
        assert!(watch.ended("ch:a", "msg:2", None, 10_000).is_some());
        // Retracted, or edited into other text: not notified.
        take(&mut watch, "msg:3");
        let read = sent("msg:3", end, true);
        assert_eq!(watch.ended("ch:a", "msg:3", Some(&read), 10_000), None);
        take(&mut watch, "msg:4");
        let read = sent("msg:4", "never mind", false);
        assert_eq!(watch.ended("ch:a", "msg:4", Some(&read), 10_000), None);
        assert!(watch.to_keep().is_empty());
        // Edited to a later time: counted again.
        take(&mut watch, "msg:5");
        let read = sent("msg:5", "⏳ 1970-01-01T00:00:20Z", false);
        assert_eq!(watch.ended("ch:a", "msg:5", Some(&read), 10_000), None);
        assert_eq!(watch.next_ms(), Some(20_000));
        // An answer for a countdown that is not ending decides nothing.
        assert_eq!(watch.ended("ch:a", "msg:9", None, 10_000), None);
    }

    #[test]
    fn a_retracted_or_edited_message_changes_its_countdown() {
        let mut watch = Watch::default();
        watch.start(countdown(10_000, Some("msg:1")));
        watch.start(countdown(10_000, Some("msg:2")));
        watch.start(countdown(10_000, None));
        let same = sent("msg:1", "⏳ 1970-01-01T00:00:10Z\ntea", false);
        assert!(!watch.follow(std::slice::from_ref(&same)));
        let later = sent("msg:1", "⏳ 1970-01-01T00:00:20Z\ntea", false);
        let gone = sent("msg:2", "⏳ 1970-01-01T00:00:10Z\ntea", true);
        assert!(watch.follow(&[later, gone]));
        let running = watch.running();
        assert_eq!(
            running
                .iter()
                .map(|(c, _)| (c.at_ms, c.message.as_deref()))
                .collect::<Vec<_>>(),
            [(10_000, None), (20_000, Some("msg:1"))]
        );
    }
}
