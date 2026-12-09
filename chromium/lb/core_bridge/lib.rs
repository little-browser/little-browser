// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! The C++ binding of lb-core (`core/lb-core`, docs/design.md §4.4): plain structs and
//! functions over a `cxx` bridge, in `namespace lb::core`. C++ includes
//! `lb/core_bridge/lib.rs.h`. The rules live in lb-core and are tested there; this crate only
//! converts types. Chromium builds without C++ exceptions, so nothing here returns `Result`:
//! a failure is a non-empty `error` string. An absent optional value is an empty string.

mod rules;
mod sync;
mod tabs;

use lb_core::import::{
    addresses, arc, bookmarks, cookies, extensions, history, linux_apps, plan, profiles, safari,
    search, sources, tabs as open_tabs, ImportedTab,
};

#[cxx::bridge(namespace = "lb::core")]
mod ffi {
    /// A browser we import from with our own readers (lb_core::import::sources::Browser).
    struct BrowserSource {
        id: String,
        name: String,
        is_arc: bool,
        mac_bundle_id: String,
        mac_user_data: String,
        mac_keychain_service: String,
        mac_keychain_account: String,
    }

    /// A Linux install of a browser found with data in it (lb_core::import::sources::LinuxSource).
    struct LinuxBrowserSource {
        /// Ours for the install ("chrome", "chrome-flatpak").
        id: String,
        /// As the dialog lists it ("Chrome (Flatpak)").
        name: String,
        /// The browser's (BrowserSource::id).
        browser_id: String,
        /// Its user data folder, relative to the home folder.
        user_data: String,
        /// The Secret Service item's `application` attribute.
        secret_application: String,
        /// Its `.desktop` ids, the usual one first.
        desktop_ids: Vec<String>,
    }

    /// A document that asks for its hiding rules, or one that embeds it
    /// (lb_core::element_hiding::Frame): its host and the public suffix it ends in (empty for
    /// none).
    struct HidingFrame {
        host: String,
        public_suffix: String,
    }

    /// What a page gets when its document starts (lb_core::element_hiding::PageStyle).
    struct PageStyle {
        css: String,
        /// Whether generic rules apply: the page sends its class and id names.
        generic: bool,
    }

    /// A profile of the source browser; `dir` empty means the user data folder itself.
    struct SourceProfile {
        dir: String,
        name: String,
    }

    struct ProfilesResult {
        profiles: Vec<SourceProfile>,
        error: String,
    }

    /// A bookmark in a flat pre-order list (lb_core::import::bookmarks::FlatBookmark).
    /// `place`: 0 bookmarks bar, 1 other, 2 mobile. `is_folder` folders have no `url`.
    struct FlatBookmark {
        place: u8,
        depth: usize,
        is_folder: bool,
        title: String,
        url: String,
    }

    struct BookmarksResult {
        bookmarks: Vec<FlatBookmark>,
        error: String,
    }

    /// A bookmarks HTML file (lb_core::import::bookmarks_html): its bookmarks, and its keyword
    /// searches as search shortcuts.
    struct BookmarksFileResult {
        bookmarks: Vec<FlatBookmark>,
        search_shortcuts: Vec<SearchShortcut>,
        error: String,
    }

    struct HistoryRow {
        url: String,
        title: String,
        visit_count: i64,
        typed_count: i64,
        last_visit_time: i64,
        hidden: bool,
    }

    struct HistoryPage {
        url: String,
        title: String,
        visit_count: i64,
        typed_count: i64,
        last_visit_unix_micros: i64,
    }

    struct KeywordRow {
        short_name: String,
        keyword: String,
        url: String,
        safe_for_autoreplace: i64,
        prepopulate_id: i64,
        created_by_policy: i64,
        is_active: i64,
        starter_pack_id: i64,
    }

    struct SearchShortcut {
        name: String,
        keyword: String,
        url: String,
    }

    struct AddressFieldRow {
        guid: String,
        field_type: i64,
        value: String,
    }

    struct AddressField {
        field_type: i64,
        value: String,
    }

    struct Address {
        fields: Vec<AddressField>,
    }

    struct StoreExtension {
        id: String,
        name: String,
        name_message: String,
        default_locale: String,
        path: String,
        enabled: bool,
    }

