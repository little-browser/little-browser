// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#include "lb/browser/sync/sync_service.h"

#include <algorithm>
#include <memory>
#include <optional>
#include <string>
#include <utility>
#include <vector>

#include "base/base64.h"
#include "base/files/file_path.h"
#include "base/files/file_util.h"
#include "base/files/important_file_writer.h"
#include "base/functional/bind.h"
#include "base/functional/callback_helpers.h"
#include "base/json/json_reader.h"
#include "base/json/json_writer.h"
#include "base/logging.h"
#include "base/memory/raw_ptr.h"
#include "base/memory/weak_ptr.h"
#include "base/no_destructor.h"
#include "base/observer_list.h"
#include "base/path_service.h"
#include "base/rand_util.h"
#include "base/command_line.h"
#include "base/strings/string_number_conversions.h"
#include "base/strings/string_util.h"
#include "base/strings/utf_string_conversions.h"
#include "base/task/sequenced_task_runner.h"
#include "base/task/thread_pool.h"
#include "base/threading/sequence_bound.h"
#include "base/time/time.h"
#include "base/timer/timer.h"
#include "base/uuid.h"
#include "base/values.h"
#include "build/build_config.h"
#include "chrome/browser/browser_process.h"
#include "chrome/browser/profiles/profile_attributes_storage.h"
#include "chrome/browser/profiles/profile_manager.h"
#include "chrome/common/chrome_paths.h"
#include "components/os_crypt/async/browser/os_crypt_async.h"
#include "components/os_crypt/async/common/encryptor.h"
#include "components/prefs/pref_service.h"
#include "lb/browser/prefs/lb_prefs.h"
#include "lb/browser/rust_strings.h"
#include "lb/browser/sync/address_sync.h"
#include "lb/browser/sync/archive_sync.h"
#include "lb/browser/spaces/archive_store.h"
#include "lb/browser/spaces/space_model.h"
#include "lb/browser/spaces/space_store.h"
#include "lb/browser/sync/bookmark_sync.h"
#include "lb/browser/sync/history_sync.h"
#include "lb/browser/sync/pinned_sync.h"
#include "lb/browser/sync/sent_tabs.h"
#include "lb/browser/sync/sync_data.h"
#include "lb/browser/sync/profile_sync.h"
#include "lb/browser/sync/settings_sync.h"
#include "lb/browser/sync/space_sync.h"
#include "lb/browser/sync/sync_secrets.h"
#include "lb/browser/sync/sync_start.h"
#include "lb/browser/version/release_version.h"
#include "lb/core_bridge/sync.rs.h"
#include "lb/browser/sync/sync_rules.h"
#include "net/base/load_flags.h"
#include "net/base/net_errors.h"
#include "net/http/http_response_headers.h"
#include "net/http/http_util.h"
#include "net/traffic_annotation/network_traffic_annotation.h"
#include "net/url_request/redirect_info.h"
#include "services/network/public/cpp/resource_request.h"
#include "services/network/public/cpp/shared_url_loader_factory.h"
#include "services/network/public/cpp/simple_url_loader.h"
#include "services/network/public/mojom/url_response_head.mojom.h"
#include "url/gurl.h"

#if !BUILDFLAG(IS_ANDROID)
#include "base/callback_list.h"
#include "chrome/browser/lifetime/termination_notification.h"
#include "ui/base/idle/idle.h"
#endif

namespace lb {
namespace {

// This build's store: Little Browser's for a release, the dev store otherwise.
std::string_view DefaultStoreUrl() {
  return DefaultSyncStoreUrl(ReleaseRevision());
}

constexpr char kSyncDir[] = "Sync";
constexpr char kStateFile[] = "state.json";
constexpr char kSecretsFile[] = "secrets";
constexpr base::TimeDelta kFirstCheckAfter = base::Seconds(10);
// A local change goes up this soon, gathering the edits made meanwhile.
constexpr base::TimeDelta kCheckAfterChange = base::Seconds(3);
// A mirror's base is saved with the sync state only once its model is surely on disk (lb-core's
// Engine::settle_bases): well after Chromium's longest wait before it writes one (prefs and
// history, 10 seconds).
constexpr base::TimeDelta kSettleBasesAfter = base::Seconds(30);
// While the user is asked whether to let a device in: how often to look whether its code ran out.
constexpr base::TimeDelta kOfferPoll = base::Seconds(2);
// How often a running request is checked for having stalled (RequestProgress).
constexpr base::TimeDelta kStallCheckEvery = base::Seconds(10);
// A whole snapshot within the store's 200 MB per group, and then some.
constexpr size_t kMaxAnswer = 256 * 1024 * 1024;
#if !BUILDFLAG(IS_ANDROID)
// Idle for this long counts as not in use: checks slow to every 30 minutes.
constexpr base::TimeDelta kIdleAfter = base::Minutes(5);
#endif
constexpr net::NetworkTrafficAnnotationTag kSyncAnnotation =
    net::DefineNetworkTrafficAnnotation("lb_sync_store", R"(
      semantics {
        sender: "Little Browser sync"
        description:
          "Syncs this browser's profiles, bookmarks, spaces, tabs, settings, addresses, history and "
          "list of extensions with the user's other devices through Little Browser's sync store, "
          "which keeps only end-to-end-encrypted files it can't read."
        trigger:
          "When sync is on: at startup, every 2 minutes while the browser is used and every 30 "
          "minutes while idle, and right after a change."
        data:
          "The group's id, this device's write token, encrypted files of padded sizes, and "
          "this device's platform and Little Browser version."
        destination: OTHER
        destination_other: "Little Browser's sync store."
      }
      policy {
        cookies_allowed: NO
        setting: "Settings → Sync: off until the user turns it on."
        policy_exception_justification: "Not implemented."
      })");

uint64_t NowMs() {
  return static_cast<uint64_t>(base::Time::Now().InMillisecondsSinceUnixEpoch());
}

base::FilePath SyncDir() {
  base::FilePath user_data_dir;
  base::PathService::Get(chrome::DIR_USER_DATA, &user_data_dir);
  return user_data_dir.AppendASCII(kSyncDir);
}

bool InUse() {
#if BUILDFLAG(IS_ANDROID)
  // Android stops the browser's work in the background anyway.
  return true;
#else
  // The sync demos (--lb-sidebar-demo=sync…, demo_log.h's kDemoSwitch) run with nobody at the
  // keyboard, and must not slow to the idle pace while they wait on another device.
  if (base::CommandLine::ForCurrentProcess()
          ->GetSwitchValueASCII("lb-sidebar-demo")
          .starts_with("sync")) {
    return true;
  }
  return base::Seconds(ui::CalculateIdleTime()) < kIdleAfter;
#endif
}

std::string ToString(const rust::String& s) {
  return std::string(s);
}

SyncCame ToCame(const core::SyncCame& came) {
  SyncCame out;
  switch (came.by) {
    case core::SyncMaker::ThisDevice:
      out.by = SyncCame::By::kThisDevice;
      break;
    case core::SyncMaker::Device:
      out.by = SyncCame::By::kDevice;
      break;
    case core::SyncMaker::Phrase:
      out.by = SyncCame::By::kPhrase;
      break;
    case core::SyncMaker::Unknown:
      break;
  }
  out.device = base::UTF8ToUTF16(ToString(came.name));
  out.still_here = came.here;
  if (came.at >= 0) {
    out.at_ms = came.at;
  }
  return out;
}

std::optional<SyncPhraseInfo> ToPhrase(const core::SyncPhrase& phrase) {
  if (phrase.key.empty()) {
    return std::nullopt;
  }
  return SyncPhraseInfo{ToString(phrase.key), ToCame(phrase.came)};
}

SyncDeviceInfo ToDevice(const core::SyncDevice& d) {
  SyncDeviceInfo info;
  info.id = ToString(d.id);
  info.name = ToString(d.name);
  info.platform = ToString(d.platform);
  info.this_device = d.this_device;
  if (d.last_synced >= 0) {
    info.last_synced_ms = d.last_synced;
  }
  info.inactive = d.inactive;
  info.wrong_clock = d.wrong_clock;
  info.added = ToCame(d.added);
  return info;
}

// A random id for this device's records.
std::string NewDeviceId() {
  return base::HexEncodeLower(base::RandBytesAsVector(16));
}

// lb-core's strings are UTF-8: a header that isn't is left out (a cxx string would abort).
rust::Vec<core::SyncHeader> ToRustHeaders(
    std::vector<std::pair<std::string, std::string>> headers) {
  rust::Vec<core::SyncHeader> out;
  for (const auto& [name, value] : Utf8Headers(std::move(headers))) {
    out.push_back(core::SyncHeader{rust::String(name), rust::String(value)});
  }
  return out;
}

rust::Slice<const uint8_t> ToBytes(const std::string& body) {
  return rust::Slice<const uint8_t>(reinterpret_cast<const uint8_t*>(body.data()), body.size());
}

// How joining ended, from the session's word for it.
SyncJoinResult JoinResult(const std::string& failure) {
  if (failure == "expired") {
    return SyncJoinResult::kExpired;
  }
  if (failure == "unreachable") {
    return SyncJoinResult::kUnreachable;
  }
  if (failure == "not_a_code" || failure == "not_a_phrase") {
    return SyncJoinResult::kNotACode;
  }
  if (failure == "wrong_code") {
    return SyncJoinResult::kWrongCode;
  }
  if (failure == "outdated") {
    return SyncJoinResult::kOutdated;
  }
  return SyncJoinResult::kRefused;
}

// The session, on a background sequence: it loads and writes the files, and solves the store's
// proof of work without holding up the UI.
class SyncWorker {
 public:
  explicit SyncWorker(base::FilePath dir) : dir_(std::move(dir)) {}

  // Loads the session if sync is on. Answers whether it is.
  bool Load(scoped_refptr<os_crypt_async::Encryptor> encryptor) {
    encryptor_ = std::move(encryptor);
    std::string state;
    std::string sealed;
    if (!base::ReadFileToString(dir_.AppendASCII(kStateFile), &state) ||
        !base::ReadFileToString(dir_.AppendASCII(kSecretsFile), &sealed)) {
      return false;
    }
    std::string plain;
    if (!encryptor_->DecryptString(sealed, &plain)) {
      LOG(ERROR) << "lb sync: can't decrypt the sync secrets";
      return false;
    }
    std::optional<core::SyncSecrets> secrets = ParseSyncSecrets(plain);
    if (!secrets) {
      LOG(ERROR) << "lb sync: unreadable sync secrets";
      return false;
    }
    if (!LoadableSyncState(state)) {
      LOG(ERROR) << "lb sync: the sync state isn't UTF-8";
      return false;
    }
    rust::Box<core::SyncSession> session = core::sync_load(state, *secrets);
    if (!std::string(session->load_error()).empty()) {
      LOG(ERROR) << "lb sync: can't load the sync state: " << ToString(session->load_error());
      return false;
    }
    session_.emplace(std::move(session));
    return true;
  }

