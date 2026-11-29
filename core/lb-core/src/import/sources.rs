// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! The browsers we import from with our own readers: Chrome-family browsers and Arc
//! (docs/ux.md §13). Firefox and Safari are found by Chromium's own importer list.
//!
//! macOS has one install of each browser. Linux can have several, each with its own user data
//! folder: the distribution's package, a Flatpak, and for Chromium a Snap.

/// How a browser's data is read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SourceKind {
    /// Chromium's profile layout: `Local State` and one folder per profile.
    Chromium,
    /// Chromium's profile layout, plus Arc's sidebar file for spaces and tabs.
    Arc,
}

/// One browser and where it keeps its data.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Browser {
    /// Our id for it, stable across releases.
    pub id: &'static str,
    /// Its name, as the import dialog shows it.
    pub name: &'static str,
    pub kind: SourceKind,
    /// macOS: its bundle id, to tell whether it's the default browser.
    pub mac_bundle_id: &'static str,
    /// macOS: its user data folder, under `~/Library/Application Support`.
    pub mac_user_data: &'static str,
    /// macOS: the keychain item holding the key its cookies are encrypted with.
    pub mac_keychain_service: &'static str,
    pub mac_keychain_account: &'static str,
    /// Linux: where it can be installed. Empty for a browser Linux doesn't have.
    pub linux_installs: &'static [LinuxInstall],
    /// Linux: the `application` attribute of the Secret Service item holding the key its
    /// cookies are encrypted with (schema `chrome_libsecret_os_crypt_password_v2`).
    pub linux_secret_application: &'static str,
}

/// How a browser was installed on Linux.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinuxPackage {
    /// The distribution's or the vendor's own package.
    Native,
    Flatpak,
    Snap,
}

/// One Linux install of a browser.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LinuxInstall {
    pub package: LinuxPackage,
    /// Its user data folder, relative to the home folder.
    pub user_data: &'static str,
    /// The ids of its `.desktop` file, as `xdg-settings get default-web-browser` names them,
    /// the usual one first (distributions name Chromium's differently).
    pub desktop_ids: &'static [&'static str],
}