    struct ExtensionsResult {
        store: Vec<StoreExtension>,
        not_from_store: Vec<String>,
        error: String,
    }

    struct CookieRow {
        host_key: String,
        name: String,
        value: String,
        path: String,
        creation_utc: i64,
        expires_utc: i64,
        last_access_utc: i64,
        is_secure: bool,
        is_httponly: bool,
        has_expires: bool,
        is_persistent: bool,
        samesite: i64,
        priority: i64,
        top_frame_site_key: String,
        source_scheme: i64,
        source_port: i64,
    }

    struct Cookie {
        host_key: String,
        name: String,
        value: String,
        path: String,
        creation_unix_micros: i64,
        expires_unix_micros: i64,
        last_access_unix_micros: i64,
        is_secure: bool,
        is_httponly: bool,
        is_persistent: bool,
        samesite: i64,
        priority: i64,
        source_scheme: i64,
        source_port: i64,
    }

    struct Tab {
        url: String,
        title: String,
    }

    /// A pinned Arc tab. `folder` numbers its space's top-level pinned folders (it becomes a
    /// pinned group), -1 when it is in none; a folder's tabs are neighbours.
    struct ArcPinnedTab {
        url: String,
        title: String,
        folder: i32,
        folder_name: String,
    }

    /// An Arc space, Favourites already at the top of its profile's first space. `id` is Arc's
    /// (lb_core::import::arc::ArcSpace::id); `profile_dir` empty is Arc's default profile; `hue`
    /// is -1 when it has none.
    struct ArcSpace {
        id: String,
        name: String,
        emoji: String,
        hue: i32,
        profile_dir: String,
        pinned: Vec<ArcPinnedTab>,
        unpinned: Vec<Tab>,
    }

    struct ArcResult {
        spaces: Vec<ArcSpace>,
        error: String,
    }

    /// An open tab of a Chrome-family browser (lb_core::import::tabs::OpenTab). `group` is
    /// empty when it has none.
    struct OpenTab {
        window: usize,
        url: String,
        title: String,
        pinned: bool,
        group: String,
        group_title: String,
        group_color: i32,
    }

    struct SafariHistoryResult {
        pages: Vec<HistoryPage>,
        error: String,
    }

    struct ExistingSpace {
        name: String,
        profile: String,
        is_empty: bool,
    }

    struct SpaceToPlace {
        name: String,
        profile: String,
    }

    /// Fill the existing space at `fill_index`, or (when it is -1) make one called `new_name`.
    struct SpaceTarget {
        fill_index: i64,
        new_name: String,
    }

    struct ExistingProfile {
        id: String,
        name: String,
    }

    /// A source browser's profile (`dir` empty: its default profile) and the name the browser
    /// shows for it.
    struct ProfileName {
        dir: String,
        name: String,
    }

    /// The existing profile `existing_id`, or (when that is empty) a new one called `new_name`.
    struct ProfileTarget {
        existing_id: String,
        new_name: String,
    }

