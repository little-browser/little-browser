// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! The releases Little Browser published, as its `releases.json` lists them: checks are counted
//! by the release a client names only when it is one of them, so the counts stay as few as the
//! releases, whatever clients send.

use crate::service::Client;
use std::collections::BTreeSet;

/// The platforms a device record names.
const PLATFORMS: [&str; 5] = ["android", "ios", "linux", "macos", "windows"];

/// The platform and version pairs published.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Releases {
    published: BTreeSet<(String, String)>,
}

impl Releases {
    /// From `releases.json`: `{"releases": [{"version": "159.0.8154.112-1", "files":
    /// [{"platform": "macos", …}, …]}, …]}`. `None` when it isn't that. An entry or a file that
    /// names no version or platform publishes nothing; the others still count.
    pub fn from_json(bytes: &[u8]) -> Option<Self> {
        let value: serde_json::Value = serde_json::from_slice(bytes).ok()?;
        let mut published = BTreeSet::new();
        for release in value.get("releases")?.as_array()? {
            let Some(version) = release.get("version").and_then(|v| v.as_str()) else {
                continue;
            };
            let files = release.get("files").and_then(|f| f.as_array());
            for file in files.into_iter().flatten() {
                if let Some(platform) = file.get("platform").and_then(|p| p.as_str()) {
                    published.insert((platform.to_string(), version.to_string()));
                }
            }
        }
        Some(Releases { published })
    }

    /// The platform and version a check is counted under: those the client names when they are
    /// a published release; `dev` for a known platform's build that isn't a release (it names
    /// the Chromium version alone, four numbers); `other` for any other version of a known
    /// platform, and for both otherwise; `legacy` for both without a header.
    pub fn counted_as(&self, client: &Client) -> (String, String) {
        let (platform, version) = match client {
            Client::Legacy => return ("legacy".into(), "legacy".into()),
            Client::Other => return ("other".into(), "other".into()),
            Client::Named { platform, version } => (platform, version),
        };
        if !PLATFORMS.contains(&platform.as_str()) {
            return ("other".into(), "other".into());
        }
        let key = (platform.clone(), version.clone());
        let version = if self.published.contains(&key) {
            version.clone()
        } else if chromium_shaped(version) {
            "dev".into()
        } else {
            "other".into()
        };
        (platform.clone(), version)
    }
}

/// `159.0.8154.112`: four numbers, as a build that isn't a release names itself.
fn chromium_shaped(version: &str) -> bool {
    let parts: Vec<&str> = version.split('.').collect();
    parts.len() == 4
        && parts
            .iter()
            .all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn named(platform: &str, version: &str) -> Client {
        Client::Named {
            platform: platform.into(),
            version: version.into(),
        }
    }

    fn pair(platform: &str, version: &str) -> (String, String) {
        (platform.into(), version.into())
    }

    const JSON: &str = r#"{"releases": [
        {"version": "159.0.8154.112-1", "files": [{"platform": "macos"}, {"platform": "android"}]},
        {"version": "158.0.8127.107-3", "files": [{"platform": "macos"}]}
    ]}"#;

    #[test]
    fn a_published_release_counts_as_itself_and_nothing_else_does() {
        let releases = Releases::from_json(JSON.as_bytes()).unwrap();
        for (platform, version) in [
            ("macos", "159.0.8154.112-1"),
            ("android", "159.0.8154.112-1"),
            ("macos", "158.0.8127.107-3"),
        ] {
            assert_eq!(
                releases.counted_as(&named(platform, version)),
                pair(platform, version)
            );
        }
        // Not published for that platform, or made up: other.
        for (platform, version) in [
            ("android", "158.0.8127.107-3"),
            ("macos", "159.0.8154.112-2"),
            ("macos", "1.0.0.1-1"),
            ("macos", "159.0.8154"),
        ] {
            assert_eq!(
                releases.counted_as(&named(platform, version)),
                pair(platform, "other"),
                "{platform}/{version}"
            );
        }
        // A build that isn't a release names the Chromium version alone.
        assert_eq!(
            releases.counted_as(&named("macos", "159.0.8154.58")),
            pair("macos", "dev")
        );
        assert_eq!(
            releases.counted_as(&named("beos", "159.0.8154.112-1")),
            pair("other", "other")
        );
        assert_eq!(releases.counted_as(&Client::Other), pair("other", "other"));
        assert_eq!(
            releases.counted_as(&Client::Legacy),
            pair("legacy", "legacy")
        );
    }

    #[test]
    fn without_the_list_no_version_counts_as_itself() {
        let none = Releases::default();
        assert_eq!(
            none.counted_as(&named("macos", "159.0.8154.112-1")),
            pair("macos", "other")
        );
    }

    #[test]
    fn a_list_not_shaped_like_releases_json_is_refused() {
        for json in ["", "[]", "{}", r#"{"releases": {}}"#] {
            assert_eq!(Releases::from_json(json.as_bytes()), None, "{json}");
        }
        assert_eq!(
            Releases::from_json(br#"{"releases": []}"#),
            Some(Releases::default())
        );
    }

    #[test]
    fn an_entry_that_names_no_release_leaves_the_others() {
        let releases = Releases::from_json(
            br#"{"releases": [{"files": [{"platform": "macos"}]}, {"version": "2.0.0.0-1"},
                {"version": "1.0.0.0-1", "files": [{}, {"platform": "macos"}]}]}"#,
        )
        .unwrap();
        let one = pair("macos", "1.0.0.0-1");
        assert_eq!(releases.published, BTreeSet::from([one]));
    }
}