const fn native(user_data: &'static str, desktop_ids: &'static [&'static str]) -> LinuxInstall {
    LinuxInstall {
        package: LinuxPackage::Native,
        user_data,
        desktop_ids,
    }
}

const fn flatpak(user_data: &'static str, desktop_ids: &'static [&'static str]) -> LinuxInstall {
    LinuxInstall {
        package: LinuxPackage::Flatpak,
        user_data,
        desktop_ids,
    }
}

/// Arc's sidebar file (spaces, pinned and unpinned tabs, Favourites), under
/// `~/Library/Application Support`.
pub const ARC_SIDEBAR_FILE: &str = "Arc/StorableSidebar.json";

/// Every browser we read, by name.
pub const BROWSERS: &[Browser] = &[
    Browser {
        id: "arc",
        name: "Arc",
        kind: SourceKind::Arc,
        mac_bundle_id: "company.thebrowser.Browser",
        mac_user_data: "Arc/User Data",
        mac_keychain_service: "Arc Safe Storage",
        mac_keychain_account: "Arc",
        linux_installs: &[],
        linux_secret_application: "",
    },
    Browser {
        id: "brave",
        name: "Brave",
        kind: SourceKind::Chromium,
        mac_bundle_id: "com.brave.Browser",
        mac_user_data: "BraveSoftware/Brave-Browser",
        mac_keychain_service: "Brave Safe Storage",
        mac_keychain_account: "Brave",
        linux_installs: &[
            native(
                ".config/BraveSoftware/Brave-Browser",
                &["brave-browser.desktop"],
            ),
            flatpak(
                ".var/app/com.brave.Browser/config/BraveSoftware/Brave-Browser",
                &["com.brave.Browser.desktop"],
            ),
        ],
        linux_secret_application: "brave",
    },
    Browser {
        id: "chrome",
        name: "Chrome",
        kind: SourceKind::Chromium,
        mac_bundle_id: "com.google.Chrome",
        mac_user_data: "Google/Chrome",
        mac_keychain_service: "Chrome Safe Storage",
        mac_keychain_account: "Chrome",
        linux_installs: &[
            native(".config/google-chrome", &["google-chrome.desktop"]),
            flatpak(
                ".var/app/com.google.Chrome/config/google-chrome",
                &["com.google.Chrome.desktop"],
            ),
        ],
        linux_secret_application: "chrome",
    },
    Browser {
        id: "chromium",
        name: "Chromium",
        kind: SourceKind::Chromium,
        mac_bundle_id: "org.chromium.Chromium",
        mac_user_data: "Chromium",
        mac_keychain_service: "Chromium Safe Storage",
        mac_keychain_account: "Chromium",
        linux_installs: &[
            native(
                ".config/chromium",
                &["chromium-browser.desktop", "chromium.desktop"],
            ),
            flatpak(
                ".var/app/org.chromium.Chromium/config/chromium",
                &["org.chromium.Chromium.desktop"],
            ),
            LinuxInstall {
                package: LinuxPackage::Snap,
                user_data: "snap/chromium/common/chromium",
                desktop_ids: &["chromium_chromium.desktop"],
            },
        ],
        linux_secret_application: "chromium",
    },
    Browser {
        id: "edge",
        name: "Edge",
        kind: SourceKind::Chromium,
        mac_bundle_id: "com.microsoft.edgemac",
        mac_user_data: "Microsoft Edge",
        mac_keychain_service: "Microsoft Edge Safe Storage",
        mac_keychain_account: "Microsoft Edge",
        linux_installs: &[
            native(".config/microsoft-edge", &["microsoft-edge.desktop"]),
            // Flathub's Edge is Edge Beta.
            flatpak(
                ".var/app/com.microsoft.Edge/config/microsoft-edge-beta",
                &["com.microsoft.Edge.desktop"],
            ),
        ],
        linux_secret_application: "chromium",
    },
    Browser {
        id: "opera",
        name: "Opera",
        kind: SourceKind::Chromium,
        mac_bundle_id: "com.operasoftware.Opera",
        mac_user_data: "com.operasoftware.Opera",
        mac_keychain_service: "Opera Safe Storage",
        mac_keychain_account: "Opera",
        linux_installs: &[
            native(".config/opera", &["opera.desktop"]),
            flatpak(
                ".var/app/com.opera.Opera/config/opera",
                &["com.opera.Opera.desktop"],
            ),
        ],
        linux_secret_application: "chromium",
    },
    Browser {
        id: "vivaldi",
        name: "Vivaldi",
        kind: SourceKind::Chromium,
        mac_bundle_id: "com.vivaldi.Vivaldi",
        mac_user_data: "Vivaldi",
        mac_keychain_service: "Vivaldi Safe Storage",
        mac_keychain_account: "Vivaldi",
        linux_installs: &[
            native(".config/vivaldi", &["vivaldi-stable.desktop"]),
            flatpak(
                ".var/app/com.vivaldi.Vivaldi/config/vivaldi",
                &["com.vivaldi.Vivaldi.desktop"],
            ),
        ],
        linux_secret_application: "chrome",
    },
];

/// The browser with our id `id`.
pub fn browser(id: &str) -> Option<&'static Browser> {
    BROWSERS.iter().find(|b| b.id == id)
}

/// Firefox and Safari, which Chromium's own importers read: their macOS bundle ids, so they can
/// come first too when one of them is the default browser.
pub const FIREFOX_BUNDLE_ID: &str = "org.mozilla.firefox";
pub const SAFARI_BUNDLE_ID: &str = "com.apple.Safari";

/// Firefox's `.desktop` ids on Linux (its package, the ESR's, the Flatpak's and the Snap's), so it
/// can come first when it is the default browser.
pub const FIREFOX_LINUX_DESKTOP_IDS: &[&str] = &[
    "firefox.desktop",
    "firefox-esr.desktop",
    "org.mozilla.firefox.desktop",
    "firefox_firefox.desktop",
];

/// A Linux install found with data in it, as the import dialog lists it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinuxSource {
    /// Our id for it: the browser's, with "-flatpak" or "-snap" for those installs.
    pub id: String,
    /// The browser's name, with the package in brackets when another install of the same
    /// browser is listed too ("Chrome (Flatpak)").
    pub name: String,
    pub browser: &'static Browser,
    pub install: &'static LinuxInstall,
}

/// The installs whose user data folders are in `present` (folders relative to the home folder
/// that hold a `Local State`), by browser name, then the distribution's package, the Flatpak and
/// the Snap.
pub fn linux_sources(present: &[&str]) -> Vec<LinuxSource> {
    let mut found = Vec::new();
    for browser in BROWSERS {
        let installs: Vec<&'static LinuxInstall> = browser
            .linux_installs
            .iter()
            .filter(|i| present.contains(&i.user_data))
            .collect();
        for install in &installs {
            let (suffix, label) = match install.package {
                LinuxPackage::Native => ("", ""),
                LinuxPackage::Flatpak => ("-flatpak", " (Flatpak)"),
                LinuxPackage::Snap => ("-snap", " (Snap)"),
            };
            let name = if installs.len() > 1 {
                format!("{}{label}", browser.name)
            } else {
                browser.name.to_string()
            };
            found.push(LinuxSource {
                id: format!("{}{suffix}", browser.id),
                name,
                browser,
                install,
            });
        }
    }
    found
}

