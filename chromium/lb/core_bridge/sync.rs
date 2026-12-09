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
use lb_core::sync::add_device;
use lb_core::sync::crypto::{self, Crypto, Key, Pake};
use lb_core::sync::driver::{self, Driver, Step};
use lb_core::sync::engine::Engine;
use lb_core::sync::join::{JoinFailure, JoinStep, Joining, POLL_MS};
use lb_core::sync::keys::{DeviceKey, EpochKeys};
use lb_core::sync::mirror::{self, Edit, Scope};
use lb_core::sync::own_copy;
use lb_core::sync::pairing::{Invite, PairError, PairingCode, Welcome};
use lb_core::sync::pinned;
use lb_core::sync::today;
use lb_core::sync::{history, keyed};
use lb_core::sync::profiles::{self, Profile};
use lb_core::sync::records::Kind;
use lb_core::sync::recovery::{self, RecoveryPhrase};
use lb_core::sync::restore::Restoring;
use lb_core::sync::schedule::{self, Activity, Outcome};
use lb_core::sync::sent;
use lb_core::sync::settings;
use lb_core::sync::spaces;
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
    }

    struct SyncStep {
        kind: SyncStepKind,
        request: SyncRequest,
        next_check_ms: u64,
        /// The check ended without reaching the store.
        unreachable: bool,
    }

    enum SyncJoinKind {
        /// Send `request` (to the route, `join_route`) and pass its answer to the next
        /// `join_step`.
        Send,
        /// Call `join_step` again, with no answer, after `wait_ms`.
        Wait,
        /// In the group: save, and check. Letting a device in: it is in (save).
        Joined,
        /// Joining is over: `failure` says why ("expired", "unreachable", "refused" or
        /// "wrong_code").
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
        /// What takes the old phrase's token off the store: send it whatever the answer (an
        /// empty method for none).
        remove_old: SyncRequest,
        /// Why it didn't work: "unreachable" or "refused"; "" when it did.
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
    }

    // Adding a device with both codes at once (lb_core::sync::add_device).
    enum SyncAddCode {
        None,
        Qr,
        Typed,
    }

    enum SyncAddOutcome {
        None,
        Added,
        WrongCode,
        Expired,
        Unreachable,
        Refused,
    }

    struct SyncAddState {
        /// The code a device answered first; None until one did.
        answered: SyncAddCode,
        ended: bool,
    }

    struct SyncAddActions {
        /// The code to stop; None for neither.
        stop: SyncAddCode,
        /// Ask "Add ‹device› to sync?".
        ask: bool,
        /// How adding ended; None while it goes on.
        end: SyncAddOutcome,
        state: SyncAddState,
    }

    extern "Rust" {
        /// What an event does while adding a device: `code` answered (`outcome` None), or its
        /// offer ended with `outcome`.
        fn sync_add_device_next(
            state: &SyncAddState,
            code: SyncAddCode,
            outcome: SyncAddOutcome,
        ) -> SyncAddActions;
    }

    extern "Rust" {
        type SyncSession;

        /// "" when BoringSSL gives every standard test vector, and its CPace's two sides agree;
        /// otherwise what differs.
        fn sync_crypto_known_answers() -> String;

        /// A new group, started by this device: a new device key, store token and epoch key.
        fn sync_start_group(
            device: &str,
            name: &str,
            platform: &str,
            now_ms: u64,
        ) -> Box<SyncSession>;
        /// A session from `sync_save`'s state and the keychain's secrets.
        fn sync_load(saved: &str, secrets: &SyncSecrets) -> Box<SyncSession>;
        /// Joining a group from a scanned code (the link, or the code alone), as a new device:
        /// `load_error` is "not_a_code" or "expired" when the code can't be joined; otherwise
        /// `join_step` runs it until the session is in the group.
        fn sync_join(
            text: &str,
            device: &str,
            name: &str,
            platform: &str,
            now_ms: u64,
        ) -> Box<SyncSession>;

        /// Restoring a group from its recovery phrase as typed (`text`: 24 words, each whole or
        /// by its first four letters) from the sync store at `store_url`, as a new device:
        /// `load_error` is "not_a_phrase" when the words aren't one; otherwise `join_step` runs it
        /// as `sync_join`'s ("refused" when the phrase opens no group there, or was replaced or
        /// removed).
        fn sync_restore(
            text: &str,
            store_url: &str,
            device: &str,
            name: &str,
            platform: &str,
        ) -> Box<SyncSession>;

        /// Joining a group by typing the 8 digits a device of the group shows (`text`, spaces
        /// allowed), through the sync store at `store_url`: `load_error` is "not_a_code" when
        /// they aren't 8 digits; otherwise `join_step` runs it as `sync_join`'s.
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
        /// Names device `id` of the group (Engine::rename_device); false when nothing changed.
        fn rename_device(self: &mut SyncSession, id: &str, name: &str, now_ms: u64) -> bool;
        /// The live records of `kind` as a JSON array of `{"id", "fields": {name: value}}`.
        fn records_json(self: &SyncSession, kind: &str) -> String;

        /// A platform tree's changes (lb_core::sync::mirror): `kinds` comma-separated,
        /// `nodes_json` its nodes in order (mirror::nodes_to_json's format), within the records
        /// whose `scope_field` is `scope_value_json` ("" for all). Adds, moves and edits only: a
        /// node the platform removed is deleted with `delete_record`, so a tree that just doesn't
        /// have other devices' nodes yet deletes nothing.
        fn mirror_local(
            self: &mut SyncSession,
            kinds: &str,
            scope_field: &str,
            scope_value_json: &str,
            nodes_json: &str,
            now_ms: u64,
        ) -> bool;
        /// The tree the records describe, in the same format: what the platform applies.
        fn mirror_target(
            self: &SyncSession,
            kinds: &str,
            scope_field: &str,
            scope_value_json: &str,
        ) -> String;

        /// A space's pinned tabs and pinned groups as the mirror's nodes (lb_core::sync::pinned),
        /// each tab with its record id: `tabs_json` in pinned::tabs_to_json's format, without
        /// ids. "[]" for anything else.
        fn sync_pinned_nodes(space: &str, tabs_json: &str) -> String;
        /// The pinned tabs the mirror's target for one space describes, in tabs_to_json's format.
        fn sync_pinned_tabs(nodes_json: &str) -> String;
        /// For each synced pinned tab's link (`wanted`), the index of the device's pinned tab it is
        /// among `live` (their links), or -1 for one to add (pinned::matching).
        fn sync_pinned_matching(live: &Vec<String>, wanted: &Vec<String>) -> Vec<i64>;
        /// A space's grouped today tabs (`tabs_json` in pinned::tabs_to_json's format, each with
        /// the id its device keeps for it) as the mirror's nodes (today::to_nodes).
        fn sync_today_nodes(space: &str, tabs_json: &str) -> String;
        /// The grouped today tabs the mirror's target for one space describes, in
        /// pinned::tabs_to_json's format.
        fn sync_today_tabs(nodes_json: &str) -> String;
        /// For each synced today tab's id (`wanted`), the index of the device's grouped today
        /// tab with that id among `live` (their ids), or -1 for one to add (today::matching).
        fn sync_today_matching(live: &Vec<String>, wanted: &Vec<String>) -> Vec<i64>;
        /// Which of a window's today tabs in groups (their sync ids, in order) need a new id
        /// (today::needs_new_ids).
        fn sync_today_needs_new_ids(ids: &Vec<String>) -> Vec<bool>;
        /// A profile's items of `kind` (a kind kept by key: `setting`, `address`,
        /// `history_visit`, `extension`), keyed::to_json's format, as the mirror's nodes.
        fn sync_keyed_nodes(kind: &str, profile: &str, items_json: &str) -> String;
        /// The record id of a profile's item `key` of `kind` (keyed::record_id).
        fn sync_keyed_id(kind: &str, profile: &str, key: &str) -> String;
        /// What makes a profile's items of `kind` here (`local_json`) and the mirror's target for
        /// them (`target_json`, its nodes) agree at `now_ms` (keyed::plan; history::plan for
        /// `history_visit`).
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
        /// "": a mirror of every profile): whether the mirror sends its copy up, and the state to
        /// keep.
        fn sync_own_copy_sends(state: &str, mirror: &str, profile: &str) -> SyncOwnCopySends;
        /// own_copy::met_profiles_in: the state to keep ("" when not replacing).
        fn sync_own_copy_met_profiles(state: &str, target_json: &str) -> String;
        /// own_copy::group_had.
        fn sync_own_copy_group_had(state: &str, profile: &str) -> bool;
        /// The device's profiles (each one's id and name, in order) as the mirror's nodes.
        fn sync_profile_nodes(ids: &Vec<String>, names: &Vec<String>) -> String;
        /// The id each of the device's profiles takes on meeting the group's, which the mirror's
        /// target for profiles (`target_json`) describes (profiles::adopted_ids).
        fn sync_profile_ids(
            ids: &Vec<String>,
            names: &Vec<String>,
            target_json: &str,
        ) -> Vec<String>;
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
        /// down (`known_json`), both in settings::to_json's format (settings::changed).
        fn sync_settings_changed(known_json: &str, local_json: &str) -> SyncSettingsChanged;
        /// What makes a profile's settings here (`local_json`) and the mirror's target for them
        /// (`target_json`, its nodes) agree (settings::plan).
        fn sync_settings_plan(
            local_json: &str,
            target_json: &str,
            meeting: bool,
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
        /// none). The next check starts a new epoch without it.
        fn remove_device(self: &mut SyncSession, id: &str, now_ms: u64) -> String;
        fn leave(self: &mut SyncSession, now_ms: u64);

        /// What takes a device's token off the store: another's (a hash from `remove_device`),
        /// or this device's own when `token_hash` is "" (turning sync off). The last token going
        /// deletes the group.
        fn remove_token_request(self: &SyncSession, token_hash: &str) -> SyncRequest;
        /// Whether this is the group's only device left.
        fn only_device(self: &SyncSession, now_ms: u64) -> bool;

        /// Whether the group has a recovery phrase.
        fn has_recovery(self: &SyncSession) -> bool;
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
        /// none). The next check starts an epoch that isn't sealed to it.
        fn recovery_remove(self: &mut SyncSession, now_ms: u64) -> SyncRequest;

        /// Adding a device: a new pairing code for this group, `store_url` being its route.
        /// Answers the link the QR code holds (https://littlebrowser.app/pair#LBPAIR1:…).
        fn pairing_start(self: &mut SyncSession, store_url: &str, now_s: u64) -> String;
        /// Reads the pairing slot.
        fn pairing_poll_request(self: &SyncSession) -> SyncRequest;
        /// The new device's hello from the slot's bytes: whether there is one, and its name.
        fn pairing_read(self: &mut SyncSession, status: u16, body: &[u8]) -> SyncPairingHello;
        /// On "Add ‹device›?" yes: what lets it in (its token on the store, then the welcome in the
        /// slot), in order. The device counts for this epoch from now on.
        fn pairing_approve(self: &mut SyncSession, now_ms: u64) -> Vec<SyncRequest>;
        fn pairing_cancel(self: &mut SyncSession);

        /// The sync store a joining session's requests go to; once joined, the group's.
        fn join_route(self: &SyncSession) -> String;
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
        /// The name of the device that typed the code.
        fn offer_name(self: &SyncSession) -> String;
        /// On "Add ‹device›?" yes.
        fn offer_approve(self: &mut SyncSession);
        /// Stops showing the code: what clears its slot, to send whatever the answer (an empty
        /// method for nothing).
        fn offer_cancel(self: &mut SyncSession) -> SyncRequest;
    }

    /// What a device does to its profiles so they match the records (profiles::changes):
    /// profiles to make (`create_ids`, `create_names`), its profiles to rename (indexes into the
    /// profiles given, `rename_to` their names) and those deleted elsewhere (`gone`).
    struct SyncProfileChanges {
        create_ids: Vec<String>,
        create_names: Vec<String>,
        rename: Vec<i64>,
        rename_to: Vec<String>,
        gone: Vec<i64>,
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
    /// (`expired`, history's only).
    /// sync_own_copy_sends's answer.
    struct SyncOwnCopySends {
        sends: bool,
        state: String,
    }

    struct SyncKeyedPlan {
        apply_json: String,
        remove: Vec<String>,
        upload_json: String,
        expired: Vec<String>,
    }

    /// settings::Changed (keyed::changed, for every kind kept by key): the items to send up
    /// (`set_json`) and the keys of those removed.
    struct SyncSettingsChanged {
        set_json: String,
        gone: Vec<String>,
    }

    struct SyncPairingHello {
        /// A hello is in the slot (the new device scanned the code).
        ready: bool,
        name: String,
        platform: String,
    }
}

use ffi::{
    SyncDevice, SyncEpochKey, SyncHeader, SyncJoinKind, SyncJoinStep, SyncPairingHello,
    SyncRecovery, SyncRequest, SyncSecrets, SyncSentTab, SyncStep, SyncStepKind,
};

const B: &Bssl = &Bssl;

pub struct SyncSession {
    driver: Option<Driver>,
    error: String,
    activity: Activity,
    pairing: Option<Pairing>,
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

/// A pairing this device runs for a new one.
struct Pairing {
    code: PairingCode,
    route: String,
    hello: Option<lb_core::sync::pairing::Hello>,
}

fn sync_pinned_nodes(space: &str, tabs_json: &str) -> String {
    let tabs = pinned::tabs_from_json(tabs_json).unwrap_or_default();
    mirror::nodes_to_json(&pinned::to_nodes(space, &pinned::with_ids(B, space, &tabs)))
}

fn sync_pinned_tabs(nodes_json: &str) -> String {
    let nodes = mirror::nodes_from_json(nodes_json).unwrap_or_default();
    pinned::tabs_to_json(&pinned::from_nodes(&nodes))
}

fn sync_pinned_matching(live: &Vec<String>, wanted: &Vec<String>) -> Vec<i64> {
    pinned::matching(live, wanted)
        .into_iter()
        .map(|i| i.map_or(-1, |i| i as i64))
        .collect()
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

fn sync_today_nodes(space: &str, tabs_json: &str) -> String {
    let tabs = pinned::tabs_from_json(tabs_json).unwrap_or_default();
    mirror::nodes_to_json(&today::to_nodes(space, &tabs))
}

fn sync_today_tabs(nodes_json: &str) -> String {
    let nodes = mirror::nodes_from_json(nodes_json).unwrap_or_default();
    pinned::tabs_to_json(&today::from_nodes(&nodes))
}

fn sync_today_needs_new_ids(ids: &Vec<String>) -> Vec<bool> {
    today::needs_new_ids(ids)
}

fn sync_today_matching(live: &Vec<String>, wanted: &Vec<String>) -> Vec<i64> {
    today::matching(live, wanted)
        .into_iter()
        .map(|i| i.map_or(-1, |i| i as i64))
        .collect()
}

fn sync_keyed_nodes(kind: &str, profile: &str, items_json: &str) -> String {
    let items = keyed::from_json(items_json).unwrap_or_default();
    mirror::nodes_to_json(&keyed::to_nodes(B, &Kind::from_name(kind), profile, &items))
}

fn sync_keyed_id(kind: &str, profile: &str, key: &str) -> String {
    keyed::record_id(B, &Kind::from_name(kind), profile, key)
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
    if kind == Kind::HistoryVisit {
        let plan = history::plan(&local, &target, meeting, now_ms);
        return ffi::SyncKeyedPlan {
            apply_json: keyed::to_json(&plan.apply),
            remove: plan.remove,
            upload_json: keyed::to_json(&plan.upload),
            expired: plan.expired,
        };
    }
    let plan = keyed::plan(&local, &target, meeting);
    ffi::SyncKeyedPlan {
        apply_json: keyed::to_json(&plan.apply),
        remove: plan.remove,
        upload_json: keyed::to_json(&plan.upload),
        expired: vec![],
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

fn some_state(state: &str) -> Option<&str> {
    (!state.is_empty()).then_some(state)
}

fn sync_own_copy_sends(state: &str, mirror: &str, profile: &str) -> ffi::SyncOwnCopySends {
    let (sends, state) =
        own_copy::sends_own_copy(some_state(state), mirror, some_state(profile));
    ffi::SyncOwnCopySends {
        sends,
        state: state.unwrap_or_default(),
    }
}

fn sync_own_copy_met_profiles(state: &str, target_json: &str) -> String {
    own_copy::met_profiles_in(some_state(state), target_json).unwrap_or_default()
}

fn sync_own_copy_group_had(state: &str, profile: &str) -> bool {
    own_copy::group_had(some_state(state), profile)
}

fn sync_profile_nodes(ids: &Vec<String>, names: &Vec<String>) -> String {
    mirror::nodes_to_json(&profiles::to_nodes(&profiles_of(ids, names)))
}

fn sync_profile_ids(ids: &Vec<String>, names: &Vec<String>, target_json: &str) -> Vec<String> {
    profiles::adopted_ids(&profiles_of(ids, names), &target_profiles(target_json))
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
        gone: c.gone.into_iter().map(|i| i as i64).collect(),
    }
}

fn sync_setting_nodes(profile: &str, settings_json: &str) -> String {
    let local = settings::from_json(settings_json).unwrap_or_default();
    mirror::nodes_to_json(&settings::to_nodes(B, profile, &local))
}

fn sync_setting_id(profile: &str, key: &str) -> String {
    settings::record_id(B, profile, key)
}

fn sync_settings_plan(local_json: &str, target_json: &str, meeting: bool) -> ffi::SyncSettingsPlan {
    let local = settings::from_json(local_json).unwrap_or_default();
    let target = settings::from_nodes(&mirror::nodes_from_json(target_json).unwrap_or_default());
    let plan = settings::plan(&local, &target, meeting);
    ffi::SyncSettingsPlan {
        apply_json: settings::to_json(&plan.apply),
        remove: plan.remove,
        upload_json: settings::to_json(&plan.upload),
    }
}

fn sync_settings_changed(known_json: &str, local_json: &str) -> ffi::SyncSettingsChanged {
    let known = settings::from_json(known_json).unwrap_or_default();
    let local = settings::from_json(local_json).unwrap_or_default();
    let changed = settings::changed(&known, &local);
    ffi::SyncSettingsChanged {
        set_json: settings::to_json(&changed.set),
        gone: changed.gone,
    }
}

fn sync_crypto_known_answers() -> String {
    crypto::known_answers(B).err().unwrap_or_else(pake_check)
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
        pairing: None,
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
            pairing: None,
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
        Ok(driver) => Box::new(SyncSession {
            driver: Some(driver),
            error: String::new(),
            activity: Activity::InUse,
            pairing: None,
            joining: None,
            joined_route: String::new(),
            offering: None,
            restoring: None,
            phrase: None,
        }),
        Err(err) => fail(&err.0),
    }
}

fn sync_join(text: &str, device: &str, name: &str, platform: &str, now_ms: u64) -> Box<SyncSession> {
    let (joining, error) = match Joining::new(B, text, device, name, platform, now_ms) {
        Ok(j) => (Some(j), String::new()),
        Err(PairError::Expired) => (None, "expired".to_string()),
        Err(_) => (None, "not_a_code".to_string()),
    };
    Box::new(SyncSession {
        driver: None,
        error,
        activity: Activity::InUse,
        pairing: None,
        joining,
        joined_route: String::new(),
        offering: None,
        restoring: None,
        phrase: None,
    })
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
        pairing: None,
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
        pairing: None,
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
        let done = |outcome: Outcome, activity: Activity| SyncStep {
            kind: SyncStepKind::Done,
            request: SyncRequest {
                method: String::new(),
                path: String::new(),
                headers: vec![],
                body: vec![],
            },
            next_check_ms: schedule::next_check(activity, outcome),
            unreachable: outcome == Outcome::Unreachable,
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
            },
            Step::Done(outcome) => done(outcome, self.activity),
            Step::Removed => SyncStep {
                kind: SyncStepKind::Removed,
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
        now_ms: u64,
    ) -> bool {
        let (Some(d), Some(nodes)) = (&mut self.driver, mirror::nodes_from_json(nodes_json)) else {
            return false;
        };
        let kinds = parse_kinds(kinds);
        let scope_value = serde_json::from_str::<Value>(scope_value_json).ok();
        let scope = scope_value.as_ref().map(|value| Scope {
            field: scope_field,
            value,
        });
        let edits: Vec<Edit> = mirror::local_edits(&nodes, d.engine().records(), &kinds, scope)
            .into_iter()
            .filter(|e| matches!(e, Edit::Set { .. }))
            .collect();
        d.engine_mut().apply(&edits, now_ms)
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
            .map(|info| SyncDevice {
                id: info.id,
                name: info.name,
                platform: info.platform,
                this_device: info.this_device,
                last_synced: info
                    .last_synced
                    .and_then(|t| i64::try_from(t).ok())
                    .unwrap_or(-1),
                inactive: info.inactive,
                wrong_clock: info.wrong_clock,
            })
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

    fn leave(&mut self, now_ms: u64) {
        if let Some(d) = &mut self.driver {
            d.engine_mut().leave(now_ms);
        }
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

    fn has_recovery(&self) -> bool {
        self.driver.as_ref().is_some_and(|d| d.engine().has_recovery())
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
            remove_old: empty_request(),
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
        let remove_old = recovery::use_phrase(B, d, &phrase, now_ms)
            .map(to_request)
            .unwrap_or_else(empty_request);
        SyncRecovery {
            words: phrase.words(B).into_iter().map(str::to_string).collect(),
            remove_old,
            failure: String::new(),
        }
    }

    fn recovery_remove(&mut self, now_ms: u64) -> SyncRequest {
        self.driver
            .as_mut()
            .and_then(|d| recovery::remove_phrase(d, now_ms))
            .map(to_request)
            .unwrap_or_else(empty_request)
    }

    fn pairing_start(&mut self, store_url: &str, now_s: u64) -> String {
        let Some(d) = &self.driver else {
            return String::new();
        };
        let code = PairingCode::new(
            B,
            Invite::Join {
                group: d.group().id,
                route: store_url.to_string(),
            },
            now_s,
        );
        let text = code.link();
        self.pairing = Some(Pairing {
            code,
            route: store_url.to_string(),
            hello: None,
        });
        text
    }

    fn pairing_poll_request(&self) -> SyncRequest {
        match &self.pairing {
            Some(p) => to_request(store::get_slot(&p.code.slot(B))),
            None => empty_request(),
        }
    }

    fn pairing_read(&mut self, status: u16, body: &[u8]) -> SyncPairingHello {
        let none = SyncPairingHello {
            ready: false,
            name: String::new(),
            platform: String::new(),
        };
        let Some(p) = &mut self.pairing else {
            return none;
        };
        if status != 200 {
            return none;
        }
        match p.code.open_hello(B, body) {
            Ok(hello) => {
                let answer = SyncPairingHello {
                    ready: true,
                    name: hello.name.clone(),
                    platform: hello.platform.clone(),
                };
                p.hello = Some(hello);
                answer
            }
            Err(_) => none,
        }
    }

    fn pairing_approve(&mut self, now_ms: u64) -> Vec<SyncRequest> {
        let (Some(d), Some(p)) = (&mut self.driver, self.pairing.take()) else {
            return vec![];
        };
        let Some(hello) = p.hello else {
            return vec![];
        };
        let welcome = Welcome {
            group: d.group().id,
            route: p.route,
            keys: d.engine().all_keys(),
        };
        let Some(answer) = p.code.seal_welcome(B, &hello.public_key, &welcome) else {
            return vec![];
        };
        d.engine_mut().admit(&hello.device, now_ms);
        let mut out = Vec::new();
        if let Some(token) = hello.token {
            out.push(to_request(d.group().add_token(B, &token)));
        }
        out.push(to_request(store::put_slot(B, &p.code.slot(B), answer, None)));
        out
    }

    fn pairing_cancel(&mut self) {
        self.pairing = None;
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
        self.offering = None;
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

    fn offer_name(&self) -> String {
        self.offering
            .as_ref()
            .map(|o| o.name().to_string())
            .unwrap_or_default()
    }

    fn offer_approve(&mut self) {
        if let Some(o) = &mut self.offering {
            o.approve();
        }
    }

    fn offer_cancel(&mut self) -> SyncRequest {
        self.offering
            .take()
            .and_then(|o| o.cancel(B))
            .map_or_else(empty_request, to_request)
    }
}

fn add_code(code: ffi::SyncAddCode) -> Option<add_device::Code> {
    match code {
        ffi::SyncAddCode::Qr => Some(add_device::Code::Qr),
        ffi::SyncAddCode::Typed => Some(add_device::Code::Typed),
        _ => None,
    }
}

fn ffi_add_code(code: Option<add_device::Code>) -> ffi::SyncAddCode {
    match code {
        Some(add_device::Code::Qr) => ffi::SyncAddCode::Qr,
        Some(add_device::Code::Typed) => ffi::SyncAddCode::Typed,
        None => ffi::SyncAddCode::None,
    }
}

fn add_outcome(outcome: ffi::SyncAddOutcome) -> Option<add_device::Outcome> {
    match outcome {
        ffi::SyncAddOutcome::Added => Some(add_device::Outcome::Added),
        ffi::SyncAddOutcome::WrongCode => Some(add_device::Outcome::WrongCode),
        ffi::SyncAddOutcome::Expired => Some(add_device::Outcome::Expired),
        ffi::SyncAddOutcome::Unreachable => Some(add_device::Outcome::Unreachable),
        ffi::SyncAddOutcome::Refused => Some(add_device::Outcome::Refused),
        _ => None,
    }
}

fn ffi_add_outcome(outcome: Option<add_device::Outcome>) -> ffi::SyncAddOutcome {
    match outcome {
        Some(add_device::Outcome::Added) => ffi::SyncAddOutcome::Added,
        Some(add_device::Outcome::WrongCode) => ffi::SyncAddOutcome::WrongCode,
        Some(add_device::Outcome::Expired) => ffi::SyncAddOutcome::Expired,
        Some(add_device::Outcome::Unreachable) => ffi::SyncAddOutcome::Unreachable,
        Some(add_device::Outcome::Refused) => ffi::SyncAddOutcome::Refused,
        None => ffi::SyncAddOutcome::None,
    }
}

fn sync_add_device_next(
    state: &ffi::SyncAddState,
    code: ffi::SyncAddCode,
    outcome: ffi::SyncAddOutcome,
) -> ffi::SyncAddActions {
    let state = add_device::State {
        answered: add_code(state.answered),
        ended: state.ended,
    };
    let unchanged = add_device::Actions {
        state,
        ..add_device::Actions::default()
    };
    let actions = match (add_code(code), add_outcome(outcome)) {
        (Some(code), None) => add_device::next(state, add_device::Event::Hello(code)),
        (Some(code), Some(outcome)) => {
            add_device::next(state, add_device::Event::Ended(code, outcome))
        }
        (None, _) => unchanged,
    };
    ffi::SyncAddActions {
        stop: ffi_add_code(actions.stop),
        ask: actions.ask,
        end: ffi_add_outcome(actions.end),
        state: ffi::SyncAddState {
            answered: ffi_add_code(actions.state.answered),
            ended: actions.state.ended,
        },
    }
}
