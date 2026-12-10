use super::Scenario;
use crate::common::{Party, invite_writer, text};
use cucumber::{given, when};
use tempfile::TempDir;

pub(super) struct Enrollment {
    author: String,
    owner: String,
    proof: OwnerProof,
    files: TempDir,
}

struct OwnerProof {
    statement: String,
    author_endorsement: String,
    second_endorsement: String,
}

impl OwnerProof {
    fn sign(&self, author: &Party, second_signer: &Party) {
        author.json(&[
            "owner",
            "endorse",
            &self.statement,
            "--to",
            &self.author_endorsement,
        ]);
        second_signer.json(&[
            "owner",
            "endorse",
            &self.statement,
            "--to",
            &self.second_endorsement,
        ]);
    }

    fn submit(&self, receiver: &Party) {
        receiver.json(&[
            "owner",
            "submit",
            &self.statement,
            "--endorsement",
            &self.author_endorsement,
            "--endorsement",
            &self.second_endorsement,
        ]);
    }
}

fn proof_files(files: &TempDir, kind: &str) -> OwnerProof {
    let path = |suffix| {
        files
            .path()
            .join(format!("{kind}-{suffix}"))
            .to_str()
            .unwrap()
            .to_owned()
    };
    OwnerProof {
        statement: path("statement"),
        author_endorsement: path("author"),
        second_endorsement: path("second"),
    }
}

#[given(regex = r"^(\w+) enrolls an owner$")]
fn enroll(s: &mut Scenario, author: String) {
    let channel = s.channel();
    let recovery = Party::new("owner-recovery");
    let recovery_key = text(&recovery.json(&["identity", "show"]), "identity");
    let files = tempfile::tempdir().unwrap();
    let proof = proof_files(&files, "enrollment");
    let issuer = &channel.parties[&author];
    let owner = text(
        &issuer.json(&[
            "owner",
            "enroll",
            "--recovery",
            &recovery_key,
            "--threshold",
            "1",
            "--to",
            &proof.statement,
        ]),
        "owner",
    );
    proof.sign(issuer, &recovery);
    for party in channel.parties.values() {
        proof.submit(party);
    }
    assert!(
        s.enrolled_owner
            .replace(Enrollment {
                author,
                owner,
                proof,
                files
            })
            .is_none()
    );
}

#[when(regex = r"^(\w+) rotates the owner key to (\w+)$")]
fn rotate(s: &mut Scenario, author: String, successor: String) {
    let enrollment = s.enrolled_owner.as_ref().expect("enroll an owner first");
    assert_eq!(enrollment.author, author);
    let channel = s.channel.as_mut().expect("create a channel first");
    let mut replacement = Party::new(&successor);
    enrollment.proof.submit(&replacement);
    let contact = text(&replacement.json(&["identity", "show"]), "contact");
    let proof = proof_files(&enrollment.files, "rotation");
    let issuer = &channel.parties[&author];
    issuer.json(&[
        "owner",
        "rotate",
        "--replacement",
        &contact,
        "--to",
        &proof.statement,
    ]);
    proof.sign(issuer, &replacement);
    for party in channel.parties.values().chain([&replacement]) {
        proof.submit(party);
    }
    replacement.start();
    assert!(channel.parties.insert(successor, replacement).is_none());
}

#[when(regex = r"^(\w+) admits (\w+) as a writer$")]
fn admit(s: &mut Scenario, admin: String, writer: String) {
    let channel = s.channel();
    invite_writer(
        &channel.parties[&admin],
        &channel.parties[&writer],
        &channel.channel,
    );
}

#[when(regex = r"^(\w+) (ignores|removes the ignore of) (\w+)'s owner$")]
fn owner_ignore(s: &mut Scenario, actor: String, action: String, author: String) {
    let enrollment = s.enrolled_owner.as_ref().expect("enroll an owner first");
    assert_eq!(enrollment.author, author);
    let action = if action == "ignores" { "add" } else { "remove" };
    s.channel.as_ref().unwrap().parties[&actor].json(&["ignore", action, &enrollment.owner]);
}
