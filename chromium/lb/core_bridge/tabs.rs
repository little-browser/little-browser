// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! The C++ binding of lb-core's tab rules (pinned close, the tab to show, restore order, tab
//! names and pinned links, pinned groups, the load progress line, auto-archive), the password
//! manager list and when a setting's question is asked,
//! in `namespace lb::core`: include `lb/core_bridge/tabs.rs.h`. The rules live in lb-core and are
//! tested there; this module only converts types. An absent optional value is -1; a missing link
//! or group is empty.

use lb_core::sync::keyed::Items;
use lb_core::browser_lock::{self, LockAfter};
use lb_core::{archive, load_progress, password_manager, pinned_groups, setting_question, tabs};

#[cxx::bridge(namespace = "lb::core")]
mod ffi {
    // Auto-archive (lb_core::archive). Times are milliseconds since the Unix epoch.
    struct ArchiveTodayTab {
        group: String,
        last_used_ms: i64,
        in_use: bool,
    }

    /// A tab in the archive; an empty `group_id` for none.
    struct ArchivedTab {
        id: String,
        url: String,
        title: String,
        name: String,
        space: String,
        group_id: String,
        group_title: String,
        group_color: i32,
        archived_ms: i64,
        profile: String,
    }

    /// A row of the Archived tabs list: the indexes of its tabs, and how many days ago.
    struct ArchiveRow {
        tabs: Vec<i64>,
        days_ago: i64,
    }

    // Pinned close (lb_core::tabs).
    struct PinnedCloseState {
        user_gesture: bool,
        closing_all: bool,
        pinned: bool,
        split: bool,
        asleep: bool,
        shown: bool,
        hidden_by_earlier_close: bool,
        sleep_pending: bool,
        asks_before_leaving: bool,
        had_user_edits: bool,
    }

    enum PinnedCloseOutcome {
        Close,
        CloseAskingFirst,
        Sleep,
        Hide,
        AlreadySleeping,
    }

    enum PeekTabAction {
        None,
        Hide,
        Show,
        Close,
    }

    struct TabToShowCandidate {
        asleep: bool,
        last_focused: i64,
        in_collapsed_group: bool,
    }

    enum TabNameCommand {
        Rename,
        EditPinnedLink,
        UsePageAsPinnedLink,
    }

    struct TabNameMenuItem {
        command: TabNameCommand,
        enabled: bool,
    }

    /// A pinned tab's link and what it keeps with it; empty strings for none.
    struct PinnedLink {
        link: String,
        wakes_at_link: bool,
        title: String,
    }

    struct TabShown {
        load_link: bool,
        pinned_link: PinnedLink,
    }

    // Pinned groups (lb_core::pinned_groups).
    struct PinnedGroupTab {
        asleep: bool,
        hidden_after_close: bool,
    }

    struct PinnedGroupClose {
        remove: bool,
        tabs: Vec<usize>,
    }

    struct PinnedItem {
        group: String,
        active: bool,
    }

    struct PinnedGroupInfo {
        id: String,
        collapsed: bool,
    }

    /// `header`: the group's index for a header row, -1 for an item row.
    struct PinnedRow {
        header: i64,
        item: usize,
        indented: bool,
        shown: bool,
    }

    enum PinnedGroupCommand {
        Rename,
        Color,
        Unpin,
        Ungroup,
        Close,
        Remove,
    }

    // The load progress line (lb_core::load_progress).
    struct PageLoad {
        loading: bool,
        progress: f64,
    }

    struct LoadProgressLine {
        visible: bool,
        fraction: f64,
        finishing: bool,
    }

    // Password managers (lb_core::password_manager).
    struct PasswordManagerInfo {
        name: String,
        about: String,
        extension_id: String,
        android_package: String,
    }

    struct PasswordManagerChoiceState {
        off_the_record: bool,
        offered_before: bool,
        /// Extension ids on desktop, app package names on Android.
        installed: Vec<String>,
    }

    enum PasswordManagerChoiceStep {
        Offer,
        Skip,
        Settled,
    }