    extern "Rust" {
        fn browser_sources() -> Vec<BrowserSource>;
        fn arc_sidebar_file() -> &'static str;
        /// `ids` (with their macOS bundle ids or Linux .desktop ids, same order) with the default
        /// browser's first.
        fn default_first(
            ids: &Vec<String>,
            bundle_ids: &Vec<String>,
            default_bundle_id: &str,
        ) -> Vec<String>;
        fn firefox_bundle_id() -> &'static str;
        /// Linux: every user data folder an install can have, relative to the home folder.
        fn linux_user_data_folders() -> Vec<String>;
        /// Linux: the installs whose folders (from linux_user_data_folders) hold a Local State.
        fn linux_sources(present: &Vec<String>) -> Vec<LinuxBrowserSource>;
        /// Linux: the `.desktop` id of an app with `desktop_ids` to compare with the default
        /// browser's (`default_app_id`, empty for none).
        fn linux_app_id(desktop_ids: &Vec<String>, default_app_id: &str) -> String;
        /// Linux: where KDE's KWallet keeps a browser's cookie key (lb_core::import::sources).
        fn kwallet_folder(secret_application: &str) -> String;
        fn kwallet_entry(secret_application: &str) -> String;
        fn firefox_linux_desktop_ids() -> Vec<String>;
        /// Linux: the folders .desktop files and icons are under (lb_core::import::linux_apps).
        /// Empty strings for unset variables.
        fn linux_data_dirs(home: &str, xdg_data_home: &str, xdg_data_dirs: &str) -> Vec<String>;
        /// Linux: where a .desktop file with `desktop_id` can be, in order.
        fn linux_desktop_files(desktop_id: &str, data_dirs: &Vec<String>) -> Vec<String>;
        /// Linux: a .desktop file's icon, or empty.
        fn linux_desktop_entry_icon(text: &str) -> String;
        /// Linux: the PNG files that can hold `icon`, in the order to try them.
        fn linux_icon_files(icon: &str, data_dirs: &Vec<String>) -> Vec<String>;
        fn safari_bundle_id() -> &'static str;

        fn chromium_profiles(local_state: &str) -> ProfilesResult;

        fn chromium_bookmarks(text: &str) -> BookmarksResult;
        fn bookmarks_html(text: &str) -> BookmarksFileResult;
        fn merge_bookmarks(
            existing: &Vec<FlatBookmark>,
            imported: &Vec<FlatBookmark>,
        ) -> Vec<FlatBookmark>;

        /// Pages last visited before `oldest_unix_micros` don't come along.
        fn history_pages(rows: Vec<HistoryRow>, oldest_unix_micros: i64) -> Vec<HistoryPage>;
        fn search_shortcuts(rows: Vec<KeywordRow>) -> Vec<SearchShortcut>;
        fn addresses(rows: Vec<AddressFieldRow>) -> Vec<Address>;
        /// The Chromium `FieldType`s of address fields that come along.
        fn address_field_types() -> Vec<i64>;
        /// The addresses of `imported` not already saved in `existing`.
        fn new_addresses(existing: &Vec<Address>, imported: Vec<Address>) -> Vec<Address>;

        fn extensions(
            preferences: &str,
            secure_preferences: &str,
            installed: &Vec<String>,
        ) -> ExtensionsResult;
        fn localized_message(messages_json: &str, key: &str) -> String;
        /// `list` by name (unnamed ones last), as lb-core orders it.
        fn sort_store_extensions(list: Vec<StoreExtension>) -> Vec<StoreExtension>;

        fn decrypted_cookie_value(
            plaintext: &[u8],
            db_version: i64,
            domain_hash: &[u8],
            value: &mut String,
        ) -> bool;
        fn importable_cookies(rows: Vec<CookieRow>, now_unix_micros: i64) -> Vec<Cookie>;

        /// The open tabs in the order they join the space: pinned first, web pages only.
        fn place_open_tabs(tabs: Vec<OpenTab>) -> Vec<OpenTab>;
        /// The pages of Safari's exported history files (one per Safari profile); `error` names
        /// the files that couldn't be read.
        fn safari_history(texts: &Vec<String>, oldest_unix_micros: i64) -> SafariHistoryResult;

        /// Every Arc space, as the import dialog lists them.
        fn arc_sidebar(text: &str) -> ArcResult;
        /// The Arc spaces `chosen` names by id, Favourites in the first chosen space of their
        /// profile (lb_core::import::plan::arc_spaces).
        fn chosen_arc_spaces(text: &str, chosen: &Vec<String>) -> ArcResult;
        fn place_spaces(
            existing: &Vec<ExistingSpace>,
            imported: &Vec<SpaceToPlace>,
            fallback_name: &str,
        ) -> Vec<SpaceTarget>;
        fn map_profiles(
            existing: &Vec<ExistingProfile>,
            default_profile_id: &str,
            source_profiles: &Vec<ProfileName>,
        ) -> Vec<ProfileTarget>;

        /// `url` without its tracking parameters; empty when it has none
        /// (lb_core::tracking_params).
        fn strip_tracking_params(url: &str) -> String;

        /// The filter lists' element-hiding rules, indexed (lb_core::element_hiding).
        type ElementHiding;
        /// Whether element hiding uses this filter-list line.
        fn is_element_hiding_line(line: &str) -> bool;
        fn element_hiding(rules: &str) -> Box<ElementHiding>;
        /// A page's stylesheet when its document starts: its site's rules and the generic
        /// rules that name no class or id first. `frames`: the document, then the documents
        /// that embed it.
        fn page_style(self: &ElementHiding, frames: &Vec<HidingFrame>) -> PageStyle;
        /// The generic rules that start with one of the page's `classes` or `ids`.
        fn generic_style(
            self: &ElementHiding,
            frames: &Vec<HidingFrame>,
            classes: &Vec<String>,
            ids: &Vec<String>,
        ) -> String;
        /// How many rules there are for sites, and generic ones.
        fn site_rule_count(self: &ElementHiding) -> usize;
        fn generic_rule_count(self: &ElementHiding) -> usize;
    }
}