  void StartGroup(const std::string& name, const std::string& platform) {
    session_.emplace(core::sync_start_group(NewDeviceId(), name, platform, NowMs()));
    Save();
  }

  void StartCheck() {
    if (session_) {
      (*session_)->start_check();
    }
  }

  core::SyncStep Next(bool has_answer,
                      uint16_t status,
                      std::vector<std::pair<std::string, std::string>> headers,
                      std::string body,
                      bool in_use,
                      uint64_t added_at_ms) {
    if (!session_) {
      return core::SyncStep{core::SyncStepKind::Done, core::SyncRequest{}, 0, false};
    }
    core::SyncStep step = (*session_)->next_step(has_answer, status,
                                                 ToRustHeaders(std::move(headers)),
                                                 ToBytes(body), NowMs(), in_use,
                                                 added_at_ms);
    if (step.kind != core::SyncStepKind::Send) {
      Save();
    }
    return step;
  }

  // How a check ended for the mirrors: whether it changed the records, and whether it took the
  // group's records in place of this device's (back after over a year away).
  struct CheckEnd {
    bool changed = false;
    bool replaced = false;
  };

  CheckEnd TakeChanged() {
    if (!session_) {
      return {};
    }
    return {(*session_)->take_changed(), (*session_)->replaced_after_away()};
  }

  // The shell has it on disk that the mirrors take the group's copy.
  void ReplacementNoted() {
    if (session_ && (*session_)->replacement_noted()) {
      Save();
    }
  }

  bool HasRead() { return session_ && (*session_)->has_read(); }

  // What the loaded session says: whether this device has read the group, whether its group was
  // found gone, whether it took the group's records in place of its own (CheckEnd::replaced)
  // and stopped before that was noted, and whether it stopped while sync was being turned off.
  struct Loaded {
    bool has_read = false;
    bool gone = false;
    bool replaced = false;
    bool leaving = false;
  };

  Loaded LoadedState() {
    return {HasRead(), session_ && (*session_)->group_gone(),
            session_ && (*session_)->replaced_after_away(),
            session_ && (*session_)->is_leaving()};
  }

  void Leave() {
    if (session_) {
      (*session_)->leave(NowMs());
      Save();
    }
  }

  // Forgets the group: the files go, the session too.
  void Forget() {
    session_.reset();
    base::DeletePathRecursively(dir_);
  }

  // `told`: from the notice about it (SyncService::RemoveToldDevice).
  std::string RemoveDevice(const std::string& id, bool told) {
    if (!session_) {
      return std::string();
    }
    const std::string hash = ToString(told ? (*session_)->remove_told_of(id, NowMs())
                                           : (*session_)->remove_device(id, NowMs()));
    Save();
    return hash;
  }

  bool RenameDevice(const std::string& id, const std::string& name) {
    if (!session_ || !(*session_)->rename_device(id, name, NowMs())) {
      return false;
    }
    Save();
    return true;
  }

  core::SyncRequest RemoveTokenRequest(const std::string& hash) {
    return session_ ? (*session_)->remove_token_request(hash) : core::SyncRequest{};
  }

  // Starts joining by typing a code, through `store_url`: answers why it can't ("not_a_code";
  // "" when it can).
  std::string JoinTypedStart(const std::string& digits,
                             const std::string& store_url,
                             const std::string& name,
                             const std::string& platform) {
    joining_.emplace(
        core::sync_join_typed(digits, store_url, NewDeviceId(), name, platform, NowMs()));
    const std::string error = ToString((*joining_)->load_error());
    if (!error.empty()) {
      joining_.reset();
    }
    return error;
  }

  // Starts restoring a group from its recovery phrase, through `store_url`: answers why it can't
  // ("not_a_phrase"; "" when it can). JoinStep runs it.
  std::string RestoreStart(const std::string& words,
                           const std::string& store_url,
                           const std::string& name,
                           const std::string& platform) {
    joining_.emplace(core::sync_restore(words, store_url, NewDeviceId(), name, platform));
    const std::string error = ToString((*joining_)->load_error());
    if (!error.empty()) {
      joining_.reset();
    }
    return error;
  }

  // The group's recovery phrase, and whether `made`, the words of one made here, are
  // still its.
  struct Phrase {
    std::optional<SyncPhraseInfo> info;
    bool made_is_the_groups = false;
  };

  Phrase LookAtPhrase(const std::vector<std::string>& made) {
    if (!session_) {
      return {};
    }
    return {ToPhrase((*session_)->phrase(NowMs())),
            (*session_)->is_the_groups_phrase(ToRustStrings(made))};
  }

  SyncNews News() {
    SyncNews out;
    if (session_) {
      core::SyncNews news = (*session_)->news(NowMs());
      out.phrase = ToPhrase(news.phrase);
      for (const core::SyncDevice& device : news.devices) {
        out.devices.push_back(ToDevice(device));
      }
    }
    return out;
  }

  // The user knows of the phrase ("" for none) and the devices.
  void Tell(const std::string& phrase, const std::vector<std::string>& devices) {
    if (!session_) {
      return;
    }
    const bool phrase_told = !phrase.empty() && (*session_)->tell_phrase(phrase);
    const bool devices_told = (*session_)->tell_devices(ToRustStrings(devices));
    if (phrase_told || devices_told) {
      Save();
    }
  }

  // Making a recovery phrase: what lets its token in on the store.
  core::SyncRequest RecoveryStart() {
    return session_ ? (*session_)->recovery_start() : core::SyncRequest{};
  }

  // The store's answer to RecoveryStart's request: the words, and what takes a token that no
  // phrase of the group has off the store.
  core::SyncRecovery RecoveryAdded(bool has_answer,
                                   uint16_t status,
                                   std::vector<std::pair<std::string, std::string>> headers,
                                   std::string body) {
    if (!session_) {
      return core::SyncRecovery{{}, core::SyncRequest{}, rust::String("refused")};
    }
    rust::Vec<core::SyncHeader> rust_headers = ToRustHeaders(std::move(headers));
    core::SyncRecovery made = (*session_)->recovery_added(
        has_answer, status, std::move(rust_headers), ToBytes(body), NowMs());
    Save();
    return made;
  }

  // Removing the group's phrase: whether that ended one, and what takes its token off the store.
  std::pair<bool, core::SyncRequest> RecoveryRemove(const std::string& key) {
    if (!session_) {
      return {false, core::SyncRequest{}};
    }
    const bool had = !(*session_)->phrase(NowMs()).key.empty();
    core::SyncRequest remove = (*session_)->recovery_remove(key, NowMs());
    Save();
    return {had && (*session_)->phrase(NowMs()).key.empty(), std::move(remove)};
  }

  // The next step of joining. Once joined, the joining session is this device's sync session.
  core::SyncJoinStep JoinStep(bool has_answer,
                              uint16_t status,
                              std::vector<std::pair<std::string, std::string>> headers,
                              std::string body) {
    if (!joining_) {
      return core::SyncJoinStep{core::SyncJoinKind::Failed, core::SyncRequest{}, 0,
                                rust::String("refused"), rust::String()};
    }
    rust::Vec<core::SyncHeader> rust_headers = ToRustHeaders(std::move(headers));
    core::SyncJoinStep step = (*joining_)->join_step(has_answer, status,
                                                     std::move(rust_headers),
                                                     ToBytes(body), NowMs());
    if (step.kind == core::SyncJoinKind::Joined) {
      session_ = std::move(joining_);
      joining_.reset();
      Save();
    } else if (step.kind == core::SyncJoinKind::Failed) {
      joining_.reset();
    }
    return step;
  }

  // Stops joining. A restore that added its token takes it off again: the route and the request
  // that does it (an empty method for nothing), to send whatever the answer.
  std::pair<std::string, core::SyncRequest> JoinCancel() {
    std::pair<std::string, core::SyncRequest> undo{std::string(), core::SyncRequest{}};
    if (joining_) {
      undo.first = ToString((*joining_)->join_route());
      undo.second = (*joining_)->restore_cancel();
    }
    joining_.reset();
    return undo;
  }

  // Starts showing a typed code for a new device, this group being on `store_url`: false when
  // sync isn't on.
  bool OfferStart(const std::string& store_url) {
    return session_ && (*session_)->offer_start(store_url, NowMs());
  }

  // The next step of showing it and letting the device that types it in. The session is saved
  // before the step that lets it in goes out, and once it is known whether it is in.
  core::SyncJoinStep OfferStep(bool has_answer,
                               uint16_t status,
                               std::vector<std::pair<std::string, std::string>> headers,
                               std::string body) {
    if (!session_) {
      return core::SyncJoinStep{core::SyncJoinKind::Failed, core::SyncRequest{}, 0,
                                rust::String("refused"), rust::String()};
    }
    rust::Vec<core::SyncHeader> rust_headers = ToRustHeaders(std::move(headers));
    const bool was_letting_in = (*session_)->is_letting_in();
    core::SyncJoinStep step = (*session_)->offer_step(has_answer, status,
                                                      std::move(rust_headers),
                                                      ToBytes(body), NowMs());
    if (step.kind == core::SyncJoinKind::Joined || was_letting_in ||
        (*session_)->is_letting_in()) {
      Save();
    }
    return step;
  }

  // The name and platform of the device that typed the code.
  std::pair<std::string, std::string> OfferHello() {
    if (!session_) {
      return {};
    }
    return {ToString((*session_)->offer_name()), ToString((*session_)->offer_platform())};
  }

  void OfferApprove() {
    if (session_) {
      (*session_)->offer_approve();
    }
  }

  // Stops showing it: what clears its slot (an empty method for nothing).
  core::SyncRequest OfferCancel() {
    if (!session_) {
      return core::SyncRequest{};
    }
    const bool was_letting_in = (*session_)->is_letting_in();
    core::SyncRequest clear = (*session_)->offer_cancel(NowMs());
    if (was_letting_in) {
      Save();
    }
    return clear;
  }

  void Edit(const std::string& id,
            const std::string& kind,
            const std::string& field,
            const std::string& value_json) {
    if (session_ && (*session_)->edit(id, kind, field, value_json, NowMs())) {
      Save();
    }
  }

  void DeleteRecords(const std::vector<std::string>& ids, const std::string& kind) {
    if (!session_) {
      return;
    }
    bool changed = false;
    for (const std::string& id : ids) {
      changed |= (*session_)->delete_record(id, kind, NowMs());
    }
    if (changed) {
      Save();
    }
  }

  void Revive(const std::vector<std::string>& ids, const std::string& kind) {
    if (!session_) {
      return;
    }
    bool changed = false;
    for (const std::string& id : ids) {
      changed |= (*session_)->revive(id, kind, NowMs());
    }
    if (changed) {
      Save();
    }
  }

  void MirrorLocal(const std::string& kinds,
                   const std::string& scope_field,
                   const std::string& scope_value_json,
                   const std::string& nodes_json,
                   bool applied) {
    if (session_ && (*session_)->mirror_local(kinds, scope_field, scope_value_json, nodes_json,
                                              applied, NowMs())) {
      Save();
    }
  }