    extern "Rust" {
        /// Whether to ask a setting's question now (lb_core::setting_question): once, in a
        /// normal window, never tied to the first run.
        fn ask_setting_question(off_the_record: bool, asked: bool) -> bool;
        /// The browser lock (lb_core::browser_lock): the setting's value as the shells keep it (an
        /// unknown one is still a lock), its choices in order, the one its question offers, after
        /// how long away it locks (-1 for never), and whether the browser is locked now (`away_ms`
        /// -1 while the user is here).
        fn browser_lock_setting(value: i64) -> i32;
        fn browser_lock_choices(phone: bool) -> Vec<i32>;
        fn browser_lock_offered() -> i32;
        fn browser_lock_away_ms(setting: i32) -> i64;
        fn browser_locked(setting: i32, can_ask: bool, unlocked: bool, away_ms: i64) -> bool;
        /// The setting's value as the shells keep it: an unknown one is the default's.
        fn archive_setting(value: i64) -> i32;
        fn archive_to_archive(tabs: &Vec<ArchiveTodayTab>, now_ms: i64, setting: i32) -> Vec<bool>;
        fn archive_now(tabs: &Vec<ArchiveTodayTab>) -> Vec<bool>;
        /// The archive in `json`, newest first, without what is no longer kept at `now_ms`.
        fn archive_read(json: &str, now_ms: i64) -> Vec<ArchivedTab>;
        fn archive_write(archive: &Vec<ArchivedTab>) -> String;
        fn archive_rows(
            archive: &Vec<ArchivedTab>,
            now_ms: i64,
            utc_offset_ms: i64,
        ) -> Vec<ArchiveRow>;
        /// The archive as sync's items (one JSON object, tab id to value), and back, newest first.
        fn archive_items(archive: &Vec<ArchivedTab>) -> String;
        fn archive_from_items(items_json: &str) -> Vec<ArchivedTab>;
        /// `mine`, the archived tabs of `profile`, with its records' items (JSON) set in them.
        fn archive_with_items(
            mine: &Vec<ArchivedTab>,
            items_json: &str,
            profile: &str,
        ) -> Vec<ArchivedTab>;
        /// Whose an archived tab is, by the profile it was kept with and its space's (empty when
        /// the space isn't here): whether `profile`'s, whether a window in it lists the tab, and
        /// whether it takes the tab from its records (`here`: whether the archive has it already,
        /// kept with `kept_with`).
        fn archive_is_of(kept_with: &str, space_profile: &str, profile: &str) -> bool;
        fn archive_is_listed(kept_with: &str, space_profile: &str, window_profile: &str) -> bool;
        fn archive_takes_synced(
            space_profile: &str,
            here: bool,
            kept_with: &str,
            profile: &str,
        ) -> bool;

        fn may_hold_unsaved_input(state: &PinnedCloseState) -> bool;
        fn decide_pinned_close(state: &PinnedCloseState) -> PinnedCloseOutcome;
        /// The index in `others`, or -1 when it is empty.
        fn choose_tab_to_show(others: &[TabToShowCandidate]) -> i64;
        fn peek_tab_action(tab_in_window: bool, tab_shown: bool, peek_shown: bool)
            -> PeekTabAction;
        /// `selected` -1: none.
        fn tab_restore_order(tab_count: usize, selected: i64) -> Vec<usize>;

        fn clean_tab_name(typed: &str) -> String;
        fn name_from_input(typed: &str, page_title: &str) -> String;
        fn tab_title_to_show(
            name: &str,
            pinned_link: &PinnedLink,
            page_title: &str,
            asleep: bool,
        ) -> String;
        fn has_own_title(name: &str, pinned_link: &PinnedLink, asleep: bool) -> bool;
        fn has_left_pinned_link(link: &str, page: &str) -> bool;
        fn settle_pinned_link(
            pinned_link: &PinnedLink,
            pinned: bool,
            committed: &str,
            page_is_blank: bool,
        ) -> PinnedLink;
        fn restored_pinned_link(
            pinned_link: &PinnedLink,
            pinned: bool,
            committed: &str,
            page_is_blank: bool,
            shown: bool,
        ) -> PinnedLink;
        fn take_pinned_title(
            pinned_link: &PinnedLink,
            committed: &str,
            page_title: &str,
        ) -> PinnedLink;
        fn with_pinned_link(pinned_link: &PinnedLink, link: &str) -> PinnedLink;
        fn after_pinned_sleep(pinned_link: &PinnedLink, current: &str) -> PinnedLink;
        fn on_tab_shown(pinned_link: &PinnedLink) -> TabShown;
        fn tab_name_menu_items(
            tabs: usize,
            pinned: bool,
            left_pinned_link: bool,
        ) -> Vec<TabNameMenuItem>;
        fn tab_menu_targets(
            menu_tab_selected: bool,
            selected: usize,
            selected_in_split: usize,
        ) -> usize;

        fn normalize_pinned_groups(groups: &Vec<String>) -> Vec<String>;
        fn group_after_move(
            own: &str,
            before: &str,
            after: &str,
            own_has_other_items: bool,
        ) -> String;
        fn restored_tab_group(saved: &str, before: &str, after: &str) -> String;
        fn decide_pinned_group_close(tabs: &[PinnedGroupTab]) -> PinnedGroupClose;
        fn new_pinned_group_position(groups: &Vec<String>, selected: &[bool]) -> usize;
        fn pinned_rows(items: &Vec<PinnedItem>, groups: &Vec<PinnedGroupInfo>) -> Vec<PinnedRow>;
        fn pinned_group_menu(all_tabs_asleep: bool) -> Vec<PinnedGroupCommand>;

        fn load_progress_height() -> i32;
        fn load_progress_grow_ms() -> i64;
        fn load_progress_fade_ms() -> i64;
        fn load_progress_reset(load: &PageLoad) -> LoadProgressLine;
        fn load_progress_update(line: &LoadProgressLine, load: &PageLoad) -> LoadProgressLine;
        fn load_progress_faded_out(line: &LoadProgressLine) -> LoadProgressLine;

        fn password_managers() -> Vec<PasswordManagerInfo>;
        fn password_manager_choice_step(
            state: &PasswordManagerChoiceState,
        ) -> PasswordManagerChoiceStep;
    }
}

