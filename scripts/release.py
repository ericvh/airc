#!/usr/bin/env python3
"""Prepare, build, publish, and verify an AiRC release. See docs/release.md."""

import argparse
import hashlib
import json
import os
from pathlib import Path
import platform
import re
import shutil
import subprocess
import sys
import tarfile
import tempfile
import time
import tomllib
import zipfile

ROOT = Path(__file__).resolve().parent.parent
REPO = "hugoferreira/airc"
TAP = "hugoferreira/homebrew-tap"
GITHUB = "https://github.com"
PAGES = "https://hugosereno.com/airc/"
VERSION = r"(?:0|[1-9][0-9]*)\.(?:0|[1-9][0-9]*)\.(?:0|[1-9][0-9]*)"
CHECKSUMS = "SHA256SUMS.txt"
MACOS_TARGET = "aarch64-apple-darwin"
CASK_URL = ('  url "https://github.com/hugoferreira/airc/releases/download/'
            'v#{version}/AiRC-#{version}-macos-aarch64.dmg"')
LEGACY_CASK_URL = CASK_URL.replace("macos-aarch64", "macos-universal")
CASK_ARCH = "  depends_on arch: :arm64"
GIT_AUTH = ("git", "-c", "credential.helper=", "-c", "credential.helper=!gh auth git-credential")
ENV = {**os.environ, "GH_PROMPT_DISABLED": "1", "GIT_TERMINAL_PROMPT": "0"}


class ReleaseError(Exception):
    """An unmet release precondition or verification step."""


def require(condition, message):
    if not condition:
        raise ReleaseError(message)


def run(*args, cwd=ROOT, capture=False, env=ENV):
    return subprocess.run(
        args, cwd=cwd, env=env, stdin=subprocess.DEVNULL,
        stdout=subprocess.PIPE if capture else sys.stderr, check=True,
    ).stdout


def read(*args, cwd=ROOT):
    return run(*args, cwd=cwd, capture=True).decode().strip()


def gh(*args):
    return read("gh", *args, "-R", REPO) if args[0] != "api" else read("gh", *args)


def clean_checkout():
    require(not read("git", "status", "--porcelain", "--untracked-files=all"),
            "Commit or set aside checkout changes before running this command.")
    return read("git", "rev-parse", "HEAD")


def version_number(version):
    return tuple(map(int, version.split(".")))


def replace_once(text, pattern, replacement, label):
    matches = list(re.finditer(pattern, text, re.MULTILINE))
    require(len(matches) == 1, f"Expected one {label} in the current file layout.")
    return re.sub(pattern, replacement, text, count=1, flags=re.MULTILINE)


def workspace_version():
    return tomllib.loads((ROOT / "Cargo.toml").read_text())["workspace"]["package"]["version"]


def site_at_version(page, old, new):
    for label, prefix, suffix in (
        ("site version badge", '<span class="ver">', ' ·'),
        ("site status version", 'Pre-release (', ').'),
    ):
        pattern = rf"({re.escape(prefix)}){re.escape(old)}(?={re.escape(suffix)})"
        page = replace_once(page, pattern, rf"\g<1>{new}", label)
    return page


def prepare(args):
    version = args.version
    old = workspace_version()
    require(re.fullmatch(VERSION, old), f"The workspace version {old} is outside the stable release format.")
    page = ROOT / "site/index.html"
    updated_page = site_at_version(page.read_text(), old, version)
    manifests = (ROOT / "Cargo.toml", ROOT / "fuzz/Cargo.toml")
    if old == version:
        for manifest in manifests:
            run("cargo", "metadata", "--format-version", "1", "--locked",
                "--manifest-path", manifest, capture=True)
        print(f"AiRC {version} is already prepared.")
        return
    require(version_number(version) > version_number(old), f"{version} must be newer than {old}.")
    clean_checkout()
    original = {path: path.read_bytes() for path in
                (manifests[0], ROOT / "Cargo.lock", ROOT / "fuzz/Cargo.lock", page)}
    manifest = replace_once(original[manifests[0]].decode(),
                            rf'(\[workspace\.package\]\nversion = "){re.escape(old)}(")$',
                            rf"\g<1>{version}\2", "workspace package version")
    try:
        manifests[0].write_text(manifest)
        page.write_text(updated_page)
        for path in manifests:
            run("cargo", "metadata", "--format-version", "1", "--manifest-path", path, capture=True)
        run("git", "diff", "--check")
    except (Exception, KeyboardInterrupt):
        for path, contents in original.items():
            path.write_bytes(contents)
        raise
    print(f"Prepared AiRC {version}. Review and commit Cargo.toml, both lockfiles, and site/index.html.")


