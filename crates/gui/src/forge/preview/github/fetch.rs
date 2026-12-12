//! Convert a single GitHub reference to the same projection used by offline cards.

use super::super::{Branch, Commit, Item, Snapshot, Target, Ticket, hash, plain, valid_part};
use super::cli::{Client, Error, Result};
use serde_json::Value;
use std::{collections::BTreeMap, sync::Arc};

#[derive(Clone)]
pub(super) struct Cached {
    pub data: Arc<Snapshot>,
    pub tag: Option<String>,
}

fn text<'a>(v: &'a Value, key: &str) -> Result<&'a str> {
    v.pointer(key).and_then(Value::as_str).ok_or(Error::Invalid)
}

fn oid(s: &str) -> Result<&str> {
    if s.len() == 40 && hash(s) {
        Ok(s)
    } else {
        Err(Error::Invalid)
    }
}

fn count(v: &Value) -> Option<usize> {
    usize::try_from(v.as_u64()?).ok()
}

fn commit(c: &Value) -> Result<Commit> {
    let files = c["files"].as_array().map(Vec::len).filter(|n| *n < 300);
    Ok(Commit {
        unique: 7,
        subject: plain(
            text(c, "/commit/message")?
                .lines()
                .next()
                .unwrap_or_default(),
        ),
        author: plain(text(c, "/commit/author/name")?),
        date: plain(text(c, "/commit/author/date")?),
        files,
        added: count(&c["stats"]["additions"]),
        removed: count(&c["stats"]["deletions"]),
    })
}