  // Saves the mirrors' bases whose models are on disk by now, or all of them when every model is
  // `written`. Answers whether to ask again later.
  bool SettleBases(bool written) {
    if (!session_) {
      return false;
    }
    const core::SyncSettled settled = (*session_)->settle_bases(written);
    if (settled.save) {
      Save();
    }
    return settled.again;
  }

  void ForgetBase(const std::string& kinds,
                  const std::string& scope_field,
                  const std::string& scope_value_json) {
    if (session_ && (*session_)->forget_base(kinds, scope_field, scope_value_json)) {
      Save();
    }
  }

  void ForgetBases() {
    if (session_ && (*session_)->forget_bases()) {
      Save();
    }
  }

  std::string MirrorBase(const std::string& kinds,
                         const std::string& scope_field,
                         const std::string& scope_value_json) {
    return session_ ? ToString((*session_)->mirror_base(kinds, scope_field, scope_value_json))
                    : "null";
  }

  SyncSpaceTabs MirrorTabs(const std::string& space,
                           const SyncSpaceTabs& tabs,
                           const std::vector<std::string>& others,
                           bool applied) {
    if (!session_) {
      return tabs;
    }
    const core::SyncTabsMirrored mirrored = (*session_)->mirror_tabs(
        space, tabs.pinned, tabs.today, ToRustStrings(others), applied, NowMs());
    if (mirrored.changed) {
      Save();
    }
    return {ToString(mirrored.pinned_json), ToString(mirrored.today_json)};
  }

  SyncSpaceTabs TabsTarget(const std::string& space) {
    if (!session_) {
      return {"null", "null"};
    }
    return {ToString((*session_)->tabs_target(space, /*pinned=*/true)),
            ToString((*session_)->tabs_target(space, /*pinned=*/false))};
  }

  std::vector<std::string> UnconfirmedProfiles() {
    std::vector<std::string> ids;
    if (session_) {
      for (const rust::String& id : (*session_)->unconfirmed_profiles()) {
        ids.push_back(std::string(id));
      }
    }
    return ids;
  }

  void ConfirmProfileGone(const std::string& id) {
    if (session_ && (*session_)->confirm_profile_gone(id, NowMs())) {
      Save();
    }
  }

  std::string RenewProfile(const std::string& id) {
    if (!session_) {
      return std::string();
    }
    std::string renewed = ToString((*session_)->renew_profile(id, NowMs()));
    if (!renewed.empty()) {
      Save();
    }
    return renewed;
  }

  std::vector<std::string> MeetProfiles(const std::vector<std::string>& ids,
                                        const std::vector<std::string>& names) {
    if (!session_) {
      return ids;
    }
    const core::SyncProfilesMet met =
        (*session_)->meet_profiles(ToRustStrings(ids), ToRustStrings(names), NowMs());
    if (met.changed) {
      Save();
    }
    std::vector<std::string> adopted;
    for (const rust::String& id : met.ids) {
      adopted.push_back(std::string(id));
    }
    return adopted;
  }

  std::string MirrorTarget(const std::string& kinds,
                           const std::string& scope_field,
                           const std::string& scope_value_json) {
    return session_ ? ToString((*session_)->mirror_target(kinds, scope_field, scope_value_json))
                    : "[]";
  }

  std::vector<std::string> SpaceIds(const std::vector<std::string>& ids,
                                    const std::vector<std::string>& names,
                                    const std::vector<std::string>& profiles) {
    if (!session_) {
      return ids;
    }
    std::vector<std::string> adopted;
    for (const rust::String& id : (*session_)->space_ids(
             ToRustStrings(ids), ToRustStrings(names), ToRustStrings(profiles))) {
      adopted.push_back(std::string(id));
    }
    return adopted;
  }

  std::string RecordsJson(const std::string& kind) {
    return session_ ? ToString((*session_)->records_json(kind)) : "[]";
  }

  void SendTab(const std::string& id, const std::string& to, const SyncSentTab& page) {
    if (session_ && (*session_)->send_tab(id, to, page.url, page.title, page.space, page.tab,
                                          NowMs())) {
      Save();
    }
  }

  std::vector<SyncSentTab> TakeSentTabs() {
    std::vector<SyncSentTab> out;
    if (!session_) {
      return out;
    }
    for (const core::SyncSentTab& t : (*session_)->take_sent_tabs(NowMs())) {
      out.push_back({ToString(t.from), ToString(t.url), ToString(t.title), ToString(t.space),
                     ToString(t.tab)});
    }
    if (!out.empty()) {
      Save();
    }
    return out;
  }

  std::vector<SyncDeviceInfo> Devices() {
    std::vector<SyncDeviceInfo> out;
    if (!session_) {
      return out;
    }
    for (const core::SyncDevice& d : (*session_)->devices(NowMs())) {
      out.push_back(ToDevice(d));
    }
    return out;
  }

 private:
  // Writes the state and the encrypted secrets, each replacing the old file whole.
  void Save() {
    if (!session_ || !encryptor_) {
      return;
    }
    if (!base::CreateDirectory(dir_)) {
      LOG(ERROR) << "lb sync: can't create " << dir_;
      return;
    }
    std::string sealed;
    if (!encryptor_->EncryptString(SerializeSyncSecrets((*session_)->secrets()), &sealed)) {
      LOG(ERROR) << "lb sync: can't encrypt the sync secrets";
      return;
    }
    if (!base::ImportantFileWriter::WriteFileAtomically(dir_.AppendASCII(kSecretsFile), sealed) ||
        !base::ImportantFileWriter::WriteFileAtomically(dir_.AppendASCII(kStateFile),
                                                        ToString((*session_)->save()))) {
      LOG(ERROR) << "lb sync: can't write the sync state";
    }
  }

  const base::FilePath dir_;
  std::optional<rust::Box<core::SyncSession>> session_;
  // A group this device is joining, until it is in it.
  std::optional<rust::Box<core::SyncSession>> joining_;
  scoped_refptr<os_crypt_async::Encryptor> encryptor_;
};

}  // namespace

// The UI side: the worker, the network and the check timer.
class SyncService::Impl {
 public:
  explicit Impl(SyncService* owner)
      : owner_(owner),
        worker_(base::ThreadPool::CreateSequencedTaskRunner(
                    {base::MayBlock(), base::TaskPriority::USER_VISIBLE,
                     base::TaskShutdownBehavior::BLOCK_SHUTDOWN}),
                SyncDir()) {}

  void Start() {
    owner_->state_ = SyncState::kLoading;
#if !BUILDFLAG(IS_ANDROID)
    // Quitting writes every model, so the bases are saved as they are. Android has no quit: the
    // browser is killed some time after it went to the background.
    quitting_ = browser_shutdown::AddAppTerminatingCallback(
        base::BindOnce(&Impl::SettleBases, base::Unretained(this), /*written=*/true));
#endif
    g_browser_process->os_crypt_async()->GetInstance(
        base::BindOnce(&Impl::OnEncryptor, weak_.GetWeakPtr()));
  }

  void TurnOn(const std::string& name, const std::string& platform) {
    const TurnOnStep step = TurnOnFrom(owner_->state_);
    if (step == TurnOnStep::kRefuse || !encryptor_) {
      return;
    }
    if (step == TurnOnStep::kForgetFirst) {
      Forget();  // the old group's files go before the new group's are written
    }
    ResetChecks();
    // A join that was to replace this device's copy never came about: a new group has only it.
    SetReplacingOwnCopy(*g_browser_process->local_state(), false);
    worker_.AsyncCall(&SyncWorker::StartGroup).WithArgs(name, platform);
    SetState(SyncState::kOn);
    CheckNow();
  }

  // A new device is in: check often for a while (lb-core's schedule, Welcoming), so it shows in
  // this device's list once it has synced, seconds later, not at the next 2-minute check.
  void Welcome() {
    added_at_ms_ = NowMs();
    CheckNow();
  }

  // Wall-clock time, so the time asleep counts; a clock set back counts as long ago.
  void CameToFront() {
    const uint64_t now = NowMs();
    const int64_t since_last =
        last_check_ended_ms_ == 0 || now < last_check_ended_ms_
            ? -1
            : static_cast<int64_t>(now - last_check_ended_ms_);
    if (core::sync_check_on_front(checks_.checking(), since_last)) {
      CheckNow();
    }
  }

  void CheckNow() {
    if (owner_->state_ != SyncState::kOn) {
      return;
    }
    const std::optional<int> check = checks_.Start();
    if (!check) {
      return;  // one runs: another follows it
    }
    timer_.Stop();
    worker_.AsyncCall(&SyncWorker::StartCheck);
    Next(*check, false, 0, {}, std::string());
  }

  // How many times the group was forgotten: a mirror's target asked for before then is no
  // group's.
  int group() const { return group_; }

  base::SequenceBound<SyncWorker>& worker() { return worker_; }

  // Turns sync off on this device: it marks itself as left and uploads that, then takes its token
  // off the store (on the group's last device that deletes the group) and forgets the group.
  void TurnOff() {
    if (owner_->state_ != SyncState::kOn && !SyncStopped(owner_->state_)) {
      return;
    }
    if (SyncStopped(owner_->state_)) {
      Forget();
      return;
    }
    checks_.TurnOff();
    worker_.AsyncCall(&SyncWorker::Leave);
    CheckNow();
  }

  void RenameDevice(const std::string& id,
                    const std::string& name,
                    base::OnceCallback<void(bool)> done) {
    worker_.AsyncCall(&SyncWorker::RenameDevice)
        .WithArgs(id, name)
        .Then(base::BindOnce(
            [](base::WeakPtr<Impl> self, base::OnceCallback<void(bool)> done, bool renamed) {
              if (self && renamed) {
                self->CheckNow();  // the name goes up, and shows here too
              }
              std::move(done).Run(renamed);
            },
            weak_.GetWeakPtr(), std::move(done)));
  }

  void RemoveDevice(const std::string& id, bool told) {
    worker_.AsyncCall(&SyncWorker::RemoveDevice)
        .WithArgs(id, told)
        .Then(base::BindOnce(&Impl::OnDeviceRemoved, weak_.GetWeakPtr()));
  }

  // Joining a group by typing a code: while sync is off here (or this device was removed), and
  // one at a time.
  void JoinWithCode(const std::string& digits,
                    const std::string& name,
                    const std::string& platform,
                    base::OnceCallback<void(SyncJoinResult)> done) {
    if (!encryptor_ || !join_done_.is_null() ||
        (owner_->state_ != SyncState::kOff && !SyncStopped(owner_->state_))) {
      std::move(done).Run(SyncJoinResult::kRefused);
      return;
    }
    join_done_ = std::move(done);
    const int flow = join_flow_.Start();
    join_replace_ = owner_->replace_on_join_.TakeForJoin();
    join_route_ = SyncStoreUrl();
    worker_.AsyncCall(&SyncWorker::JoinTypedStart)
        .WithArgs(digits, join_route_, name, platform)
        .Then(base::BindOnce(&Impl::OnJoinTypedStarted, weak_.GetWeakPtr(), flow));
  }