fn browser_sources() -> Vec<ffi::BrowserSource> {
    sources::BROWSERS
        .iter()
        .map(|b| ffi::BrowserSource {
            id: b.id.into(),
            name: b.name.into(),
            is_arc: b.kind == sources::SourceKind::Arc,
            mac_bundle_id: b.mac_bundle_id.into(),
            mac_user_data: b.mac_user_data.into(),
            mac_keychain_service: b.mac_keychain_service.into(),
            mac_keychain_account: b.mac_keychain_account.into(),
        })
        .collect()
}

fn linux_user_data_folders() -> Vec<String> {
    sources::linux_user_data_folders()
        .into_iter()
        .map(String::from)
        .collect()
}

fn linux_sources(present: &Vec<String>) -> Vec<ffi::LinuxBrowserSource> {
    let present: Vec<&str> = present.iter().map(String::as_str).collect();
    sources::linux_sources(&present)
        .into_iter()
        .map(|s| ffi::LinuxBrowserSource {
            id: s.id,
            name: s.name,
            browser_id: s.browser.id.into(),
            user_data: s.install.user_data.into(),
            secret_application: s.browser.linux_secret_application.into(),
            desktop_ids: s
                .install
                .desktop_ids
                .iter()
                .map(|d| d.to_string())
                .collect(),
        })
        .collect()
}

fn linux_app_id(desktop_ids: &Vec<String>, default_app_id: &str) -> String {
    let ids: Vec<&str> = desktop_ids.iter().map(String::as_str).collect();
    let default = (!default_app_id.is_empty()).then_some(default_app_id);
    sources::linux_app_id(&ids, default).to_string()
}

fn kwallet_folder(secret_application: &str) -> String {
    sources::kwallet_folder(secret_application)
}

fn kwallet_entry(secret_application: &str) -> String {
    sources::kwallet_entry(secret_application)
}

fn linux_data_dirs(home: &str, xdg_data_home: &str, xdg_data_dirs: &str) -> Vec<String> {
    linux_apps::data_dirs(home, xdg_data_home, xdg_data_dirs)
}

fn linux_desktop_files(desktop_id: &str, data_dirs: &Vec<String>) -> Vec<String> {
    linux_apps::desktop_files(desktop_id, data_dirs)
}

fn linux_desktop_entry_icon(text: &str) -> String {
    linux_apps::desktop_entry_icon(text)
        .unwrap_or_default()
        .to_string()
}

fn linux_icon_files(icon: &str, data_dirs: &Vec<String>) -> Vec<String> {
    linux_apps::icon_files(icon, data_dirs)
}

fn firefox_linux_desktop_ids() -> Vec<String> {
    sources::FIREFOX_LINUX_DESKTOP_IDS
        .iter()
        .map(|d| d.to_string())
        .collect()
}

fn arc_sidebar_file() -> &'static str {
    sources::ARC_SIDEBAR_FILE
}

fn chromium_profiles(local_state: &str) -> ffi::ProfilesResult {
    match profiles::profiles(local_state) {
        Ok(list) => ffi::ProfilesResult {
            profiles: list
                .into_iter()
                .map(|p| ffi::SourceProfile {
                    dir: p.dir,
                    name: p.name,
                })
                .collect(),
            error: String::new(),
        },
        Err(e) => ffi::ProfilesResult {
            profiles: Vec::new(),
            error: e.to_string(),
        },
    }
}

fn to_flat(list: Vec<bookmarks::FlatBookmark>) -> Vec<ffi::FlatBookmark> {
    list.into_iter()
        .map(|b| ffi::FlatBookmark {
            place: match b.place {
                bookmarks::Place::Bar => 0,
                bookmarks::Place::Other => 1,
                bookmarks::Place::Mobile => 2,
            },
            depth: b.depth,
            is_folder: b.url.is_none(),
            title: b.title,
            url: b.url.unwrap_or_default(),
        })
        .collect()
}