impl Client<'_> {
    pub(super) fn fetch(&self, target: &Target, previous: Option<&Cached>) -> Result<Cached> {
        let repo = target.repository().ok_or(Error::Invalid)?;
        let base = format!("repos/{repo}");
        let mut data = Snapshot {
            remote: true,
            version: 1,
            project: target.project.clone(),
            provider: "github".into(),
            captured: String::new(),
            default: String::new(),
            revision: String::new(),
            trees: BTreeMap::new(),
            blobs: BTreeMap::new(),
            commits: BTreeMap::new(),
            branches: BTreeMap::new(),
            tickets: BTreeMap::new(),
        };
        let mut tag = None;
        let old_tag = previous.and_then(|p| p.tag.as_deref());
        match &target.item {
            Item::Commit(id) => {
                let reply = self.get(&format!("{base}/commits/{id}"), old_tag)?;
                let c = reply.json()?;
                let full = oid(text(&c, "/sha")?)?;
                if !full.starts_with(id) {
                    return Err(Error::Invalid);
                }
                data.commits.insert(full.to_owned(), commit(&c)?);
                tag = reply.tag;
            }
            Item::Branch(name) => {
                data.default = self.default_branch(&base)?;
                let branch = self.branch(&base, name, None)?.json()?;
                let tip = oid(text(&branch, "/commit/sha")?)?;
                data.commits.insert(tip.into(), commit(&branch["commit"])?);
                let (ahead, behind) = if *name == data.default {
                    (Some(0), Some(0))
                } else {
                    let default = self.branch(&base, &data.default, None)?.json()?;
                    let other = oid(text(&default, "/commit/sha")?)?;
                    let comparison = self
                        .get(&format!("{base}/compare/{other}...{tip}?per_page=1"), None)
                        .and_then(|r| r.json());
                    match comparison {
                        Ok(v) => (count(&v["ahead_by"]), count(&v["behind_by"])),
                        Err(Error::Limit | Error::Unavailable) => (None, None),
                        Err(e) => return Err(e),
                    }
                };
                data.branches.insert(
                    name.clone(),
                    Branch {
                        tip: tip.into(),
                        ahead,
                        behind,
                    },
                );
            }
            Item::Ticket(id) => {
                let (kind, number) = id.split_once('/').ok_or(Error::Invalid)?;
                let ticket = if kind == "issues" {
                    let reply = self.get(&format!("{base}/issues/{number}"), old_tag)?;
                    let issue = reply.json()?;
                    if issue.get("pull_request").is_some()
                        || issue["number"].as_u64() != number.parse().ok()
                    {
                        return Err(Error::Unavailable);
                    }
                    tag = reply.tag;
                    Ticket {
                        title: plain(text(&issue, "/title")?),
                        author: plain(issue["user"]["login"].as_str().unwrap_or("Unknown")),
                        state: match text(&issue, "/state")? {
                            "open" => "Open",
                            "closed" => "Closed",
                            _ => return Err(Error::Invalid),
                        }
                        .into(),
                        date: Some(plain(text(&issue, "/created_at")?)),
                        description: plain(issue["body"].as_str().unwrap_or("")),
                        source: None,
                        target: None,
                        head: None,
                        checks: None,
                        review: None,
                    }
                } else {
                    self.pull(repo, number)?
                };
                data.tickets.insert(id.clone(), ticket);
            }
            Item::File { revision, path, .. } => {
                let tree = if revision == "HEAD" {
                    data.default = self.default_branch(&base)?;
                    let branch = self.branch(
                        &base,
                        &data.default,
                        previous
                            .filter(|p| p.data.default == data.default)
                            .and(old_tag),
                    )?;
                    let v = branch.json()?;
                    tag = branch.tag;
                    data.revision = oid(text(&v, "/commit/sha")?)?.into();
                    if let Some(p) = previous
                        && p.data.revision == data.revision
                    {
                        data.trees = p.data.trees.clone();
                        data.blobs = p.data.blobs.clone();
                    }
                    oid(text(&v, "/commit/commit/tree/sha")?)?.to_owned()
                } else {
                    let v = self
                        .get(&format!("{base}/git/commits/{revision}"), None)?
                        .json()?;
                    if text(&v, "/sha")? != revision {
                        return Err(Error::Invalid);
                    }
                    data.revision.clone_from(revision);
                    oid(text(&v, "/tree/sha")?)?.to_owned()
                };
                if data.blobs.is_empty() {
                    let (blob, contents) = self.file(&base, &tree, path)?;
                    data.trees
                        .insert(data.revision.clone(), [(path.clone(), blob.clone())].into());
                    data.blobs.insert(blob, Some(contents));
                }
            }
        }
        data.captured = jiff::Timestamp::now().to_string();
        Ok(Cached {
            data: Arc::new(data),
            tag,
        })
    }

    fn default_branch(&self, base: &str) -> Result<String> {
        let repo = self.get(base, None)?.json()?;
        let name = text(&repo, "/default_branch")?;
        if !name.split('/').all(valid_part) || name.len() > 255 {
            return Err(Error::Invalid);
        }
        Ok(name.into())
    }

    fn branch(&self, base: &str, name: &str, tag: Option<&str>) -> Result<super::cli::Response> {
        let name = name.replace('/', "%2F");
        let reply = self.get(&format!("{base}/branches/{name}"), tag)?;
        if text(&reply.json()?, "/name")?.replace('/', "%2F") != name {
            return Err(Error::Unavailable);
        }
        Ok(reply)
    }

    // Resolve the exact regular blob at the captured tree. The contents
    // endpoint can dereference a symlink, so never read a file by path.
    fn file(&self, base: &str, tree: &str, path: &str) -> Result<(String, String)> {
        let v = self
            .get(&format!("{base}/git/trees/{tree}?recursive=1"), None)?
            .json()?;
        if text(&v, "/sha")? != tree {
            return Err(Error::Invalid);
        }
        let entry = v["tree"]
            .as_array()
            .ok_or(Error::Invalid)?
            .iter()
            .find(|e| e["path"] == path)
            .ok_or(if v["truncated"] == true {
                Error::Limit
            } else {
                Error::Unavailable
            })?;
        if entry["type"] != "blob" || !matches!(text(entry, "/mode")?, "100644" | "100755") {
            return Err(Error::Unavailable);
        }
        let size = count(&entry["size"]).ok_or(Error::Invalid)?;
        if size > 512 * 1024 {
            return Err(Error::Limit);
        }
        let blob = oid(text(entry, "/sha")?)?;
        let bytes = self.get(&format!("{base}/git/blobs/{blob}"), None)?.body;
        if bytes.len() != size || bytes.contains(&0) {
            return Err(Error::Unavailable);
        }
        Ok((
            blob.into(),
            String::from_utf8(bytes).map_err(|_| Error::Unavailable)?,
        ))
    }
}