  // Restoring a group from its recovery phrase: while sync is off here (or this device was
  // removed), and one at a time, as joining is.
  void RestoreWithPhrase(const std::string& words,
                         const std::string& name,
                         const std::string& platform,
                         base::OnceCallback<void(SyncJoinResult)> done) {
    if (!encryptor_ || !join_done_.is_null() ||
        (owner_->state_ != SyncState::kOff && !SyncStopped(owner_->state_))) {
      std::move(done).Run(SyncJoinResult::kRefused);
      return;
    }
    join_done_ = std::move(done);
    const int flow = join_flow_.Start();
    join_replace_ = owner_->replace_on_join_.TakeForRestore();
    join_route_ = SyncStoreUrl();
    worker_.AsyncCall(&SyncWorker::RestoreStart)
        .WithArgs(words, join_route_, name, platform)
        .Then(base::BindOnce(&Impl::OnJoinTypedStarted, weak_.GetWeakPtr(), flow));
  }

  void RecoveryPhrase(base::OnceCallback<void(std::optional<SyncPhraseInfo>)> done) {
    const std::vector<std::string>& made = pending_phrase_.words();
    worker_.AsyncCall(&SyncWorker::LookAtPhrase)
        .WithArgs(made)
        .Then(base::BindOnce(&Impl::OnPhraseLookedAt, weak_.GetWeakPtr(), made,
                             std::move(done)));
  }

  // Making a recovery phrase, one at a time, once the group is on the store: right after sync is
  // turned on, after the first check.
  void MakeRecoveryPhrase(base::OnceCallback<void(std::vector<std::string>)> done) {
    if (owner_->state_ != SyncState::kOn || !phrase_done_.is_null()) {
      std::move(done).Run({});
      return;
    }
    phrase_done_ = std::move(done);
    if (!owner_->has_read_) {
      phrase_after_check_ = true;
      CheckNow();
      return;
    }
    StartPhrase();
  }

  void PendingRecoveryPhrase(base::OnceCallback<void(std::vector<std::string>)> done) {
    RecoveryPhrase(base::BindOnce(
        [](base::WeakPtr<Impl> self, base::OnceCallback<void(std::vector<std::string>)> done,
           std::optional<SyncPhraseInfo>) {
          std::move(done).Run(self ? self->pending_phrase_.words() : std::vector<std::string>());
        },
        weak_.GetWeakPtr(), std::move(done)));
  }

  void RemoveRecoveryPhrase(const std::string& key, base::OnceCallback<void(bool)> done) {
    if (key.empty()) {
      pending_phrase_.Clear();
    }
    worker_.AsyncCall(&SyncWorker::RecoveryRemove)
        .WithArgs(key)
        .Then(base::BindOnce(&Impl::OnPhraseRemoved, weak_.GetWeakPtr(), std::move(done)));
  }

  void CancelJoin() {
    join_timer_.Stop();
    join_flow_.End();
    join_done_.Reset();
    join_replace_ = false;
    owner_->replace_on_join_.Cancel();
    worker_.AsyncCall(&SyncWorker::JoinCancel)
        .Then(base::BindOnce(&Impl::SendUndo, weak_.GetWeakPtr()));
  }

  // What cancelling a restore takes off the store, sent to its route; the answer doesn't matter.
  void SendUndo(std::pair<std::string, core::SyncRequest> undo) {
    if (!ToString(undo.second.method).empty()) {
      SendRequest(undo.second, base::BindOnce([](Answer) {}), undo.first);
    }
  }

  // Adding a device by showing a typed code: while sync is on. Starting again replaces the code
  // with a new one.
  void StartAddingDevice(base::RepeatingCallback<void(std::string)> on_code,
                         base::OnceCallback<void(std::string, std::string)> on_hello,
                         base::OnceCallback<void(SyncJoinResult)> done) {
    CancelAddingDevice();
    if (!encryptor_ || owner_->state_ != SyncState::kOn) {
      std::move(done).Run(SyncJoinResult::kRefused);
      return;
    }
    on_offer_code_ = std::move(on_code);
    on_offer_hello_ = std::move(on_hello);
    offer_done_ = std::move(done);
    const int flow = offer_flow_.Start();
    worker_.AsyncCall(&SyncWorker::OfferStart)
        .WithArgs(SyncStoreUrl())
        .Then(base::BindOnce(&Impl::OnOfferStarted, weak_.GetWeakPtr(), flow));
  }

  void ApproveAddingDevice() {
    if (offer_done_.is_null() || !offer_flow_.running()) {
      return;
    }
    // A flow of its own from here: an answer still to come to a step that waited for the yes would
    // feed the steps that let the device in.
    offer_timer_.Stop();
    worker_.AsyncCall(&SyncWorker::OfferApprove)
        .Then(base::BindOnce(&Impl::OfferNext, weak_.GetWeakPtr(), offer_flow_.Start(), false, 0,
                             std::vector<std::pair<std::string, std::string>>(), std::string()));
  }

  void CancelAddingDevice() {
    if (offer_done_.is_null()) {
      return;
    }
    offer_timer_.Stop();
    offer_flow_.End();
    on_offer_code_.Reset();
    on_offer_hello_.Reset();
    offer_done_.Reset();
    // Its slot goes now, so its digits are free again; the answer doesn't matter.
    worker_.AsyncCall(&SyncWorker::OfferCancel)
        .Then(base::BindOnce(
            [](base::WeakPtr<Impl> self, core::SyncRequest r) {
              if (self && !r.method.empty()) {
                self->SendRequest(r, base::DoNothing());
              }
            },
            weak_.GetWeakPtr()));
  }

  // A local edit: check soon, unless a check is due sooner or running (it checks again after).
  void LocalChanged() {
    if (owner_->state_ != SyncState::kOn) {
      return;
    }
    if (checks_.AgainIfRunning()) {
      return;
    }
    if (!timer_.IsRunning() || timer_.GetCurrentDelay() > kCheckAfterChange) {
      timer_.Start(FROM_HERE, kCheckAfterChange,
                   base::BindOnce(&Impl::CheckNow, base::Unretained(this)));
    }
  }

  // A mirror reported its model: its base is saved later.
  void Reported() {
    if (!settle_timer_.IsRunning()) {
      settle_timer_.Start(FROM_HERE, kSettleBasesAfter,
                          base::BindOnce(&Impl::SettleBases, base::Unretained(this),
                                         /*written=*/false));
    }
  }

  void Changed() {
    for (SyncObserver& o : observers_) {
      o.OnSyncRecordsChanged();
    }
  }

  bool NoticesMayCome() const { return owner_->state_ == SyncState::kOn && read_this_run_; }

  base::ObserverList<SyncObserver> observers_;
  MirrorTargets mirror_targets_;
  PendingPhrase pending_phrase_;
  SyncNotices notices_;

 private:
  void SettleBases(bool written) {
    worker_.AsyncCall(&SyncWorker::SettleBases)
        .WithArgs(written)
        .Then(base::BindOnce(&Impl::OnSettled, weak_.GetWeakPtr()));
  }

  void OnSettled(bool again) {
    if (again) {
      Reported();
    }
  }

  void OnEncryptor(scoped_refptr<os_crypt_async::Encryptor> encryptor) {
    encryptor_ = encryptor;
    worker_.AsyncCall(&SyncWorker::Load)
        .WithArgs(std::move(encryptor))
        .Then(base::BindOnce(&Impl::OnLoaded, weak_.GetWeakPtr()));
  }

  void OnLoaded(bool on) {
    if (!on) {
      SetState(SyncState::kOff);
      return;
    }
    // Local State has the profiles, the spaces and their tabs, and the ids every mirror goes by.
    if (PrefsLost(*g_browser_process->local_state())) {
      worker_.AsyncCall(&SyncWorker::ForgetBases);
    }
    worker_.AsyncCall(&SyncWorker::LoadedState)
        .Then(base::BindOnce(&Impl::OnLoadedOn, weak_.GetWeakPtr()));
  }

  void OnLoadedOn(SyncWorker::Loaded loaded) {
    switch (LoadedStepFor(loaded.gone, loaded.leaving)) {
      case LoadedStep::kForget:
        Forget();
        return;
      case LoadedStep::kStop:
        SetState(SyncState::kGroupGone);
        return;
      case LoadedStep::kTurnOff:
        checks_.TurnOff();
        break;
      case LoadedStep::kSync:
        break;
    }
    owner_->has_read_ = loaded.has_read;
    if (loaded.replaced) {
      TakeGroupsCopy();
    }
    SetState(SyncState::kOn);
    timer_.Start(FROM_HERE, kFirstCheckAfter,
                 base::BindOnce(&Impl::CheckNow, base::Unretained(this)));
  }

  // Back after over a year away, this device took the group's records: each mirror's next sync
  // takes the group's copy as it is (SendsOwnCopy), as joining to replace this device's does, once
  // the profiles have met the group's again. The session says so until that is on disk: a browser
  // that quits before would send its own copy up at the next start.
  void TakeGroupsCopy() {
    if (std::exchange(noting_replacement_, true)) {
      return;
    }
    PrefService& local_state = *g_browser_process->local_state();
    SetReplacingOwnCopy(local_state, true);
    owner_->profiles_matched_ = false;
    local_state.CommitPendingWrite(
        base::BindOnce(&Impl::OnReplacementOnDisk, weak_.GetWeakPtr()));
  }

  void OnReplacementOnDisk() {
    noting_replacement_ = false;
    worker_.AsyncCall(&SyncWorker::ReplacementNoted);
  }

  void SetState(SyncState state) {
    owner_->state_ = state;
    if (state != SyncState::kOn) {
      owner_->has_read_ = false;
      owner_->profiles_matched_ = false;
      owner_->stage_ = 0;
      read_this_run_ = false;
      FinishPhrase({});
      pending_phrase_.Clear();
    }
    for (SyncObserver& o : observers_) {
      o.OnSyncStateChanged();
    }
  }

  // The next step of check `check`, given the answer to its last request.
  void Next(int check,
            bool has_answer,
            uint16_t status,
            std::vector<std::pair<std::string, std::string>> headers,
            std::string body) {
    worker_.AsyncCall(&SyncWorker::Next)
        .WithArgs(has_answer, status, std::move(headers), std::move(body), InUse(), added_at_ms_)
        .Then(base::BindOnce(&Impl::OnStep, weak_.GetWeakPtr(), check));
  }

  void OnStep(int check, core::SyncStep step) {
    if (!checks_.Current(check)) {
      return;  // a check of a group forgotten since
    }
    switch (step.kind) {
      case core::SyncStepKind::Send:
        SetProgress(static_cast<uint8_t>(step.stage), step.done, step.total);
        Send(check, step.request);
        return;
      case core::SyncStepKind::Removed:
        Stop(SyncState::kRemoved);
        return;
      case core::SyncStepKind::GroupGone:
        // Gone from the store while this device was away for over a year: it keeps its data.
        Stop(SyncState::kGroupGone);
        return;
      case core::SyncStepKind::Done:
      default:
        break;
    }
    ended_how_ = CheckNoteOf(step.unreachable, step.full);
    worker_.AsyncCall(&SyncWorker::HasRead)
        .Then(base::BindOnce(&Impl::OnRead, weak_.GetWeakPtr(), check,
                             base::Milliseconds(step.next_check_ms)));
  }

