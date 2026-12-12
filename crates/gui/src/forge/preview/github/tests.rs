use super::*;
use crate::forge::Forge;
use airc_api::api;

fn target(route: &str) -> Target {
    let f = Forge::new(&api::Forge {
        provider: Provider::Github,
        base_url: "https://github.com".into(),
        repository: Some("cli/cli".into()),
    })
    .unwrap();
    f.preview(&format!("{ORIGIN}cli/cli/{route}")).unwrap()
}

#[test]
fn unavailable_commit_keeps_the_popup_compact() {
    let dir = tempfile::tempdir().unwrap();
    let hash = "64f18e8a6eb4344e0964fab79a6c6715bc782506";
    let mut t = target(&format!("commit/{hash}"));
    t.project = "https://github.com/hugoferreira/airc".into();
    let url = format!("{}/commit/{hash}", t.project);
    let show_hover = |response: &egui::Response| {
        let ctx = &response.ctx;
        sample(ctx, &Paths::at(dir.path()), "reader");
        session(ctx)
            .unwrap()
            .lock()
            .unwrap()
            .cache
            .push_back(Entry {
                key: t.clone(),
                cached: None,
                error: Some(Error::Unavailable),
                next: Instant::now() + Duration::from_secs(30),
                refresh_on_entry: false,
            });
        t.hover(response, &url);
        if ctx.content_rect().width() >= 490.
            && let Some(rect) = crate::reference::popup_rect(ctx)
        {
            assert!(rect.height() < 90., "{rect:?}");
        }
    };
    for width in [320., 490.] {
        let ctx = Context::default();
        crate::theme::install(&ctx);
        ctx.global_style_mut(|style| style.animation_time = 0.001);
        let frame = || super::super::study::popup_labels(&ctx, width, vec![], show_hover);
        frame();
        frame();
        let labels = frame();
        for expected in ["Commit", &hash[..10], "hugoferreira/airc", "Retry"] {
            assert!(labels.contains_key(expected), "{labels:?}");
        }
        assert!(
            !labels
                .keys()
                .any(|s| s.contains("https://") || s.contains("Disconnect"))
        );
    }
    if let Some(path) = std::env::var_os("AIRC_UNAVAILABLE_PREVIEW") {
        super::super::study::capture(&hash[..10], show_hover)
            .save(path)
            .unwrap();
    }
}

#[test]
fn only_the_exact_github_origin_and_valid_project_are_eligible() {
    let mut t = target("commit/abcdef1");
    assert_eq!(t.repository(), Some("cli/cli"));
    for project in [
        "http://github.com/cli/cli",
        "https://github.com.evil/cli/cli",
        "https://github.com/../cli",
        "https://github.com/cli/cli/other",
        "https://github.com/cli/cli?redirect",
        "https://github.com/cli/{owner}",
    ] {
        t.project = project.into();
        assert_eq!(t.repository(), None);
    }
    t.project = "https://github.com/cli/cli".into();
    t.provider = "gitlab";
    assert!(t.repository().is_none());
    assert!(!cli::executable(std::path::Path::new("relative/gh")));
}

#[test]
fn only_the_line_selection_is_shared() {
    let file = target("blob/HEAD/file.rs#L1");
    assert_eq!(
        file.cache_key(),
        target("blob/HEAD/file.rs#L3-L8").cache_key()
    );
    assert_ne!(
        file.cache_key(),
        target("blob/HEAD/other.rs#L1").cache_key()
    );
    assert_ne!(
        file.cache_key(),
        target(&format!("blob/{}/file.rs#L1", "a".repeat(40))).cache_key()
    );
    assert_eq!(file.lifetime().as_secs(), 30);
    assert_eq!(target("issues/21").lifetime().as_secs(), 60);
    assert_eq!(target("pull/21").lifetime().as_secs(), 30);
}

#[cfg(unix)]
mod command {
    use super::*;
    use std::{fs, os::unix::fs::PermissionsExt};
    use tempfile::TempDir;