// One read-only query ties the review decision and check rollup to the PR head.
const PULL: &str = r#"query($owner:String!, $name:String!, $number:Int!) {
 repository(owner:$owner,name:$name) {
  pullRequest(number:$number) {
   number state isDraft title createdAt body author { login } baseRefName headRefName headRefOid reviewDecision
   commits(last:1) { nodes { commit { oid statusCheckRollup {
    state contexts(first:10) { totalCount nodes {
     ... on CheckRun {name status conclusion}
     ... on StatusContext {context state}
    }}
   }}}}
  }
 }
}"#;

impl Client<'_> {
    fn pull(&self, repo: &str, number: &str) -> Result<Ticket> {
        let (owner, name) = repo.split_once('/').ok_or(Error::Invalid)?;
        let v = self
            .run(&[
                "graphql",
                "-f",
                &format!("query={PULL}"),
                "-f",
                &format!("owner={owner}"),
                "-f",
                &format!("name={name}"),
                "-F",
                &format!("number={number}"),
            ])?
            .json()?;
        let p = &v["data"]["repository"]["pullRequest"];
        if !v["errors"].is_null() || p.is_null() || p["number"].as_u64() != number.parse().ok() {
            return Err(Error::Unavailable);
        }
        let head = oid(text(p, "/headRefOid")?)?;
        let tip = &p["commits"]["nodes"][0]["commit"];
        let mut notes = Vec::new();
        if let Some(review) = p["reviewDecision"].as_str() {
            match review {
                "APPROVED" => notes.push("Approved".to_owned()),
                "CHANGES_REQUESTED" => notes.push("Changes requested".to_owned()),
                "REVIEW_REQUIRED" => notes.push("Review required".to_owned()),
                _ => {}
            }
        }
        let mut checks = BTreeMap::new();
        if tip["oid"] == head {
            let rollup = &tip["statusCheckRollup"];
            let contexts = &rollup["contexts"];
            if let Some(rows) = contexts["nodes"].as_array() {
                let n = count(&contexts["totalCount"]).ok_or(Error::Invalid)?;
                if rows.len() == n {
                    for (i, row) in rows.iter().enumerate() {
                        let name = row["name"]
                            .as_str()
                            .or_else(|| row["context"].as_str())
                            .unwrap_or("Check");
                        let result = row["conclusion"]
                            .as_str()
                            .or_else(|| row["state"].as_str())
                            .or_else(|| row["status"].as_str())
                            .unwrap_or("UNKNOWN");
                        let status = match result {
                            "SUCCESS" => "passed",
                            "FAILURE" | "ERROR" | "TIMED_OUT" => "failed",
                            other => other,
                        };
                        checks.insert(format!("{}. {}", i + 1, plain(name)), plain(status));
                    }
                } else if let Some(status) = rollup["state"].as_str() {
                    notes.push(format!("{n} checks · {} at {}", plain(status), &head[..10]));
                }
            }
        }
        Ok(Ticket {
            title: plain(text(p, "/title")?),
            author: plain(p["author"]["login"].as_str().unwrap_or("Unknown")),
            state: match text(p, "/state")? {
                "MERGED" => "Merged",
                "CLOSED" => "Closed",
                "OPEN" if p["isDraft"] == true => "Draft",
                "OPEN" => "Open",
                _ => return Err(Error::Invalid),
            }
            .into(),
            date: Some(plain(text(p, "/createdAt")?)),
            description: plain(p["body"].as_str().unwrap_or("")),
            source: Some(plain(text(p, "/headRefName")?)),
            target: Some(plain(text(p, "/baseRefName")?)),
            head: Some(head.into()),
            review: (!notes.is_empty()).then(|| notes.join(" · ")),
            checks: Some(checks),
        })
    }
}
