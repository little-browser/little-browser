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
#include "net/base/load_flags.h"
#include "net/http/http_response_headers.h"
#include "net/traffic_annotation/network_traffic_annotation.h"
#include "net/url_request/redirect_info.h"
#include "services/network/public/cpp/resource_request.h"
#include "services/network/public/cpp/shared_url_loader_factory.h"
#include "services/network/public/cpp/simple_url_loader.h"
#include "services/network/public/mojom/url_response_head.mojom.h"
#include "url/gurl.h"

#if !BUILDFLAG(IS_ANDROID)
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
constexpr base::TimeDelta kRequestTimeout = base::Minutes(2);
// A whole snapshot within the store's 50 MB per group, and then some.
constexpr size_t kMaxAnswer = 64 * 1024 * 1024;
#if !BUILDFLAG(IS_ANDROID)
// Idle for this long counts as not in use: checks slow to every 30 minutes.
constexpr base::TimeDelta kIdleAfter = base::Minutes(5);
#endif
// A pairing code works for 10 minutes; its slot is read this often meanwhile.
constexpr base::TimeDelta kPairingFor = base::Minutes(10);
constexpr base::TimeDelta kPairingPollEvery = base::Seconds(3);

constexpr net::NetworkTrafficAnnotationTag kSyncAnnotation =
    net::DefineNetworkTrafficAnnotation("lb_sync_store", R"(
      semantics {
        sender: "Little Browser sync"
        description:
          "Syncs this browser's bookmarks, spaces, pinned tabs and settings with the user's other "
          "devices through Little Browser's sync store, which keeps only end-to-end-encrypted "
          "files it can't read."
        trigger:
          "When sync is on: at startup, every 2 minutes while the browser is used and every 30 "
          "minutes while idle, and right after a change."
        data:
          "The group's id, this device's write token, and encrypted files of padded sizes."
        destination: OTHER
        destination_other: "Little Browser's sync store, or the store the user chose."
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

// A random id for this device's records.
std::string NewDeviceId() {
  return base::HexEncodeLower(base::RandBytesAsVector(16));
}

std::string ToString(const rust::String& s) {
  return std::string(s);
}

rust::Vec<core::SyncHeader> ToRustHeaders(
    const std::vector<std::pair<std::string, std::string>>& headers) {
  rust::Vec<core::SyncHeader> out;
  for (const auto& [name, value] : headers) {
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
    core::SyncStep step = (*session_)->next_step(has_answer, status, ToRustHeaders(headers),
                                                 ToBytes(body), NowMs(), in_use,
                                                 added_at_ms);
    if (step.kind != core::SyncStepKind::Send) {
      Save();
    }
    return step;
  }

  bool TakeChanged() { return session_ && (*session_)->take_changed(); }

  bool HasRead() { return session_ && (*session_)->has_read(); }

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

  std::string RemoveDevice(const std::string& id) {
    if (!session_) {
      return std::string();
    }
    const std::string hash = ToString((*session_)->remove_device(id, NowMs()));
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

  std::string PairingStart(const std::string& store_url) {
    return session_ ? ToString((*session_)->pairing_start(
                          store_url, static_cast<uint64_t>(base::Time::Now().ToTimeT())))
                    : std::string();
  }

  core::SyncRequest PairingPollRequest() {
    return session_ ? (*session_)->pairing_poll_request() : core::SyncRequest{};
  }

  core::SyncPairingHello PairingRead(uint16_t status, std::string body) {
    if (!session_) {
      return core::SyncPairingHello{};
    }
    return (*session_)->pairing_read(status, ToBytes(body));
  }

  std::vector<core::SyncRequest> PairingApprove() {
    std::vector<core::SyncRequest> out;
    if (!session_) {
      return out;
    }
    for (core::SyncRequest& r : (*session_)->pairing_approve(NowMs())) {
      out.push_back(std::move(r));
    }
    Save();
    return out;
  }

  void PairingCancel() {
    if (session_) {
      (*session_)->pairing_cancel();
    }
  }

  // Starts joining from a scanned code: answers why it can't ("not_a_code", "expired"; "" when
  // it can) and the sync store its requests go to.
  std::pair<std::string, std::string> JoinStart(const std::string& link,
                                                const std::string& name,
                                                const std::string& platform) {
    joining_.emplace(core::sync_join(link, NewDeviceId(), name, platform, NowMs()));
    const std::string error = ToString((*joining_)->load_error());
    if (!error.empty()) {
      joining_.reset();
      return {error, std::string()};
    }
    return {std::string(), ToString((*joining_)->join_route())};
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

  // Starts joining by showing a code, waiting on `store_url`: answers the code's link.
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

  bool HasRecovery() { return session_ && (*session_)->has_recovery(); }

  // Making a recovery phrase: what lets its token in on the store.
  core::SyncRequest RecoveryStart() {
    return session_ ? (*session_)->recovery_start() : core::SyncRequest{};
  }

  // The store's answer to RecoveryStart's request: the words, and what takes the old phrase's
  // token off. Saved once the group is sealed to it.
  core::SyncRecovery RecoveryAdded(bool has_answer,
                                   uint16_t status,
                                   std::vector<std::pair<std::string, std::string>> headers,
                                   std::string body) {
    if (!session_) {
      return core::SyncRecovery{{}, core::SyncRequest{}, rust::String("refused")};
    }
    core::SyncRecovery made = (*session_)->recovery_added(has_answer, status, ToRustHeaders(headers),
                                                          ToBytes(body), NowMs());
    if (std::string(made.failure).empty()) {
      Save();
    }
    return made;
  }

  // Removing the group's phrase: what takes its token off the store.
  core::SyncRequest RecoveryRemove() {
    if (!session_) {
      return core::SyncRequest{};
    }
    core::SyncRequest remove = (*session_)->recovery_remove(NowMs());
    Save();
    return remove;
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
    core::SyncJoinStep step = (*joining_)->join_step(has_answer, status, ToRustHeaders(headers),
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

  // The group's sync store, once joined.
  std::string JoinedRoute() { return session_ ? ToString((*session_)->join_route()) : ""; }

  void JoinCancel() { joining_.reset(); }

  // Starts showing a typed code for a new device, this group being on `store_url`: false when
  // sync isn't on.
  bool OfferStart(const std::string& store_url) {
    return session_ && (*session_)->offer_start(store_url, NowMs());
  }

  // The next step of showing it and letting the device that types it in; once it is in, the
  // session is saved.
  core::SyncJoinStep OfferStep(bool has_answer,
                               uint16_t status,
                               std::vector<std::pair<std::string, std::string>> headers,
                               std::string body) {
    if (!session_) {
      return core::SyncJoinStep{core::SyncJoinKind::Failed, core::SyncRequest{}, 0,
                                rust::String("refused"), rust::String()};
    }
    core::SyncJoinStep step = (*session_)->offer_step(has_answer, status, ToRustHeaders(headers),
                                                      ToBytes(body), NowMs());
    if (step.kind == core::SyncJoinKind::Joined) {
      Save();
    }
    return step;
  }

  std::string OfferName() { return session_ ? ToString((*session_)->offer_name()) : ""; }

  void OfferApprove() {
    if (session_) {
      (*session_)->offer_approve();
    }
  }

  // Stops showing it: what clears its slot (an empty method for nothing).
  core::SyncRequest OfferCancel() {
    return session_ ? (*session_)->offer_cancel() : core::SyncRequest{};
  }

  void Edit(const std::string& id,
            const std::string& kind,
            const std::string& field,
            const std::string& value_json) {
    if (session_ && (*session_)->edit(id, kind, field, value_json, NowMs())) {
      Save();
    }
  }

  void DeleteRecord(const std::string& id, const std::string& kind) {
    if (session_ && (*session_)->delete_record(id, kind, NowMs())) {
      Save();
    }
  }

  void MirrorLocal(const std::string& kinds,
                   const std::string& scope_field,
                   const std::string& scope_value_json,
                   const std::string& nodes_json) {
    if (session_ &&
        (*session_)->mirror_local(kinds, scope_field, scope_value_json, nodes_json, NowMs())) {
      Save();
    }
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
      out.push_back(std::move(info));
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
    g_browser_process->os_crypt_async()->GetInstance(
        base::BindOnce(&Impl::OnEncryptor, weak_.GetWeakPtr()));
  }

  void TurnOn(const std::string& name, const std::string& platform) {
    if (owner_->state_ == SyncState::kOn || !encryptor_) {
      return;
    }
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

  void CheckNow() {
    if (owner_->state_ != SyncState::kOn) {
      return;
    }
    if (checking_) {
      check_again_ = true;
      return;
    }
    timer_.Stop();
    checking_ = true;
    worker_.AsyncCall(&SyncWorker::StartCheck);
    Next(false, 0, {}, std::string());
  }

  base::SequenceBound<SyncWorker>& worker() { return worker_; }

  // Turns sync off on this device: it marks itself as left and uploads that, then takes its token
  // off the store (on the group's last device that deletes the group) and forgets the group.
  void TurnOff() {
    if (owner_->state_ != SyncState::kOn && owner_->state_ != SyncState::kRemoved) {
      return;
    }
    if (owner_->state_ == SyncState::kRemoved) {
      Forget();
      return;
    }
    turning_off_ = true;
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

  void RemoveDevice(const std::string& id) {
    worker_.AsyncCall(&SyncWorker::RemoveDevice)
        .WithArgs(id)
        .Then(base::BindOnce(&Impl::OnDeviceRemoved, weak_.GetWeakPtr()));
  }

  // Adding a device with both codes at once: the QR code's pairing and the typed code's offer
  // run side by side, and lb-core's add_device rule says what each event does to them.
  void StartAddingDevice(base::OnceCallback<void(std::string)> on_qr,
                         base::RepeatingCallback<void(std::string)> on_digits,
                         base::OnceCallback<void(std::string, std::string)> on_hello,
                         base::OnceCallback<void(SyncJoinResult)> done) {
    CancelAddingDevice();
    add_state_ = core::SyncAddState{core::SyncAddCode::None, false};
    on_add_hello_ = std::move(on_hello);
    add_done_ = std::move(done);
    // The typed code first: when it can't start (sync isn't on), adding ends before the QR code
    // is made.
    ShowTypedCode(
        std::move(on_digits),
        base::BindOnce(
            [](base::WeakPtr<Impl> self, std::string name) {
              if (self) {
                self->OnAddHello(core::SyncAddCode::Typed, std::move(name), std::string());
              }
            },
            weak_.GetWeakPtr()),
        base::BindOnce(&Impl::OnTypedEnded, weak_.GetWeakPtr()));
    if (add_done_.is_null()) {
      return;
    }
    StartPairing(std::move(on_qr), base::BindOnce(
                                       [](base::WeakPtr<Impl> self, std::string name,
                                          std::string platform) {
                                         if (self) {
                                           self->OnAddHello(core::SyncAddCode::Qr,
                                                            std::move(name), std::move(platform));
                                         }
                                       },
                                       weak_.GetWeakPtr()));
  }

  void ApproveAddingDevice() {
    if (add_done_.is_null()) {
      return;
    }
    if (add_state_.answered == core::SyncAddCode::Qr) {
      ApprovePairing(base::BindOnce(&Impl::AddEvent, weak_.GetWeakPtr(), core::SyncAddCode::Qr,
                                    core::SyncAddOutcome::Added));
    } else if (add_state_.answered == core::SyncAddCode::Typed) {
      ApproveTypedCode();
    }
  }

  void CancelAddingDevice() {
    const bool adding = !add_done_.is_null();
    add_done_.Reset();
    on_add_hello_.Reset();
    if (adding) {
      CancelPairing();
      CancelTypedCode();
    }
  }

  // The typed code's name, or the QR code's name and platform: a new device answered `code`.
  void OnAddHello(core::SyncAddCode code, std::string name, std::string platform) {
    add_name_ = std::move(name);
    add_platform_ = std::move(platform);
    AddEvent(code, core::SyncAddOutcome::None);
  }

  void OnTypedEnded(SyncJoinResult result) {
    core::SyncAddOutcome outcome = core::SyncAddOutcome::Refused;
    switch (result) {
      case SyncJoinResult::kAdded:
      case SyncJoinResult::kJoined:
        outcome = core::SyncAddOutcome::Added;
        break;
      case SyncJoinResult::kWrongCode:
        outcome = core::SyncAddOutcome::WrongCode;
        break;
      case SyncJoinResult::kExpired:
        outcome = core::SyncAddOutcome::Expired;
        break;
      case SyncJoinResult::kUnreachable:
        outcome = core::SyncAddOutcome::Unreachable;
        break;
      case SyncJoinResult::kNotACode:
      case SyncJoinResult::kRefused:
        break;
    }
    AddEvent(core::SyncAddCode::Typed, outcome);
  }

  // `code` was answered (`outcome` None) or ended: stop, ask and end as lb-core says.
  void AddEvent(core::SyncAddCode code, core::SyncAddOutcome outcome) {
    if (add_done_.is_null()) {
      return;  // cancelled, or over
    }
    const core::SyncAddActions actions = core::sync_add_device_next(add_state_, code, outcome);
    add_state_ = actions.state;
    if (actions.stop == core::SyncAddCode::Qr) {
      CancelPairing();
    } else if (actions.stop == core::SyncAddCode::Typed) {
      CancelTypedCode();
    }
    if (actions.ask && !on_add_hello_.is_null()) {
      std::move(on_add_hello_).Run(add_name_, add_platform_);
    }
    if (actions.end == core::SyncAddOutcome::None) {
      return;
    }
    SyncJoinResult result = SyncJoinResult::kRefused;
    switch (actions.end) {
      case core::SyncAddOutcome::Added:
        result = SyncJoinResult::kAdded;
        Welcome();
        break;
      case core::SyncAddOutcome::WrongCode:
        result = SyncJoinResult::kWrongCode;
        break;
      case core::SyncAddOutcome::Expired:
        result = SyncJoinResult::kExpired;
        break;
      case core::SyncAddOutcome::Unreachable:
        result = SyncJoinResult::kUnreachable;
        break;
      default:
        break;
    }
    on_add_hello_.Reset();
    std::move(add_done_).Run(result);
  }

  // Adding a device: `on_code` gets the pairing code's text; `on_hello` the new device's name and
  // platform once it scanned the code.
  void StartPairing(base::OnceCallback<void(std::string)> on_code,
                    base::OnceCallback<void(std::string, std::string)> on_hello) {
    on_hello_ = std::move(on_hello);
    pairing_until_ = base::Time::Now() + kPairingFor;
    worker_.AsyncCall(&SyncWorker::PairingStart)
        .WithArgs(SyncStoreUrl())
        .Then(std::move(on_code).Then(base::BindOnce(&Impl::PollPairing, weak_.GetWeakPtr())));
  }

  void ApprovePairing(base::OnceClosure done) {
    pairing_timer_.Stop();
    worker_.AsyncCall(&SyncWorker::PairingApprove)
        .Then(base::BindOnce(&Impl::SendAll, weak_.GetWeakPtr(), std::move(done)));
  }

  void CancelPairing() {
    pairing_timer_.Stop();
    on_hello_.Reset();
    worker_.AsyncCall(&SyncWorker::PairingCancel);
  }

  // A scanned code: joining a group as a new device while sync is off here (or this device was
  // removed); one at a time.
  void Join(const std::string& link,
            const std::string& name,
            const std::string& platform,
            base::OnceCallback<void(SyncJoinResult)> done) {
    if (!encryptor_ || !join_done_.is_null()) {
      std::move(done).Run(SyncJoinResult::kRefused);
      return;
    }
    join_done_ = std::move(done);
    if (owner_->state_ != SyncState::kOff && owner_->state_ != SyncState::kRemoved) {
      FinishJoin(SyncJoinResult::kRefused);
      return;
    }
    worker_.AsyncCall(&SyncWorker::JoinStart)
        .WithArgs(link, name, platform)
        .Then(base::BindOnce(&Impl::OnJoinStarted, weak_.GetWeakPtr()));
  }

  // Joining a group by typing a code: while sync is off here (or this device was removed), and
  // one at a time.
  void JoinWithCode(const std::string& digits,
                    const std::string& name,
                    const std::string& platform,
                    base::OnceCallback<void(SyncJoinResult)> done) {
    if (!encryptor_ || !join_done_.is_null() ||
        (owner_->state_ != SyncState::kOff && owner_->state_ != SyncState::kRemoved)) {
      std::move(done).Run(SyncJoinResult::kRefused);
      return;
    }
    join_done_ = std::move(done);
    join_route_ = SyncStoreUrl();
    worker_.AsyncCall(&SyncWorker::JoinTypedStart)
        .WithArgs(digits, join_route_, name, platform)
        .Then(base::BindOnce(&Impl::OnJoinTypedStarted, weak_.GetWeakPtr()));
  }

  // Restoring a group from its recovery phrase: while sync is off here (or this device was
  // removed), and one at a time, as joining is.
  void RestoreWithPhrase(const std::string& words,
                         const std::string& name,
                         const std::string& platform,
                         base::OnceCallback<void(SyncJoinResult)> done) {
    if (!encryptor_ || !join_done_.is_null() ||
        (owner_->state_ != SyncState::kOff && owner_->state_ != SyncState::kRemoved)) {
      std::move(done).Run(SyncJoinResult::kRefused);
      return;
    }
    join_done_ = std::move(done);
    join_route_ = SyncStoreUrl();
    worker_.AsyncCall(&SyncWorker::RestoreStart)
        .WithArgs(words, join_route_, name, platform)
        .Then(base::BindOnce(&Impl::OnJoinTypedStarted, weak_.GetWeakPtr()));
  }

  void HasRecoveryPhrase(base::OnceCallback<void(bool)> done) {
    worker_.AsyncCall(&SyncWorker::HasRecovery).Then(std::move(done));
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

  void RemoveRecoveryPhrase() {
    worker_.AsyncCall(&SyncWorker::RecoveryRemove)
        .Then(base::BindOnce(&Impl::SendThen, weak_.GetWeakPtr(),
                             base::BindOnce(&Impl::CheckNow, weak_.GetWeakPtr())));
  }

  void CancelJoin() {
    join_timer_.Stop();
    join_done_.Reset();
    worker_.AsyncCall(&SyncWorker::JoinCancel);
  }

  // Adding a device by showing a typed code: while sync is on, one at a time.
  void ShowTypedCode(base::RepeatingCallback<void(std::string)> on_code,
                     base::OnceCallback<void(std::string)> on_hello,
                     base::OnceCallback<void(SyncJoinResult)> done) {
    if (!encryptor_ || !offer_done_.is_null() || owner_->state_ != SyncState::kOn) {
      std::move(done).Run(SyncJoinResult::kRefused);
      return;
    }
    on_offer_code_ = std::move(on_code);
    on_offer_hello_ = std::move(on_hello);
    offer_done_ = std::move(done);
    worker_.AsyncCall(&SyncWorker::OfferStart)
        .WithArgs(SyncStoreUrl())
        .Then(base::BindOnce(&Impl::OnOfferStarted, weak_.GetWeakPtr()));
  }

  void ApproveTypedCode() {
    if (offer_done_.is_null()) {
      return;
    }
    worker_.AsyncCall(&SyncWorker::OfferApprove)
        .Then(base::BindOnce(&Impl::OfferNext, weak_.GetWeakPtr(), false, 0,
                             std::vector<std::pair<std::string, std::string>>(), std::string()));
  }

  void CancelTypedCode() {
    offer_timer_.Stop();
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
    if (checking_) {
      check_again_ = true;
      return;
    }
    if (!timer_.IsRunning() || timer_.GetCurrentDelay() > kCheckAfterChange) {
      timer_.Start(FROM_HERE, kCheckAfterChange,
                   base::BindOnce(&Impl::CheckNow, base::Unretained(this)));
    }
  }

  void Changed() {
    for (SyncObserver& o : observers_) {
      o.OnSyncRecordsChanged();
    }
  }

  base::ObserverList<SyncObserver> observers_;
  MirrorTargets mirror_targets_;

 private:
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
    worker_.AsyncCall(&SyncWorker::HasRead)
        .Then(base::BindOnce(&Impl::OnLoadedOn, weak_.GetWeakPtr()));
  }

  void OnLoadedOn(bool has_read) {
    owner_->has_read_ = has_read;
    SetState(SyncState::kOn);
    timer_.Start(FROM_HERE, kFirstCheckAfter,
                 base::BindOnce(&Impl::CheckNow, base::Unretained(this)));
  }

  void SetState(SyncState state) {
    owner_->state_ = state;
    if (state != SyncState::kOn) {
      owner_->has_read_ = false;
      owner_->profiles_matched_ = false;
      FinishPhrase({});
    }
    for (SyncObserver& o : observers_) {
      o.OnSyncStateChanged();
    }
  }

  void Next(bool has_answer,
            uint16_t status,
            std::vector<std::pair<std::string, std::string>> headers,
            std::string body) {
    worker_.AsyncCall(&SyncWorker::Next)
        .WithArgs(has_answer, status, std::move(headers), std::move(body), InUse(), added_at_ms_)
        .Then(base::BindOnce(&Impl::OnStep, weak_.GetWeakPtr()));
  }

  void OnStep(core::SyncStep step) {
    switch (step.kind) {
      case core::SyncStepKind::Send:
        Send(step.request);
        return;
      case core::SyncStepKind::Removed:
        checking_ = false;
        SetState(SyncState::kRemoved);
        return;
      case core::SyncStepKind::Done:
      default:
        break;
    }
    checking_ = false;
    owner_->unreachable_ = step.unreachable;
    worker_.AsyncCall(&SyncWorker::HasRead)
        .Then(base::BindOnce(&Impl::OnRead, weak_.GetWeakPtr(),
                             base::Milliseconds(step.next_check_ms)));
  }

  void OnRead(base::TimeDelta next, bool has_read) {
    if (owner_->state_ == SyncState::kOn) {
      owner_->has_read_ = has_read;
    }
    worker_.AsyncCall(&SyncWorker::TakeChanged)
        .Then(base::BindOnce(&Impl::OnChecked, weak_.GetWeakPtr(), next));
  }

  void OnChecked(base::TimeDelta next, bool changed) {
    VLOG(1) << "lb sync: checked, " << (changed ? "records changed" : "nothing new")
            << ", next in " << next;
    if (turning_off_) {
      turning_off_ = false;
      worker_.AsyncCall(&SyncWorker::RemoveTokenRequest)
          .WithArgs(std::string())
          .Then(base::BindOnce(&Impl::SendThen, weak_.GetWeakPtr(),
                               base::BindOnce(&Impl::Forget, weak_.GetWeakPtr())));
      return;
    }
    if (phrase_after_check_) {
      if (owner_->has_read_) {
        phrase_after_check_ = false;
        StartPhrase();
      } else if (!check_again_) {
        FinishPhrase({});
      }
    }
    if (check_again_) {
      check_again_ = false;
      next = base::TimeDelta();
    }
    // The next check is set before the mirrors hear of this one: one that sends something up as
    // it starts or applies the records asks for a sooner check (LocalChanged), which this would
    // otherwise put off until `next`.
    timer_.Start(FROM_HERE, next, base::BindOnce(&Impl::CheckNow, base::Unretained(this)));
    if (!owner_->unreachable_) {
      SetLastSynced(*g_browser_process->local_state(), base::Time::Now());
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

  // A check's request: its answer goes to the session.
  void Send(const core::SyncRequest& r) {
    SendRequest(r, base::BindOnce(&Impl::OnCheckAnswer, weak_.GetWeakPtr()));
  }

  void OnCheckAnswer(Answer a) {
    Next(a.has_answer, a.status, std::move(a.headers), std::move(a.body));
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

  // Requests in order, then `done`.
  void SendAll(base::OnceClosure done, std::vector<core::SyncRequest> requests) {
    if (requests.empty()) {
      CheckNow();
      std::move(done).Run();
      return;
    }
    core::SyncRequest first = std::move(requests.front());
    requests.erase(requests.begin());
    SendThen(
        base::BindOnce(&Impl::SendAll, weak_.GetWeakPtr(), std::move(done), std::move(requests)),
        std::move(first));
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
  // token comes off first.
  void OnPhraseAdded(core::SyncRecovery made) {
    std::vector<std::string> words;
    for (const rust::String& w : made.words) {
      words.push_back(ToString(w));
    }
    if (!words.empty()) {
      SendThen(base::BindOnce(&Impl::CheckNow, weak_.GetWeakPtr()), std::move(made.remove_old));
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

  void Forget() {
    timer_.Stop();
    worker_.AsyncCall(&SyncWorker::Forget);
    SetLastSynced(*g_browser_process->local_state(), base::Time());
    g_browser_process->local_state()->ClearPref(kSyncReplacingPref);
    SetState(SyncState::kOff);
  }

  void OnJoinTypedStarted(std::string error) {
    if (!error.empty()) {
      FinishJoin(JoinResult(error));
      return;
    }
    JoinNext(false, 0, {}, std::string());
  }

  void OnOfferStarted(bool started) {
    if (!started) {
      FinishOffer(SyncJoinResult::kRefused);
      return;
    }
    OfferNext(false, 0, {}, std::string());
  }

  void OfferNext(bool has_answer,
                 uint16_t status,
                 std::vector<std::pair<std::string, std::string>> headers,
                 std::string body) {
    worker_.AsyncCall(&SyncWorker::OfferStep)
        .WithArgs(has_answer, status, std::move(headers), std::move(body))
        .Then(base::BindOnce(&Impl::OnOfferStep, weak_.GetWeakPtr()));
  }

  void OnOfferAnswer(Answer a) {
    if (offer_done_.is_null()) {
      return;  // cancelled meanwhile
    }
    OfferNext(a.has_answer, a.status, std::move(a.headers), std::move(a.body));
  }

  void OnOfferStep(core::SyncJoinStep step) {
    if (offer_done_.is_null()) {
      return;  // cancelled meanwhile
    }
    switch (step.kind) {
      case core::SyncJoinKind::Send:
        SendRequest(step.request, base::BindOnce(&Impl::OnOfferAnswer, weak_.GetWeakPtr()));
        return;
      case core::SyncJoinKind::Show:
        on_offer_code_.Run(ToString(step.code));
        [[fallthrough]];
      case core::SyncJoinKind::Wait:
        offer_timer_.Start(FROM_HERE, base::Milliseconds(step.wait_ms),
                           base::BindOnce(&Impl::OfferNext, weak_.GetWeakPtr(), false, 0,
                                          std::vector<std::pair<std::string, std::string>>(),
                                          std::string()));
        return;
      case core::SyncJoinKind::Ask:
        worker_.AsyncCall(&SyncWorker::OfferName)
            .Then(base::BindOnce(
                [](base::WeakPtr<Impl> self, std::string name) {
                  if (self && !self->on_offer_hello_.is_null()) {
                    std::move(self->on_offer_hello_).Run(std::move(name));
                  }
                },
                weak_.GetWeakPtr()));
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

  void FinishOffer(SyncJoinResult result) {
    offer_timer_.Stop();
    on_offer_code_.Reset();
    on_offer_hello_.Reset();
    if (!offer_done_.is_null()) {
      std::move(offer_done_).Run(result);
    }
  }

  void OnJoinStarted(std::pair<std::string, std::string> started) {
    if (!started.first.empty()) {
      FinishJoin(JoinResult(started.first));
      return;
    }
    join_route_ = std::move(started.second);
    JoinNext(false, 0, {}, std::string());
  }

  void JoinNext(bool has_answer,
                uint16_t status,
                std::vector<std::pair<std::string, std::string>> headers,
                std::string body) {
    worker_.AsyncCall(&SyncWorker::JoinStep)
        .WithArgs(has_answer, status, std::move(headers), std::move(body))
        .Then(base::BindOnce(&Impl::OnJoinStep, weak_.GetWeakPtr()));
  }

  void OnJoinAnswer(Answer a) {
    if (join_done_.is_null()) {
      return;  // cancelled meanwhile
    }
    JoinNext(a.has_answer, a.status, std::move(a.headers), std::move(a.body));
  }

  void OnJoinStep(core::SyncJoinStep step) {
    switch (step.kind) {
      case core::SyncJoinKind::Send:
        if (!join_done_.is_null()) {
          SendRequest(step.request, base::BindOnce(&Impl::OnJoinAnswer, weak_.GetWeakPtr()),
                      join_route_);
        }
        return;
      case core::SyncJoinKind::Wait:
        if (!join_done_.is_null()) {
          join_timer_.Start(FROM_HERE, base::Milliseconds(step.wait_ms),
                            base::BindOnce(&Impl::JoinNext, weak_.GetWeakPtr(), false, 0,
                                           std::vector<std::pair<std::string, std::string>>(),
                                           std::string()));
        }
        return;
      case core::SyncJoinKind::Joined:
        worker_.AsyncCall(&SyncWorker::JoinedRoute)
            .Then(base::BindOnce(&Impl::OnJoined, weak_.GetWeakPtr()));
        return;
      case core::SyncJoinKind::Failed:
      default:
        FinishJoin(JoinResult(ToString(step.failure)));
        return;
    }
  }

  void OnJoined(std::string route) {
    // The group's store is this device's from now on.
    PrefService* local_state = g_browser_process->local_state();
    if (route.empty() || route == DefaultStoreUrl()) {
      local_state->ClearPref(kSyncStoreUrlPref);
    } else {
      local_state->SetString(kSyncStoreUrlPref, route);
    }
    // Replacing this device's copy: each mirror's first sync takes the group's (SendsOwnCopy).
    if (owner_->replace_on_join_) {
      local_state->SetString(kSyncReplacingPref, "{}");
    } else {
      local_state->ClearPref(kSyncReplacingPref);
    }
    SetState(SyncState::kOn);
    CheckNow();
    FinishJoin(SyncJoinResult::kJoined);
  }

  void FinishJoin(SyncJoinResult result) {
    join_timer_.Stop();
    owner_->replace_on_join_ = false;
    if (!join_done_.is_null()) {
      std::move(join_done_).Run(result);
    }
  }

  void PollPairing() {
    if (on_hello_.is_null()) {
      return;
    }
    if (base::Time::Now() > pairing_until_) {
      // No device scanned it in its 10 minutes.
      on_hello_.Reset();
      AddEvent(core::SyncAddCode::Qr, core::SyncAddOutcome::Expired);
      return;
    }
    worker_.AsyncCall(&SyncWorker::PairingPollRequest)
        .Then(base::BindOnce(
            [](base::WeakPtr<Impl> self, core::SyncRequest r) {
              if (self) {
                self->SendRequest(r, base::BindOnce(&Impl::OnPairingPolled, self));
              }
            },
            weak_.GetWeakPtr()));
  }

  void OnPairingPolled(Answer a) {
    worker_.AsyncCall(&SyncWorker::PairingRead)
        .WithArgs(a.status, std::move(a.body))
        .Then(base::BindOnce(&Impl::OnPairingRead, weak_.GetWeakPtr()));
  }

  void OnPairingRead(core::SyncPairingHello hello) {
    if (on_hello_.is_null()) {
      return;
    }
    if (hello.ready) {
      std::move(on_hello_).Run(ToString(hello.name), ToString(hello.platform));
      return;
    }
    pairing_timer_.Start(FROM_HERE, kPairingPollEvery,
                         base::BindOnce(&Impl::PollPairing, weak_.GetWeakPtr()));
  }

  // Sends a request to the sync store at `store` (this device's when empty).
  void SendRequest(const core::SyncRequest& r,
                   base::OnceCallback<void(Answer)> done,
                   const std::string& store = std::string()) {
    // One request at a time: a check's, or another's after it.
    if (loader_) {
      queued_.push_back(Queued{r, std::move(done), store});
      return;
    }
    answer_ = std::move(done);
    const GURL url = GURL(store.empty() ? SyncStoreUrl() : store).Resolve(ToString(r.path));
    auto request = std::make_unique<network::ResourceRequest>();
    request->url = url;
    request->method = ToString(r.method);
    request->credentials_mode = network::mojom::CredentialsMode::kOmit;
    request->load_flags = net::LOAD_BYPASS_CACHE | net::LOAD_DISABLE_CACHE;
    std::string content_type = "application/octet-stream";
    for (const core::SyncHeader& h : r.headers) {
      const std::string name = ToString(h.name);
      if (base::EqualsCaseInsensitiveASCII(name, "content-type")) {
        content_type = ToString(h.value);
      } else {
        request->headers.SetHeader(name, ToString(h.value));
      }
    }
    loader_ = network::SimpleURLLoader::Create(std::move(request), kSyncAnnotation);
    loader_->SetAllowHttpErrorResults(true);
    loader_->SetTimeoutDuration(kRequestTimeout);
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
    if (!head || !head->headers) {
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
    Answered(Answer{true, static_cast<uint16_t>(head->headers->response_code()), std::move(headers),
                    body.value_or(std::string())});
  }

  const raw_ptr<SyncService> owner_;
  base::SequenceBound<SyncWorker> worker_;
  scoped_refptr<os_crypt_async::Encryptor> encryptor_;
  std::unique_ptr<network::SimpleURLLoader> loader_;
  base::OnceCallback<void(Answer)> answer_;
  struct Queued {
    core::SyncRequest request;
    base::OnceCallback<void(Answer)> done;
    std::string store;
  };
  std::vector<Queued> queued_;
  base::OneShotTimer timer_;
  bool checking_ = false;
  bool check_again_ = false;
  // When this device last let a new one in (Unix ms), 0 if not since it started: see Welcome().
  uint64_t added_at_ms_ = 0;
  bool turning_off_ = false;
  // A recovery phrase being made, and whether it waits for a check to put the group on the store.
  base::OnceCallback<void(std::vector<std::string>)> phrase_done_;
  bool phrase_after_check_ = false;
  base::OnceCallback<void(std::string, std::string)> on_hello_;
  base::Time pairing_until_;
  // Adding a device with both codes (StartAddingDevice): lb-core's state, the device that
  // answered, and the caller's callbacks.
  core::SyncAddState add_state_{core::SyncAddCode::None, false};
  std::string add_name_;
  std::string add_platform_;
  base::OnceCallback<void(std::string, std::string)> on_add_hello_;
  base::OnceCallback<void(SyncJoinResult)> add_done_;
  base::OneShotTimer pairing_timer_;
  base::OnceCallback<void(SyncJoinResult)> join_done_;
  std::string join_route_;
  base::OneShotTimer join_timer_;
  base::RepeatingCallback<void(std::string)> on_offer_code_;
  base::OnceCallback<void(std::string)> on_offer_hello_;
  base::OnceCallback<void(SyncJoinResult)> offer_done_;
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
  const std::string url = g_browser_process->local_state()->GetString(kSyncStoreUrlPref);
  return url.empty() ? std::string(DefaultStoreUrl()) : url;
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

void SyncService::TurnOff() {
  impl().TurnOff();
}

void SyncService::RemoveDevice(const std::string& id) {
  impl().RemoveDevice(id);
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

void SyncService::StartAddingDevice(base::OnceCallback<void(std::string)> on_qr,
                                    base::RepeatingCallback<void(std::string)> on_digits,
                                    base::OnceCallback<void(std::string, std::string)> on_hello,
                                    base::OnceCallback<void(SyncJoinResult)> done) {
  impl().StartAddingDevice(std::move(on_qr), std::move(on_digits), std::move(on_hello),
                           std::move(done));
}

void SyncService::ApproveAddingDevice() {
  impl().ApproveAddingDevice();
}

void SyncService::CancelAddingDevice() {
  impl().CancelAddingDevice();
}

void SyncService::Join(const std::string& link,
                       const std::string& device_name,
                       base::OnceCallback<void(SyncJoinResult)> done) {
  impl().Join(link, device_name, SyncPlatformName(), std::move(done));
}

void SyncService::JoinWithCode(const std::string& digits,
                               const std::string& device_name,
                               base::OnceCallback<void(SyncJoinResult)> done) {
  impl().JoinWithCode(digits, device_name, SyncPlatformName(), std::move(done));
}

void SyncService::RestoreWithPhrase(const std::string& words,
                                    const std::string& device_name,
                                    base::OnceCallback<void(SyncJoinResult)> done) {
  impl().RestoreWithPhrase(words, device_name, SyncPlatformName(), std::move(done));
}

void SyncService::HasRecoveryPhrase(base::OnceCallback<void(bool)> done) {
  impl().HasRecoveryPhrase(std::move(done));
}

void SyncService::MakeRecoveryPhrase(base::OnceCallback<void(std::vector<std::string>)> done) {
  impl().MakeRecoveryPhrase(std::move(done));
}

void SyncService::RemoveRecoveryPhrase() {
  impl().RemoveRecoveryPhrase();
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
  replace_on_join_ = replace;
}

bool SyncService::SendsOwnCopy(const std::string& mirror, const std::string& profile_id) {
  PrefService& local_state = *g_browser_process->local_state();
  const std::string state = local_state.GetString(kSyncReplacingPref);
  if (state.empty()) {
    return true;
  }
  const core::SyncOwnCopySends answer = core::sync_own_copy_sends(state, mirror, profile_id);
  local_state.SetString(kSyncReplacingPref, std::string(answer.state));
  return answer.sends;
}

void SyncService::MetGroupProfiles(const std::string& target_json) {
  PrefService& local_state = *g_browser_process->local_state();
  const std::string state = local_state.GetString(kSyncReplacingPref);
  if (!state.empty()) {
    local_state.SetString(kSyncReplacingPref,
                          std::string(core::sync_own_copy_met_profiles(state, target_json)));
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
  impl().worker().AsyncCall(&SyncWorker::DeleteRecord).WithArgs(id, kind);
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
                              const std::string& nodes_json) {
  impl().mirror_targets_.Exported(MirrorOf(kinds, scope_field, scope_value_json));
  impl()
      .worker()
      .AsyncCall(&SyncWorker::MirrorLocal)
      .WithArgs(kinds, scope_field, scope_value_json, nodes_json);
  impl().LocalChanged();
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
                           scope_field, scope_value_json, asked, std::move(done)));
}

void SyncService::OnMirrorTarget(const std::string& kinds,
                                 const std::string& scope_field,
                                 const std::string& scope_value_json,
                                 int asked,
                                 base::OnceCallback<void(std::string)> done,
                                 std::string json) {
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
