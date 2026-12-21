"""Tests for release packaging, Homebrew updates, and Pages retries."""

from argparse import Namespace
from collections import Counter
import json
from pathlib import Path
import subprocess
from tempfile import TemporaryDirectory
import unittest
from unittest.mock import Mock, patch

import release


REVISION = "a" * 40
DEPLOYED = {"status": "completed", "conclusion": "success", "url": "https://example.test/run"}


class PagesTests(unittest.TestCase):
    def test_pages_run_filters_the_workflow_by_commit_and_master(self):
        with patch.object(release, "gh", return_value=json.dumps([DEPLOYED])) as gh:
            self.assertEqual(release.pages_run(REVISION), DEPLOYED)
        gh.assert_called_once_with(
            "run", "list", "--workflow", "pages.yml", "--branch", "master", "--commit", REVISION,
            "--limit", "1", "--json", "status,conclusion,url",
        )

    def test_retries_stale_and_temporarily_missing_assets(self):
        sources = {
            "site/index.html": b'<img src="images/desktop.jpg">',
            "site/style.css": b"current CSS",
            "site/get-started.html": b'<img src="images/setup-invite.jpg">',
            "docs/images/desktop.jpg": b"current screenshot",
            "docs/images/setup-invite.jpg": b"invitation screenshot",
        }
        routes = {
            "": "site/index.html",
            "style.css": "site/style.css",
            "get-started.html": "site/get-started.html",
            "images/desktop.jpg": "docs/images/desktop.jpg",
            "images/setup-invite.jpg": "docs/images/setup-invite.jpg",
        }
        attempts = Counter()

        def read_source(program, command, *args, capture):
            self.assertEqual((program, capture), ("git", True))
            if command == "ls-tree":
                self.assertEqual(args, ("-rz", "--name-only", REVISION, "--", "site/"))
                return b"site/get-started.html\0site/index.html\0site/style.css\0"
            self.assertEqual(command, "show")
            (source,) = args
            self.assertTrue(source.startswith(f"{REVISION}:"))
            return sources[source.removeprefix(f"{REVISION}:")]

        def download(url, destination):
            name = url.removeprefix(release.PAGES)
            attempts[name] += 1
            if attempts[name] == 1:
                if name == "style.css":
                    destination.write_bytes(b"previous CSS")
                    return
                if name == "get-started.html":
                    destination.write_bytes(b"previous guide")
                    return
                if name == "images/desktop.jpg":
                    raise subprocess.CalledProcessError(22, ["curl", url])
            destination.write_bytes(sources[routes[name]])

        with (patch.object(release, "run", side_effect=read_source),
              patch.object(release, "pages_run", return_value=DEPLOYED) as status,
              patch.object(release, "download", side_effect=download),
              patch.object(release.time, "monotonic", side_effect=[0, 0, 0]),
              patch.object(release.time, "sleep") as sleep):
            release.pages(REVISION, 10)

        status.assert_called_once_with(REVISION)
        sleep.assert_called_once_with(5)
        self.assertEqual(attempts, {name: 2 for name in routes})

    def test_timeout_identifies_pending_asset(self):
        expected = {"": b"current HTML", "style.css": b"current CSS"}

        def download(url, destination):
            destination.write_bytes(expected[""] if url == release.PAGES else b"previous CSS")

        with (patch.object(release, "pages_assets", return_value=expected),
              patch.object(release, "pages_run", return_value=DEPLOYED),
              patch.object(release, "download", side_effect=download)):
            with self.assertRaisesRegex(release.ReleaseError, r"still awaited style\.css"):
                release.pages(REVISION, 0)

    def test_ignores_only_what_the_cdn_adds_to_html(self):
        meta = (b'<meta name="agent:instructions" content="Use this search API.">'
                b'<meta name="agent:endpoint" content="https://hugosereno.com/.well-known/search?q={query}">')
        script = (b'<script type="module" async fetchpriority="low" '
                  b'src="https://hugosereno.com/.webmcp/bridge.js" data-packs="c2pa"></script>')
        page = b'<head>\n  <link rel="stylesheet" href="style.css">\n</head>'
        served = page.replace(b"  <link", b"  " + meta + script + b"<link")
        self.assertEqual(release.as_committed("", served), page)
        served = page.replace(b"  <link", b"  " + script + meta + b"<link")
        self.assertEqual(release.as_committed("agents.html", served), page)
        served = page.replace(b"  <link", b"  " + meta + b"<link")
        self.assertEqual(release.as_committed("how-it-works.html", served), page)
        self.assertEqual(release.as_committed("style.css", meta), meta)
        other = page.replace(b"  <link", b'  <script src="https://example.test/x.js"></script><link')
        self.assertEqual(release.as_committed("", other), other)

    def test_deployed_page_with_cdn_insertion_verifies(self):
        expected = {"": b"<head><title>0.5.1</title></head>", "style.css": b"current CSS"}
        insertion = b'<meta name="agent:method" content="GET">'

        def download(url, destination):
            if url == release.PAGES:
                destination.write_bytes(b"<head>" + insertion + b"<title>0.5.1</title></head>")
            else:
                destination.write_bytes(b"current CSS")

        with (patch.object(release, "pages_assets", return_value=expected),
              patch.object(release, "pages_run", return_value=DEPLOYED),
              patch.object(release, "download", side_effect=download)):
            release.pages(REVISION, 0)

    def test_page_with_cdn_insertion_and_another_change_stays_pending(self):
        expected = {"": b"<head><title>0.5.1</title></head>"}
        insertion = b'<meta name="agent:method" content="GET">'

        def download(url, destination):
            destination.write_bytes(b"<head>" + insertion + b"<title>0.5.0</title></head>")

        with (patch.object(release, "pages_assets", return_value=expected),
              patch.object(release, "pages_run", return_value=DEPLOYED),
              patch.object(release, "download", side_effect=download)):
            with self.assertRaisesRegex(release.ReleaseError, r"still awaited index\.html"):
                release.pages(REVISION, 0)

    def test_publish_dry_run_accepts_untagged_release_already_on_master(self):
        with TemporaryDirectory() as directory:
            output = Path(directory)
            notes = output / "notes.md"
            notes.write_text("Release notes\n")
            args = Namespace(yes=False, dry_run=True, version="0.2.5", output=output, notes=notes)
            with (patch.multiple(release,
                                 check_checkout=Mock(return_value=REVISION),
                                 local_assets=Mock(return_value={}),
                                 git_refs=Mock(return_value=(REVISION, None)),
                                 release_list=Mock(return_value=[]),
                                 contains=Mock(return_value=True),
                                 pages_run=Mock(return_value=DEPLOYED),
                                 read=Mock(return_value=""),
                                 check_macos=Mock(),
                                 run=Mock()),
                  patch.object(release, "require_apple_silicon")):
                release.publish(args)
                release.read.assert_called_once_with("git", "tag", "--list", "v0.2.5")
                release.check_macos.assert_called_once_with(output, "0.2.5", REVISION)
                release.run.assert_not_called()

    def test_already_pushed_commit_requires_a_pages_run(self):
        with patch.object(release, "pages_run", return_value=None):
            with self.assertRaisesRegex(release.ReleaseError, "Start the Pages workflow on master"):
                release.check_pages_trigger(REVISION, REVISION)