fn close_state(s: &ffi::PinnedCloseState) -> tabs::PinnedCloseState {
    tabs::PinnedCloseState {
        user_gesture: s.user_gesture,
        closing_all: s.closing_all,
        pinned: s.pinned,
        split: s.split,
        asleep: s.asleep,
        shown: s.shown,
        hidden_by_earlier_close: s.hidden_by_earlier_close,
        sleep_pending: s.sleep_pending,
        asks_before_leaving: s.asks_before_leaving,
        had_user_edits: s.had_user_edits,
    }
}

fn may_hold_unsaved_input(state: &ffi::PinnedCloseState) -> bool {
    tabs::may_hold_unsaved_input(&close_state(state))
}

fn decide_pinned_close(state: &ffi::PinnedCloseState) -> ffi::PinnedCloseOutcome {
    match tabs::decide_pinned_close(&close_state(state)) {
        tabs::PinnedCloseOutcome::Close => ffi::PinnedCloseOutcome::Close,
        tabs::PinnedCloseOutcome::CloseAskingFirst => ffi::PinnedCloseOutcome::CloseAskingFirst,
        tabs::PinnedCloseOutcome::Sleep => ffi::PinnedCloseOutcome::Sleep,
        tabs::PinnedCloseOutcome::Hide => ffi::PinnedCloseOutcome::Hide,
        tabs::PinnedCloseOutcome::AlreadySleeping => ffi::PinnedCloseOutcome::AlreadySleeping,
    }
}

fn peek_tab_action(tab_in_window: bool, tab_shown: bool, peek_shown: bool) -> ffi::PeekTabAction {
    match tabs::peek_tab_action(tab_in_window, tab_shown, peek_shown) {
        tabs::PeekTabAction::None => ffi::PeekTabAction::None,
        tabs::PeekTabAction::Hide => ffi::PeekTabAction::Hide,
        tabs::PeekTabAction::Show => ffi::PeekTabAction::Show,
        tabs::PeekTabAction::Close => ffi::PeekTabAction::Close,
    }
}

