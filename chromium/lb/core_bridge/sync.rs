// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! The C++ binding of lb-core's sync (docs/design.md §8), in `namespace lb::core`: include
//! `lb/core_bridge/sync.rs.h`. lb-core decides everything and is tested there; this module gives
//! it BoringSSL's primitives (through Chromium's `bssl_crypto` crate, so every Chromium platform
//! shares them) and carries a sync session's requests, answers and records across. Nothing
//! returns `Result`: a session that couldn't load says so in `load_error`.

use bssl_crypto::aead::{Aead, Chacha20Poly1305};
use bssl_crypto::cpace;
use bssl_crypto::digest::Sha256;
use bssl_crypto::hkdf::{HkdfSha256, Salt};
use bssl_crypto::x25519;
use lb_core::sync::crypto::{self, Crypto, Key, Pake};
use lb_core::sync::driver::{self, Driver, Progress, Stage, Step};
use lb_core::sync::engine::{Engine, Report};
use lb_core::sync::join::{JoinFailure, JoinStep, Joining, POLL_MS};
use lb_core::sync::engine::DeviceInfo;
use lb_core::sync::keys::{DeviceKey, EpochKeys};
use lb_core::sync::mirror::{self, Scope};
use lb_core::sync::own_copy;
use lb_core::sync::pinned;
use lb_core::sync::tabs;
use lb_core::sync::today;
use lb_core::sync::told::{Came, Maker, PhraseInfo};
use lb_core::sync::{history, keyed};
use lb_core::sync::profiles::{self, Profile};
use lb_core::sync::records::Kind;
use lb_core::sync::recovery::{self, RecoveryPhrase};
use lb_core::sync::restore::Restoring;
use lb_core::sync::schedule::{self, Activity, Outcome};
use lb_core::sync::sent;
use lb_core::sync::settings;
use lb_core::sync::spaces;
use lb_core::sync::status;
use lb_core::sync::store::{self, Group, Method, Response};
use lb_core::sync::typed::{OfferStep, Offering};
use serde_json::Value;

/// lb-core's `Crypto` over BoringSSL.
pub struct Bssl;

impl Crypto for Bssl {
    fn random(&self, out: &mut [u8]) {
        bssl_crypto::rand_bytes(out);
    }

    fn sha256(&self, data: &[u8]) -> Key {
        Sha256::hash(data)
    }

    fn hkdf_sha256(&self, ikm: &[u8], salt: &[u8], info: &[u8], out: &mut [u8]) {
        let salt = if salt.is_empty() {
            Salt::None
        } else {
            Salt::NonEmpty(salt)
        };
        HkdfSha256::derive_into(ikm, salt, info, out).expect("sync derives short outputs");
    }

    fn aead_seal(&self, key: &Key, nonce: &[u8; 12], aad: &[u8], plaintext: &[u8]) -> Vec<u8> {
        Chacha20Poly1305::new(key).seal(nonce, plaintext, aad)
    }

    fn aead_open(
        &self,
        key: &Key,
        nonce: &[u8; 12],
        aad: &[u8],
        sealed: &[u8],
    ) -> Option<Vec<u8>> {
        Chacha20Poly1305::new(key).open(nonce, sealed, aad)
    }

    fn x25519_public(&self, private: &Key) -> Key {
        x25519::PrivateKey(*private).to_public()
    }

    fn x25519(&self, private: &Key, peer_public: &Key) -> Option<Key> {
        x25519::PrivateKey(*private).compute_shared_key(peer_public)
    }

    fn pake(&self, initiator: bool, password: &[u8], channel: &[u8]) -> Option<Box<dyn Pake>> {
        let role = if initiator {
            cpace::Role::Initiator
        } else {
            cpace::Role::Responder
        };
        let (message, context) = cpace::Context::new(role, password, channel, &[], &[]);
        Some(Box::new(BsslPake { message, context }))
    }
}

/// One side of BoringSSL's CPace (CPACE-X25519-SHA512).
struct BsslPake {
    message: cpace::Message,
    context: cpace::Context,
}

impl Pake for BsslPake {
    fn message(&self) -> Vec<u8> {
        self.message.to_vec()
    }

    fn finish(self: Box<Self>, peer: &[u8]) -> Option<Vec<u8>> {
        let peer: &cpace::Message = peer.try_into().ok()?;
        self.context.finalize(peer, &[]).ok().map(|key| key.to_vec())
    }
}

/// Whether two sides of CPace agree on a key with the same password and not with another: ""
/// when they do.
fn pake_check() -> String {
    let exchange = |a: &[u8], b: &[u8]| {
        let first = B.pake(true, a, b"channel")?;
        let second = B.pake(false, b, b"channel")?;
        let (m1, m2) = (first.message(), second.message());
        Some((first.finish(&m2)?, second.finish(&m1)?))
    };
    match (exchange(b"12345678", b"12345678"), exchange(b"12345678", b"12345679")) {
        (Some((a, b)), Some((c, d))) if a == b && c != d && a.len() == 64 => String::new(),
        _ => "CPace: the two sides don't agree as they should".into(),
    }
}

#[cxx::bridge(namespace = "lb::core")]
mod ffi {
    struct SyncHeader {
        name: String,
        value: String,
    }

    /// A request to send: `path` is relative to the store's address unless it is absolute.
    struct SyncRequest {
        method: String,
        path: String,
        headers: Vec<SyncHeader>,
        body: Vec<u8>,
    }

    enum SyncStepKind {
        /// Send `request` and pass its answer to the next `next_step`.
        Send,
        /// The check is over: check again in `next_check_ms`.
        Done,
        /// Another device removed this one.
        Removed,
        /// The store has no group and this device hadn't reached it for over a year: sync
        /// stopped, the data stays, and sync is to be set up again (Driver::group_gone).
        GroupGone,
    }

    struct SyncStep {
        kind: SyncStepKind,
        request: SyncRequest,
        next_check_ms: u64,
        /// The check ended without reaching the store.
        unreachable: bool,
        /// The check reached the store, which had no room for this device's changes.
        full: bool,
        /// How far the check has got (driver::Progress): Idle once it is over.
        stage: SyncStage,
        done: u32,
        total: u32,
    }

    /// What a check is doing (driver::Stage).
    enum SyncStage {
        Idle,
        Connecting,
        Receiving,
        Sending,
        Finishing,
    }

    /// The status card's look (status::Look).
    enum SyncLook {
        UpToDate,
        Syncing,
        Problem,
    }

    /// The line under its headline (status::Line).
    enum SyncLine {
        LastSynced,
        NotSyncedYet,
        Connecting,
        Receiving,
        Sending,
        Finishing,
        Unreachable,
        Full,
    }

    /// Settings → Sync's status card (status::Status). `percent`: the bar's fill, -1 for no
    /// bar, -2 for a bar that moves.
    struct SyncStatus {
        look: SyncLook,
        line: SyncLine,
        percent: i32,
        first: bool,
        done: u32,
        total: u32,
    }

    enum SyncJoinKind {
        /// Send `request` (to the route, `join_route`) and pass its answer to the next
        /// `join_step`.
        Send,
        /// Call `join_step` again, with no answer, after `wait_ms`.
        Wait,
        /// In the group: save, and check. Letting a device in: it is in (save).
        Joined,
        /// Joining is over: `failure` says why ("expired", "unreachable", "refused", "wrong_code"
        /// or, letting a device in, "outdated").
        Failed,
        /// Showing a typed code: show `code` (a new one replaces the last), then call
        /// `offer_step` again after `wait_ms`.
        Show,
        /// Showing a typed code: a device typed it. Ask "Add ‹`offer_name`›?"; on yes,
        /// `offer_approve` and call `offer_step` again; on no, `offer_cancel`.
        Ask,
    }

    struct SyncJoinStep {
        kind: SyncJoinKind,
        request: SyncRequest,
        wait_ms: u64,
        failure: String,
        /// The typed code to show ("1234 5678"), for `Show`.
        code: String,
    }

    /// How making a recovery phrase went (`recovery_added`).
    struct SyncRecovery {
        /// The 24 words to show; empty when it didn't work.
        words: Vec<String>,
        /// What takes a token off the store that no phrase of the group has: the old phrase's, or
        /// the new one's when that didn't become the group's. Send it with or without words (an
        /// empty method for none).
        remove_token: SyncRequest,
        /// Why it didn't work: "unreachable" or "refused" (by the store, or because another device
        /// holds the group's phrase in place); "" when it did.
        failure: String,
    }

    /// One epoch's sync key, for the keychain.
    struct SyncEpochKey {
        epoch: u32,
        sync_key: Vec<u8>,
    }

    /// What the keychain keeps for a session: the device's private key, its store token and
    /// every epoch's key.
    struct SyncSecrets {
        device_private_key: Vec<u8>,
        token: Vec<u8>,
        keys: Vec<SyncEpochKey>,
        /// The key of a recovery phrase made here, while this device still needs it
        /// (Engine::phrase); empty for none.
        phrase_key: Vec<u8>,
    }