fn from_flat(list: &[ffi::FlatBookmark]) -> bookmarks::BookmarkTree {
    let flat: Vec<bookmarks::FlatBookmark> = list
        .iter()
        .map(|b| bookmarks::FlatBookmark {
            place: match b.place {
                0 => bookmarks::Place::Bar,
                1 => bookmarks::Place::Other,
                _ => bookmarks::Place::Mobile,
            },
            depth: b.depth,
            title: b.title.clone(),
            url: (!b.is_folder).then(|| b.url.clone()),
        })
        .collect();
    bookmarks::unflatten(&flat)
}

fn chromium_bookmarks(text: &str) -> ffi::BookmarksResult {
    match bookmarks::chromium_bookmarks(text) {
        Ok(tree) => ffi::BookmarksResult {
            bookmarks: to_flat(bookmarks::flatten(&tree)),
            error: String::new(),
        },
        Err(e) => ffi::BookmarksResult {
            bookmarks: Vec::new(),
            error: e.to_string(),
        },
    }
}

fn bookmarks_html(text: &str) -> ffi::BookmarksFileResult {
    match lb_core::import::bookmarks_html::bookmarks_html(text) {
        Ok(file) => ffi::BookmarksFileResult {
            bookmarks: to_flat(bookmarks::flatten(&file.bookmarks)),
            search_shortcuts: file
                .search_shortcuts
                .into_iter()
                .map(|s| ffi::SearchShortcut {
                    name: s.name,
                    keyword: s.keyword,
                    url: s.url,
                })
                .collect(),
            error: String::new(),
        },
        Err(e) => ffi::BookmarksFileResult {
            bookmarks: Vec::new(),
            search_shortcuts: Vec::new(),
            error: e.to_string(),
        },
    }
}

fn merge_bookmarks(
    existing: &Vec<ffi::FlatBookmark>,
    imported: &Vec<ffi::FlatBookmark>,
) -> Vec<ffi::FlatBookmark> {
    let added = bookmarks::merge(&from_flat(existing), &from_flat(imported));
    to_flat(bookmarks::flatten(&added))
}

fn history_pages(rows: Vec<ffi::HistoryRow>, oldest_unix_micros: i64) -> Vec<ffi::HistoryPage> {
    let rows = rows
        .into_iter()
        .map(|r| history::HistoryRow {
            url: r.url,
            title: r.title,
            visit_count: r.visit_count,
            typed_count: r.typed_count,
            last_visit_time: r.last_visit_time,
            hidden: r.hidden,
        })
        .collect();
    history::history_pages(rows, oldest_unix_micros)
        .into_iter()
        .map(|p| ffi::HistoryPage {
            url: p.url,
            title: p.title,
            visit_count: p.visit_count,
            typed_count: p.typed_count,
            last_visit_unix_micros: p.last_visit_unix_micros,
        })
        .collect()
}

fn search_shortcuts(rows: Vec<ffi::KeywordRow>) -> Vec<ffi::SearchShortcut> {
    let rows = rows
        .into_iter()
        .map(|r| search::KeywordRow {
            short_name: r.short_name,
            keyword: r.keyword,
            url: r.url,
            safe_for_autoreplace: r.safe_for_autoreplace,
            prepopulate_id: r.prepopulate_id,
            created_by_policy: r.created_by_policy,
            is_active: r.is_active,
            starter_pack_id: r.starter_pack_id,
        })
        .collect();
    search::search_shortcuts(rows)
        .into_iter()
        .map(|s| ffi::SearchShortcut {
            name: s.name,
            keyword: s.keyword,
            url: s.url,
        })
        .collect()
}

fn addresses(rows: Vec<ffi::AddressFieldRow>) -> Vec<ffi::Address> {
    let rows = rows
        .into_iter()
        .map(|r| addresses::AddressFieldRow {
            guid: r.guid,
            field_type: r.field_type,
            value: r.value,
        })
        .collect();
    addresses::addresses(rows)
        .into_iter()
        .map(from_core_address)
        .collect()
}