  // A check stopped sync: removed, or its group gone. While turning off, it was leaving anyway.
  void Stop(SyncState stopped) {
    if (std::optional<SyncState> state = StateAfterStopping(stopped, ResetChecks())) {
      SetState(*state);
    } else {
      Forget();
    }
  }

  void OnRead(int check, base::TimeDelta next, bool has_read) {
    if (!checks_.Current(check)) {
      return;
    }
    if (owner_->state_ == SyncState::kOn) {
      owner_->has_read_ = has_read;
    }
    worker_.AsyncCall(&SyncWorker::TakeChanged)
        .Then(base::BindOnce(&Impl::OnChecked, weak_.GetWeakPtr(), check, next));
  }

  void OnChecked(int check, base::TimeDelta next, SyncWorker::CheckEnd end) {
    const bool changed = end.changed || end.replaced;
    const SyncChecks::Next then = checks_.Ended(check, ended_how_);
    if (then == SyncChecks::Next::kDropped) {
      return;
    }
    // Over: the state change below draws the card again, idle.
    owner_->stage_ = 0;
    owner_->last_check_ = checks_.last();
    last_check_ended_ms_ = NowMs();
    VLOG(1) << "lb sync: checked, " << (changed ? "records changed" : "nothing new")
            << ", next in " << next;
    if (then == SyncChecks::Next::kLeave) {
      worker_.AsyncCall(&SyncWorker::RemoveTokenRequest)
          .WithArgs(std::string())
          .Then(base::BindOnce(&Impl::SendThen, weak_.GetWeakPtr(),
                               base::BindOnce(&Impl::Forget, weak_.GetWeakPtr())));
      return;
    }
    const bool again = then == SyncChecks::Next::kCheckAgain;
    if (phrase_after_check_) {
      if (owner_->has_read_) {
        phrase_after_check_ = false;
        StartPhrase();
      } else if (!again) {
        FinishPhrase({});
      }
    }
    if (again) {
      next = base::TimeDelta();
    }
    // The next check is set before the mirrors hear of this one: one that sends something up as
    // it starts or applies the records asks for a sooner check (LocalChanged), which this would
    // otherwise put off until `next`.
    timer_.Start(FROM_HERE, next, base::BindOnce(&Impl::CheckNow, base::Unretained(this)));
    if (checks_.last() != SyncCheckNote::kUnreachable) {
      read_this_run_ = true;
      SetLastSynced(*g_browser_process->local_state(), base::Time::Now());
    }
    if (end.replaced) {
      TakeGroupsCopy();
    }
    SetState(SyncState::kOn);
    if (changed) {
      Changed();
    }
  }

  // The answer to a request: none (status 0), or its status, headers and body.
  struct Answer {
    bool has_answer = false;
    uint16_t status = 0;
    std::vector<std::pair<std::string, std::string>> headers;
    std::string body;
  };

  // A check's request: its answer goes to the session, while the check is the running one.
  void Send(int check, const core::SyncRequest& r) {
    SendRequest(r, base::BindOnce(&Impl::OnCheckAnswer, weak_.GetWeakPtr(), check));
  }

  void OnCheckAnswer(int check, Answer a) {
    if (!checks_.Current(check)) {
      return;
    }
    Next(check, a.has_answer, a.status, std::move(a.headers), std::move(a.body));
  }

  // A request outside a check, then `then` whatever the answer.
  void SendThen(base::OnceClosure then, core::SyncRequest r) {
    if (ToString(r.method).empty()) {
      std::move(then).Run();
      return;
    }
    SendRequest(r, base::BindOnce([](base::OnceClosure then, Answer) { std::move(then).Run(); },
                                  std::move(then)));
  }

  void OnPhraseLookedAt(const std::vector<std::string>& made,
                        base::OnceCallback<void(std::optional<SyncPhraseInfo>)> done,
                        SyncWorker::Phrase phrase) {
    if (!phrase.made_is_the_groups) {
      pending_phrase_.Ended(made);
    }
    std::move(done).Run(std::move(phrase.info));
  }

  void OnPhraseRemoved(base::OnceCallback<void(bool)> done,
                       std::pair<bool, core::SyncRequest> removed) {
    SendThen(base::BindOnce(&Impl::CheckNow, weak_.GetWeakPtr()), std::move(removed.second));
    std::move(done).Run(removed.first);
  }

  void StartPhrase() {
    worker_.AsyncCall(&SyncWorker::RecoveryStart)
        .Then(base::BindOnce(&Impl::SendPhraseToken, weak_.GetWeakPtr()));
  }

  void SendPhraseToken(core::SyncRequest add) {
    if (ToString(add.method).empty()) {
      FinishPhrase({});
      return;
    }
    SendRequest(add, base::BindOnce(&Impl::OnPhraseTokenAnswer, weak_.GetWeakPtr()));
  }

  void OnPhraseTokenAnswer(Answer a) {
    worker_.AsyncCall(&SyncWorker::RecoveryAdded)
        .WithArgs(a.has_answer, a.status, std::move(a.headers), std::move(a.body))
        .Then(base::BindOnce(&Impl::OnPhraseAdded, weak_.GetWeakPtr()));
  }

  // The group is sealed to the phrase from the next check on, which goes now; the old phrase's
  // token comes off first. So does the new one's when it didn't become the group's (no words).
  void OnPhraseAdded(core::SyncRecovery made) {
    std::vector<std::string> words;
    for (const rust::String& w : made.words) {
      words.push_back(ToString(w));
    }
    SendThen(words.empty() ? base::DoNothing()
                           : base::BindOnce(&Impl::CheckNow, weak_.GetWeakPtr()),
             std::move(made.remove_token));
    if (!words.empty()) {
      // Kept until a page shows them: the old phrase stops working whether or not one does.
      pending_phrase_.Made(words);
    }
    FinishPhrase(std::move(words));
  }

  void FinishPhrase(std::vector<std::string> words) {
    phrase_after_check_ = false;
    if (!phrase_done_.is_null()) {
      std::move(phrase_done_).Run(std::move(words));
    }
  }

  void OnDeviceRemoved(std::string token_hash) {
    if (token_hash.empty()) {
      CheckNow();
      return;
    }
    worker_.AsyncCall(&SyncWorker::RemoveTokenRequest)
        .WithArgs(token_hash)
        .Then(base::BindOnce(&Impl::SendThen, weak_.GetWeakPtr(),
                             base::BindOnce(&Impl::CheckNow, weak_.GetWeakPtr())));
  }

  // The group's chain of checks starts over (SyncChecks::Reset), and so does what the Sync page
  // says of its last check.
  bool ResetChecks() {
    const bool turning_off = checks_.Reset();
    owner_->last_check_ = checks_.last();
    owner_->stage_ = 0;
    return turning_off;
  }

  // The running check reached `stage` (lb-core's SyncStage), `done` of `total` while receiving.
  void SetProgress(uint8_t stage, uint32_t done, uint32_t total) {
    if (owner_->stage_ == stage && owner_->stage_done_ == done &&
        owner_->stage_total_ == total) {
      return;
    }
    owner_->stage_ = stage;
    owner_->stage_done_ = done;
    owner_->stage_total_ = total;
    for (SyncObserver& o : observers_) {
      o.OnSyncProgress();
    }
  }

  void Forget() {
    timer_.Stop();
    ResetChecks();
    ++group_;
    worker_.AsyncCall(&SyncWorker::Forget);
    ForgetSyncGroup(*g_browser_process->local_state());
    SetState(SyncState::kOff);
  }

  void OnJoinTypedStarted(int flow, std::string error) {
    if (!join_flow_.Current(flow)) {
      return;  // cancelled meanwhile
    }
    if (!error.empty()) {
      FinishJoin(JoinResult(error));
      return;
    }
    JoinNext(flow, false, 0, {}, std::string());
  }

  void OnOfferStarted(int flow, bool started) {
    if (!offer_flow_.Current(flow)) {
      return;  // cancelled meanwhile
    }
    if (!started) {
      FinishOffer(SyncJoinResult::kRefused);
      return;
    }
    OfferNext(flow, false, 0, {}, std::string());
  }

  void OfferNext(int flow,
                 bool has_answer,
                 uint16_t status,
                 std::vector<std::pair<std::string, std::string>> headers,
                 std::string body) {
    if (!offer_flow_.Current(flow)) {
      return;
    }
    worker_.AsyncCall(&SyncWorker::OfferStep)
        .WithArgs(has_answer, status, std::move(headers), std::move(body))
        .Then(base::BindOnce(&Impl::OnOfferStep, weak_.GetWeakPtr(), flow));
  }

  void OnOfferAnswer(int flow, Answer a) {
    if (!offer_flow_.Current(flow)) {
      return;  // cancelled meanwhile: its answer would feed the next code's offer
    }
    OfferNext(flow, a.has_answer, a.status, std::move(a.headers), std::move(a.body));
  }

  void OnOfferStep(int flow, core::SyncJoinStep step) {
    if (!offer_flow_.Current(flow)) {
      // Cancelled meanwhile. A device that got in all the same is in the group (the worker saved
      // it): the others learn of it.
      if (step.kind == core::SyncJoinKind::Joined) {
        Welcome();
      }
      return;
    }
    switch (step.kind) {
      case core::SyncJoinKind::Send:
        SendRequest(step.request,
                    base::BindOnce(&Impl::OnOfferAnswer, weak_.GetWeakPtr(), flow));
        return;
      case core::SyncJoinKind::Show:
        on_offer_code_.Run(ToString(step.code));
        [[fallthrough]];
      case core::SyncJoinKind::Wait:
        OfferNextIn(base::Milliseconds(step.wait_ms), flow);
        return;
      case core::SyncJoinKind::Ask:
        worker_.AsyncCall(&SyncWorker::OfferHello)
            .Then(base::BindOnce(
                [](base::WeakPtr<Impl> self, std::pair<std::string, std::string> hello) {
                  if (self && !self->on_offer_hello_.is_null()) {
                    std::move(self->on_offer_hello_)
                        .Run(std::move(hello.first), std::move(hello.second));
                  }
                },
                weak_.GetWeakPtr()));
        // The code still runs out while the user is asked: the steps go on, to say so then.
        OfferNextIn(kOfferPoll, flow);
        return;
      case core::SyncJoinKind::Joined:
        // Its place in the epoch goes up, and the other devices learn of it.
        Welcome();
        FinishOffer(SyncJoinResult::kAdded);
        return;
      case core::SyncJoinKind::Failed:
      default:
        FinishOffer(JoinResult(ToString(step.failure)));
        return;
    }
  }

  void OfferNextIn(base::TimeDelta wait, int flow) {
    offer_timer_.Start(FROM_HERE, wait,
                       base::BindOnce(&Impl::OfferNext, weak_.GetWeakPtr(), flow, false, 0,
                                      std::vector<std::pair<std::string, std::string>>(),
                                      std::string()));
  }