    /// A page another device sent to this one (lb_core::sync::sent).
    struct SyncSentTab {
        from: String,
        url: String,
        title: String,
        space: String,
        tab: String,
    }

    struct SyncDevice {
        id: String,
        name: String,
        platform: String,
        this_device: bool,
        /// Milliseconds since the Unix epoch; -1 for never.
        last_synced: i64,
        inactive: bool,
        wrong_clock: bool,
        added: SyncCame,
    }

    /// Who made a recovery phrase or let a device in (told::Maker).
    enum SyncMaker {
        Unknown,
        ThisDevice,
        Device,
        Phrase,
    }

    /// Where a phrase or a device came from (told::Came).
    struct SyncCame {
        by: SyncMaker,
        /// For Device: its name, and whether it is still in the group.
        name: String,
        here: bool,
        /// Milliseconds since the Unix epoch; -1 when it isn't known.
        at: i64,
    }

    /// The group's recovery phrase (told::PhraseInfo): an empty `key` for none.
    struct SyncPhrase {
        key: String,
        came: SyncCame,
    }

    /// What this device's user hasn't been told of (told::News).
    struct SyncNews {
        phrase: SyncPhrase,
        devices: Vec<SyncDevice>,
    }

    extern "Rust" {
        type SyncSession;

        /// "" when BoringSSL gives every standard test vector, and its CPace's two sides agree;
        /// otherwise what differs.
        fn sync_crypto_known_answers() -> String;
        /// The header naming this client (`macos/159.0.8154.112-1`) for a request to `path`:
        /// an empty name when that request doesn't carry it (lb-core's `store::client_header`).
        fn sync_client_header(path: &str, platform: &str, release: &str) -> SyncHeader;

        /// A new group, started by this device: a new device key, store token and epoch key.
        fn sync_start_group(
            device: &str,
            name: &str,
            platform: &str,
            now_ms: u64,
        ) -> Box<SyncSession>;
        /// A session from `sync_save`'s state and the keychain's secrets.
        fn sync_load(saved: &str, secrets: &SyncSecrets) -> Box<SyncSession>;
        /// Restoring a group from its recovery phrase as typed (`text`: 24 words, each whole or
        /// by its first four letters) from the sync store at `store_url`, as a new device:
        /// `load_error` is "not_a_phrase" when the words aren't one; otherwise `join_step` runs it
        /// until the session is in the group ("refused" when the phrase opens no group there, or
        /// was replaced or removed).
        fn sync_restore(
            text: &str,
            store_url: &str,
            device: &str,
            name: &str,
            platform: &str,
        ) -> Box<SyncSession>;

        /// Joining a group by typing the 8 digits a device of the group shows (`text`, spaces
        /// allowed), through the sync store at `store_url`: `load_error` is "not_a_code" when
        /// they aren't 8 digits; otherwise `join_step` runs it until the session is in the group.
        fn sync_join_typed(
            text: &str,
            store_url: &str,
            device: &str,
            name: &str,
            platform: &str,
            now_ms: u64,
        ) -> Box<SyncSession>;

        /// Why `sync_load` failed; "" when it didn't.
        fn load_error(self: &SyncSession) -> String;
        fn save(self: &SyncSession) -> String;
        fn secrets(self: &SyncSession) -> SyncSecrets;

        fn start_check(self: &mut SyncSession);
        /// The next step of a check: `status` 0 for no answer (or none yet, right after
        /// `start_check`).
        fn next_step(
            self: &mut SyncSession,
            has_answer: bool,
            status: u16,
            headers: &Vec<SyncHeader>,
            body: &[u8],
            now_ms: u64,
            in_use: bool,
            added_at_ms: u64,
        ) -> SyncStep;
        /// Whether the records changed since the last call.
        fn take_changed(self: &mut SyncSession) -> bool;
        /// Whether this device has read the group's files since it joined or started it
        /// (Driver::has_read).
        fn has_read(self: &SyncSession) -> bool;
        /// Whether the group is gone from the store after this device hadn't reached it for
        /// over a year (Driver::group_gone): sync stopped and Settings → Sync asks for it to be
        /// set up again.
        fn group_gone(self: &SyncSession) -> bool;
        /// Whether this device took the group's records in place of its own, back after over a
        /// year away, and the shell hasn't noted it (Engine::replaced_after_away): it replaces
        /// what its models have with the records before it mirrors them again.
        fn replaced_after_away(self: &SyncSession) -> bool;
        /// The shell has that on disk (Engine::replacement_noted). Whether there is something to
        /// save.
        fn replacement_noted(self: &mut SyncSession) -> bool;
        /// The id each of the device's spaces (each one's id, name and profile's sync id, in
        /// order) takes on meeting the group's spaces (spaces::adopted_ids).
        fn space_ids(
            self: &SyncSession,
            ids: &Vec<String>,
            names: &Vec<String>,
            profiles: &Vec<String>,
        ) -> Vec<String>;

        /// A local edit of one field; `value_json` is the field's JSON value.
        fn edit(
            self: &mut SyncSession,
            id: &str,
            kind: &str,
            field: &str,
            value_json: &str,
            now_ms: u64,
        ) -> bool;
        fn delete_record(self: &mut SyncSession, id: &str, kind: &str, now_ms: u64) -> bool;
        /// A record deleted before is made again here (an extension installed again, a site's
        /// ads choice set again): it comes back, even if another device deleted it
        /// (Engine::revive). False for a record that isn't deleted.
        fn revive(self: &mut SyncSession, id: &str, kind: &str, now_ms: u64) -> bool;
        /// Names device `id` of the group (Engine::rename_device); false when nothing changed.
        fn rename_device(self: &mut SyncSession, id: &str, name: &str, now_ms: u64) -> bool;
        /// The live records of `kind` as a JSON array of `{"id", "fields": {name: value}}`.
        fn records_json(self: &SyncSession, kind: &str) -> String;

        /// A platform's report of its tree (lb_core::sync::mirror, Engine::mirror_local):
        /// `kinds` comma-separated, `nodes_json` its nodes in order (mirror::nodes_to_json's
        /// format), within the records whose `scope_field` is `scope_value_json` ("" for all).
        /// `applied`: the tree after applying `mirror_target`'s, which becomes the base and
        /// sends nothing; otherwise the tree changed here, and what changed since the base goes
        /// up, a node the base had and the tree hasn't deleted. Kinds kept by key send only the
        /// items that changed (a removed one with `delete_record`). Whether there is something
        /// to save now; the base is saved later (`settle_bases`).
        fn mirror_local(
            self: &mut SyncSession,
            kinds: &str,
            scope_field: &str,
            scope_value_json: &str,
            nodes_json: &str,
            applied: bool,
            now_ms: u64,
        ) -> bool;
        /// The base of the tree of `kinds` within the scope (Engine::mirror_base), in
        /// mirror::nodes_to_json's format; "null" without one: it wasn't reported since sync was
        /// turned on or this device joined, and the platform meets the group (the records win
        /// where they have a node, and the rest goes up).
        fn mirror_base(
            self: &SyncSession,
            kinds: &str,
            scope_field: &str,
            scope_value_json: &str,
        ) -> String;
        /// Drops that base, or every mirror's: the model isn't the one it is of
        /// (Engine::forget_base, Engine::forget_bases). Whether there was one, to save.
        fn forget_base(
            self: &mut SyncSession,
            kinds: &str,
            scope_field: &str,
            scope_value_json: &str,
        ) -> bool;
        fn forget_bases(self: &mut SyncSession) -> bool;
        /// Brings the saved bases up to date with the models on disk (Engine::settle_bases):
        /// all of them when every model is `written`.
        fn settle_bases(self: &mut SyncSession, written: bool) -> SyncSettled;
        /// A space's pinned and today tabs here, each in order (in pinned::tabs_to_json's format,
        /// each with its saved sync id, empty for none; "" for a part that doesn't sync here),
        /// reported after a change here or after the records were `applied` (tabs::mirror_tabs):
        /// each gets its id, `others` being the sync ids of the device's other tabs (a part that
        /// doesn't sync, and other spaces'). The tabs with their ids, to keep.
        fn mirror_tabs(
            self: &mut SyncSession,
            space: &str,
            pinned_json: &str,
            today_json: &str,
            others: &Vec<String>,
            applied: bool,
            now_ms: u64,
        ) -> SyncTabsMirrored;
        /// The pinned (or today) tabs of `space` the records describe, in pinned::tabs_to_json's
        /// format (tabs::tabs_target).
        fn tabs_target(self: &SyncSession, space: &str, pinned: bool) -> String;
        /// The deleted profiles this device hasn't confirmed (Engine::unconfirmed_profiles).
        fn unconfirmed_profiles(self: &SyncSession) -> Vec<String>;
        /// Confirms that this device no longer has deleted profile `id`.
        fn confirm_profile_gone(self: &mut SyncSession, id: &str, now_ms: u64) -> bool;
        /// Keeps deleted profile `id` under its derived new id (Engine::renew_profile): the new
        /// id, "" when it isn't deleted.
        fn renew_profile(self: &mut SyncSession, id: &str, now_ms: u64) -> String;
        /// The id each of the device's profiles (ids and names, in order) takes on meeting the
        /// group's (Engine::meet_profiles).
        fn meet_profiles(
            self: &mut SyncSession,
            ids: &Vec<String>,
            names: &Vec<String>,
            now_ms: u64,
        ) -> SyncProfilesMet;
        /// The tree the records describe, in the same format: what the platform applies.
        fn mirror_target(
            self: &SyncSession,
            kinds: &str,
            scope_field: &str,
            scope_value_json: &str,
        ) -> String;

        /// Whether coming to the front checks now, `since_last_ms` after the last check ended
        /// (-1: none has since the browser opened), unless one runs (`checking`;
        /// schedule::check_on_front).
        fn sync_check_on_front(checking: bool, since_last_ms: i64) -> bool;
        /// The status card for a check at `stage` (`done` of `total` while receiving), on a device
        /// that has read the group (`has_read`), has synced (`synced`), and whose last check
        /// didn't reach the store (`unreachable`) or found no room (`full`) (status::status).
        fn sync_status(
            stage: SyncStage,
            done: u32,
            total: u32,
            has_read: bool,
            synced: bool,
            unreachable: bool,
            full: bool,
        ) -> SyncStatus;
        /// For each synced tab (`wanted_ids` and `wanted_links`), the index of the device's tab it
        /// is among `live_ids` and `live_links` (empty id: none saved yet), or -1 for one to add
        /// (tabs::matching).
        fn sync_tabs_matching(
            live_ids: &Vec<String>,
            live_links: &Vec<String>,
            wanted_ids: &Vec<String>,
            wanted_links: &Vec<String>,
        ) -> Vec<i64>;
        /// Which of a window's today tabs in groups (their sync ids, in order) need a new id
        /// (today::needs_new_ids).
        fn sync_today_needs_new_ids(ids: &Vec<String>) -> Vec<bool>;
        /// A profile's items of `kind` (a kind kept by key: `setting`, `address`,
        /// `history_visit`, `extension`), keyed::to_json's format, as the mirror's nodes.
        fn sync_keyed_nodes(kind: &str, profile: &str, items_json: &str) -> String;
        /// The items of `kind` (kept by key, or `setting`) that a mirror's nodes (its base) have,
        /// in keyed::to_json's format.
        fn sync_keyed_items(kind: &str, nodes_json: &str) -> String;
        /// The record id of a profile's item `key` of `kind` (keyed::record_id).
        fn sync_keyed_id(kind: &str, profile: &str, key: &str) -> String;
        /// The items of `local_json` the model has, as in `model_json` (keyed::in_model): what a
        /// mirror whose model answers later reports as applied.
        fn sync_keyed_in_model(local_json: &str, model_json: &str) -> String;
        /// Those it hasn't, each with what it has instead (keyed::awaited), for
        /// `sync_keyed_changed`.
        fn sync_keyed_awaited(local_json: &str, model_json: &str) -> String;
        /// What changed in a profile's items of `kind` here since they last went up or came
        /// down, at `now_ms` (keyed::changed_awaiting).
        fn sync_keyed_changed(
            kind: &str,
            known_json: &str,
            local_json: &str,
            model_json: &str,
            awaited_json: &str,
            now_ms: i64,
        ) -> SyncSettingsChanged;
        /// Whether the items here aren't of the model the base (`known_json`) is of: its store
        /// was lost (keyed::lost).
        fn sync_keyed_lost(kind: &str, known_json: &str, local_json: &str) -> bool;
        /// What makes a profile's items of `kind` here (`local_json`) and the mirror's target for
        /// them (`target_json`, its nodes) agree at `now_ms` (keyed::plan; history::plan for
        /// `history_visit`, keyed::plan_addresses for `address`).
        fn sync_keyed_plan(
            kind: &str,
            local_json: &str,
            target_json: &str,
            meeting: bool,
            now_ms: i64,
        ) -> SyncKeyedPlan;
        /// A history visit's key and the start of the window of visits that sync
        /// (history::key, history::window_start).
        fn sync_history_key(url: &str, time_ms: i64) -> String;
        fn sync_history_window_start(now_ms: i64) -> i64;
        /// A device name as typed, as it would be kept (engine::clean_device_name); "" for none.
        fn sync_clean_device_name(name: &str) -> String;
        /// Whether joining asks what to do with this device's own data (own_copy::asks).
        fn sync_own_copy_asks(
            profiles: u32,
            spaces: u32,
            bookmarks: u32,
            pinned: u32,
            archived: u32,
        ) -> bool;
        /// own_copy::sends_own_copy over the kept state (`state` "": not replacing; `profile`
        /// "": a mirror of every profile; `space` "": not one of a space's): whether the mirror
        /// sends its copy up.
        fn sync_own_copy_sends(state: &str, mirror: &str, profile: &str, space: &str) -> bool;
        /// own_copy::took_groups_copy and own_copy::met_spaces: the state to keep ("" when not
        /// replacing).
        fn sync_own_copy_took(state: &str, mirror: &str) -> String;
        fn sync_own_copy_met_spaces(state: &str, spaces: &Vec<String>) -> String;
        /// own_copy::met_profiles_in: the state to keep ("" when not replacing).
        fn sync_own_copy_met_profiles(state: &str, target_json: &str) -> String;
        /// own_copy::group_had.
        fn sync_own_copy_group_had(state: &str, profile: &str) -> bool;
        /// The device's profiles (each one's id and name, in order) as the mirror's nodes.
        fn sync_profile_nodes(ids: &Vec<String>, names: &Vec<String>) -> String;
        /// What changes the device's profiles to match the mirror's target (profiles::changes).
        fn sync_profile_changes(
            ids: &Vec<String>,
            names: &Vec<String>,
            target_json: &str,
        ) -> SyncProfileChanges;
        /// A profile's settings (`settings_json`, settings::to_json's format) as the mirror's
        /// nodes, `profile` its sync id.
        fn sync_setting_nodes(profile: &str, settings_json: &str) -> String;
        /// The record id of a profile's setting `key` (settings::record_id).
        fn sync_setting_id(profile: &str, key: &str) -> String;
        /// What changed in a profile's settings here (`local_json`) since they last went up or came
        /// down (`known_json`), both in settings::to_json's format, `unchosen` the keys of those
        /// nobody chose here (settings::changed).
        fn sync_settings_changed(
            known_json: &str,
            local_json: &str,
            unchosen: &Vec<String>,
        ) -> SyncSettingsChanged;
        /// Whether the search engine is the user's again (settings::shows_again): it meets the
        /// group's.
        fn sync_settings_show_again(known_json: &str, local_json: &str) -> bool;
        /// The search engine's value while an extension or a policy sets it (settings::held).
        fn sync_setting_held() -> String;
        /// What makes a profile's settings here (`local_json`) and the mirror's target for them
        /// (`target_json`, its nodes) agree (settings::plan).
        fn sync_settings_plan(
            local_json: &str,
            target_json: &str,
            meeting: bool,
            unchosen: &Vec<String>,
        ) -> SyncSettingsPlan;

        fn devices(self: &SyncSession, now_ms: u64) -> Vec<SyncDevice>;
        /// Sends a page to the group's device `to` as the new record `id`: its link and title,
        /// the space it was sent from and the tab's sync id. False when it can't go there.
        #[allow(clippy::too_many_arguments)]
        fn send_tab(
            self: &mut SyncSession,
            id: &str,
            to: &str,
            url: &str,
            title: &str,
            space: &str,
            tab: &str,
            now_ms: u64,
        ) -> bool;
        /// The pages sent to this device, oldest first; their records are deleted.
        fn take_sent_tabs(self: &mut SyncSession, now_ms: u64) -> Vec<SyncSentTab>;
        /// Removes another device; answers the store token hash to take off the store ("" for
        /// none). The next check starts a new epoch without it, and without the group's recovery
        /// phrase, which ends.
        fn remove_device(self: &mut SyncSession, id: &str, now_ms: u64) -> String;
        /// `remove_device` for one a notice is about: nothing when it left meanwhile.
        fn remove_told_of(self: &mut SyncSession, id: &str, now_ms: u64) -> String;
        /// Turning sync off here: the next check says so on the store.
        fn leave(self: &mut SyncSession, now_ms: u64);
        /// Whether sync is being turned off here, as the saved state says too (Engine::leave).
        fn is_leaving(self: &SyncSession) -> bool;

        /// What takes a device's token off the store: another's (a hash from `remove_device`),
        /// or this device's own when `token_hash` is "" (turning sync off). The last token going
        /// deletes the group.
        fn remove_token_request(self: &SyncSession, token_hash: &str) -> SyncRequest;
        /// Whether this is the group's only device left.
        fn only_device(self: &SyncSession, now_ms: u64) -> bool;

        /// The group's recovery phrase, where and when it was made.
        fn phrase(self: &SyncSession, now_ms: u64) -> SyncPhrase;
        /// The phrase made and the devices let in elsewhere that this device's user hasn't been
        /// told of, and telling: whether that changed anything, to save.
        fn news(self: &SyncSession, now_ms: u64) -> SyncNews;
        fn tell_phrase(self: &mut SyncSession, key: &str) -> bool;
        fn tell_devices(self: &mut SyncSession, ids: &Vec<String>) -> bool;
        /// Whether `words`, a phrase made here, are still the group's: neither a newer phrase nor
        /// a device's removal ended it.
        fn is_the_groups_phrase(self: &SyncSession, words: &Vec<String>) -> bool;
        /// Making a recovery phrase (or a new one replacing the last): what lets its token in on
        /// the store, to send and pass the answer to `recovery_added` (an empty method when sync
        /// isn't on).
        fn recovery_start(self: &mut SyncSession) -> SyncRequest;
        /// The store's answer to `recovery_start`'s request (`has_answer` false for none): on
        /// success the group's next epoch is sealed to the phrase, and the words come back.
        fn recovery_added(
            self: &mut SyncSession,
            has_answer: bool,
            status: u16,
            headers: &Vec<SyncHeader>,
            body: &[u8],
            now_ms: u64,
        ) -> SyncRecovery;
        /// Removing the group's phrase: what takes its token off the store (an empty method for
        /// none). The next check starts an epoch that isn't sealed to it. With a `key`, only when
        /// the group's is still that one; "" for whichever it has.
        fn recovery_remove(self: &mut SyncSession, key: &str, now_ms: u64) -> SyncRequest;

        /// The sync store a joining session's requests go to; once joined, the group's.
        fn join_route(self: &SyncSession) -> String;
        /// The user cancelled restoring: what takes the token it added off the store, to send
        /// whatever the answer (an empty method for nothing). Restoring ends; `join_step` then
        /// fails.
        fn restore_cancel(self: &mut SyncSession) -> SyncRequest;
        /// The next step of joining: `has_answer` false after a wait (or none yet).
        fn join_step(
            self: &mut SyncSession,
            has_answer: bool,
            status: u16,
            headers: &Vec<SyncHeader>,
            body: &[u8],
            now_ms: u64,
        ) -> SyncJoinStep;

        /// Adding a device by showing a typed code, `store_url` being the group's route; false
        /// when sync isn't on. `offer_step` runs it.
        fn offer_start(self: &mut SyncSession, store_url: &str, now_ms: u64) -> bool;
        /// The next step of showing the code and letting the device that types it in, as
        /// `join_step`'s, with `Show` and `Ask`.
        fn offer_step(
            self: &mut SyncSession,
            has_answer: bool,
            status: u16,
            headers: &Vec<SyncHeader>,
            body: &[u8],
            now_ms: u64,
        ) -> SyncJoinStep;
        /// Whether the step to send now lets the new device in, or one before it may have: the
        /// session is to be saved before it goes out, so that quitting meanwhile doesn't lose the
        /// device, and again when it no longer is.
        fn is_letting_in(self: &SyncSession) -> bool;
        /// The name of the device that typed the code.
        fn offer_name(self: &SyncSession) -> String;
        /// Its platform ("macos", "android", …).
        fn offer_platform(self: &SyncSession) -> String;
        /// On "Add ‹device›?" yes.
        fn offer_approve(self: &mut SyncSession);
        /// Stops showing the code: what clears its slot, to send whatever the answer (an empty
        /// method for nothing).
        fn offer_cancel(self: &mut SyncSession, now_ms: u64) -> SyncRequest;
    }