fn choose_tab_to_show(others: &[ffi::TabToShowCandidate]) -> i64 {
    let others: Vec<tabs::TabToShowCandidate> = others
        .iter()
        .map(|t| tabs::TabToShowCandidate {
            asleep: t.asleep,
            last_focused: t.last_focused,
            in_collapsed_group: t.in_collapsed_group,
        })
        .collect();
    tabs::choose_tab_to_show(&others).map_or(-1, |i| i as i64)
}

fn tab_restore_order(tab_count: usize, selected: i64) -> Vec<usize> {
    tabs::tab_restore_order(tab_count, usize::try_from(selected).ok())
}

fn clean_tab_name(typed: &str) -> String {
    tabs::clean_tab_name(typed)
}

fn name_from_input(typed: &str, page_title: &str) -> String {
    tabs::name_from_input(typed, page_title)
}

fn tab_title_to_show(
    name: &str,
    pinned_link: &ffi::PinnedLink,
    page_title: &str,
    asleep: bool,
) -> String {
    tabs::tab_title_to_show(name, &to_link(pinned_link), page_title, asleep)
}

fn has_own_title(name: &str, pinned_link: &ffi::PinnedLink, asleep: bool) -> bool {
    tabs::has_own_title(name, &to_link(pinned_link), asleep)
}

fn has_left_pinned_link(link: &str, page: &str) -> bool {
    tabs::has_left_pinned_link(link, page)
}

fn to_link(p: &ffi::PinnedLink) -> tabs::PinnedLink {
    tabs::PinnedLink {
        link: p.link.clone(),
        wakes_at_link: p.wakes_at_link,
        title: p.title.clone(),
    }
}

fn from_link(p: tabs::PinnedLink) -> ffi::PinnedLink {
    ffi::PinnedLink {
        link: p.link,
        wakes_at_link: p.wakes_at_link,
        title: p.title,
    }
}

fn settle_pinned_link(
    pinned_link: &ffi::PinnedLink,
    pinned: bool,
    committed: &str,
    page_is_blank: bool,
) -> ffi::PinnedLink {
    from_link(tabs::settle_pinned_link(
        to_link(pinned_link),
        pinned,
        committed,
        page_is_blank,
    ))
}

fn restored_pinned_link(
    pinned_link: &ffi::PinnedLink,
    pinned: bool,
    committed: &str,
    page_is_blank: bool,
    shown: bool,
) -> ffi::PinnedLink {
    from_link(tabs::restored_pinned_link(
        to_link(pinned_link),
        pinned,
        committed,
        page_is_blank,
        shown,
    ))
}

fn take_pinned_title(
    pinned_link: &ffi::PinnedLink,
    committed: &str,
    page_title: &str,
) -> ffi::PinnedLink {
    from_link(tabs::take_pinned_title(
        to_link(pinned_link),
        committed,
        page_title,
    ))
}

fn with_pinned_link(pinned_link: &ffi::PinnedLink, link: &str) -> ffi::PinnedLink {
    from_link(tabs::with_pinned_link(to_link(pinned_link), link))
}

fn after_pinned_sleep(pinned_link: &ffi::PinnedLink, current: &str) -> ffi::PinnedLink {
    from_link(tabs::after_pinned_sleep(to_link(pinned_link), current))
}

fn on_tab_shown(pinned_link: &ffi::PinnedLink) -> ffi::TabShown {
    let (load_link, pinned_link) = tabs::on_tab_shown(to_link(pinned_link));
    ffi::TabShown {
        load_link,
        pinned_link: from_link(pinned_link),
    }
}