    // A real executable at a path containing spaces. Reject unexpected hosts,
    // switches, endpoints and requests for file contents by working path.
    fn fixture() -> (TempDir, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let program = dir.path().join("test gh");
        fs::write(&program,r#"#!/bin/sh
set -eu
cd "$(dirname "$0")"
echo "$*" >> log
test "$GH_PROMPT_DISABLED" = 1
test "$1 $2 $3 $4" = "api --hostname github.com --include"
shift 4
if test -f hold; then exec sleep 4; fi
if test -f logout; then exit 4; fi
if test -f offline; then exit 1; fi
if test -f forbidden; then printf 'HTTP/2.0 403 Forbidden\n\r\n\r\n'; exit 1; fi
if test -f rate; then printf 'HTTP/2.0 429 Too many requests\n\r\n\r\n'; exit 1; fi
if test -f changed && test "$1" != graphql && test "$3" = repos/cli/cli/issues/21; then
 test "$5" = 'If-None-Match: "v1"'
 printf 'HTTP/2.0 304 Not Modified\n\r\n\r\n'
 exit 1
fi
printf 'HTTP/2.0 200 OK\nEtag: "v1"\r\n\r\n'
sha=aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa
if test -f advanced; then sha=dddddddddddddddddddddddddddddddddddddddd; fi
tree=bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb
blob=cccccccccccccccccccccccccccccccccccccccc
if test "$1" = graphql; then
 case "$*" in *'owner=cli -f name=cli -F number=23') ;; *) exit 2;; esac
 if test -f graphql-rate; then
  echo '{"errors":[{"type":"RATE_LIMITED"}]}'
  exit "$(cat graphql-rate)"
 fi
 head=$sha
 if test -f mismatch; then head=$tree; fi
 echo "{\"data\":{\"repository\":{\"pullRequest\":{\"number\":23,\"state\":\"OPEN\",\"title\":\"A change\",\"reviewDecision\":\"APPROVED\",\"createdAt\":\"now\",\"headRefName\":\"topic\",\"baseRefName\":\"trunk\",\"headRefOid\":\"$sha\",\"commits\":{\"nodes\":[{\"commit\":{\"oid\":\"$head\",\"statusCheckRollup\":{\"contexts\":{\"totalCount\":2,\"nodes\":[{\"name\":\"A\",\"conclusion\":\"SUCCESS\"},{\"context\":\"B\",\"state\":\"PENDING\"}]}}}}]}}}}}"
 exit
fi
test "$1 $2" = '--method GET'
commit="{\"sha\":\"$sha\",\"commit\":{\"tree\":{\"sha\":\"$tree\"},\"author\":{\"name\":\"Ada\",\"date\":\"today\"},\"message\":\"Fix\\nDetails\"}}"
case "$3" in
 user) echo '{"login":"reader"}';;
 repos/cli/cli) echo '{"default_branch":"trunk"}';;
 repos/cli/cli/commits/aaaaaaa) printf '%s\n' "$commit";;
 repos/cli/cli/branches/*) name="${3##*/}"; printf '%s\n' "{\"name\":\"$name\",\"commit\":$commit}";;
 repos/cli/cli/compare/*) echo '{"ahead_by":2,"behind_by":1}';;
 repos/cli/cli/issues/21) echo '{"number":21,"title":"Bug","state":"open","created_at":"today","user":{"login":"Rosa"}}';;
 repos/cli/cli/git/commits/*) echo "{\"sha\":\"$sha\",\"tree\":{\"sha\":\"$tree\"}}";;
 repos/cli/cli/git/trees/*)
 mode=100644
 if test -f symlink; then mode=120000; fi
 echo "{\"sha\":\"$tree\",\"tree\":[{\"path\":\"file.rs\",\"mode\":\"$mode\",\"type\":\"blob\",\"size\":6,\"sha\":\"$blob\"}]}";;
 repos/cli/cli/git/blobs/*) test "$5" = 'Accept: application/vnd.github.raw+json'; printf 'ab\ncd\n';;
 *) exit 2;;
esac
"#).unwrap();
        fs::set_permissions(&program, fs::Permissions::from_mode(0o700)).unwrap();
        (dir, program)
    }

    #[test]
    fn gh_reads_specific_objects_and_matches_pull_checks_to_the_head() {
        let (dir, program) = fixture();
        let cancel = AtomicBool::new(false);
        let client = Client::new(&program, &cancel);
        let load = |route: &str| client.fetch(&target(route), None).unwrap().data;
        let hash = "a".repeat(40);
        assert_eq!(load("commit/aaaaaaa").commits[&hash].subject, "Fix");
        assert_eq!(load("tree/topic").branches["topic"].ahead, Some(2));
        let pr = load("pull/23");
        assert_eq!(pr.tickets["pull/23"].review.as_deref(), Some("Approved"));
        assert_eq!(
            pr.tickets["pull/23"].checks.as_ref().unwrap()["2. B"],
            "PENDING"
        );
        fs::write(dir.path().join("mismatch"), "").unwrap();
        assert!(
            load("pull/23").tickets["pull/23"]
                .checks
                .as_ref()
                .unwrap()
                .is_empty()
        );
        let file = load("blob/HEAD/file.rs#L1-L2");
        assert_eq!(file.revision, hash);
        assert_eq!(file.blobs[&"c".repeat(40)].as_deref(), Some("ab\ncd\n"));
        fs::write(dir.path().join("symlink"), "").unwrap();
        assert!(matches!(
            client.fetch(&target(&format!("blob/{hash}/file.rs#L2")), None),
            Err(Error::Unavailable)
        ));
        let wrong = target(&format!("blob/{}/file.rs#L2", "d".repeat(40)));
        assert!(matches!(client.fetch(&wrong, None), Err(Error::Invalid)));
        let log = fs::read_to_string(dir.path().join("log")).unwrap();
        assert_eq!(log.matches("git/blobs/").count(), 1);
        assert!(!log.contains("file.rs"));
    }

    fn hover_fixture() -> (TempDir, Context, Handle) {
        let (dir, program) = fixture();
        let paths = Paths::at(dir.path());
        let ctx = Context::default();
        install(&ctx, paths, Options::default());
        select(
            &ctx,
            DaemonLocation::Local {
                directory: dir.path().into(),
            },
            "alice",
        );
        let handle = session(&ctx).unwrap();
        {
            let mut s = handle.lock().unwrap();
            s.save(|o| o.executable = Some(program));
            s.grant("cli/cli", true);
        }
        crate::theme::install(&ctx);
        (dir, ctx, handle)
    }

    fn hover_frame(ctx: &Context, t: Option<&Target>) {
        let mut out = ctx.run_ui(Default::default(), |ui| {
            if let Some(t) = t {
                assert!(show(ui, t, "https://github.com/cli/cli"));
            }
            finish_frame(ctx);
        });
        out.textures_delta.clear();
    }

    #[test]
    fn thread_reply_refreshes_the_branch_on_next_hover() {
        let (dir, ctx, handle) = hover_fixture();
        let frame = |t| hover_frame(&ctx, t);
        let branch = target("tree/topic");
        let stream = crate::daemon::Stream::main("ch:one".into());
        let mut links = crate::forge::Links::default();
        links.channels.insert(
            stream.channel.clone(),
            Arc::new(Forge {
                provider: Provider::Github,
                base: ORIGIN.parse().unwrap(),
                repository: Some("cli/cli".into()),
            }),
        );
        links.store(&ctx);
        let mut thread = crate::thread::Thread::new(stream, "root".into(), false, None);
        let mut page = api::ThreadPage {
            sub: None,
            root: crate::message::chat_message("root", "alice"),
            replies: vec![],
            omitted: 0,
            older: false,
            newer: false,
            activity: vec![],
            watched: true,
        };
        frame(Some(&branch));
        let tip = || {
            let mut s = handle.lock().unwrap();
            finish(&mut s);
            s.cache[0].cached.as_ref().unwrap().data.branches["topic"]
                .tip
                .clone()
        };
        assert_eq!(tip(), "a".repeat(40));
        thread.accept(&ctx, page.clone());
        assert!(!handle.lock().unwrap().cache[0].refresh_on_entry);
        fs::write(dir.path().join("advanced"), "").unwrap();
        let mut reply = crate::message::chat_message("reply", "bob");
        reply.position = 2;
        reply.refers_to = Some(page.root.id.clone());
        page.replies.push(reply);
        thread.accept(&ctx, page.clone());
        frame(Some(&branch));
        assert!(handle.lock().unwrap().job.is_none());
        frame(None);
        frame(Some(&branch));
        assert_eq!(tip(), "d".repeat(40));
        thread.accept(&ctx, page);
        assert!(!handle.lock().unwrap().cache[0].refresh_on_entry);
        if let Some(path) = std::env::var_os("AIRC_BRANCH_PREVIEW") {
            super::super::super::study::capture("cli/cli · topic", |response| {
                response
                    .ctx
                    .data_mut(|d| d.insert_temp(key(), handle.clone()));
                branch.hover(response, "https://github.com/cli/cli/tree/topic");
            })
            .save(path)
            .unwrap();
        }
    }

    #[test]
    fn hover_dismissal_cancels_work_and_activity_waits_for_reentry() {
        let (dir, ctx, handle) = hover_fixture();
        let frame = |t| hover_frame(&ctx, t);
        let branch = target("tree/topic");
        let issue = target("issues/21");
        frame(Some(&branch));
        {
            let mut s = handle.lock().unwrap();
            finish(&mut s);
            assert!(s.cache[0].cached.is_some());
            for _ in 0..20 {
                s.expire_moving("cli/cli");
            }
        }
        frame(Some(&branch));
        assert!(handle.lock().unwrap().job.is_none());
        frame(None);
        fs::write(dir.path().join("hold"), "").unwrap();
        frame(Some(&branch));
        let old = handle
            .lock()
            .unwrap()
            .job
            .as_ref()
            .unwrap()
            .cancelled
            .clone();
        frame(Some(&issue));
        assert!(old.load(Ordering::Acquire));
        let current = handle
            .lock()
            .unwrap()
            .job
            .as_ref()
            .unwrap()
            .cancelled
            .clone();
        frame(None);
        assert!(current.load(Ordering::Acquire));
        frame(Some(&issue));
        let hidden = handle
            .lock()
            .unwrap()
            .job
            .as_ref()
            .unwrap()
            .cancelled
            .clone();
        hide(&ctx);
        assert!(hidden.load(Ordering::Acquire));
        let mut s = handle.lock().unwrap();
        assert!(s.job.is_none());
        let (send, result) = mpsc::channel();
        s.job = Some(Job {
            target: Some(branch),
            cancelled: Arc::default(),
            result,
            hover: false,
            refresh_on_entry: false,
        });
        let delayed = Answer {
            login: "reader".to_owned(),
            data: s.cache[0].cached.clone(),
        };
        send.send((
            Instant::now()
                .checked_sub(Duration::from_secs(120))
                .unwrap(),
            Ok(delayed),
        ))
        .unwrap();
        s.poll();
        assert!(s.cache[0].next < Instant::now());
        s.focus(Some(&issue));
        let (send, result) = mpsc::channel();
        s.job = Some(Job {
            target: Some(issue),
            cancelled: Arc::default(),
            result,
            hover: true,
            refresh_on_entry: false,
        });
        send.send((Instant::now(), Err(Error::Denied))).unwrap();
        s.focus(None);
        assert!(s.cache.iter().all(|e| e.cached.is_none()));
        assert!(s.login.is_none());
    }

    fn finish(s: &mut Session) {
        let deadline = Instant::now() + Duration::from_secs(6);
        while s.job.is_some() {
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(5));
            s.poll();
        }
    }

    #[test]
    fn graphql_rate_limits_keep_the_pull_and_pause_other_requests() {
        for status in ["1", "0"] {
            let (dir, program) = fixture();
            let ctx = Context::default();
            install(&ctx, Paths::at(dir.path()), Options::default());
            select(
                &ctx,
                DaemonLocation::Local {
                    directory: dir.path().into(),
                },
                "alice",
            );
            let handle = session(&ctx).unwrap();
            let mut s = handle.lock().unwrap();
            s.save(|o| o.executable = Some(program));
            s.grant("cli/cli", true);
            s.start(&ctx, Some(target("pull/23")));
            finish(&mut s);
            assert_eq!(s.cache[0].error, None);
            fs::write(dir.path().join("graphql-rate"), status).unwrap();
            s.start(&ctx, Some(target("pull/23")));
            finish(&mut s);
            assert_eq!(s.cache[0].error, Some(Error::Rate));
            assert_eq!(
                s.cache[0].cached.as_ref().unwrap().data.tickets["pull/23"].title,
                "A change"
            );
            s.start(&ctx, Some(target("pull/24")));
            assert!(s.job.is_none());
            drop(s);
            if status == "1"
                && let Some(path) = std::env::var_os("AIRC_RATE_PREVIEW")
            {
                super::super::super::study::capture("cli/cli!23", |response| {
                    response
                        .ctx
                        .data_mut(|d| d.insert_temp(key(), handle.clone()));
                    target("pull/23").hover(response, "https://github.com/cli/cli/pull/23");
                })
                .save(path)
                .unwrap();
            }
        }
    }

    #[test]
    fn permissions_survive_restart_and_refresh_respects_auth_and_cache() {
        let (dir, program) = fixture();
        let paths = Paths::at(dir.path());
        let location = DaemonLocation::Local {
            directory: dir.path().into(),
        };
        let ctx = Context::default();
        let issue = target("issues/21");
        install(&ctx, paths.clone(), Options::default());
        select(&ctx, location.clone(), "one");
        {
            let handle = session(&ctx).unwrap();
            let mut s = handle.lock().unwrap();
            assert!(s.save(|options| options.executable = Some(program.clone())));
            s.start(&ctx, Some(issue.clone()));
            assert!(s.job.is_none());
            s.grant("cli/cli", true);
        }
        let options = Settings::open(&paths).unwrap().github;
        assert_eq!(options.executable.as_ref(), Some(&program));
        install(&ctx, paths.clone(), options);
        select(&ctx, location.clone(), "two");
        let handle = session(&ctx).unwrap();
        handle.lock().unwrap().start(&ctx, Some(issue.clone()));
        assert!(!dir.path().join("log").exists());
        select(&ctx, location, "one");
        let mut s = handle.lock().unwrap();
        assert!(s.granted("cli/cli"));
        assert!(!s.granted("other/cli"));
        let fetch = |s: &mut Session| {
            s.start(&ctx, Some(issue.clone()));
            s.start(&ctx, Some(issue.clone()));
            finish(s);
        };
        fetch(&mut s);
        assert_eq!(s.login.as_deref(), Some("reader"));
        assert_eq!(
            s.cache[0].cached.as_ref().unwrap().data.tickets["issues/21"].title,
            "Bug"
        );
        fs::write(dir.path().join("changed"), "").unwrap();
        fetch(&mut s);
        assert_eq!(s.cache[0].error, None);
        assert_eq!(s.cache.len(), 1);
        assert_eq!(
            fs::read_to_string(dir.path().join("log"))
                .unwrap()
                .matches("issues/21")
                .count(),
            2
        );
        let offline = dir.path().join("offline");
        fs::write(&offline, "").unwrap();
        fetch(&mut s);
        assert_eq!(s.cache[0].error, Some(Error::Offline));
        assert!(s.cache[0].cached.is_some());
        fs::remove_file(offline).unwrap();
        fs::write(dir.path().join("logout"), "").unwrap();
        s.start(&ctx, None);
        finish(&mut s);
        assert!(s.login.is_none() && s.cache.is_empty());
        fs::remove_file(dir.path().join("logout")).unwrap();
        fs::write(dir.path().join("forbidden"), "").unwrap();
        fetch(&mut s);
        assert_eq!(s.cache[0].error, Some(Error::Denied));
        assert!(s.cache[0].cached.is_none());
        fs::write(dir.path().join("rate"), "").unwrap();
        fs::remove_file(dir.path().join("forbidden")).unwrap();
        fetch(&mut s);
        assert_eq!(s.cache[0].error, Some(Error::Rate));
        s.start(&ctx, Some(issue.clone()));
        assert!(s.job.is_none());
        s.retry = None;
        s.start(&ctx, Some(issue));
        let cancelled = s.job.as_ref().unwrap().cancelled.clone();
        s.grant("cli/cli", false);
        assert!(cancelled.load(Ordering::Acquire));
        assert!(s.job.is_none() && s.cache.is_empty());
        assert!(
            Settings::load(&paths)
                .unwrap()
                .github
                .repositories
                .is_empty()
        );
    }
}

// Manual smoke test uses only public cli/cli references with the current gh login.
#[test]
#[ignore = "contacts github.com through the reader's gh account"]
fn public_github_smoke() {
    let program = cli::discover().unwrap();
    let cancel = AtomicBool::new(false);
    let client = Client::new(&program, &cancel);
    let file = client
        .fetch(&target("blob/HEAD/README.md#L1"), None)
        .unwrap();
    assert!(file.data.blobs.values().any(|b| b.is_some()));
    let reference = target(&format!("commit/{}", &file.data.revision[..10]));
    let commit = Client::new(&program, &cancel)
        .fetch(&reference, None)
        .unwrap();
    assert!(commit.data.commits.contains_key(&file.data.revision));
    let branch = Client::new(&program, &cancel)
        .fetch(&target(&format!("tree/{}", file.data.default)), None)
        .unwrap();
    assert!(branch.data.branches.contains_key(&file.data.default));
    for route in ["issues/15319", "pull/15317"] {
        let response = Client::new(&program, &cancel)
            .fetch(&target(route), None)
            .unwrap_or_else(|e| panic!("{route}: {e:?}"));
        assert!(response.data.tickets.contains_key(route));
    }
}