fn to_core_address(a: &ffi::Address) -> addresses::Address {
    addresses::Address {
        fields: a
            .fields
            .iter()
            .map(|f| (f.field_type, f.value.clone()))
            .collect(),
    }
}

fn from_core_address(a: addresses::Address) -> ffi::Address {
    ffi::Address {
        fields: a
            .fields
            .into_iter()
            .map(|(field_type, value)| ffi::AddressField { field_type, value })
            .collect(),
    }
}

fn address_field_types() -> Vec<i64> {
    addresses::FIELD_TYPES.to_vec()
}

fn new_addresses(existing: &Vec<ffi::Address>, imported: Vec<ffi::Address>) -> Vec<ffi::Address> {
    let existing: Vec<addresses::Address> = existing.iter().map(to_core_address).collect();
    let imported = imported.iter().map(to_core_address).collect();
    addresses::new_addresses(&existing, imported)
        .into_iter()
        .map(from_core_address)
        .collect()
}

fn extensions(
    preferences: &str,
    secure_preferences: &str,
    installed: &Vec<String>,
) -> ffi::ExtensionsResult {
    let installed: Vec<&str> = installed.iter().map(String::as_str).collect();
    fn present(text: &str) -> Option<&str> {
        (!text.is_empty()).then_some(text)
    }
    match extensions::extensions(
        present(preferences),
        present(secure_preferences),
        &installed,
    ) {
        Ok(list) => ffi::ExtensionsResult {
            store: list
                .store
                .into_iter()
                .map(|e| ffi::StoreExtension {
                    id: e.id,
                    name: e.name,
                    name_message: e.name_message.unwrap_or_default(),
                    default_locale: e.default_locale.unwrap_or_default(),
                    path: e.path.unwrap_or_default(),
                    enabled: e.enabled,
                })
                .collect(),
            not_from_store: list.not_from_store,
            error: String::new(),
        },
        Err(e) => ffi::ExtensionsResult {
            store: Vec::new(),
            not_from_store: Vec::new(),
            error: e.to_string(),
        },
    }
}

fn localized_message(messages_json: &str, key: &str) -> String {
    extensions::localized_message(messages_json, key).unwrap_or_default()
}

fn decrypted_cookie_value(
    plaintext: &[u8],
    db_version: i64,
    domain_hash: &[u8],
    value: &mut String,
) -> bool {
    match cookies::decrypted_value(plaintext, db_version, domain_hash) {
        Some(v) => {
            *value = v;
            true
        }
        None => false,
    }
}

fn importable_cookies(rows: Vec<ffi::CookieRow>, now_unix_micros: i64) -> Vec<ffi::Cookie> {
    let rows = rows
        .into_iter()
        .map(|r| cookies::CookieRow {
            host_key: r.host_key,
            name: r.name,
            value: r.value,
            path: r.path,
            creation_utc: r.creation_utc,
            expires_utc: r.expires_utc,
            last_access_utc: r.last_access_utc,
            is_secure: r.is_secure,
            is_httponly: r.is_httponly,
            has_expires: r.has_expires,
            is_persistent: r.is_persistent,
            samesite: r.samesite,
            priority: r.priority,
            top_frame_site_key: r.top_frame_site_key,
            source_scheme: r.source_scheme,
            source_port: r.source_port,
        })
        .collect();
    cookies::importable_cookies(rows, now_unix_micros)
        .into_iter()
        .map(|c| ffi::Cookie {
            host_key: c.host_key,
            name: c.name,
            value: c.value,
            path: c.path,
            creation_unix_micros: c.creation_unix_micros,
            expires_unix_micros: c.expires_unix_micros,
            last_access_unix_micros: c.last_access_unix_micros,
            is_secure: c.is_secure,
            is_httponly: c.is_httponly,
            is_persistent: c.is_persistent,
            samesite: c.samesite,
            priority: c.priority,
            source_scheme: c.source_scheme,
            source_port: c.source_port,
        })
        .collect()
}

fn tabs(list: Vec<ImportedTab>) -> Vec<ffi::Tab> {
    list.into_iter()
        .map(|t| ffi::Tab {
            url: t.url,
            title: t.title,
        })
        .collect()
}

fn profile_dir(profile: arc::ArcProfile) -> String {
    match profile {
        arc::ArcProfile::Default => String::new(),
        arc::ArcProfile::Dir(dir) => dir,
    }
}