    /// tabs::mirror_tabs's answer: each part's tabs with their ids (pinned::tabs_to_json's
    /// format, "" for a part that doesn't sync), and whether the state changed.
    struct SyncTabsMirrored {
        pinned_json: String,
        today_json: String,
        changed: bool,
    }

    /// Engine::meet_profiles's answer: each profile's id, and whether the state changed.
    struct SyncProfilesMet {
        ids: Vec<String>,
        changed: bool,
    }

    /// engine::Settled: whether the state changed, to save, and whether to ask again later.
    struct SyncSettled {
        save: bool,
        again: bool,
    }

    /// What a device does to its profiles so they match the records (profiles::changes):
    /// profiles to make (`create_ids`, `create_names`) and its profiles to rename (indexes into
    /// the profiles given, `rename_to` their names).
    struct SyncProfileChanges {
        create_ids: Vec<String>,
        create_names: Vec<String>,
        rename: Vec<i64>,
        rename_to: Vec<String>,
    }

    /// settings::Plan: the settings to set here (`apply_json`, settings::to_json's format), to
    /// remove here (their keys) and to send up (`upload_json`).
    struct SyncSettingsPlan {
        apply_json: String,
        remove: Vec<String>,
        upload_json: String,
    }

    /// keyed::Plan (history::Plan): the items to set here (`apply_json`, keyed::to_json's
    /// format), to remove here (their keys), to send up (`upload_json`) and whose records go
    /// (`twins`: addresses equal to another one's).
    struct SyncKeyedPlan {
        apply_json: String,
        remove: Vec<String>,
        upload_json: String,
        twins: Vec<String>,
    }