  void FinishOffer(SyncJoinResult result) {
    offer_timer_.Stop();
    offer_flow_.End();
    on_offer_code_.Reset();
    on_offer_hello_.Reset();
    if (!offer_done_.is_null()) {
      std::move(offer_done_).Run(result);
    }
  }

  void JoinNext(int flow,
                bool has_answer,
                uint16_t status,
                std::vector<std::pair<std::string, std::string>> headers,
                std::string body) {
    worker_.AsyncCall(&SyncWorker::JoinStep)
        .WithArgs(has_answer, status, std::move(headers), std::move(body))
        .Then(base::BindOnce(&Impl::OnJoinStep, weak_.GetWeakPtr(), flow, join_replace_));
  }

  void OnJoinAnswer(int flow, Answer a) {
    if (!join_flow_.Current(flow)) {
      return;  // cancelled meanwhile: its answer would feed the next join
    }
    JoinNext(flow, a.has_answer, a.status, std::move(a.headers), std::move(a.body));
  }

  // `replace`: the answer the flow started with, for a Joined step that comes after it ended.
  void OnJoinStep(int flow, bool replace, core::SyncJoinStep step) {
    const bool current = join_flow_.Current(flow);
    switch (step.kind) {
      case core::SyncJoinKind::Send:
        if (current) {
          SendRequest(step.request,
                      base::BindOnce(&Impl::OnJoinAnswer, weak_.GetWeakPtr(), flow), join_route_);
        }
        return;
      case core::SyncJoinKind::Wait:
        if (current) {
          join_timer_.Start(FROM_HERE, base::Milliseconds(step.wait_ms),
                            base::BindOnce(&Impl::JoinNext, weak_.GetWeakPtr(), flow, false, 0,
                                           std::vector<std::pair<std::string, std::string>>(),
                                           std::string()));
        }
        return;
      case core::SyncJoinKind::Joined:
        // The device is in the group, and the worker saved it, even if joining was cancelled
        // meanwhile (a yes that already came counts): sync turns on. A join started since then
        // ends, refused, since sync is on.
        if (!current && join_flow_.running()) {
          worker_.AsyncCall(&SyncWorker::JoinCancel)
              .Then(base::BindOnce(&Impl::SendUndo, weak_.GetWeakPtr()));
          FinishJoin(SyncJoinResult::kRefused);
        }
        OnJoined(current, replace);
        return;
      case core::SyncJoinKind::Failed:
      default:
        if (current) {
          FinishJoin(JoinResult(ToString(step.failure)));
        }
        return;
    }
  }

  // `reports`: whether the flow that joined is still the running one, which hears of it.
  void OnJoined(bool reports, bool replace) {
    PrefService* local_state = g_browser_process->local_state();
    // A check of a group before is no longer this one's.
    ResetChecks();
    // Replacing this device's copy: each mirror's first sync takes the group's (SendsOwnCopy).
    SetReplacingOwnCopy(*local_state, replace);
    // The group's records are on disk by now: how this device meets them has to be too.
    local_state->CommitPendingWrite();
    SetState(SyncState::kOn);
    CheckNow();
    if (reports) {
      FinishJoin(SyncJoinResult::kJoined);
    }
  }

  void FinishJoin(SyncJoinResult result) {
    join_timer_.Stop();
    join_flow_.End();
    join_replace_ = false;
    if (!join_done_.is_null()) {
      std::move(join_done_).Run(result);
    }
  }

  // Sends a request to the sync store at `store` (this device's when empty).
  void SendRequest(const core::SyncRequest& r,
                   base::OnceCallback<void(Answer)> done,
                   const std::string& store = std::string()) {
    // One request at a time: a check's, or another's after it.
    if (sending_) {
      queued_.push_back(Queued{r, std::move(done), store});
      return;
    }
    sending_ = true;
    answer_ = std::move(done);
    const GURL url = GURL(store.empty() ? SyncStoreUrl() : store).Resolve(ToString(r.path));
    auto request = std::make_unique<network::ResourceRequest>();
    request->url = url;
    request->method = ToString(r.method);
    request->credentials_mode = network::mojom::CredentialsMode::kOmit;
    request->load_flags = net::LOAD_BYPASS_CACHE | net::LOAD_DISABLE_CACHE;
    std::string content_type = "application/octet-stream";
    bool sendable = url.is_valid();
    for (const core::SyncHeader& h : r.headers) {
      const std::string name = ToString(h.name);
      const std::string value = ToString(h.value);
      const RequestHeaderUse use = UseOfRequestHeader(name, value);
      if (use == RequestHeaderUse::kRefuse) {
        sendable = false;
      } else if (use == RequestHeaderUse::kLeave) {
        continue;
      } else if (base::EqualsCaseInsensitiveASCII(name, "content-type")) {
        content_type = value;
      } else {
        request->headers.SetHeader(name, value);
      }
    }
    const core::SyncHeader client =
        core::sync_client_header(r.path, SyncPlatformName(), ReleaseVersion());
    if (!client.name.empty()) {
      request->headers.SetHeader(ToString(client.name), ToString(client.value));
    }
    if (!sendable || !net::HttpUtil::IsValidHeaderValue(content_type)) {
      // A request the network stack can't send: answered as unreachable, after this call.
      LOG(ERROR) << "lb sync: a request the network can't send, to " << url.path();
      base::SequencedTaskRunner::GetCurrentDefault()->PostTask(
          FROM_HERE, base::BindOnce(&Impl::Unsent, weak_.GetWeakPtr()));
      return;
    }
    loader_ = network::SimpleURLLoader::Create(std::move(request), kSyncAnnotation);
    loader_->SetAllowHttpErrorResults(true);
    // Bounded by progress, not in all: a large snapshot on a slow link still finishes.
    loader_->SetTimeoutDuration(RequestProgress::kAtMost);
    progress_.emplace(base::TimeTicks::Now());
    loader_->SetOnUploadProgressCallback(base::BindRepeating(
        [](base::WeakPtr<Impl> self, uint64_t position, uint64_t) {
          if (self && self->progress_) {
            self->progress_->Progressed(position, 0, base::TimeTicks::Now());
          }
        },
        weak_.GetWeakPtr()));
    loader_->SetOnDownloadProgressCallback(base::BindRepeating(
        [](base::WeakPtr<Impl> self, uint64_t current) {
          if (self && self->progress_) {
            self->progress_->Progressed(0, current, base::TimeTicks::Now());
          }
        },
        weak_.GetWeakPtr()));
    stall_timer_.Start(FROM_HERE, kStallCheckEvery,
                       base::BindRepeating(&Impl::CheckStalled, weak_.GetWeakPtr()));
    if (!r.body.empty()) {
      loader_->AttachStringForUpload(
          std::string(reinterpret_cast<const char*>(r.body.data()), r.body.size()), content_type);
    }
    // Downloads redirect to where the file is: the driver fetches it there itself, without the
    // token, so the redirect is its answer.
    loader_->SetOnRedirectCallback(base::BindRepeating(&Impl::OnRedirect, weak_.GetWeakPtr()));
    loader_->DownloadToString(g_browser_process->shared_url_loader_factory().get(),
                              base::BindOnce(&Impl::OnAnswer, weak_.GetWeakPtr()), kMaxAnswer);
  }

  // A request that couldn't go: no answer.
  void Unsent() { Answered(Answer{true, 0, {}, std::string()}); }

  // A request with no byte up or down for a while gives up: no answer.
  void CheckStalled() {
    if (!loader_ || !progress_ || !progress_->TimedOut(base::TimeTicks::Now())) {
      return;
    }
    loader_.reset();
    Answered(Answer{true, 0, {}, std::string()});
  }

  void OnRedirect(const GURL&,
                  const net::RedirectInfo& info,
                  const network::mojom::URLResponseHead& head,
                  std::vector<std::string>*) {
    loader_.reset();  // the callback may delete the loader
    Answered(Answer{true,
                    static_cast<uint16_t>(info.status_code),
                    {{"location", info.new_url.spec()}},
                    std::string()});
  }

  void Answered(Answer a) {
    stall_timer_.Stop();
    progress_.reset();
    sending_ = false;
    base::OnceCallback<void(Answer)> done = std::move(answer_);
    if (!queued_.empty()) {
      Queued next = std::move(queued_.front());
      queued_.erase(queued_.begin());
      SendRequest(next.request, std::move(next.done), next.store);
    }
    std::move(done).Run(std::move(a));
  }

  void OnAnswer(std::optional<std::string> body) {
    std::unique_ptr<network::SimpleURLLoader> loader = std::move(loader_);
    const network::mojom::URLResponseHead* head = loader ? loader->ResponseInfo() : nullptr;
    // A body cut off after the headers (a timeout, a reset) is no answer, not an empty one.
    const bool has_headers = head && head->headers;
    const uint16_t status =
        AnswerStatus(has_headers, has_headers ? head->headers->response_code() : 0,
                     body.has_value(), loader ? loader->NetError() : net::ERR_FAILED);
    if (status == 0) {
      Answered(Answer{true, 0, {}, std::string()});
      return;
    }
    std::vector<std::pair<std::string, std::string>> headers;
    size_t iter = 0;
    std::string name;
    std::string value;
    while (head->headers->EnumerateHeaderLines(&iter, &name, &value)) {
      headers.emplace_back(name, value);
    }
    headers = Utf8Headers(std::move(headers));
    Answered(Answer{true, status, std::move(headers), std::move(*body)});
  }

