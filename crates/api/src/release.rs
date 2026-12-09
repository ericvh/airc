//! Releases of AiRC: the order of versions and the tags releases are
//! published under.
//!
//! A version is a Semantic Versioning 2.0 version, such as `0.2.0` or
//! `0.1.0+g0123456789ab.dirty`. Build metadata does not count in the order.

use std::cmp::Ordering;
use std::time::Duration;

/// The release list of the project on GitHub.
pub const RELEASES: &str = "https://github.com/hugoferreira/airc/releases";

/// Longest run of `airc --version` when a program file is checked: by the
/// daemon's program check and by the desktop client before it installs its
/// bundled command.
pub const VERSION_LIMIT: Duration = Duration::from_secs(10);

/// The version in what `airc --version` printed on standard output,
/// `airc VERSION`. `None` when it names no version.
#[must_use]
pub fn reported_version(stdout: &str) -> Option<&str> {
    let version = stdout.trim().strip_prefix("airc ")?.trim();
    semver::Version::parse(version).ok()?;
    Some(version)
}

/// The order of two versions by Semantic Versioning precedence. `None`
/// when either is not a version.
#[must_use]
pub fn compare(a: &str, b: &str) -> Option<Ordering> {
    let a = semver::Version::parse(a).ok()?;
    let b = semver::Version::parse(b).ok()?;
    Some(a.cmp_precedence(&b))
}

/// The version a release tag names: the tag without a leading `v`. `None`
/// when the rest is not a version.
#[must_use]
pub fn tag_version(tag: &str) -> Option<String> {
    let version = tag.strip_prefix('v').unwrap_or(tag);
    semver::Version::parse(version).ok()?;
    Some(version.to_owned())
}

/// The tag at the end of a release page address, such as the `Location`
/// that `RELEASES/latest` redirects to:
/// `https://github.com/OWNER/NAME/releases/tag/v0.2.0` gives `v0.2.0`.
/// `None` when the address is not a release page or the tag does not name
/// a version.
#[must_use]
pub fn location_tag(location: &str) -> Option<String> {
    let location = location.trim();
    let path = location
        .split(['?', '#'])
        .next()
        .unwrap_or_default()
        .trim_end_matches('/');
    let (_, tag) = path.rsplit_once("/releases/tag/")?;
    if tag.is_empty() || tag.contains('/') {
        return None;
    }
    tag_version(tag)?;
    Some(tag.to_owned())
}

/// The release page of `tag` in [`RELEASES`].
#[must_use]
pub fn page(tag: &str) -> String {
    format!("{RELEASES}/tag/{tag}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_compare_by_precedence() {
        assert_eq!(compare("0.2.0", "0.1.9"), Some(Ordering::Greater));
        assert_eq!(
            compare("0.1.0", "0.1.0+g0123456789ab"),
            Some(Ordering::Equal)
        );
        assert_eq!(
            compare("0.1.0+g0123456789ab.dirty", "0.1.0+gfedcba987654"),
            Some(Ordering::Equal)
        );
        assert_eq!(compare("1.0.0-rc.1", "1.0.0"), Some(Ordering::Less));
        assert_eq!(compare("1.0.0-rc.2", "1.0.0-rc.10"), Some(Ordering::Less));
        assert_eq!(compare("0.10.0", "0.9.0"), Some(Ordering::Greater));
        assert_eq!(compare("airc", "0.1.0"), None);
        assert_eq!(compare("0.1", "0.1.0"), None);
    }

    #[test]
    fn version_output_names_a_version() {
        assert_eq!(reported_version("airc 0.2.0+g0123\n"), Some("0.2.0+g0123"));
        assert_eq!(
            reported_version("  airc  1.0.0-rc.1 \n"),
            Some("1.0.0-rc.1")
        );
        assert_eq!(reported_version("airc\n"), None);
        assert_eq!(reported_version("airc \n"), None);
        assert_eq!(reported_version("other 0.3.0\n"), None);
        assert_eq!(reported_version("airc next\n"), None);
    }

    #[test]
    fn tags_name_versions() {
        assert_eq!(tag_version("v0.2.0").as_deref(), Some("0.2.0"));
        assert_eq!(tag_version("0.2.0").as_deref(), Some("0.2.0"));
        assert_eq!(tag_version("v1.0.0-rc.1").as_deref(), Some("1.0.0-rc.1"));
        assert_eq!(tag_version("nightly"), None);
        assert_eq!(tag_version("vv0.2.0"), None);
        assert_eq!(tag_version(""), None);
    }

    #[test]
    fn the_tag_is_read_from_the_location() {
        let base = "https://github.com/hugoferreira/airc/releases";
        assert_eq!(
            location_tag(&format!("{base}/tag/v0.2.0")).as_deref(),
            Some("v0.2.0")
        );
        assert_eq!(
            location_tag(&format!(" {base}/tag/v0.2.0/?x=1#notes\r")).as_deref(),
            Some("v0.2.0")
        );
        assert_eq!(location_tag(&format!("{base}/tag/latest-build")), None);
        // Without a published release, GitHub redirects to the list.
        assert_eq!(location_tag(base), None);
        assert_eq!(location_tag(&format!("{base}/tag/")), None);
        assert_eq!(location_tag(&format!("{base}/tag/v0.2.0/assets")), None);
        assert_eq!(location_tag(""), None);
        assert_eq!(page("v0.2.0"), format!("{base}/tag/v0.2.0"));
    }
}