    /// settings::Changed (keyed::changed, for every kind kept by key): the items to send up
    /// (`set_json`) and the keys of those removed.
    struct SyncSettingsChanged {
        set_json: String,
        gone: Vec<String>,
    }
}

use ffi::{
    SyncCame, SyncDevice, SyncEpochKey, SyncHeader, SyncJoinKind, SyncJoinStep, SyncMaker,
    SyncNews, SyncPhrase, SyncRecovery, SyncRequest, SyncSecrets, SyncSentTab, SyncStep,
    SyncStepKind,
};

const B: &Bssl = &Bssl;

pub struct SyncSession {
    driver: Option<Driver>,
    error: String,
    activity: Activity,
    /// Checks in a row that couldn't reach the route: each waits longer before the next
    /// (lb-core's `schedule::UNREACHABLE_RETRY_MILLIS`).
    misses: u32,
    /// This device joining a group, until it is in it.
    joining: Option<Joining>,
    /// The group's route once joined.
    joined_route: String,
    /// A typed code this device shows, for a new device.
    offering: Option<Offering>,
    /// This device restoring a group from its recovery phrase, until it is in it.
    restoring: Option<Restoring>,
    /// A recovery phrase being made, until the store let its token in.
    phrase: Option<RecoveryPhrase>,
}

fn sync_check_on_front(checking: bool, since_last_ms: i64) -> bool {
    schedule::check_on_front(checking, u64::try_from(since_last_ms).ok())
}

fn stage_of(stage: Stage) -> ffi::SyncStage {
    match stage {
        Stage::Idle => ffi::SyncStage::Idle,
        Stage::Connecting => ffi::SyncStage::Connecting,
        Stage::Receiving => ffi::SyncStage::Receiving,
        Stage::Sending => ffi::SyncStage::Sending,
        Stage::Finishing => ffi::SyncStage::Finishing,
    }
}

fn sync_status(
    stage: ffi::SyncStage,
    done: u32,
    total: u32,
    has_read: bool,
    synced: bool,
    unreachable: bool,
    full: bool,
) -> ffi::SyncStatus {
    let stage = match stage {
        ffi::SyncStage::Connecting => Stage::Connecting,
        ffi::SyncStage::Receiving => Stage::Receiving,
        ffi::SyncStage::Sending => Stage::Sending,
        ffi::SyncStage::Finishing => Stage::Finishing,
        _ => Stage::Idle,
    };
    let note = if unreachable {
        status::Note::Unreachable
    } else if full {
        status::Note::Full
    } else {
        status::Note::Through
    };
    let s = status::status(Progress { stage, done, total }, has_read, synced, note);
    ffi::SyncStatus {
        look: match s.look {
            status::Look::UpToDate => ffi::SyncLook::UpToDate,
            status::Look::Syncing => ffi::SyncLook::Syncing,
            status::Look::Problem => ffi::SyncLook::Problem,
        },
        line: match s.line {
            status::Line::LastSynced => ffi::SyncLine::LastSynced,
            status::Line::NotSyncedYet => ffi::SyncLine::NotSyncedYet,
            status::Line::Connecting => ffi::SyncLine::Connecting,
            status::Line::Receiving => ffi::SyncLine::Receiving,
            status::Line::Sending => ffi::SyncLine::Sending,
            status::Line::Finishing => ffi::SyncLine::Finishing,
            status::Line::Unreachable => ffi::SyncLine::Unreachable,
            status::Line::Full => ffi::SyncLine::Full,
        },
        percent: match s.bar {
            status::Bar::None => -1,
            status::Bar::Moving => -2,
            status::Bar::Filled(p) => i32::from(p),
        },
        first: s.first,
        done: s.done,
        total: s.total,
    }
}

fn profiles_of(ids: &[String], names: &[String]) -> Vec<Profile> {
    ids.iter()
        .zip(names)
        .map(|(id, name)| Profile {
            id: id.clone(),
            name: name.clone(),
        })
        .collect()
}

fn target_profiles(target_json: &str) -> Vec<Profile> {
    profiles::from_nodes(&mirror::nodes_from_json(target_json).unwrap_or_default())
}