def packages(version):
    return (f"AiRC-{version}-macos-aarch64.dmg", f"airc-{version}-macos-aarch64.zip")


def sha256(path):
    with path.open("rb") as file:
        return hashlib.file_digest(file, "sha256").hexdigest()


def local_assets(directory, version):
    names = (*packages(version), CHECKSUMS)
    assets = {name: sha256(directory / name) for name in names}
    expected = "".join(f"{assets[name]}  {name}\n" for name in names[:-1])
    require((directory / CHECKSUMS).read_text() == expected,
            f"{directory / CHECKSUMS} differs from the checksums of the staged packages.")
    return assets


def check_program(path, name, build_version):
    require(read("lipo", "-archs", path) == "arm64", f"{path} must contain only arm64.")
    require(read(path, "--version") == f"{name} {build_version}",
            f"{path} does not report {build_version}.")


def check_macos(directory, version, revision):
    dmg, cli_zip = (directory / name for name in packages(version))
    build_version = f"{version}+g{read('git', 'rev-parse', '--short=12', revision)}"
    run("hdiutil", "verify", dmg)
    with tempfile.TemporaryDirectory(prefix="airc-verify-") as temporary:
        mount = Path(temporary) / "image"
        mount.mkdir()
        run("hdiutil", "attach", "-readonly", "-nobrowse", "-mountpoint", mount, dmg, capture=True)
        try:
            app = mount / "AiRC.app"
            info = json.loads(read("plutil", "-convert", "json", "-o", "-", app / "Contents/Info.plist"))
            for key, expected in (
                ("CFBundleShortVersionString", version), ("CFBundleVersion", version),
                ("AiRCBuildVersion", build_version), ("LSMinimumSystemVersion", "11.0"),
            ):
                require(info.get(key) == expected, f"The image's {key} must be {expected}.")
            run("codesign", "--verify", "--all-architectures", "--deep", app)
            check_program(app / "Contents/MacOS/airc", "airc", build_version)
            check_program(app / "Contents/MacOS/airc-gui", "AiRC", build_version)
        finally:
            run("hdiutil", "detach", mount, capture=True)
        folder = cli_zip.stem
        with zipfile.ZipFile(cli_zip) as archive:
            require(sorted(archive.namelist()) == [f"{folder}/", f"{folder}/LICENSE", f"{folder}/airc"],
                    f"Unexpected entries in {cli_zip}.")
            require(archive.testzip() is None, f"CRC check failed for {cli_zip}.")
        run("ditto", "-x", "-k", cli_zip, temporary)
        cli = Path(temporary) / folder / "airc"
        run("codesign", "--verify", "--all-architectures", "--strict", cli)
        check_program(cli, "airc", build_version)


def check_checkout(version):
    revision = clean_checkout()
    require(workspace_version() == version, f"Prepare and commit workspace version {version} first.")
    site_at_version((ROOT / "site/index.html").read_text(), version, version)
    return revision


def require_apple_silicon():
    require(sys.platform == "darwin" and platform.machine() == "arm64",
            "Use an Apple silicon Mac with native tools to check the macOS packages.")