fn tab_name_menu_items(
    tabs: usize,
    pinned: bool,
    left_pinned_link: bool,
) -> Vec<ffi::TabNameMenuItem> {
    tabs::tab_name_menu_items(tabs, pinned, left_pinned_link)
        .into_iter()
        .map(|item| ffi::TabNameMenuItem {
            command: match item.command {
                tabs::TabNameCommand::Rename => ffi::TabNameCommand::Rename,
                tabs::TabNameCommand::EditPinnedLink => ffi::TabNameCommand::EditPinnedLink,
                tabs::TabNameCommand::UsePageAsPinnedLink => {
                    ffi::TabNameCommand::UsePageAsPinnedLink
                }
            },
            enabled: item.enabled,
        })
        .collect()
}

fn tab_menu_targets(menu_tab_selected: bool, selected: usize, selected_in_split: usize) -> usize {
    tabs::tab_menu_targets(menu_tab_selected, selected, selected_in_split)
}

fn normalize_pinned_groups(groups: &Vec<String>) -> Vec<String> {
    pinned_groups::normalize_pinned_groups(groups.clone())
}

fn group_after_move(own: &str, before: &str, after: &str, own_has_other_items: bool) -> String {
    pinned_groups::group_after_move(own, before, after, own_has_other_items)
}

fn restored_tab_group(saved: &str, before: &str, after: &str) -> String {
    pinned_groups::restored_tab_group(saved, before, after)
}

fn decide_pinned_group_close(tabs: &[ffi::PinnedGroupTab]) -> ffi::PinnedGroupClose {
    let tabs: Vec<pinned_groups::PinnedGroupTab> = tabs
        .iter()
        .map(|t| pinned_groups::PinnedGroupTab {
            asleep: t.asleep,
            hidden_after_close: t.hidden_after_close,
        })
        .collect();
    let close = pinned_groups::decide_pinned_group_close(&tabs);
    ffi::PinnedGroupClose {
        remove: close.remove,
        tabs: close.tabs,
    }
}

fn new_pinned_group_position(groups: &Vec<String>, selected: &[bool]) -> usize {
    pinned_groups::new_pinned_group_position(groups, selected)
}

fn pinned_rows(
    items: &Vec<ffi::PinnedItem>,
    groups: &Vec<ffi::PinnedGroupInfo>,
) -> Vec<ffi::PinnedRow> {
    let items: Vec<pinned_groups::PinnedItem> = items
        .iter()
        .map(|i| pinned_groups::PinnedItem {
            group: i.group.clone(),
            active: i.active,
        })
        .collect();
    let groups: Vec<pinned_groups::PinnedGroupInfo> = groups
        .iter()
        .map(|g| pinned_groups::PinnedGroupInfo {
            id: g.id.clone(),
            collapsed: g.collapsed,
        })
        .collect();
    pinned_groups::pinned_rows(&items, &groups)
        .into_iter()
        .map(|r| ffi::PinnedRow {
            header: r.header.map_or(-1, |h| h as i64),
            item: r.item,
            indented: r.indented,
            shown: r.shown,
        })
        .collect()
}

fn pinned_group_menu(all_tabs_asleep: bool) -> Vec<ffi::PinnedGroupCommand> {
    pinned_groups::pinned_group_menu(all_tabs_asleep)
        .into_iter()
        .map(|c| match c {
            pinned_groups::PinnedGroupCommand::Rename => ffi::PinnedGroupCommand::Rename,
            pinned_groups::PinnedGroupCommand::Color => ffi::PinnedGroupCommand::Color,
            pinned_groups::PinnedGroupCommand::Unpin => ffi::PinnedGroupCommand::Unpin,
            pinned_groups::PinnedGroupCommand::Ungroup => ffi::PinnedGroupCommand::Ungroup,
            pinned_groups::PinnedGroupCommand::Close => ffi::PinnedGroupCommand::Close,
            pinned_groups::PinnedGroupCommand::Remove => ffi::PinnedGroupCommand::Remove,
        })
        .collect()
}

fn password_managers() -> Vec<ffi::PasswordManagerInfo> {
    password_manager::PASSWORD_MANAGERS
        .iter()
        .map(|m| ffi::PasswordManagerInfo {
            name: m.name.to_owned(),
            about: m.about.to_owned(),
            extension_id: m.extension_id.to_owned(),
            android_package: m.android_package.to_owned(),
        })
        .collect()
}