fn sync_tabs_matching(
    live_ids: &Vec<String>,
    live_links: &Vec<String>,
    wanted_ids: &Vec<String>,
    wanted_links: &Vec<String>,
) -> Vec<i64> {
    let zip = |ids: &Vec<String>, links: &Vec<String>| -> Vec<(String, String)> {
        ids.iter().cloned().zip(links.iter().cloned()).collect()
    };
    tabs::matching(&zip(live_ids, live_links), &zip(wanted_ids, wanted_links))
        .into_iter()
        .map(|i| i.map_or(-1, |i| i as i64))
        .collect()
}

fn sync_today_needs_new_ids(ids: &Vec<String>) -> Vec<bool> {
    today::needs_new_ids(ids)
}

fn sync_keyed_nodes(kind: &str, profile: &str, items_json: &str) -> String {
    let items = keyed::from_json(items_json).unwrap_or_default();
    mirror::nodes_to_json(&keyed::to_nodes(B, &Kind::from_name(kind), profile, &items))
}

fn sync_keyed_items(kind: &str, nodes_json: &str) -> String {
    let nodes = mirror::nodes_from_json(nodes_json).unwrap_or_default();
    keyed::to_json(&keyed::from_nodes(&Kind::from_name(kind), &nodes))
}

fn sync_keyed_id(kind: &str, profile: &str, key: &str) -> String {
    keyed::record_id(B, &Kind::from_name(kind), profile, key)
}

fn sync_keyed_in_model(local_json: &str, model_json: &str) -> String {
    let local = keyed::from_json(local_json).unwrap_or_default();
    let model = keyed::from_json(model_json).unwrap_or_default();
    keyed::to_json(&keyed::in_model(&local, &model))
}

fn sync_keyed_awaited(local_json: &str, model_json: &str) -> String {
    let local = keyed::from_json(local_json).unwrap_or_default();
    let model = keyed::from_json(model_json).unwrap_or_default();
    keyed::to_json(&keyed::awaited(&local, &model))
}

fn sync_keyed_changed(
    kind: &str,
    known_json: &str,
    local_json: &str,
    model_json: &str,
    awaited_json: &str,
    now_ms: i64,
) -> ffi::SyncSettingsChanged {
    let known = keyed::from_json(known_json).unwrap_or_default();
    let local = keyed::from_json(local_json).unwrap_or_default();
    let model = keyed::from_json(model_json).unwrap_or_default();
    let awaited = keyed::awaited_from_json(awaited_json).unwrap_or_default();
    let changed = keyed::changed_awaiting(
        &Kind::from_name(kind),
        &known,
        &local,
        &model,
        &awaited,
        u64::try_from(now_ms).unwrap_or(0),
    );
    ffi::SyncSettingsChanged {
        set_json: keyed::to_json(&changed.set),
        gone: changed.gone,
    }
}

fn sync_keyed_lost(kind: &str, known_json: &str, local_json: &str) -> bool {
    let known = keyed::from_json(known_json).unwrap_or_default();
    let local = keyed::from_json(local_json).unwrap_or_default();
    keyed::lost(&Kind::from_name(kind), &known, &local)
}

fn sync_keyed_plan(
    kind: &str,
    local_json: &str,
    target_json: &str,
    meeting: bool,
    now_ms: i64,
) -> ffi::SyncKeyedPlan {
    let kind = Kind::from_name(kind);
    let local = keyed::from_json(local_json).unwrap_or_default();
    let nodes = mirror::nodes_from_json(target_json).unwrap_or_default();
    let target = keyed::from_nodes(&kind, &nodes);
    let (plan, twins) = match kind {
        Kind::HistoryVisit => (history::plan(&local, &target, meeting, now_ms), vec![]),
        Kind::Address => keyed::plan_addresses(&local, &target, meeting),
        _ => (keyed::plan(&local, &target, meeting), vec![]),
    };
    ffi::SyncKeyedPlan {
        apply_json: keyed::to_json(&plan.apply),
        remove: plan.remove,
        upload_json: keyed::to_json(&plan.upload),
        twins,
    }
}

fn sync_history_key(url: &str, time_ms: i64) -> String {
    history::key(url, time_ms)
}

fn sync_history_window_start(now_ms: i64) -> i64 {
    history::window_start(now_ms)
}

fn sync_clean_device_name(name: &str) -> String {
    lb_core::sync::engine::clean_device_name(name).unwrap_or_default()
}

fn sync_own_copy_asks(profiles: u32, spaces: u32, bookmarks: u32, pinned: u32, archived: u32) -> bool {
    own_copy::asks(&own_copy::OwnData {
        profiles,
        spaces,
        bookmarks,
        pinned,
        archived,
    })
}

fn some_text(text: &str) -> Option<&str> {
    (!text.is_empty()).then_some(text)
}

fn sync_own_copy_sends(state: &str, mirror: &str, profile: &str, space: &str) -> bool {
    own_copy::sends_own_copy(
        some_text(state),
        mirror,
        some_text(profile),
        some_text(space),
    )
}

fn sync_own_copy_took(state: &str, mirror: &str) -> String {
    own_copy::took_groups_copy(some_text(state), mirror).unwrap_or_default()
}

fn sync_own_copy_met_spaces(state: &str, spaces: &Vec<String>) -> String {
    own_copy::met_spaces(some_text(state), spaces).unwrap_or_default()
}

fn sync_own_copy_met_profiles(state: &str, target_json: &str) -> String {
    own_copy::met_profiles_in(some_text(state), target_json).unwrap_or_default()
}

fn sync_own_copy_group_had(state: &str, profile: &str) -> bool {
    own_copy::group_had(some_text(state), profile)
}

fn sync_profile_nodes(ids: &Vec<String>, names: &Vec<String>) -> String {
    mirror::nodes_to_json(&profiles::to_nodes(&profiles_of(ids, names)))
}

fn sync_profile_changes(
    ids: &Vec<String>,
    names: &Vec<String>,
    target_json: &str,
) -> ffi::SyncProfileChanges {
    let c = profiles::changes(&profiles_of(ids, names), &target_profiles(target_json));
    ffi::SyncProfileChanges {
        create_ids: c.create.iter().map(|p| p.id.clone()).collect(),
        create_names: c.create.into_iter().map(|p| p.name).collect(),
        rename: c.rename.iter().map(|(i, _)| *i as i64).collect(),
        rename_to: c.rename.into_iter().map(|(_, name)| name).collect(),
    }
}

fn sync_setting_nodes(profile: &str, settings_json: &str) -> String {
    let local = settings::from_json(settings_json).unwrap_or_default();
    mirror::nodes_to_json(&settings::to_nodes(B, profile, &local))
}

fn sync_setting_id(profile: &str, key: &str) -> String {
    settings::record_id(B, profile, key)
}

fn sync_settings_plan(
    local_json: &str,
    target_json: &str,
    meeting: bool,
    unchosen: &Vec<String>,
) -> ffi::SyncSettingsPlan {
    let local = settings::from_json(local_json).unwrap_or_default();
    let target = settings::from_nodes(&mirror::nodes_from_json(target_json).unwrap_or_default());
    let plan = settings::plan(&local, &target, meeting, &unchosen.iter().cloned().collect());
    ffi::SyncSettingsPlan {
        apply_json: settings::to_json(&plan.apply),
        remove: plan.remove,
        upload_json: settings::to_json(&plan.upload),
    }
}

fn sync_settings_show_again(known_json: &str, local_json: &str) -> bool {
    let known = settings::from_json(known_json).unwrap_or_default();
    let local = settings::from_json(local_json).unwrap_or_default();
    settings::shows_again(&known, &local)
}

fn sync_setting_held() -> String {
    settings::held().to_string()
}

fn sync_settings_changed(
    known_json: &str,
    local_json: &str,
    unchosen: &Vec<String>,
) -> ffi::SyncSettingsChanged {
    let known = settings::from_json(known_json).unwrap_or_default();
    let local = settings::from_json(local_json).unwrap_or_default();
    let changed = settings::changed(&known, &local, &unchosen.iter().cloned().collect());
    ffi::SyncSettingsChanged {
        set_json: settings::to_json(&changed.set),
        gone: changed.gone,
    }
}

fn sync_client_header(path: &str, platform: &str, release: &str) -> ffi::SyncHeader {
    let (name, value) = lb_core::sync::store::client_header(path, platform, release)
        .unwrap_or_default();
    ffi::SyncHeader { name, value }
}

fn sync_crypto_known_answers() -> String {
    crypto::known_answers(B)
        .and_then(|()| crypto::format_vectors(B))
        .err()
        .unwrap_or_else(pake_check)
}

fn sync_start_group(device: &str, name: &str, platform: &str, now_ms: u64) -> Box<SyncSession> {
    let (token, token_hash) = driver::new_device_token(B);
    let mut engine = Engine::new(device, DeviceKey::generate(B), EpochKeys::generate(B, 1));
    engine.register(name, platform, &token_hash, now_ms);
    let group = Group {
        id: store::new_group_id(B),
        token,
    };
    Box::new(SyncSession {
        driver: Some(Driver::new(engine, group, false)),
        error: String::new(),
        activity: Activity::InUse,
        misses: 0,
        joining: None,
        joined_route: String::new(),
        offering: None,
        restoring: None,
        phrase: None,
    })
}