def build(args):
    revision = check_checkout(args.version)
    require_apple_silicon()
    output = args.output
    require(not output.exists(), f"{output} already exists. Choose a fresh --output directory.")
    lib = Path(read(ENV.get("RUSTC", "rustc"), "--print", "target-libdir", "--target", MACOS_TARGET))
    require(lib.is_dir(), f"Active rustc lacks {MACOS_TARGET}. See docs/release.md.")
    run("cargo", "fmt", "--all", "--", "--check")
    run("cargo", "metadata", "--locked", "--format-version", "1", "--manifest-path",
        ROOT / "fuzz/Cargo.toml", capture=True)
    run("cargo", "test", "--locked", "--workspace", "--all-features")
    run("cargo", "clippy", "--locked", "--workspace", "--all-targets", "--all-features", "--", "-D", "warnings")
    metadata = json.loads(read("cargo", "metadata", "--locked", "--no-deps", "--format-version", "1"))
    require(clean_checkout() == revision, "HEAD changed during release checks. Restart the build.")
    env = {**ENV, "CARGO_TARGET_DIR": metadata["target_directory"], "MACOSX_DEPLOYMENT_TARGET": "11.0"}
    run("cargo", "build", "--release", "--locked", "-p", "airc-gui", "-p", "airc-cli",
        "--target", MACOS_TARGET, env=env)
    require(clean_checkout() == revision, "HEAD changed during the release build. Restart the build.")
    output.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix=".airc-build-", dir=output.parent) as temporary:
        stage = Path(temporary)
        run("git", "archive", "--output", stage / "source.tar", revision)
        with tarfile.open(stage / "source.tar") as archive:
            archive.extractall(stage / "source", filter="data")
        source = stage / "source"
        signing = ("--sign",) if args.sign else ()
        run(source / "scripts/package-macos.sh", "--skip-build", *signing,
            cwd=source, env=env)
        ready = stage / "packages"
        ready.mkdir()
        for name in packages(args.version):
            shutil.copyfile(source / "target/macos" / name, ready / name)
        check_macos(ready, args.version, revision)
        (ready / CHECKSUMS).write_text("".join(
            f"{sha256(ready / name)}  {name}\n" for name in packages(args.version)))
        ready.rename(output)
    print(f"Built and verified AiRC {args.version} from {revision}\n{output}")


def git_refs(tag):
    lines = read("git", "ls-remote", f"{GITHUB}/{REPO}.git",
                 "refs/heads/master", f"refs/tags/{tag}", f"refs/tags/{tag}^{{}}")
    refs = {name: sha for sha, name in map(str.split, lines.splitlines())}
    tagged = refs.get(f"refs/tags/{tag}^{{}}", refs.get(f"refs/tags/{tag}"))
    return refs["refs/heads/master"], tagged


def contains(commit, ancestor):
    result = subprocess.run(["git", "merge-base", "--is-ancestor", ancestor, commit],
                            cwd=ROOT, stdin=subprocess.DEVNULL)
    return result.returncode == 0


def release_list():
    return json.loads(gh("release", "list", "--limit", "100",
                         "--json", "tagName,isDraft,isLatest,isPrerelease"))


def release_info(tag):
    return json.loads(gh("release", "view", tag, "--json", "tagName,isDraft,isPrerelease,assets,url"))


def missing_assets(release, assets, tag):
    require(release["tagName"] == tag and not release["isPrerelease"],
            f"The existing release is not the stable {tag} release.")
    missing = dict(assets)
    for item in release["assets"]:
        name = item["name"]
        require(name in missing and item["state"] == "uploaded"
                and item["digest"] == f"sha256:{missing[name]}",
                f"GitHub asset {name} differs from the staged release. Inspect {release['url']}.")
        del missing[name]
    require(release["isDraft"] or not missing,
            f"Published release {tag} is missing assets: {', '.join(missing)}.")
    return missing


def download(url, destination):
    run("curl", "-q", "--fail", "--silent", "--show-error", "--location",
        "--max-time", "90", "--retry", "3", "--retry-max-time", "180",
        "--output", destination, url)


def latest_is(tag):
    return gh("api", f"repos/{REPO}/releases/latest", "--jq", ".tag_name") == tag


def tap_definitions(version, revision, assets, temporary):
    source = temporary / "source.tar.gz"
    dmg = temporary / packages(version)[0]
    source_url = f"{GITHUB}/{REPO}/archive/refs/tags/v{version}.tar.gz"
    download(source_url, source)
    with tarfile.open(source) as archive:
        require(archive.pax_headers.get("comment") == revision,
                "GitHub's source archive does not identify the release commit.")
    download(f"{GITHUB}/{REPO}/releases/download/v{version}/{dmg.name}", dmg)
    require(sha256(dmg) == assets[dmg.name], "Public disk image checksum differs from the staged file.")
    return {
        "Formula/airc.rb": (rf'  url "{re.escape(GITHUB + "/" + REPO)}/archive/refs/tags/v({VERSION})\.tar\.gz"$',
                            sha256(source)),
        "Casks/airc.rb": (rf'  version "({VERSION})"$', assets[dmg.name]),
    }