fn arc_sidebar(text: &str) -> ffi::ArcResult {
    arc_result(text, None)
}

fn chosen_arc_spaces(text: &str, chosen: &Vec<String>) -> ffi::ArcResult {
    arc_result(text, Some(chosen))
}

fn arc_result(text: &str, chosen: Option<&[String]>) -> ffi::ArcResult {
    match arc::arc_sidebar(text) {
        Ok(sidebar) => ffi::ArcResult {
            spaces: plan::arc_spaces(sidebar, chosen)
                .into_iter()
                .map(|s| ffi::ArcSpace {
                    id: s.id,
                    name: s.name,
                    emoji: s.emoji.unwrap_or_default(),
                    hue: s.hue.unwrap_or(-1),
                    profile_dir: profile_dir(s.profile),
                    pinned: s
                        .pinned
                        .into_iter()
                        .map(|p| ffi::ArcPinnedTab {
                            url: p.tab.url,
                            title: p.tab.title,
                            folder: p
                                .folder
                                .as_ref()
                                .and_then(|f| i32::try_from(f.id).ok())
                                .unwrap_or(-1),
                            folder_name: p.folder.map(|f| f.name).unwrap_or_default(),
                        })
                        .collect(),
                    unpinned: tabs(s.unpinned),
                })
                .collect(),
            error: String::new(),
        },
        Err(e) => ffi::ArcResult {
            spaces: Vec::new(),
            error: e.to_string(),
        },
    }
}

fn place_spaces(
    existing: &Vec<ffi::ExistingSpace>,
    imported: &Vec<ffi::SpaceToPlace>,
    fallback_name: &str,
) -> Vec<ffi::SpaceTarget> {
    let existing: Vec<plan::ExistingSpace> = existing
        .iter()
        .map(|s| plan::ExistingSpace {
            name: s.name.clone(),
            profile: s.profile.clone(),
            is_empty: s.is_empty,
        })
        .collect();
    let imported: Vec<(String, String)> = imported
        .iter()
        .map(|s| (s.name.clone(), s.profile.clone()))
        .collect();
    plan::place_spaces(&existing, &imported, fallback_name)
        .into_iter()
        .map(|t| match t {
            plan::SpaceTarget::Fill(i) => ffi::SpaceTarget {
                fill_index: i64::try_from(i).unwrap_or(i64::MAX),
                new_name: String::new(),
            },
            plan::SpaceTarget::New(name) => ffi::SpaceTarget {
                fill_index: -1,
                new_name: name,
            },
        })
        .collect()
}

fn map_profiles(
    existing: &Vec<ffi::ExistingProfile>,
    default_profile_id: &str,
    source_profiles: &Vec<ffi::ProfileName>,
) -> Vec<ffi::ProfileTarget> {
    let existing: Vec<plan::ExistingProfile> = existing
        .iter()
        .map(|p| plan::ExistingProfile {
            id: p.id.clone(),
            name: p.name.clone(),
        })
        .collect();
    let source_profiles: Vec<(arc::ArcProfile, String)> = source_profiles
        .iter()
        .map(|p| {
            let profile = match p.dir.as_str() {
                "" => arc::ArcProfile::Default,
                dir => arc::ArcProfile::Dir(dir.to_owned()),
            };
            (profile, p.name.clone())
        })
        .collect();
    plan::map_profiles(&existing, default_profile_id, &source_profiles)
        .into_iter()
        .map(|t| match t {
            plan::ProfileTarget::Existing(id) => ffi::ProfileTarget {
                existing_id: id,
                new_name: String::new(),
            },
            plan::ProfileTarget::New(name) => ffi::ProfileTarget {
                existing_id: String::new(),
                new_name: name,
            },
        })
        .collect()
}

fn place_open_tabs(tabs: Vec<ffi::OpenTab>) -> Vec<ffi::OpenTab> {
    let tabs = tabs
        .into_iter()
        .map(|t| open_tabs::OpenTab {
            window: t.window,
            url: t.url,
            title: t.title,
            pinned: t.pinned,
            group: t.group,
            group_title: t.group_title,
            group_color: t.group_color,
        })
        .collect();
    open_tabs::place_open_tabs(tabs)
        .into_iter()
        .map(|t| ffi::OpenTab {
            window: t.window,
            url: t.url,
            title: t.title,
            pinned: t.pinned,
            group: t.group,
            group_title: t.group_title,
            group_color: t.group_color,
        })
        .collect()
}