fn key32(bytes: &[u8]) -> Option<Key> {
    bytes.try_into().ok()
}

fn sync_load(saved: &str, secrets: &SyncSecrets) -> Box<SyncSession> {
    let fail = |error: &str| {
        Box::new(SyncSession {
            driver: None,
            error: error.to_string(),
            activity: Activity::InUse,
            misses: 0,
                joining: None,
            joined_route: String::new(),
            offering: None,
            restoring: None,
            phrase: None,
        })
    };
    let (Some(private), Some(token)) = (
        key32(&secrets.device_private_key),
        key32(&secrets.token),
    ) else {
        return fail("secrets");
    };
    let mut keys = Vec::new();
    for k in &secrets.keys {
        let Some(sync_key) = key32(&k.sync_key) else {
            return fail("secrets");
        };
        keys.push(EpochKeys::derive(B, k.epoch, sync_key));
    }
    match Driver::load(saved, DeviceKey::from_private(B, private), keys, token) {
        Ok(mut driver) => Box::new(SyncSession {
            driver: {
                if let Some(phrase) = key32(&secrets.phrase_key) {
                    driver
                        .engine_mut()
                        .keep_phrase(&DeviceKey::from_private(B, phrase));
                }
                Some(driver)
            },
            error: String::new(),
            activity: Activity::InUse,
            misses: 0,
                joining: None,
            joined_route: String::new(),
            offering: None,
            restoring: None,
            phrase: None,
        }),
        Err(err) => fail(&err.0),
    }
}

fn sync_join_typed(
    text: &str,
    store_url: &str,
    device: &str,
    name: &str,
    platform: &str,
    now_ms: u64,
) -> Box<SyncSession> {
    let (joining, error) = match Joining::typed(B, text, store_url, device, name, platform, now_ms)
    {
        Ok(j) => (Some(j), String::new()),
        Err(_) => (None, "not_a_code".to_string()),
    };
    Box::new(SyncSession {
        driver: None,
        error,
        activity: Activity::InUse,
        misses: 0,
        joining,
        joined_route: String::new(),
        offering: None,
        restoring: None,
        phrase: None,
    })
}

fn sync_restore(
    text: &str,
    store_url: &str,
    device: &str,
    name: &str,
    platform: &str,
) -> Box<SyncSession> {
    let (restoring, error) = match Restoring::new(B, text, store_url, device, name, platform) {
        Ok(r) => (Some(r), String::new()),
        Err(_) => (None, "not_a_phrase".to_string()),
    };
    Box::new(SyncSession {
        driver: None,
        error,
        activity: Activity::InUse,
        misses: 0,
        joining: None,
        joined_route: String::new(),
        offering: None,
        restoring,
        phrase: None,
    })
}

fn answer_of(has_answer: bool, status: u16, headers: &[SyncHeader], body: &[u8]) -> Option<Response> {
    has_answer.then(|| Response {
        status,
        headers: headers
            .iter()
            .map(|h| (h.name.clone(), h.value.clone()))
            .collect(),
        body: body.to_vec(),
    })
}

fn join_step_of(kind: SyncJoinKind, request: SyncRequest, wait_ms: u64, failure: &str) -> SyncJoinStep {
    SyncJoinStep {
        kind,
        request,
        wait_ms,
        failure: failure.to_string(),
        code: String::new(),
    }
}

fn failure_name(why: JoinFailure) -> &'static str {
    match why {
        JoinFailure::Expired => "expired",
        JoinFailure::Unreachable => "unreachable",
        JoinFailure::Refused => "refused",
        JoinFailure::WrongCode => "wrong_code",
        JoinFailure::Outdated => "outdated",
    }
}

fn to_ms(at: Option<u64>) -> i64 {
    at.and_then(|t| i64::try_from(t).ok()).unwrap_or(-1)
}

fn to_came(came: Came) -> SyncCame {
    let (by, name, here) = match came.by {
        Maker::Unknown => (SyncMaker::Unknown, String::new(), false),
        Maker::ThisDevice => (SyncMaker::ThisDevice, String::new(), true),
        Maker::Device { name, here } => (SyncMaker::Device, name, here),
        Maker::Phrase => (SyncMaker::Phrase, String::new(), false),
    };
    SyncCame {
        by,
        name,
        here,
        at: to_ms(came.at),
    }
}

/// `None` as one with no key.
fn to_phrase(info: Option<PhraseInfo>) -> SyncPhrase {
    let (key, came) = match info {
        Some(info) => (info.key, info.came),
        None => Default::default(),
    };
    SyncPhrase {
        key,
        came: to_came(came),
    }
}

fn to_device(info: DeviceInfo) -> SyncDevice {
    SyncDevice {
        id: info.id,
        name: info.name,
        platform: info.platform,
        this_device: info.this_device,
        last_synced: to_ms(info.last_synced),
        inactive: info.inactive,
        wrong_clock: info.wrong_clock,
        added: to_came(info.added),
    }
}

fn empty_request() -> SyncRequest {
    SyncRequest {
        method: String::new(),
        path: String::new(),
        headers: vec![],
        body: vec![],
    }
}

fn to_request(r: store::Request) -> SyncRequest {
    SyncRequest {
        method: method_name(r.method),
        path: r.path,
        headers: r
            .headers
            .into_iter()
            .map(|(name, value)| SyncHeader { name, value })
            .collect(),
        body: r.body,
    }
}

/// The engine's name for a mirror, as SyncService's MirrorTargets names it: its kinds and scope.
fn mirror_name(kinds: &str, scope_field: &str, scope_value_json: &str) -> String {
    format!("{kinds}|{scope_field}|{scope_value_json}")
}

fn parse_kinds(kinds: &str) -> Vec<Kind> {
    kinds
        .split(',')
        .filter(|k| !k.is_empty())
        .map(Kind::from_name)
        .collect()
}

fn method_name(m: Method) -> String {
    m.as_str().to_string()
}

impl SyncSession {
    fn load_error(&self) -> String {
        self.error.clone()
    }

    fn save(&self) -> String {
        self.driver.as_ref().map(Driver::save).unwrap_or_default()
    }

    fn secrets(&self) -> SyncSecrets {
        let Some(d) = &self.driver else {
            return SyncSecrets {
                device_private_key: vec![],
                token: vec![],
                keys: vec![],
                phrase_key: vec![],
            };
        };
        SyncSecrets {
            device_private_key: d.engine().device_key().private.to_vec(),
            token: d.group().token.to_vec(),
            keys: d
                .engine()
                .all_keys()
                .into_iter()
                .map(|k| SyncEpochKey {
                    epoch: k.epoch,
                    sync_key: k.sync_key.to_vec(),
                })
                .collect(),
            phrase_key: d
                .engine()
                .phrase()
                .map(|key| key.private.to_vec())
                .unwrap_or_default(),
        }
    }

    fn start_check(&mut self) {
        if let Some(d) = &mut self.driver {
            d.start();
        }
    }

    fn next_step(
        &mut self,
        has_answer: bool,
        status: u16,
        headers: &Vec<SyncHeader>,
        body: &[u8],
        now_ms: u64,
        in_use: bool,
        added_at_ms: u64,
    ) -> SyncStep {
        // added_at_ms 0: this device hasn't let a new one in since it started.
        self.activity =
            schedule::activity(in_use, (added_at_ms != 0).then_some(added_at_ms), now_ms);
        let misses = self.misses;
        let done = |outcome: Outcome, activity: Activity| SyncStep {
            kind: SyncStepKind::Done,
            request: SyncRequest {
                method: String::new(),
                path: String::new(),
                headers: vec![],
                body: vec![],
            },
            next_check_ms: schedule::next_check(activity, outcome, misses),
            unreachable: outcome == Outcome::Unreachable,
            full: outcome == Outcome::Full,
            stage: ffi::SyncStage::Idle,
            done: 0,
            total: 0,
        };
        let Some(d) = &mut self.driver else {
            return done(Outcome::Unreachable, self.activity);
        };
        let answer = has_answer.then(|| Response {
            status,
            headers: headers
                .iter()
                .map(|h| (h.name.clone(), h.value.clone()))
                .collect(),
            body: body.to_vec(),
        });
        match d.next(B, answer, now_ms) {
            Step::Send(r) => SyncStep {
                kind: SyncStepKind::Send,
                request: SyncRequest {
                    method: method_name(r.method),
                    path: r.path,
                    headers: r
                        .headers
                        .into_iter()
                        .map(|(name, value)| SyncHeader { name, value })
                        .collect(),
                    body: r.body,
                },
                next_check_ms: 0,
                unreachable: false,
                full: false,
                stage: stage_of(d.progress().stage),
                done: d.progress().done,
                total: d.progress().total,
            },
            Step::Done(outcome) => {
                let step = done(outcome, self.activity);
                self.misses = if outcome == Outcome::Unreachable {
                    misses.saturating_add(1)
                } else {
                    0
                };
                step
            }
            Step::Removed => SyncStep {
                kind: SyncStepKind::Removed,
                ..done(Outcome::Checked, self.activity)
            },
            Step::GroupGone => SyncStep {
                kind: SyncStepKind::GroupGone,
                ..done(Outcome::Checked, self.activity)
            },
        }
    }