def cask_for_apple_silicon(text):
    lines = text.splitlines()
    if CASK_URL in lines:
        require(CASK_ARCH in lines, "The Homebrew cask needs an arm64 requirement.")
        return text
    require(LEGACY_CASK_URL in lines, "The Homebrew cask uses an unexpected download URL.")
    text = replace_once(text, rf"^{re.escape(LEGACY_CASK_URL)}$", lambda _: CASK_URL,
                        "Homebrew cask download URL")
    if CASK_ARCH in lines:
        return text
    return replace_once(text, r"^  depends_on :macos$", f"{CASK_ARCH}\n  depends_on :macos",
                        "Homebrew cask macOS requirement")


def tap_update(name, current, version, version_pattern, checksum):
    match = re.search(version_pattern, current, re.MULTILINE)
    require(match is not None, f"Cannot read the current version of {name}.")
    old = match.group(1)
    require(version_number(old) <= version_number(version), f"{name} already serves newer version {old}.")
    changed = replace_once(current, version_pattern,
                           lambda line: line[0].replace(old, version, 1), name)
    changed = replace_once(changed, r'^(  sha256 ")[a-f0-9]{64}(")$',
                           rf"\g<1>{checksum}\2", f"{name} SHA-256")
    if name.startswith("Casks/"):
        changed = cask_for_apple_silicon(changed)
    require(old != version or changed == current,
            f"{name} already serves {version} with different download settings.")
    return changed


def homebrew(version, revision, assets, publish=False):
    print("Checking the public source archive and Homebrew disk image.", file=sys.stderr)
    with tempfile.TemporaryDirectory(prefix="airc-tap-") as directory:
        temporary = Path(directory)
        definitions = tap_definitions(version, revision, assets, temporary)
        tap = temporary / "tap"
        if publish:
            run(*GIT_AUTH, "clone", "--quiet", "--depth", "1", "--branch", "main",
                f"{GITHUB}/{TAP}.git", tap)
            for name, (pattern, sha) in definitions.items():
                path = tap / name
                current = path.read_text()
                updated = tap_update(name, current, version, pattern, sha)
                if current != updated:
                    path.write_text(updated)
            if read("git", "status", "--porcelain", cwd=tap):
                run("git", "diff", "--check", cwd=tap)
                run("brew", "style", *definitions, cwd=tap, env={**ENV, "HOMEBREW_NO_AUTO_UPDATE": "1"})
                run("git", "add", "--", *definitions, cwd=tap)
                run("git", "commit", "-m", f"Bump AiRC to {version}", cwd=tap)
                run(*GIT_AUTH, "push", "origin", "HEAD:refs/heads/main", cwd=tap)
        for name, (pattern, sha) in definitions.items():
            public = gh("api", f"repos/{TAP}/contents/{name}?ref=main",
                        "-H", "Accept: application/vnd.github.raw+json") + "\n"
            require(tap_update(name, public, version, pattern, sha) == public,
                    f"Public Homebrew {name} does not serve {version}.")
    print(f"Verified the Homebrew formula and cask for {version}.")


def pages_run(revision):
    runs = json.loads(gh("run", "list", "--workflow", "pages.yml", "--branch", "master",
                         "--commit", revision, "--limit", "1", "--json", "status,conclusion,url"))
    return runs[0] if runs else None


def pages_run_succeeded(run_info):
    if run_info is None or run_info["status"] != "completed":
        return False
    require(run_info["conclusion"] == "success",
            f"Pages deployment failed. Inspect and rerun {run_info['url']}.")
    return True


def check_pages_trigger(master, revision):
    if master == revision:
        workflow = pages_run(revision)
        require(workflow is not None,
                "The release commit is already on master and has no Pages run. "
                "Start the Pages workflow on master and retry publish.")
        pages_run_succeeded(workflow)
    else:
        require(read("git", "diff", "--name-only", master, revision, "--", "site/index.html"),
                "Push must change site/index.html to trigger Pages.")