/// Every user data folder `linux_sources` looks for, relative to the home folder.
pub fn linux_user_data_folders() -> Vec<&'static str> {
    BROWSERS
        .iter()
        .flat_map(|b| b.linux_installs.iter().map(|i| i.user_data))
        .collect()
}

/// The `.desktop` id to compare with the default browser's for an app with `desktop_ids`: the
/// default's own when it is one of them (ignoring case), else its usual one.
pub fn linux_app_id<'a>(desktop_ids: &[&'a str], default: Option<&str>) -> &'a str {
    desktop_ids
        .iter()
        .find(|id| default.is_some_and(|d| id.eq_ignore_ascii_case(d)))
        .or(desktop_ids.first())
        .copied()
        .unwrap_or("")
}

/// The ids of `entries` (id, macOS bundle id or Linux `.desktop` id) with those of the default
/// browser first (they compare ignoring case), the rest in their given order.
pub fn default_first<'a>(
    entries: &[(&'a str, &str)],
    default_bundle_id: Option<&str>,
) -> Vec<&'a str> {
    let is_default = |bundle: &str| {
        default_bundle_id.is_some_and(|d| !bundle.is_empty() && bundle.eq_ignore_ascii_case(d))
    };
    let mut ordered: Vec<&str> = entries
        .iter()
        .filter(|(_, bundle)| is_default(bundle))
        .map(|(id, _)| *id)
        .collect();
    ordered.extend(
        entries
            .iter()
            .filter(|(_, bundle)| !is_default(bundle))
            .map(|(id, _)| *id),
    );
    ordered
}

/// Where a browser whose Secret Service `application` is `secret_application` keeps its cookie
/// key in KWallet, which Chromium uses on KDE instead of the Secret Service: the entry
/// "<Name> Safe Storage" in the folder "<Name> Keys", the name being the application's with a
/// capital ("chrome": "Chrome Keys", "Chrome Safe Storage"). Browsers built on Chromium keep its
/// names on Linux, as they keep its `application`.
pub fn kwallet_folder(secret_application: &str) -> String {
    format!("{} Keys", kwallet_name(secret_application))
}

/// The entry in [`kwallet_folder`].
pub fn kwallet_entry(secret_application: &str) -> String {
    format!("{} Safe Storage", kwallet_name(secret_application))
}