    fn take_changed(&mut self) -> bool {
        self.driver.as_mut().is_some_and(Driver::take_changed)
    }

    fn has_read(&self) -> bool {
        self.driver.as_ref().is_some_and(Driver::has_read)
    }

    fn group_gone(&self) -> bool {
        self.driver.as_ref().is_some_and(Driver::group_gone)
    }

    fn replaced_after_away(&self) -> bool {
        self.driver
            .as_ref()
            .is_some_and(|d| d.engine().replaced_after_away())
    }

    fn replacement_noted(&mut self) -> bool {
        self.driver
            .as_mut()
            .is_some_and(|d| d.engine_mut().replacement_noted())
    }

    fn space_ids(
        &self,
        ids: &Vec<String>,
        names: &Vec<String>,
        profiles: &Vec<String>,
    ) -> Vec<String> {
        let local: Vec<spaces::Space> = ids
            .iter()
            .zip(names)
            .zip(profiles)
            .map(|((id, name), profile)| spaces::Space {
                id: id.clone(),
                name: name.clone(),
                profile: profile.clone(),
            })
            .collect();
        match &self.driver {
            Some(d) => spaces::adopted_ids(&local, d.engine().records()),
            None => ids.clone(),
        }
    }

    fn edit(&mut self, id: &str, kind: &str, field: &str, value_json: &str, now_ms: u64) -> bool {
        let (Some(d), Ok(value)) = (&mut self.driver, serde_json::from_str::<Value>(value_json))
        else {
            return false;
        };
        d.engine_mut()
            .edit(id, Kind::from_name(kind), field, value, now_ms)
    }

    fn rename_device(&mut self, id: &str, name: &str, now_ms: u64) -> bool {
        self.driver
            .as_mut()
            .is_some_and(|d| d.engine_mut().rename_device(id, name, now_ms))
    }

    fn delete_record(&mut self, id: &str, kind: &str, now_ms: u64) -> bool {
        self.driver
            .as_mut()
            .is_some_and(|d| d.engine_mut().delete(id, Kind::from_name(kind), now_ms))
    }

    fn revive(&mut self, id: &str, kind: &str, now_ms: u64) -> bool {
        self.driver
            .as_mut()
            .is_some_and(|d| d.engine_mut().revive(id, Kind::from_name(kind), now_ms))
    }

    fn records_json(&self, kind: &str) -> String {
        let Some(d) = &self.driver else {
            return "[]".into();
        };
        let kind = Kind::from_name(kind);
        let records: Vec<Value> = d
            .engine()
            .records()
            .live()
            .filter(|r| r.kind == kind)
            .map(|r| {
                let fields: serde_json::Map<String, Value> = r
                    .fields
                    .iter()
                    .map(|(name, f)| (name.clone(), f.value.clone()))
                    .collect();
                serde_json::json!({"id": r.id, "fields": fields})
            })
            .collect();
        Value::Array(records).to_string()
    }

    fn mirror_local(
        &mut self,
        kinds: &str,
        scope_field: &str,
        scope_value_json: &str,
        nodes_json: &str,
        applied: bool,
        now_ms: u64,
    ) -> bool {
        let (Some(d), Some(nodes)) = (&mut self.driver, mirror::nodes_from_json(nodes_json)) else {
            return false;
        };
        let name = mirror_name(kinds, scope_field, scope_value_json);
        let kinds = parse_kinds(kinds);
        // Kinds kept by key send only the items that changed; the trees send all their nodes.
        let report = if applied {
            Report::Applied
        } else if kinds.iter().all(Kind::kept_by_key) {
            Report::Items
        } else {
            Report::Changed
        };
        let scope_value = serde_json::from_str::<Value>(scope_value_json).ok();
        let scope = scope_value.as_ref().map(|value| Scope {
            field: scope_field,
            value,
        });
        d.engine_mut()
            .mirror_local(&name, &nodes, &kinds, scope, report, now_ms)
    }

    fn mirror_base(&self, kinds: &str, scope_field: &str, scope_value_json: &str) -> String {
        self.driver
            .as_ref()
            .and_then(|d| {
                d.engine()
                    .mirror_base(&mirror_name(kinds, scope_field, scope_value_json))
                    .map(mirror::nodes_to_json)
            })
            .unwrap_or_else(|| "null".into())
    }

    fn forget_base(&mut self, kinds: &str, scope_field: &str, scope_value_json: &str) -> bool {
        let name = mirror_name(kinds, scope_field, scope_value_json);
        self.driver
            .as_mut()
            .is_some_and(|d| d.engine_mut().forget_base(&name))
    }

    fn forget_bases(&mut self) -> bool {
        self.driver
            .as_mut()
            .is_some_and(|d| d.engine_mut().forget_bases())
    }

    fn settle_bases(&mut self, written: bool) -> ffi::SyncSettled {
        let Some(d) = &mut self.driver else {
            return ffi::SyncSettled {
                save: false,
                again: false,
            };
        };
        let settled = d.engine_mut().settle_bases(written);
        ffi::SyncSettled {
            save: settled.save,
            again: settled.again,
        }
    }

    fn mirror_tabs(
        &mut self,
        space: &str,
        pinned_json: &str,
        today_json: &str,
        others: &Vec<String>,
        applied: bool,
        now_ms: u64,
    ) -> ffi::SyncTabsMirrored {
        let Some(d) = &mut self.driver else {
            return ffi::SyncTabsMirrored {
                pinned_json: pinned_json.to_string(),
                today_json: today_json.to_string(),
                changed: false,
            };
        };
        let parts = tabs::Parts {
            pinned: some_text(pinned_json).and_then(pinned::tabs_from_json),
            today: some_text(today_json).and_then(pinned::tabs_from_json),
        };
        let (parts, changed) =
            tabs::mirror_tabs(d.engine_mut(), B, space, &parts, others, applied, now_ms);
        let json = |tabs: Option<Vec<pinned::PinnedTab>>| {
            tabs.map(|t| pinned::tabs_to_json(&t)).unwrap_or_default()
        };
        ffi::SyncTabsMirrored {
            pinned_json: json(parts.pinned),
            today_json: json(parts.today),
            changed,
        }
    }

    fn tabs_target(&self, space: &str, pinned: bool) -> String {
        match &self.driver {
            Some(d) => pinned::tabs_to_json(&tabs::tabs_target(d.engine(), space, pinned)),
            None => "null".into(),
        }
    }

    fn unconfirmed_profiles(&self) -> Vec<String> {
        self.driver
            .as_ref()
            .map(|d| d.engine().unconfirmed_profiles())
            .unwrap_or_default()
    }

    fn confirm_profile_gone(&mut self, id: &str, now_ms: u64) -> bool {
        self.driver
            .as_mut()
            .is_some_and(|d| d.engine_mut().confirm_profile_gone(id, now_ms))
    }

    fn renew_profile(&mut self, id: &str, now_ms: u64) -> String {
        self.driver
            .as_mut()
            .and_then(|d| d.engine_mut().renew_profile(B, id, now_ms))
            .unwrap_or_default()
    }

    fn meet_profiles(
        &mut self,
        ids: &Vec<String>,
        names: &Vec<String>,
        now_ms: u64,
    ) -> ffi::SyncProfilesMet {
        let Some(d) = &mut self.driver else {
            return ffi::SyncProfilesMet {
                ids: ids.clone(),
                changed: false,
            };
        };
        let (ids, changed) = d
            .engine_mut()
            .meet_profiles(B, &profiles_of(ids, names), now_ms);
        ffi::SyncProfilesMet { ids, changed }
    }

    fn mirror_target(&self, kinds: &str, scope_field: &str, scope_value_json: &str) -> String {
        let Some(d) = &self.driver else {
            return "[]".into();
        };
        let scope_value = serde_json::from_str::<Value>(scope_value_json).ok();
        let scope = scope_value.as_ref().map(|value| Scope {
            field: scope_field,
            value,
        });
        mirror::nodes_to_json(&mirror::target(
            d.engine().records(),
            &parse_kinds(kinds),
            scope,
        ))
    }

    fn devices(&self, now_ms: u64) -> Vec<SyncDevice> {
        let Some(d) = &self.driver else {
            return vec![];
        };
        d.engine()
            .devices(now_ms)
            .into_iter()
            .map(to_device)
            .collect()
    }

    #[allow(clippy::too_many_arguments)]
    fn send_tab(
        &mut self,
        id: &str,
        to: &str,
        url: &str,
        title: &str,
        space: &str,
        tab: &str,
        now_ms: u64,
    ) -> bool {
        let Some(d) = &mut self.driver else {
            return false;
        };
        let page = sent::Page {
            url: url.into(),
            title: title.into(),
            space: space.into(),
            tab: tab.into(),
        };
        sent::send(d.engine_mut(), id, to, &page, now_ms)
    }