def pages_assets(revision):
    paths = run("git", "ls-tree", "-rz", "--name-only", revision, "--", "site/", capture=True)
    expected = {}
    screenshots = set()
    for source in filter(None, paths.decode().split("\0")):
        route = source.removeprefix("site/")
        content = run("git", "show", f"{revision}:{source}", capture=True)
        expected["" if route == "index.html" else route] = content
        if route.endswith(".html"):
            screenshots.update(re.findall(r'<img src="(images/[^"/]+\.jpg)"', content.decode()))
    require("" in expected, f"Missing site/index.html at {revision}.")
    for route in sorted(screenshots):
        if route not in expected:
            expected[route] = run("git", "show", f"{revision}:docs/{route}", capture=True)
    return expected


# The CDN in front of PAGES adds agent-search tags and a script to each HTML page it serves.
CDN_INSERTION = re.compile(
    rb'<meta name="agent:[a-z]+" content="[^"<>]*">'
    rb'|<script type="module" async fetchpriority="low" '
    rb'src="https://hugosereno\.com/\.webmcp/bridge\.js"[^<>]*></script>')


def as_committed(asset, served):
    """The served bytes of a Pages asset without what the CDN adds to HTML."""
    if asset == "" or asset.endswith(".html"):
        return CDN_INSERTION.sub(b"", served)
    return served


def pending_pages_assets(expected, destination):
    pending = []
    for asset, content in expected.items():
        try:
            download(PAGES + asset, destination)
            matches = as_committed(asset, destination.read_bytes()) == content
        except subprocess.CalledProcessError:
            matches = False
        if not matches:
            pending.append(asset or "index.html")
    return pending


def pages(revision, wait_seconds):
    expected = pages_assets(revision)
    deadline = time.monotonic() + wait_seconds
    print(f"Checking the Pages workflow and public site for {revision}.", file=sys.stderr)
    with tempfile.TemporaryDirectory(prefix="airc-pages-") as directory:
        destination = Path(directory) / "asset"
        pending = ["deployment"]
        deployed = False
        while True:
            deployed = deployed or pages_run_succeeded(pages_run(revision))
            if deployed:
                pending = pending_pages_assets(expected, destination)
                if not pending:
                    print(f"Verified GitHub Pages at {PAGES}")
                    return
            require(time.monotonic() < deadline,
                    f"Pages still awaited {', '.join(pending)} for {revision} when the wait expired. "
                    "See docs/release.md.")
            time.sleep(min(5, max(0, deadline - time.monotonic())))


def verify_github_release(tag, assets):
    require(latest_is(tag), f"{tag} is not GitHub's latest release.")
    release = release_info(tag)
    require(not release["isDraft"], f"{tag} is still a draft.")
    missing_assets(release, assets, tag)
    print(f"Verified GitHub release {release['url']}")


def verify(args):
    tag = f"v{args.version}"
    _, revision = git_refs(tag)
    require(revision is not None, f"GitHub has no {tag} tag.")
    assets = local_assets(args.output, args.version)
    verify_github_release(tag, assets)
    homebrew(args.version, revision, assets)
    pages(revision, args.pages_wait)


def check_latest(releases, version):
    for release in releases:
        if release["isLatest"]:
            latest = release["tagName"].removeprefix("v")
            require(re.fullmatch(VERSION, latest) and version_number(latest) <= version_number(version),
                    f"Latest release {release['tagName']} conflicts with v{version}.")