fn to_ffi_page(p: history::HistoryPage) -> ffi::HistoryPage {
    ffi::HistoryPage {
        url: p.url,
        title: p.title,
        visit_count: p.visit_count,
        typed_count: p.typed_count,
        last_visit_unix_micros: p.last_visit_unix_micros,
    }
}

fn safari_history(texts: &Vec<String>, oldest_unix_micros: i64) -> ffi::SafariHistoryResult {
    let texts: Vec<&str> = texts.iter().map(String::as_str).collect();
    let (pages, errors) = safari::safari_history(&texts, oldest_unix_micros);
    ffi::SafariHistoryResult {
        pages: pages.into_iter().map(to_ffi_page).collect(),
        error: errors
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join("; "),
    }
}

fn default_first(
    ids: &Vec<String>,
    bundle_ids: &Vec<String>,
    default_bundle_id: &str,
) -> Vec<String> {
    let entries: Vec<(&str, &str)> = ids
        .iter()
        .zip(
            bundle_ids
                .iter()
                .map(String::as_str)
                .chain(std::iter::repeat("")),
        )
        .map(|(id, bundle)| (id.as_str(), bundle))
        .collect();
    let default = (!default_bundle_id.is_empty()).then_some(default_bundle_id);
    sources::default_first(&entries, default)
        .into_iter()
        .map(String::from)
        .collect()
}

fn firefox_bundle_id() -> &'static str {
    sources::FIREFOX_BUNDLE_ID
}

fn safari_bundle_id() -> &'static str {
    sources::SAFARI_BUNDLE_ID
}

fn sort_store_extensions(list: Vec<ffi::StoreExtension>) -> Vec<ffi::StoreExtension> {
    let mut core_list: Vec<extensions::StoreExtension> = list
        .into_iter()
        .map(|e| extensions::StoreExtension {
            id: e.id,
            name: e.name,
            name_message: (!e.name_message.is_empty()).then_some(e.name_message),
            default_locale: (!e.default_locale.is_empty()).then_some(e.default_locale),
            path: (!e.path.is_empty()).then_some(e.path),
            enabled: e.enabled,
        })
        .collect();
    extensions::sort_by_name(&mut core_list);
    core_list
        .into_iter()
        .map(|e| ffi::StoreExtension {
            id: e.id,
            name: e.name,
            name_message: e.name_message.unwrap_or_default(),
            default_locale: e.default_locale.unwrap_or_default(),
            path: e.path.unwrap_or_default(),
            enabled: e.enabled,
        })
        .collect()
}

fn strip_tracking_params(url: &str) -> String {
    lb_core::tracking_params::strip_tracking_params(url).unwrap_or_default()
}

pub struct ElementHiding(lb_core::element_hiding::ElementHiding);

fn is_element_hiding_line(line: &str) -> bool {
    lb_core::element_hiding::is_element_hiding_line(line)
}

fn element_hiding(rules: &str) -> Box<ElementHiding> {
    Box::new(ElementHiding(
        lb_core::element_hiding::ElementHiding::parse(rules),
    ))
}

fn hiding_frames(frames: &[ffi::HidingFrame]) -> Vec<lb_core::element_hiding::Frame> {
    frames
        .iter()
        .map(|f| lb_core::element_hiding::Frame {
            host: f.host.clone(),
            public_suffix: f.public_suffix.clone(),
        })
        .collect()
}

impl ElementHiding {
    fn page_style(&self, frames: &Vec<ffi::HidingFrame>) -> ffi::PageStyle {
        let style = self.0.page_style(&hiding_frames(frames));
        ffi::PageStyle {
            css: style.css,
            generic: style.generic,
        }
    }

    fn generic_style(
        &self,
        frames: &Vec<ffi::HidingFrame>,
        classes: &Vec<String>,
        ids: &Vec<String>,
    ) -> String {
        self.0.generic_style(&hiding_frames(frames), classes, ids)
    }

    fn site_rule_count(&self) -> usize {
        self.0.counts().0
    }

    fn generic_rule_count(&self) -> usize {
        self.0.counts().1
    }
}
