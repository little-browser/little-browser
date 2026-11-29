// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Finding another browser's icon on Linux, for the import dialog: its `.desktop` file names an
//! icon, which the icon theme keeps as image files (the freedesktop.org Desktop Entry and Icon
//! Theme specifications). Only PNGs: the dialog decodes nothing else.

/// The folders `.desktop` files and icons are under, most specific first: `$XDG_DATA_HOME`
/// (default `~/.local/share`), then `$XDG_DATA_DIRS` (default `/usr/local/share:/usr/share`), then
/// the folders Flatpak and Snap export their apps' files to, which desktops add to
/// `XDG_DATA_DIRS` but a browser started some other way may not have.
pub fn data_dirs(home: &str, xdg_data_home: &str, xdg_data_dirs: &str) -> Vec<String> {
    let home = home.trim_end_matches('/');
    let mut dirs = Vec::new();
    let mut add = |dir: String| {
        let dir = dir.trim_end_matches('/').to_string();
        if dir.starts_with('/') && !dirs.contains(&dir) {
            dirs.push(dir);
        }
    };
    if xdg_data_home.is_empty() {
        add(format!("{home}/.local/share"));
    } else {
        add(xdg_data_home.to_string());
    }
    let system = if xdg_data_dirs.is_empty() {
        "/usr/local/share:/usr/share"
    } else {
        xdg_data_dirs
    };
    for dir in system.split(':').filter(|d| !d.is_empty()) {
        add(dir.to_string());
    }
    add(format!("{home}/.local/share/flatpak/exports/share"));
    add("/var/lib/flatpak/exports/share".to_string());
    add("/var/lib/snapd/desktop".to_string());
    dirs
}

/// Where a `.desktop` file with `desktop_id` can be, in `data_dirs`' order.
pub fn desktop_files(desktop_id: &str, data_dirs: &[String]) -> Vec<String> {
    if desktop_id.is_empty() || desktop_id.contains('/') {
        return Vec::new();
    }
    data_dirs
        .iter()
        .map(|dir| format!("{dir}/applications/{desktop_id}"))
        .collect()
}

/// The `Icon` key of a `.desktop` file's `[Desktop Entry]` group (not of its actions' groups,
/// nor a translated `Icon[de]`), or None.
pub fn desktop_entry_icon(text: &str) -> Option<&str> {
    let mut in_entry = false;
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            in_entry = line == "[Desktop Entry]";
            continue;
        }
        if !in_entry {
            continue;
        }
        if let Some((key, value)) = line.split_once('=') {
            if key.trim() == "Icon" {
                let value = value.trim();
                return (!value.is_empty()).then_some(value);
            }
        }
    }
    None
}

/// The sizes looked for in the hicolor theme, largest first: the dialog shows icons at 32 px,
/// twice that on a high-density screen.
const SIZES: &[u32] = &[256, 128, 96, 64, 48, 32];

/// The files that can hold `icon` (an icon name, or an absolute path) as a PNG, in the order to
/// try them: an absolute path as it is; a name in the hicolor theme of each data folder, the
/// largest size first, then in `/usr/share/pixmaps`.
pub fn icon_files(icon: &str, data_dirs: &[String]) -> Vec<String> {
    if icon.starts_with('/') {
        return if icon.ends_with(".png") {
            vec![icon.to_string()]
        } else {
            Vec::new()
        };
    }
    // A name names no folder or file type ("Icon=chrome", not "Icon=chrome.png"), though some
    // packages write one anyway.
    let name = icon.strip_suffix(".png").unwrap_or(icon);
    if name.is_empty() || name.contains('/') {
        return Vec::new();
    }
    let mut files = Vec::new();
    for size in SIZES {
        for dir in data_dirs {
            files.push(format!("{dir}/icons/hicolor/{size}x{size}/apps/{name}.png"));
        }
    }
    files.push(format!("/usr/share/pixmaps/{name}.png"));
    files
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn data_dirs_follow_xdg_and_add_flatpak_and_snap() {
        assert_eq!(
            data_dirs("/home/ana", "", ""),
            [
                "/home/ana/.local/share",
                "/usr/local/share",
                "/usr/share",
                "/home/ana/.local/share/flatpak/exports/share",
                "/var/lib/flatpak/exports/share",
                "/var/lib/snapd/desktop",
            ]
        );
        assert_eq!(
            data_dirs(
                "/home/ana/",
                "/data/ana/",
                "/usr/share:/var/lib/flatpak/exports/share::relative/dir"
            ),
            [
                "/data/ana",
                "/usr/share",
                "/var/lib/flatpak/exports/share",
                "/home/ana/.local/share/flatpak/exports/share",
                "/var/lib/snapd/desktop",
            ]
        );
    }

    #[test]
    fn desktop_files_are_under_each_data_dirs_applications() {
        let dirs = vec![
            "/home/ana/.local/share".to_string(),
            "/usr/share".to_string(),
        ];
        assert_eq!(
            desktop_files("google-chrome.desktop", &dirs),
            [
                "/home/ana/.local/share/applications/google-chrome.desktop",
                "/usr/share/applications/google-chrome.desktop",
            ]
        );
        assert!(desktop_files("../../etc/passwd", &dirs).is_empty());
        assert!(desktop_files("", &dirs).is_empty());
    }

    #[test]
    fn the_icon_is_the_desktop_entrys_own() {
        let text = "# A comment\n\
                    [Desktop Entry]\n\
                    Name=Google Chrome\n\
                    Icon[de]=chrome-de\n\
                    Icon = google-chrome \n\
                    \n\
                    [Desktop Action new-window]\n\
                    Icon=other\n";
        assert_eq!(desktop_entry_icon(text), Some("google-chrome"));
        assert_eq!(
            desktop_entry_icon("[Desktop Action x]\nIcon=a\n[Desktop Entry]\nName=B\n"),
            None
        );
        assert_eq!(desktop_entry_icon("[Desktop Entry]\nIcon=\n"), None);
        assert_eq!(desktop_entry_icon("Icon=before-any-group\n"), None);
        assert_eq!(desktop_entry_icon(""), None);
    }

    #[test]
    fn a_name_is_looked_up_in_hicolor_largest_first_then_pixmaps() {
        let dirs = vec!["/a".to_string(), "/b".to_string()];
        let files = icon_files("vivaldi", &dirs);
        assert_eq!(files.len(), SIZES.len() * 2 + 1);
        assert_eq!(files[0], "/a/icons/hicolor/256x256/apps/vivaldi.png");
        assert_eq!(files[1], "/b/icons/hicolor/256x256/apps/vivaldi.png");
        assert_eq!(files[2], "/a/icons/hicolor/128x128/apps/vivaldi.png");
        assert_eq!(files.last().unwrap(), "/usr/share/pixmaps/vivaldi.png");
        assert_eq!(
            icon_files("opera.png", &dirs)[0],
            files[0].replace("vivaldi", "opera")
        );
    }

    #[test]
    fn a_path_is_taken_as_it_is_when_it_is_a_png() {
        let dirs = vec!["/a".to_string()];
        assert_eq!(
            icon_files("/snap/chromium/123/chromium.png", &dirs),
            ["/snap/chromium/123/chromium.png"]
        );
        assert!(icon_files("/opt/edge/icon.svg", &dirs).is_empty());
        assert!(icon_files("../icon", &dirs).is_empty());
        assert!(icon_files("", &dirs).is_empty());
    }
}