def publish(args):
    require(args.yes or args.dry_run, "Pass --yes to publish or --dry-run to inspect the release first.")
    tag = f"v{args.version}"
    require(args.notes.is_file() and args.notes.read_text().strip(), "Supply a nonempty --notes file.")
    revision = check_checkout(args.version)
    assets = local_assets(args.output, args.version)
    master, tagged = git_refs(tag)
    releases = release_list()
    check_latest(releases, args.version)
    require(tagged in (None, revision), f"Remote {tag} already identifies {tagged}.")
    if tagged:
        require(contains(master, revision), "The release commit is not on remote master. Fetch origin and recheck.")
    else:
        require(contains(revision, master), "Remote master advanced. Fetch, integrate, and rebuild the release.")
        check_pages_trigger(master, revision)
        local_tag = read("git", "tag", "--list", tag)
        if local_tag:
            require(read("git", "cat-file", "-t", f"refs/tags/{tag}") == "tag"
                    and read("git", "rev-parse", f"{tag}^{{commit}}") == revision,
                    f"Local {tag} must be an annotated tag for {revision}.")
    known = any(entry["tagName"] == tag for entry in releases)
    info = release_info(tag) if known else None
    if info:
        missing_assets(info, assets, tag)
    require_apple_silicon()
    check_macos(args.output, args.version, revision)
    if args.dry_run:
        print(f"Verified {tag} at {revision}. Publish to {REPO}, {TAP}, and {PAGES} with --yes.")
        return

    require(clean_checkout() == revision, "HEAD changed during release verification.")
    require(git_refs(tag) == (master, tagged), "Remote refs changed during verification. Retry publish.")
    if not tagged:
        if not local_tag:
            run("git", "tag", "-a", tag, revision, "-m", f"AiRC {args.version}")
        run(*GIT_AUTH, "push", "--atomic", f"{GITHUB}/{REPO}.git",
            f"{revision}:refs/heads/master", f"refs/tags/{tag}")
    if info is None:
        print(gh("release", "create", tag, "--verify-tag", "--draft", "--title", f"AiRC {args.version}",
                 "--notes-file", args.notes))
        info = release_info(tag)
    missing = missing_assets(info, assets, tag)
    if missing:
        gh("release", "upload", tag, *(args.output / name for name in missing))
        info = release_info(tag)
    require(not missing_assets(info, assets, tag), f"Draft {tag} still has missing uploads. Retry publish.")
    if info["isDraft"]:
        check_latest(release_list(), args.version)
        print(gh("release", "edit", tag, "--draft=false", "--latest"))
    verify_github_release(tag, assets)
    homebrew(args.version, revision, assets, publish=True)
    pages(revision, args.pages_wait)


def cli():
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(dest="command")
    for name, action, help_text in (
        ("prepare", prepare, "Update the workspace version, locks, and site"),
        ("build", build, "Run release checks and build verified Apple silicon macOS packages"),
        ("publish", publish, "Publish the tag, GitHub release, Homebrew tap, and Pages"),
        ("verify", verify, "Check GitHub, Homebrew, and Pages against staged packages"),
    ):
        command = commands.add_parser(name, help=help_text, description=help_text)
        command.set_defaults(action=action)
        command.add_argument("version", help="Stable version in X.Y.Z form")
        if name != "prepare":
            command.add_argument("--output", type=Path, metavar="DIR",
                                 help="Package directory (default: target/releases/VERSION in the checkout)")
        if name == "build":
            command.add_argument("--sign", action="store_true",
                                 help="Use the macOS packager's Developer ID signing options")
        if name in ("publish", "verify"):
            command.add_argument("--pages-wait", type=int, default=180, metavar="SECONDS",
                                 help="Time to wait for GitHub Pages (default: 180)")
        if name == "publish":
            command.add_argument("--notes", type=Path, required=True, metavar="FILE",
                                 help="Reviewed Markdown release notes")
            mode = command.add_mutually_exclusive_group(required=True)
            mode.add_argument("--yes", action="store_true", help="Authorize publishing to the project repositories")
            mode.add_argument("--dry-run", action="store_true", help="Check release, refs and packages without public changes")
    args = parser.parse_args()
    if args.command is None:
        parser.print_help()
        return 0
    if not re.fullmatch(VERSION, args.version):
        parser.error("version must be a stable X.Y.Z number")
    if args.command != "prepare":
        args.output = (args.output or ROOT / "target/releases" / args.version).resolve()
    if getattr(args, "pages_wait", 0) < 0:
        parser.error("--pages-wait must be nonnegative")
    try:
        args.action(args)
    except (ReleaseError, subprocess.CalledProcessError, OSError, ValueError, KeyError,
            tarfile.TarError, zipfile.BadZipFile) as error:
        print(f"release {args.command}: {error}", file=sys.stderr)
        return 1
    except KeyboardInterrupt:
        print(f"release {args.command}: interrupted", file=sys.stderr)
        return 130
    return 0


if __name__ == "__main__":
    sys.exit(cli())