  const raw_ptr<SyncService> owner_;
  base::SequenceBound<SyncWorker> worker_;
  scoped_refptr<os_crypt_async::Encryptor> encryptor_;
  std::unique_ptr<network::SimpleURLLoader> loader_;
  // A request is out (or, refused before it went, about to be answered): others queue.
  bool sending_ = false;
  base::OnceCallback<void(Answer)> answer_;
  struct Queued {
    core::SyncRequest request;
    base::OnceCallback<void(Answer)> done;
    std::string store;
  };
  std::vector<Queued> queued_;
  // The running request's progress, checked every few seconds.
  std::optional<RequestProgress> progress_;
  base::RepeatingTimer stall_timer_;
  base::OneShotTimer timer_;
  base::OneShotTimer settle_timer_;
#if !BUILDFLAG(IS_ANDROID)
  base::CallbackListSubscription quitting_;
#endif
  SyncChecks checks_;
  // How the running check ended, from lb-core's last step, until the chain of checks hears of it.
  SyncCheckNote ended_how_ = SyncCheckNote::kNone;
  int group_ = 0;
  // When this device last let a new one in (Unix ms), 0 if not since it started: see Welcome().
  uint64_t added_at_ms_ = 0;
  // When the last check ended (Unix ms), 0 if none has since the browser opened: see
  // CameToFront().
  uint64_t last_check_ended_ms_ = 0;
  // Whether a check got through since the browser started, in the group it is in: until then the
  // records are those of the last time it ran.
  bool read_this_run_ = false;
  // A recovery phrase being made, and whether it waits for a check to put the group on the store.
  base::OnceCallback<void(std::vector<std::string>)> phrase_done_;
  bool phrase_after_check_ = false;
  // The mirrors' taking the group's copy is on its way to the disk (TakeGroupsCopy).
  bool noting_replacement_ = false;
  base::OnceCallback<void(SyncJoinResult)> join_done_;
  SyncFlow join_flow_;
  // The running join's answer to SetReplaceOnJoin.
  bool join_replace_ = false;
  std::string join_route_;
  base::OneShotTimer join_timer_;
  base::RepeatingCallback<void(std::string)> on_offer_code_;
  base::OnceCallback<void(std::string, std::string)> on_offer_hello_;
  base::OnceCallback<void(SyncJoinResult)> offer_done_;
  SyncFlow offer_flow_;
  base::OneShotTimer offer_timer_;
  base::WeakPtrFactory<Impl> weak_{this};
};

void StartSync() {
  SyncService::Get().Start();
  StartBookmarkSync();
  StartSpaceSync();
  StartPinnedSync();
  StartSettingsSync();
  StartArchiveSync();
  StartProfileSync();
  StartAddressSync();
  StartHistorySync();
  StartSentTabs();
}

std::string SyncStoreUrl() {
  // The demos' store (--lb-sync-store, sync_demo.h's kSyncDemoStoreSwitch).
  const std::string demo =
      base::CommandLine::ForCurrentProcess()->GetSwitchValueASCII("lb-sync-store");
  return demo.empty() ? std::string(DefaultStoreUrl()) : demo;
}

SyncService& SyncService::Get() {
  static base::NoDestructor<SyncService> service;
  return *service;
}

SyncService::SyncService() = default;
SyncService::~SyncService() = default;

SyncService::Impl& SyncService::impl() {
  // Never destroyed, like the service itself.
  static base::NoDestructor<Impl> impl(this);
  return *impl;
}

void SyncService::Start() {
  if (started_) {
    return;
  }
  started_ = true;
  impl().Start();
}

void SyncService::SetProfilesMatched() {
  if (state_ != SyncState::kOn || profiles_matched_) {
    return;
  }
  profiles_matched_ = true;
  for (SyncObserver& o : impl().observers_) {
    o.OnSyncStateChanged();
  }
}

bool SyncService::Syncs(SyncData data) const {
  return SyncsData(*g_browser_process->local_state(), data);
}

void SyncService::SetSyncs(SyncData data, bool on) {
  if (Syncs(data) == on) {
    return;
  }
  SetSyncsData(*g_browser_process->local_state(), data, on);
  // A kind turned on sends this device's copy up as it starts (sync_start.h); one turned off may
  // send something too (open tabs: none).
  for (SyncObserver& o : impl().observers_) {
    o.OnSyncStateChanged();
  }
  if (state_ == SyncState::kOn) {
    CheckNow();
  }
}

base::Time SyncService::last_synced() const {
  return LastSynced(*g_browser_process->local_state());
}

SyncStatusCard SyncService::status() const {
  const core::SyncStatus s = core::sync_status(
      static_cast<core::SyncStage>(stage_), stage_done_, stage_total_, has_read_,
      !last_synced().is_null(), last_check_ == SyncCheckNote::kUnreachable,
      last_check_ == SyncCheckNote::kFull);
  SyncStatusCard card;
  card.look = static_cast<SyncStatusCard::Look>(static_cast<uint8_t>(s.look));
  card.line = static_cast<SyncStatusCard::Line>(static_cast<uint8_t>(s.line));
  card.percent = s.percent;
  card.first = s.first;
  card.done = s.done;
  card.total = s.total;
  return card;
}

// The bridge's enums and SyncStatusCard's have the same numbers.
static_assert(static_cast<int>(core::SyncLook::UpToDate) ==
                  static_cast<int>(SyncStatusCard::Look::kUpToDate) &&
              static_cast<int>(core::SyncLook::Syncing) ==
                  static_cast<int>(SyncStatusCard::Look::kSyncing) &&
              static_cast<int>(core::SyncLook::Problem) ==
                  static_cast<int>(SyncStatusCard::Look::kProblem));
static_assert(static_cast<int>(core::SyncLine::LastSynced) ==
                  static_cast<int>(SyncStatusCard::Line::kLastSynced) &&
              static_cast<int>(core::SyncLine::NotSyncedYet) ==
                  static_cast<int>(SyncStatusCard::Line::kNotSyncedYet) &&
              static_cast<int>(core::SyncLine::Connecting) ==
                  static_cast<int>(SyncStatusCard::Line::kConnecting) &&
              static_cast<int>(core::SyncLine::Receiving) ==
                  static_cast<int>(SyncStatusCard::Line::kReceiving) &&
              static_cast<int>(core::SyncLine::Sending) ==
                  static_cast<int>(SyncStatusCard::Line::kSending) &&
              static_cast<int>(core::SyncLine::Finishing) ==
                  static_cast<int>(SyncStatusCard::Line::kFinishing) &&
              static_cast<int>(core::SyncLine::Unreachable) ==
                  static_cast<int>(SyncStatusCard::Line::kUnreachable) &&
              static_cast<int>(core::SyncLine::Full) ==
                  static_cast<int>(SyncStatusCard::Line::kFull));

void SyncService::TurnOn(const std::string& device_name) {
  impl().TurnOn(device_name, SyncPlatformName());
}

const char* SyncPlatformName() {
#if BUILDFLAG(IS_MAC)
  return "macos";
#elif BUILDFLAG(IS_ANDROID)
  return "android";
#elif BUILDFLAG(IS_WIN)
  return "windows";
#else
  return "linux";
#endif
}

void SyncService::CheckNow() {
  impl().CheckNow();
}

void SyncService::CameToFront() {
  impl().CameToFront();
}

void SyncService::TurnOff() {
  impl().TurnOff();
}

void SyncService::RemoveDevice(const std::string& id) {
  impl().RemoveDevice(id, /*told=*/false);
}

void SyncService::RemoveToldDevice(const std::string& id) {
  impl().RemoveDevice(id, /*told=*/true);
}

void SyncService::RenameDevice(const std::string& id,
                               const std::string& name,
                               base::OnceCallback<void(bool)> done) {
  impl().RenameDevice(id, name, std::move(done));
}

// static
std::string SyncService::CleanDeviceName(const std::string& name) {
  return std::string(core::sync_clean_device_name(name));
}

void SyncService::StartAddingDevice(base::RepeatingCallback<void(std::string)> on_code,
                                    base::OnceCallback<void(std::string, std::string)> on_hello,
                                    base::OnceCallback<void(SyncJoinResult)> done) {
  impl().StartAddingDevice(std::move(on_code), std::move(on_hello), std::move(done));
}

void SyncService::ApproveAddingDevice(UnlockProof proof) {
  impl().ApproveAddingDevice();
}

void SyncService::CancelAddingDevice() {
  impl().CancelAddingDevice();
}

void SyncService::JoinWithCode(UnlockProof proof,
                               const std::string& digits,
                               const std::string& device_name,
                               base::OnceCallback<void(SyncJoinResult)> done) {
  impl().JoinWithCode(digits, device_name, SyncPlatformName(), std::move(done));
}

void SyncService::RestoreWithPhrase(UnlockProof proof,
                                    const std::string& words,
                                    const std::string& device_name,
                                    base::OnceCallback<void(SyncJoinResult)> done) {
  impl().RestoreWithPhrase(words, device_name, SyncPlatformName(), std::move(done));
}

void SyncService::RecoveryPhrase(
    base::OnceCallback<void(std::optional<SyncPhraseInfo>)> done) {
  impl().RecoveryPhrase(std::move(done));
}

void SyncService::MakeRecoveryPhrase(
    UnlockProof proof,
    base::OnceCallback<void(std::vector<std::string>)> done) {
  impl().MakeRecoveryPhrase(std::move(done));
}

bool SyncService::HasPendingRecoveryPhrase() const {
  return !const_cast<SyncService*>(this)->impl().pending_phrase_.words().empty();
}

void SyncService::PendingRecoveryPhrase(
    UnlockProof proof,
    base::OnceCallback<void(std::vector<std::string>)> done) {
  impl().PendingRecoveryPhrase(std::move(done));
}

void SyncService::RecoveryPhraseShown() {
  impl().pending_phrase_.Clear();
}

void SyncService::RemoveRecoveryPhrase(const std::string& key,
                                       base::OnceCallback<void(bool)> done) {
  impl().RemoveRecoveryPhrase(key, std::move(done));
}

void SyncService::NextNotice(base::OnceCallback<void(SyncNotice)> done) {
  if (!impl().NoticesMayCome()) {
    std::move(done).Run(SyncNotice());
    return;
  }
  impl().worker().AsyncCall(&SyncWorker::News)
      .Then(base::BindOnce(
          [](base::OnceCallback<void(SyncNotice)> done, SyncNews news) {
            // Sync may have gone off meanwhile.
            Impl& impl = SyncService::Get().impl();
            std::move(done).Run(impl.NoticesMayCome() ? impl.notices_.Next(news) : SyncNotice());
          },
          std::move(done)));
}

void SyncService::IsNoticeDue(const SyncNotice& notice, base::OnceCallback<void(bool)> done) {
  impl().worker().AsyncCall(&SyncWorker::News)
      .Then(base::BindOnce(
          [](const SyncNotice& notice, base::OnceCallback<void(bool)> done, SyncNews news) {
            std::move(done).Run(SyncService::Get().impl().NoticesMayCome() &&
                                IsStillNews(notice, news));
          },
          notice, std::move(done)));
}

void SyncService::NoticeAnswered(const SyncNotice& notice) {
  // At once here too, so a look before the worker has noted it doesn't bring it back.
  impl().notices_.PutOff(notice);
  impl().worker().AsyncCall(&SyncWorker::Tell).WithArgs(notice.phrase, notice.devices);
}

void SyncService::NoticePutOff(const SyncNotice& notice) {
  impl().notices_.PutOff(notice);
}

void SyncService::CancelJoin() {
  impl().CancelJoin();
}

bool SyncService::AsksAboutOwnData() const {
  const PrefService& local_state = *g_browser_process->local_state();
  size_t profiles = 1;
  if (ProfileManager* manager = g_browser_process->profile_manager()) {
    profiles = std::max<size_t>(1, manager->GetProfileAttributesStorage().GetNumberOfProfiles());
  }
  const std::vector<Space> spaces = ReadSpaces(local_state, std::string());
  size_t pinned = 0;
  for (const Space& space : spaces) {
    for (const SavedTab& tab : ReadSpaceTabs(local_state, space.id)) {
      pinned += tab.pinned ? 1 : 0;
    }
  }
  const size_t archived = ReadArchive(local_state, base::Time::Now()).size();
  return core::sync_own_copy_asks(
      static_cast<uint32_t>(profiles), static_cast<uint32_t>(spaces.size()),
      static_cast<uint32_t>(CountSyncedBookmarks()), static_cast<uint32_t>(pinned),
      static_cast<uint32_t>(archived));
}

void SyncService::SetReplaceOnJoin(bool replace) {
  replace_on_join_.Set(replace);
}

bool SyncService::SendsOwnCopy(const std::string& mirror,
                               const std::string& profile_id,
                               const std::string& space_id) const {
  return core::sync_own_copy_sends(g_browser_process->local_state()->GetString(kSyncReplacingPref),
                                   mirror, profile_id, space_id);
}

void SyncService::TookGroupsCopy(const std::string& mirror) {
  PrefService& local_state = *g_browser_process->local_state();
  const std::string state = local_state.GetString(kSyncReplacingPref);
  if (!state.empty()) {
    local_state.SetString(kSyncReplacingPref,
                          std::string(core::sync_own_copy_took(state, mirror)));
  }
}

void SyncService::MetGroupProfiles(const std::string& target_json) {
  PrefService& local_state = *g_browser_process->local_state();
  const std::string state = local_state.GetString(kSyncReplacingPref);
  if (!state.empty()) {
    local_state.SetString(kSyncReplacingPref,
                          std::string(core::sync_own_copy_met_profiles(state, target_json)));
  }
}

void SyncService::MetGroupSpaces(const std::vector<std::string>& space_ids) {
  PrefService& local_state = *g_browser_process->local_state();
  const std::string state = local_state.GetString(kSyncReplacingPref);
  if (!state.empty()) {
    local_state.SetString(
        kSyncReplacingPref,
        std::string(core::sync_own_copy_met_spaces(state, ToRustStrings(space_ids))));
  }
}

bool SyncService::GroupHadProfile(const std::string& profile_id) const {
  return core::sync_own_copy_group_had(
      g_browser_process->local_state()->GetString(kSyncReplacingPref), profile_id);
}

void SyncService::Edit(const std::string& id,
                       const std::string& kind,
                       const std::string& field,
                       const std::string& value_json) {
  impl().worker().AsyncCall(&SyncWorker::Edit).WithArgs(id, kind, field, value_json);
  impl().LocalChanged();
}

void SyncService::DeleteRecord(const std::string& id, const std::string& kind) {
  DeleteRecords({id}, kind);
}

void SyncService::DeleteRecords(std::vector<std::string> ids, const std::string& kind) {
  if (ids.empty()) {
    return;
  }
  // A target asked for before this still has them: applying it would bring them back.
  impl().mirror_targets_.Deleted();
  impl().worker().AsyncCall(&SyncWorker::DeleteRecords).WithArgs(std::move(ids), kind);
  impl().LocalChanged();
}

void SyncService::Revive(std::vector<std::string> ids, const std::string& kind) {
  if (ids.empty()) {
    return;
  }
  impl().worker().AsyncCall(&SyncWorker::Revive).WithArgs(std::move(ids), kind);
  impl().LocalChanged();
}

void SyncService::RecordsJson(const std::string& kind, base::OnceCallback<void(std::string)> done) {
  impl().worker().AsyncCall(&SyncWorker::RecordsJson).WithArgs(kind).Then(std::move(done));
}

void SyncService::Devices(base::OnceCallback<void(std::vector<SyncDeviceInfo>)> done) {
  impl().worker().AsyncCall(&SyncWorker::Devices)
      .Then(base::BindOnce(
          [](base::OnceCallback<void(std::vector<SyncDeviceInfo>)> done,
             std::vector<SyncDeviceInfo> devices) {
            // This device's own row says when it last synced, not when its marker was renewed.
            for (SyncDeviceInfo& d : devices) {
              if (d.this_device) {
                d.last_synced_ms =
                    ThisDeviceLastSyncedMs(d.last_synced_ms, SyncService::Get().last_synced());
              }
            }
            std::move(done).Run(std::move(devices));
          },
          std::move(done)));
}

void SyncService::SendTab(const std::string& to, const SyncSentTab& page) {
  impl()
      .worker()
      .AsyncCall(&SyncWorker::SendTab)
      .WithArgs("sent-" + base::Uuid::GenerateRandomV4().AsLowercaseString(), to, page);
  impl().LocalChanged();
}

void SyncService::TakeSentTabs(base::OnceCallback<void(std::vector<SyncSentTab>)> done) {
  impl().worker().AsyncCall(&SyncWorker::TakeSentTabs)
      .Then(base::BindOnce(
          [](base::OnceCallback<void(std::vector<SyncSentTab>)> done,
             std::vector<SyncSentTab> tabs) {
            // Their deletes go up soon; taking nothing changes nothing, so checks don't chain.
            if (!tabs.empty()) {
              SyncService::Get().impl().LocalChanged();
            }
            std::move(done).Run(std::move(tabs));
          },
          std::move(done)));
}

namespace {

std::string MirrorOf(const std::string& kinds,
                     const std::string& scope_field,
                     const std::string& scope_value_json) {
  return kinds + "|" + scope_field + "|" + scope_value_json;
}

}  // namespace

void SyncService::MirrorLocal(const std::string& kinds,
                              const std::string& scope_field,
                              const std::string& scope_value_json,
                              const std::string& nodes_json,
                              bool applied) {
  if (!applied) {
    impl().mirror_targets_.Exported(MirrorOf(kinds, scope_field, scope_value_json));
  }
  impl()
      .worker()
      .AsyncCall(&SyncWorker::MirrorLocal)
      .WithArgs(kinds, scope_field, scope_value_json, nodes_json, applied);
  impl().Reported();
  if (!applied) {
    impl().LocalChanged();
  }
}

void SyncService::ForgetBase(const std::string& kinds,
                             const std::string& scope_field,
                             const std::string& scope_value_json) {
  impl().worker().AsyncCall(&SyncWorker::ForgetBase).WithArgs(kinds, scope_field, scope_value_json);
}

void SyncService::MirrorBase(const std::string& kinds,
                             const std::string& scope_field,
                             const std::string& scope_value_json,
                             base::OnceCallback<void(std::string)> done) {
  impl()
      .worker()
      .AsyncCall(&SyncWorker::MirrorBase)
      .WithArgs(kinds, scope_field, scope_value_json)
      .Then(std::move(done));
}

namespace {
// The name MirrorTargets knows a space's tabs by.
std::string TabsMirrorOf(const std::string& space) {
  return "tabs|" + space;
}
}  // namespace

void SyncService::MirrorTabs(const std::string& space,
                             SyncSpaceTabs tabs,
                             std::vector<std::string> others,
                             bool applied,
                             base::OnceCallback<void(SyncSpaceTabs)> done) {
  if (!applied) {
    impl().mirror_targets_.Exported(TabsMirrorOf(space));
  }
  impl()
      .worker()
      .AsyncCall(&SyncWorker::MirrorTabs)
      .WithArgs(space, std::move(tabs), std::move(others), applied)
      .Then(std::move(done));
  impl().Reported();
  if (!applied) {
    impl().LocalChanged();
  }
}

void SyncService::TabsTarget(const std::string& space,
                             base::OnceCallback<void(SyncSpaceTabs)> done) {
  const int asked = impl().mirror_targets_.Asked(TabsMirrorOf(space));
  impl()
      .worker()
      .AsyncCall(&SyncWorker::TabsTarget)
      .WithArgs(space)
      .Then(base::BindOnce(&SyncService::OnTabsTarget, base::Unretained(this), space, asked,
                           impl().group(), std::move(done)));
}

void SyncService::OnTabsTarget(const std::string& space,
                               int asked,
                               int asked_group,
                               base::OnceCallback<void(SyncSpaceTabs)> done,
                               SyncSpaceTabs tabs) {
  if (!KeepsMirrorTarget(state_, asked_group, impl().group())) {
    return;
  }
  if (!impl().mirror_targets_.Current(TabsMirrorOf(space), asked)) {
    TabsTarget(space, std::move(done));
    return;
  }
  std::move(done).Run(std::move(tabs));
}

void SyncService::UnconfirmedProfiles(
    base::OnceCallback<void(std::vector<std::string>)> done) {
  impl().worker().AsyncCall(&SyncWorker::UnconfirmedProfiles).Then(std::move(done));
}

void SyncService::ConfirmProfileGone(const std::string& id) {
  impl().worker().AsyncCall(&SyncWorker::ConfirmProfileGone).WithArgs(id);
  impl().LocalChanged();
}

void SyncService::RenewProfile(const std::string& id,
                               base::OnceCallback<void(std::string)> done) {
  impl().worker().AsyncCall(&SyncWorker::RenewProfile).WithArgs(id).Then(std::move(done));
  impl().LocalChanged();
}

void SyncService::MeetProfiles(std::vector<std::string> ids,
                               std::vector<std::string> names,
                               base::OnceCallback<void(std::vector<std::string>)> done) {
  impl()
      .worker()
      .AsyncCall(&SyncWorker::MeetProfiles)
      .WithArgs(std::move(ids), std::move(names))
      .Then(std::move(done));
}

void SyncService::MirrorTarget(const std::string& kinds,
                               const std::string& scope_field,
                               const std::string& scope_value_json,
                               base::OnceCallback<void(std::string)> done) {
  const int asked = impl().mirror_targets_.Asked(MirrorOf(kinds, scope_field, scope_value_json));
  impl()
      .worker()
      .AsyncCall(&SyncWorker::MirrorTarget)
      .WithArgs(kinds, scope_field, scope_value_json)
      .Then(base::BindOnce(&SyncService::OnMirrorTarget, base::Unretained(this), kinds,
                           scope_field, scope_value_json, asked, impl().group(),
                           std::move(done)));
}

void SyncService::OnMirrorTarget(const std::string& kinds,
                                 const std::string& scope_field,
                                 const std::string& scope_value_json,
                                 int asked,
                                 int asked_group,
                                 base::OnceCallback<void(std::string)> done,
                                 std::string json) {
  // Sync went off, or another group came, meanwhile: the target is no group's (it would empty
  // the mirror), and isn't passed on.
  if (!KeepsMirrorTarget(state_, asked_group, impl().group())) {
    return;
  }
  // Worked out before the scope's copy last went up: it would undo that, so it's asked again.
  if (!impl().mirror_targets_.Current(MirrorOf(kinds, scope_field, scope_value_json), asked)) {
    MirrorTarget(kinds, scope_field, scope_value_json, std::move(done));
    return;
  }
  std::move(done).Run(std::move(json));
}

void SyncService::SpaceIds(std::vector<std::string> ids,
                           std::vector<std::string> names,
                           std::vector<std::string> profiles,
                           base::OnceCallback<void(std::vector<std::string>)> done) {
  impl()
      .worker()
      .AsyncCall(&SyncWorker::SpaceIds)
      .WithArgs(std::move(ids), std::move(names), std::move(profiles))
      .Then(std::move(done));
}

void SyncService::AddObserver(SyncObserver* observer) {
  impl().observers_.AddObserver(observer);
}

void SyncService::RemoveObserver(SyncObserver* observer) {
  impl().observers_.RemoveObserver(observer);
}

}  // namespace lb
