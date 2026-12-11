use crate::common::{Party, pair, text};
use serde_json::Value;
use std::collections::BTreeMap;

mod gherkin;

enum Destination {
    First,
    Second,
}

struct Channel {
    parties: BTreeMap<String, Party>,
    channel: String,
    second_channel: Option<String>,
    messages: BTreeMap<String, String>,
}

impl Channel {
    fn new(owner: &str, writer: &str) -> Self {
        assert_ne!(owner, writer);
        let (creator, member, channel) = pair((owner, writer));
        Self {
            parties: [(owner.to_owned(), creator), (writer.to_owned(), member)].into(),
            channel,
            second_channel: None,
            messages: BTreeMap::new(),
        }
    }

    fn id(&self, destination: Destination) -> &str {
        match destination {
            Destination::First => &self.channel,
            Destination::Second => self
                .second_channel
                .as_deref()
                .expect("share a second channel first"),
        }
    }

    fn send(&mut self, destination: Destination, sender: &str, body: &str, reply_to: Option<&str>) {
        let mut args = vec!["message", "send", self.id(destination), body];
        if let Some(parent) = reply_to {
            args.extend(["--reply-to", &self.messages[parent]]);
        }
        let id = text(&self.parties[sender].json(&args), "id");
        self.remember(body, id);
    }

    fn remember(&mut self, body: &str, id: String) {
        assert!(
            self.messages.insert(body.to_owned(), id).is_none(),
            "use distinct message texts"
        );
    }

    fn receive(&self, destination: Destination, participant: &str, message: &str) {
        self.parties[participant].until(&["message", "history", self.id(destination)], |value| {
            value["items"]
                .as_array()
                .unwrap()
                .iter()
                .any(|item| item["id"] == self.messages[message] && item["text"] == message)
        });
    }

    fn check_wait(&self, participant: &str, expected: &[&str]) {
        let result = self.parties[participant].json(&["message", "wait"]);
        let actual: Vec<_> = result["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|item| item["message"]["id"].as_str().unwrap())
            .collect();
        let ids: Vec<_> = expected
            .iter()
            .map(|label| self.messages[*label].as_str())
            .collect();
        assert_eq!(
            actual, ids,
            "{participant}'s wait for {expected:?}: {result}"
        );
    }

    fn check_watched(&self, participant: &str, root: &str, watched: bool) {
        let result = self.parties[participant].json(&[
            "message",
            "thread",
            &self.channel,
            &self.messages[root],
        ]);
        assert_eq!(
            result["watched"], watched,
            "{participant}'s thread of {root:?}"
        );
    }

    fn watch(&self, participant: &str, message: &str, flag: Option<&str>) -> Value {
        let mut args = vec!["message", "watch", &self.channel, &self.messages[message]];
        args.extend(flag);
        self.parties[participant].json(&args)
    }

    fn check_watch_result(
        &self,
        participant: &str,
        result: &Value,
        root: &str,
        watched: bool,
        choice: Option<bool>,
    ) {
        // The default choice may be absent in JSON.
        assert_eq!(
            (
                result["root"].as_str(),
                result["watched"].as_bool(),
                &result["choice"],
            ),
            (
                Some(self.messages[root].as_str()),
                Some(watched),
                &Value::from(choice),
            ),
            "{participant}: watch result for {root:?}: {result}"
        );
    }

    fn stop(mut self) {
        for party in self.parties.values_mut() {
            if party.daemon_running() {
                party.stop();
            }
        }
    }
}