fn password_manager_choice_step(
    state: &ffi::PasswordManagerChoiceState,
) -> ffi::PasswordManagerChoiceStep {
    let state = password_manager::State {
        off_the_record: state.off_the_record,
        offered_before: state.offered_before,
        installed: state.installed.clone(),
    };
    match password_manager::next_step(&state) {
        password_manager::Step::Offer => ffi::PasswordManagerChoiceStep::Offer,
        password_manager::Step::Skip => ffi::PasswordManagerChoiceStep::Skip,
        password_manager::Step::Settled => ffi::PasswordManagerChoiceStep::Settled,
    }
}

fn page_load(load: &ffi::PageLoad) -> load_progress::PageLoad {
    load_progress::PageLoad {
        loading: load.loading,
        progress: load.progress,
    }
}

fn from_line(line: &ffi::LoadProgressLine) -> load_progress::Line {
    load_progress::Line {
        visible: line.visible,
        fraction: line.fraction,
        finishing: line.finishing,
    }
}

fn to_line(line: load_progress::Line) -> ffi::LoadProgressLine {
    ffi::LoadProgressLine {
        visible: line.visible,
        fraction: line.fraction,
        finishing: line.finishing,
    }
}

fn load_progress_height() -> i32 {
    load_progress::HEIGHT
}

fn load_progress_grow_ms() -> i64 {
    load_progress::GROW_MS
}

fn load_progress_fade_ms() -> i64 {
    load_progress::FADE_MS
}

fn load_progress_reset(load: &ffi::PageLoad) -> ffi::LoadProgressLine {
    to_line(load_progress::reset(page_load(load)))
}

fn load_progress_update(
    line: &ffi::LoadProgressLine,
    load: &ffi::PageLoad,
) -> ffi::LoadProgressLine {
    to_line(load_progress::update(from_line(line), page_load(load)))
}

fn load_progress_faded_out(line: &ffi::LoadProgressLine) -> ffi::LoadProgressLine {
    to_line(load_progress::faded_out(from_line(line)))
}

fn ms(value: i64) -> u64 {
    value.max(0) as u64
}

fn ask_setting_question(off_the_record: bool, asked: bool) -> bool {
    setting_question::should_ask(&setting_question::State {
        off_the_record,
        asked,
    })
}

fn browser_lock_setting(value: i64) -> i32 {
    LockAfter::from_value(value) as i32
}

fn browser_lock_choices(phone: bool) -> Vec<i32> {
    let choices = LockAfter::choices(phone);
    choices.into_iter().map(|c| c as i32).collect()
}

fn browser_lock_offered() -> i32 {
    LockAfter::OFFERED as i32
}

fn browser_lock_away_ms(setting: i32) -> i64 {
    let setting = LockAfter::from_value(setting.into());
    setting.away_ms().map_or(-1, |ms| ms as i64)
}

fn browser_locked(setting: i32, can_ask: bool, unlocked: bool, away_ms: i64) -> bool {
    browser_lock::is_locked(&browser_lock::State {
        setting: LockAfter::from_value(setting.into()),
        can_ask,
        unlocked,
        away_ms: u64::try_from(away_ms).ok(),
    })
}

fn archive_setting(value: i64) -> i32 {
    archive::AutoArchive::from_value(value) as i32
}

fn today_tabs(tabs: &[ffi::ArchiveTodayTab]) -> Vec<archive::TodayTab> {
    tabs.iter()
        .map(|t| archive::TodayTab {
            group: t.group.clone(),
            last_used_ms: ms(t.last_used_ms),
            in_use: t.in_use,
        })
        .collect()
}

fn archive_to_archive(tabs: &Vec<ffi::ArchiveTodayTab>, now_ms: i64, setting: i32) -> Vec<bool> {
    archive::to_archive(
        &today_tabs(tabs),
        ms(now_ms),
        archive::AutoArchive::from_value(setting.into()),
    )
}

fn archive_now(tabs: &Vec<ffi::ArchiveTodayTab>) -> Vec<bool> {
    archive::archive_now(&today_tabs(tabs))
}