fn kwallet_name(secret_application: &str) -> String {
    let mut chars = secret_application.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kwallet_names_follow_the_secret_services_application() {
        assert_eq!(kwallet_folder("chrome"), "Chrome Keys");
        assert_eq!(kwallet_entry("chrome"), "Chrome Safe Storage");
        assert_eq!(kwallet_folder("chromium"), "Chromium Keys");
        assert_eq!(kwallet_entry("brave"), "Brave Safe Storage");
        assert_eq!(kwallet_folder(""), " Keys");
        for b in BROWSERS.iter().filter(|b| !b.linux_installs.is_empty()) {
            assert!(
                [
                    "Chrome Safe Storage",
                    "Chromium Safe Storage",
                    "Brave Safe Storage"
                ]
                .contains(&kwallet_entry(b.linux_secret_application).as_str()),
                "{}",
                b.id
            );
        }
    }

    #[test]
    fn browsers_are_listed_by_name_with_unique_ids() {
        let names: Vec<&str> = BROWSERS.iter().map(|b| b.name).collect();
        let mut sorted = names.clone();
        sorted.sort();
        assert_eq!(names, sorted);
        for b in BROWSERS {
            assert_eq!(browser(b.id), Some(b));
            assert!(
                b.mac_keychain_service.ends_with(" Safe Storage"),
                "{}",
                b.id
            );
        }
        assert_eq!(browser("netscape"), None);
    }

    #[test]
    fn every_linux_browser_has_installs_with_their_own_folders_and_a_keyring_item() {
        let mut folders = linux_user_data_folders();
        let count = folders.len();
        folders.sort();
        folders.dedup();
        assert_eq!(folders.len(), count, "two installs share a folder");
        for b in BROWSERS {
            if b.kind == SourceKind::Arc {
                assert!(b.linux_installs.is_empty(), "Arc has no Linux version");
                continue;
            }
            assert!(!b.linux_installs.is_empty(), "{}", b.id);
            assert!(
                ["chrome", "chromium", "brave"].contains(&b.linux_secret_application),
                "{}",
                b.id
            );
            assert_eq!(
                b.linux_installs[0].package,
                LinuxPackage::Native,
                "{}",
                b.id
            );
            for i in b.linux_installs {
                assert!(!i.user_data.starts_with('/'), "{}: relative to home", b.id);
                assert!(!i.desktop_ids.is_empty(), "{}", b.id);
                assert!(
                    i.desktop_ids.iter().all(|d| d.ends_with(".desktop")),
                    "{}",
                    b.id
                );
                if i.package == LinuxPackage::Flatpak {
                    assert!(i.user_data.starts_with(".var/app/"), "{}", b.id);
                }
            }
        }
    }

    #[test]
    fn linux_lists_each_install_with_data_and_names_the_package_only_when_needed() {
        let found = linux_sources(&[
            ".config/google-chrome",
            ".var/app/com.google.Chrome/config/google-chrome",
            "snap/chromium/common/chromium",
            ".config/vivaldi",
            ".config/nothing-here",
        ]);
        let listed: Vec<(&str, &str)> = found
            .iter()
            .map(|s| (s.id.as_str(), s.name.as_str()))
            .collect();
        assert_eq!(
            listed,
            [
                ("chrome", "Chrome"),
                ("chrome-flatpak", "Chrome (Flatpak)"),
                ("chromium-snap", "Chromium"),
                ("vivaldi", "Vivaldi"),
            ]
        );
        assert_eq!(found[1].install.package, LinuxPackage::Flatpak);
        assert_eq!(found[2].browser.id, "chromium");
        assert!(linux_sources(&[]).is_empty());
    }

    #[test]
    fn linux_lists_all_three_chromium_installs_by_package() {
        let names: Vec<String> = linux_sources(&[
            "snap/chromium/common/chromium",
            ".config/chromium",
            ".var/app/org.chromium.Chromium/config/chromium",
        ])
        .into_iter()
        .map(|s| s.name)
        .collect();
        assert_eq!(names, ["Chromium", "Chromium (Flatpak)", "Chromium (Snap)"]);
    }

    #[test]
    fn the_linux_app_id_is_the_defaults_when_it_is_one_of_them() {
        let ids = ["chromium-browser.desktop", "chromium.desktop"];
        assert_eq!(
            linux_app_id(&ids, Some("Chromium.desktop")),
            "chromium.desktop"
        );
        assert_eq!(
            linux_app_id(&ids, Some("firefox.desktop")),
            "chromium-browser.desktop"
        );
        assert_eq!(linux_app_id(&ids, None), "chromium-browser.desktop");
        assert_eq!(linux_app_id(&[], Some("chromium.desktop")), "");
        assert_eq!(
            linux_app_id(
                FIREFOX_LINUX_DESKTOP_IDS,
                Some("org.mozilla.firefox.desktop")
            ),
            "org.mozilla.firefox.desktop"
        );
    }

    #[test]
    fn a_linux_default_browser_comes_first() {
        let entries = [
            ("chrome", "google-chrome.desktop"),
            ("vivaldi", "vivaldi-stable.desktop"),
            ("firefox:0", "firefox.desktop"),
        ];
        assert_eq!(
            default_first(&entries, Some("vivaldi-stable.desktop")),
            ["vivaldi", "chrome", "firefox:0"]
        );
    }

    #[test]
    fn only_arc_has_a_sidebar() {
        let arcs: Vec<&str> = BROWSERS
            .iter()
            .filter(|b| b.kind == SourceKind::Arc)
            .map(|b| b.id)
            .collect();
        assert_eq!(arcs, ["arc"]);
        assert!(ARC_SIDEBAR_FILE.starts_with("Arc/"));
    }

    #[test]
    fn firefox_or_safari_as_default_come_first_too() {
        let entries = [
            ("arc", "company.thebrowser.Browser"),
            ("firefox:default", FIREFOX_BUNDLE_ID),
            ("safari", SAFARI_BUNDLE_ID),
            ("file", ""),
        ];
        assert_eq!(
            default_first(&entries, Some("COM.APPLE.SAFARI")),
            ["safari", "arc", "firefox:default", "file"]
        );
        assert_eq!(
            default_first(&entries, Some("org.mozilla.firefox")),
            ["firefox:default", "arc", "safari", "file"]
        );
        assert_eq!(
            default_first(&entries, Some("")),
            ["arc", "firefox:default", "safari", "file"]
        );
        assert_eq!(
            default_first(&entries, None),
            ["arc", "firefox:default", "safari", "file"]
        );
    }
}