class GitHubReleaseTests(unittest.TestCase):
    def test_published_release_with_an_absent_asset_fails_verification(self):
        tag = "v0.2.5"
        live = {"tagName": tag, "isDraft": False, "isPrerelease": False,
                "url": "https://example.test/release",
                "assets": [{"name": "app.dmg", "state": "uploaded", "digest": "sha256:app-digest"}]}
        expected = {"app.dmg": "app-digest", "cli.zip": "cli-digest"}
        with (patch.object(release, "latest_is", return_value=True),
              patch.object(release, "release_info", return_value=live)):
            with self.assertRaisesRegex(release.ReleaseError, r"is missing assets: cli\.zip"):
                release.verify_github_release(tag, expected)


class MacOSPackageTests(unittest.TestCase):
    def test_rejects_universal_programs(self):
        with patch.object(release, "read", return_value="arm64 x86_64") as read:
            with self.assertRaisesRegex(release.ReleaseError, "must contain only arm64"):
                release.check_program(Path("airc"), "airc", "0.3.1")
        read.assert_called_once_with("lipo", "-archs", Path("airc"))


class HomebrewTests(unittest.TestCase):
    def test_upgrades_the_cask_to_arm64_and_accepts_a_published_retry(self):
        pattern = rf'  version "({release.VERSION})"$'
        original = ('cask "airc" do\n'
                    '  version "0.3.0"\n'
                    f'  sha256 "{"a" * 64}"\n'
                    f'{release.LEGACY_CASK_URL}\n'
                    '\n  depends_on :macos\n'
                    'end\n')
        updated = release.tap_update("Casks/airc.rb", original, "0.3.1", pattern, "b" * 64)
        self.assertIn('  version "0.3.1"\n', updated)
        self.assertIn(f'  sha256 "{"b" * 64}"\n', updated)
        self.assertIn(release.CASK_URL, updated.splitlines())
        self.assertIn(f"{release.CASK_ARCH}\n  depends_on :macos\n", updated)
        self.assertNotIn(release.LEGACY_CASK_URL, updated)
        self.assertEqual(release.tap_update("Casks/airc.rb", updated, "0.3.1", pattern, "b" * 64),
                         updated)
        with self.assertRaisesRegex(release.ReleaseError, "already serves 0.3.0"):
            release.tap_update("Casks/airc.rb", original, "0.3.0", pattern, "a" * 64)


if __name__ == "__main__":
    unittest.main()