fn to_ffi_archived(t: archive::ArchivedTab) -> ffi::ArchivedTab {
    let group = t.group.unwrap_or_default();
    ffi::ArchivedTab {
        id: t.id,
        url: t.url,
        title: t.title,
        name: t.name,
        space: t.space,
        group_id: group.id,
        group_title: group.title,
        group_color: group.color.clamp(0, i32::MAX.into()) as i32,
        archived_ms: t.archived_ms.min(i64::MAX as u64) as i64,
        profile: t.profile,
    }
}

fn from_ffi_archived(t: &ffi::ArchivedTab) -> archive::ArchivedTab {
    archive::ArchivedTab {
        id: t.id.clone(),
        url: t.url.clone(),
        title: t.title.clone(),
        name: t.name.clone(),
        space: t.space.clone(),
        group: (!t.group_id.is_empty()).then(|| archive::ArchivedGroup {
            id: t.group_id.clone(),
            title: t.group_title.clone(),
            color: t.group_color.into(),
        }),
        archived_ms: ms(t.archived_ms),
        profile: t.profile.clone(),
    }
}

fn from_ffi_archive(archive: &[ffi::ArchivedTab]) -> Vec<archive::ArchivedTab> {
    archive.iter().map(from_ffi_archived).collect()
}

fn archive_read(json: &str, now_ms: i64) -> Vec<ffi::ArchivedTab> {
    let all = archive::sorted(archive::from_json(json));
    let kept = archive::kept(&all, ms(now_ms));
    all.into_iter()
        .zip(kept)
        .filter(|(_, keep)| *keep)
        .map(|(t, _)| to_ffi_archived(t))
        .collect()
}

fn archive_write(archive: &Vec<ffi::ArchivedTab>) -> String {
    archive::to_json(&from_ffi_archive(archive))
}

fn archive_rows(
    archive: &Vec<ffi::ArchivedTab>,
    now_ms: i64,
    utc_offset_ms: i64,
) -> Vec<ffi::ArchiveRow> {
    archive::rows(&from_ffi_archive(archive), ms(now_ms), utc_offset_ms)
        .into_iter()
        .map(|r| ffi::ArchiveRow {
            tabs: r.tabs.into_iter().map(|i| i as i64).collect(),
            days_ago: r.days_ago,
        })
        .collect()
}

fn archive_items(archive: &Vec<ffi::ArchivedTab>) -> String {
    serde_json::Value::Object(
        archive::to_items(&from_ffi_archive(archive))
            .into_iter()
            .collect(),
    )
    .to_string()
}

fn items_of(json: &str) -> Items {
    match serde_json::from_str::<serde_json::Value>(json) {
        Ok(serde_json::Value::Object(map)) => map.into_iter().collect(),
        _ => Default::default(),
    }
}

fn archive_from_items(items_json: &str) -> Vec<ffi::ArchivedTab> {
    archive::from_items(&items_of(items_json))
        .into_iter()
        .map(to_ffi_archived)
        .collect()
}

fn archive_with_items(
    mine: &Vec<ffi::ArchivedTab>,
    items_json: &str,
    profile: &str,
) -> Vec<ffi::ArchivedTab> {
    archive::with_items(&from_ffi_archive(mine), &items_of(items_json), profile)
        .into_iter()
        .map(to_ffi_archived)
        .collect()
}

/// A space's profile as C++ passes it: empty when the space isn't here.
fn space_profile_of(profile: &str) -> Option<&str> {
    Some(profile).filter(|p| !p.is_empty())
}

fn archive_is_of(kept_with: &str, space_profile: &str, profile: &str) -> bool {
    archive::is_of(kept_with, space_profile_of(space_profile), profile)
}

fn archive_is_listed(kept_with: &str, space_profile: &str, window_profile: &str) -> bool {
    archive::is_listed(kept_with, space_profile_of(space_profile), window_profile)
}

fn archive_takes_synced(space_profile: &str, here: bool, kept_with: &str, profile: &str) -> bool {
    let space_profile = space_profile_of(space_profile);
    archive::takes_synced(space_profile, here.then_some(kept_with), profile)
}