    fn take_sent_tabs(&mut self, now_ms: u64) -> Vec<SyncSentTab> {
        let Some(d) = &mut self.driver else {
            return vec![];
        };
        sent::take(d.engine_mut(), now_ms)
            .into_iter()
            .map(|r| SyncSentTab {
                from: r.from,
                url: r.page.url,
                title: r.page.title,
                space: r.page.space,
                tab: r.page.tab,
            })
            .collect()
    }

    fn remove_device(&mut self, id: &str, now_ms: u64) -> String {
        self.driver
            .as_mut()
            .and_then(|d| d.engine_mut().remove(id, now_ms))
            .unwrap_or_default()
    }

    fn remove_told_of(&mut self, id: &str, now_ms: u64) -> String {
        self.driver
            .as_mut()
            .and_then(|d| d.engine_mut().remove_told_of(id, now_ms))
            .unwrap_or_default()
    }

    fn leave(&mut self, now_ms: u64) {
        if let Some(d) = &mut self.driver {
            d.engine_mut().leave(now_ms);
        }
    }

    fn is_leaving(&self) -> bool {
        self.driver.as_ref().is_some_and(|d| d.engine().is_leaving())
    }

    fn remove_token_request(&self, token_hash: &str) -> SyncRequest {
        let Some(d) = &self.driver else {
            return empty_request();
        };
        let hash = if token_hash.is_empty() {
            store::token_hash(B, &d.group().token)
        } else {
            token_hash.to_string()
        };
        to_request(d.group().remove_token(&hash))
    }

    fn only_device(&self, now_ms: u64) -> bool {
        self.driver
            .as_ref()
            .is_some_and(|d| d.engine().devices(now_ms).len() <= 1)
    }

    fn phrase(&self, now_ms: u64) -> SyncPhrase {
        let driver = self.driver.as_ref();
        to_phrase(driver.and_then(|d| d.engine().phrase_info(now_ms)))
    }

    fn news(&self, now_ms: u64) -> SyncNews {
        let news = self.driver.as_ref().map(|d| d.engine().news(now_ms));
        let news = news.unwrap_or_default();
        SyncNews {
            phrase: to_phrase(news.phrase),
            devices: news.devices.into_iter().map(to_device).collect(),
        }
    }

    fn tell_phrase(&mut self, key: &str) -> bool {
        self.driver
            .as_mut()
            .is_some_and(|d| d.engine_mut().tell_phrase(key))
    }

    fn tell_devices(&mut self, ids: &Vec<String>) -> bool {
        self.driver
            .as_mut()
            .is_some_and(|d| d.engine_mut().tell_devices(ids))
    }

    fn is_the_groups_phrase(&self, words: &Vec<String>) -> bool {
        let phrase = RecoveryPhrase::parse(B, &words.join(" ")).ok();
        let both = self.driver.as_ref().zip(phrase);
        both.is_some_and(|(d, phrase)| recovery::is_the_groups(B, d, &phrase))
    }

    fn recovery_start(&mut self) -> SyncRequest {
        let Some(d) = &self.driver else {
            return empty_request();
        };
        let (phrase, add) = recovery::new_phrase(B, d);
        self.phrase = Some(phrase);
        to_request(add)
    }

    fn recovery_added(
        &mut self,
        has_answer: bool,
        status: u16,
        headers: &Vec<SyncHeader>,
        body: &[u8],
        now_ms: u64,
    ) -> SyncRecovery {
        let failed = |why: &str| SyncRecovery {
            words: vec![],
            remove_token: empty_request(),
            failure: why.to_string(),
        };
        let (Some(phrase), Some(d)) = (self.phrase.take(), &mut self.driver) else {
            return failed("refused");
        };
        let added = answer_of(has_answer, status, headers, body)
            .filter(|a| a.status != 0)
            .map(|a| store::read_done(&a));
        match added {
            Some(Ok(())) => {}
            Some(Err(err)) if !err.code().is_some_and(|c| c.is_temporary()) => {
                return failed(if err.code().is_some() { "refused" } else { "unreachable" });
            }
            _ => return failed("unreachable"),
        }
        let used = recovery::use_phrase(B, d, &phrase, now_ms);
        let remove_token = used.remove_token.map_or_else(empty_request, to_request);
        if !used.is_the_groups {
            return SyncRecovery { remove_token, ..failed("refused") };
        }
        SyncRecovery {
            words: phrase.words(B).into_iter().map(str::to_string).collect(),
            remove_token,
            failure: String::new(),
        }
    }

    fn recovery_remove(&mut self, key: &str, now_ms: u64) -> SyncRequest {
        let named = Some(key).filter(|key| !key.is_empty());
        self.driver
            .as_mut()
            .and_then(|d| recovery::remove_phrase(d, named, now_ms))
            .map(to_request)
            .unwrap_or_else(empty_request)
    }

    fn restore_cancel(&mut self) -> SyncRequest {
        self.restoring
            .take()
            .and_then(|r| r.cancel(B))
            .map_or_else(empty_request, to_request)
    }

    fn join_route(&self) -> String {
        self.joining
            .as_ref()
            .map(|j| j.route().to_string())
            .or_else(|| self.restoring.as_ref().map(|r| r.route().to_string()))
            .unwrap_or_else(|| self.joined_route.clone())
    }

    fn join_step(
        &mut self,
        has_answer: bool,
        status: u16,
        headers: &Vec<SyncHeader>,
        body: &[u8],
        now_ms: u64,
    ) -> SyncJoinStep {
        let step = join_step_of;
        let answer = answer_of(has_answer, status, headers, body);
        let (next, route) = match (&mut self.joining, &mut self.restoring) {
            (Some(j), _) => (j.next(B, answer, now_ms), j.route().to_string()),
            (None, Some(r)) => (r.next(B, answer, now_ms), r.route().to_string()),
            (None, None) => return step(SyncJoinKind::Failed, empty_request(), 0, "refused"),
        };
        match next {
            JoinStep::Send(r) => step(SyncJoinKind::Send, to_request(r), 0, ""),
            JoinStep::Wait(ms) => step(SyncJoinKind::Wait, empty_request(), ms, ""),
            JoinStep::Joined(driver) => {
                self.joined_route = route;
                self.joining = None;
                self.restoring = None;
                self.driver = Some(*driver);
                step(SyncJoinKind::Joined, empty_request(), 0, "")
            }
            JoinStep::Failed(why) => {
                self.joining = None;
                self.restoring = None;
                step(SyncJoinKind::Failed, empty_request(), 0, failure_name(why))
            }
        }
    }

    fn offer_start(&mut self, store_url: &str, now_ms: u64) -> bool {
        self.offer_cancel(now_ms);
        if self.driver.is_none() {
            return false;
        }
        self.offering = Offering::new(B, store_url, now_ms);
        self.offering.is_some()
    }

    fn offer_step(
        &mut self,
        has_answer: bool,
        status: u16,
        headers: &Vec<SyncHeader>,
        body: &[u8],
        now_ms: u64,
    ) -> SyncJoinStep {
        let step = join_step_of;
        let (Some(o), Some(d)) = (&mut self.offering, &mut self.driver) else {
            return step(SyncJoinKind::Failed, empty_request(), 0, "refused");
        };
        match o.next(B, d, answer_of(has_answer, status, headers, body), now_ms) {
            OfferStep::Send(r) => step(SyncJoinKind::Send, to_request(r), 0, ""),
            OfferStep::Wait(ms) => step(SyncJoinKind::Wait, empty_request(), ms, ""),
            OfferStep::Show(code) => SyncJoinStep {
                code,
                ..step(SyncJoinKind::Show, empty_request(), POLL_MS, "")
            },
            OfferStep::Ask => step(SyncJoinKind::Ask, empty_request(), 0, ""),
            OfferStep::Admitted => {
                self.offering = None;
                step(SyncJoinKind::Joined, empty_request(), 0, "")
            }
            OfferStep::Failed(why) => {
                self.offering = None;
                step(SyncJoinKind::Failed, empty_request(), 0, failure_name(why))
            }
        }
    }

    fn is_letting_in(&self) -> bool {
        self.driver
            .as_ref()
            .is_some_and(|d| d.engine().is_letting_in())
    }

    fn offer_name(&self) -> String {
        self.offering
            .as_ref()
            .map(|o| o.name())
            .unwrap_or_default()
    }

    fn offer_platform(&self) -> String {
        self.offering
            .as_ref()
            .map(|o| o.platform().to_string())
            .unwrap_or_default()
    }

    fn offer_approve(&mut self) {
        if let Some(o) = &mut self.offering {
            o.approve();
        }
    }

    fn offer_cancel(&mut self, now_ms: u64) -> SyncRequest {
        let (Some(o), Some(d)) = (self.offering.take(), &mut self.driver) else {
            return empty_request();
        };
        o.cancel(B, d, now_ms)
            .map_or_else(empty_request, to_request)
    }
}
