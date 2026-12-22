// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#include "lb/browser/sync/keyed_sync.h"

#include <optional>
#include <string>
#include <utility>
#include <vector>

#include "base/functional/bind.h"
#include "base/json/json_reader.h"
#include "base/json/json_writer.h"
#include "base/logging.h"
#include "chrome/browser/browser_process.h"
#include "chrome/browser/profiles/profile.h"
#include "chrome/browser/profiles/profile_manager.h"
#include "lb/browser/sync/mirror_rules.h"
#include "lb/browser/sync/sync_profiles.h"
#include "lb/core_bridge/sync.rs.h"

namespace lb {
namespace {

constexpr char kScopeField[] = "profile";

std::string JsonString(const std::string& s) {
  return base::WriteJson(base::Value(s)).value_or("\"\"");
}

std::string ItemsJson(const base::DictValue& items) {
  return base::WriteJson(items).value_or("{}");
}

int64_t NowMs() {
  return base::Time::Now().InMillisecondsSinceUnixEpoch();
}

}  // namespace

KeyedMirror::KeyedMirror(Profile* profile,
                         const char* kind,
                         SyncData data,
                         base::TimeDelta export_after,
                         base::OnceCallback<void(Profile*)> gone)
    : profile_(profile),
      kind_(kind),
      data_(data),
      export_after_(export_after),
      gone_(std::move(gone)),
      scope_(*g_browser_process->local_state(), profile->GetBaseName().AsUTF8Unsafe()) {
  profile_observation_.Observe(profile);
  SyncService::Get().AddObserver(this);
}

KeyedMirror::~KeyedMirror() {
  SyncService::Get().RemoveObserver(this);
}

void KeyedMirror::SetAll(const base::DictValue& items) {
  for (const auto [key, value] : items) {
    Set(key, value);
  }
}

void KeyedMirror::ModelGone() {
  model_gone_ = true;
  export_timer_.Stop();
}

void KeyedMirror::OnSyncStateChanged() {
  StateChanged();
  Sync();
}

void KeyedMirror::OnSyncRecordsChanged() {
  Apply();
}

void KeyedMirror::OnProfileWillBeDestroyed(Profile*) {
  // Deletes this.
  std::move(gone_).Run(profile_);
}

bool KeyedMirror::Ready() const {
  return !model_gone_ && !scope_.gone() && Loaded() && SyncService::Get().ready(data_);
}

// Whether the profile's sync id changed (it took the group's): its items meet the records again
// under the new one.
bool KeyedMirror::TakeNewScope() {
  if (!scope_.Take()) {
    return false;
  }
  start_ = SyncStart();
  return true;
}

std::string KeyedMirror::LocalJson() {
  return ItemsJson(Local());
}

std::string KeyedMirror::NodesOf(const std::string& items_json) const {
  return std::string(core::sync_keyed_nodes(kind_, scope_.id(), items_json));
}

std::string KeyedMirror::Know(const std::string& local_json) {
  known_ = local_json;
  awaited_ = "{}";
  const std::optional<base::DictValue> model = Model();
  if (!model) {
    return known_;
  }
  const std::string model_json = ItemsJson(*model);
  awaited_ = std::string(core::sync_keyed_awaited(known_, model_json));
  return std::string(core::sync_keyed_in_model(known_, model_json));
}

void KeyedMirror::Changed() {
  if (!applying_ && start_.started() && !model_gone_) {
    export_timer_.Start(FROM_HERE, export_after_,
                        base::BindOnce(&KeyedMirror::Export, base::Unretained(this)));
  }
}

// The first sync of this profile each time sync is on: the records' items come here, and the
// others go up.
std::optional<base::DictValue> KeyedMirror::Model() {
  return std::nullopt;
}

bool KeyedMirror::Removed(const std::string& key) {
  return true;
}

bool KeyedMirror::RemovedSinceExport() {
  return false;
}

void KeyedMirror::Sync() {
  TakeNewScope();
  if (!start_.Update(Ready())) {
    return;
  }
  // Waits for the base: nothing goes up or comes down meanwhile.
  meeting_ = true;
  SyncService::Get().MirrorBase(
      kind_, kScopeField, JsonString(scope_.id()),
      base::BindOnce(&KeyedMirror::OnBase, weak_.GetWeakPtr(), scope_.id()));
}

// With a base (sync was on since, the kind maybe switched off meanwhile), the items go on from
// it as after being offline: what changed here since goes up, deletes included, and the records'
// come. Without one (sync turned on, or a group joined), they meet the records as a union.
void KeyedMirror::OnBase(const std::string& asked, std::string base_json) {
  if (asked != scope_.id() || !start_.started()) {
    return;
  }
  const bool first = !std::exchange(had_base_, true);
  if (base_json != "null") {
    const std::string known(core::sync_keyed_items(kind_, base_json));
    if (!first || RemovedSinceExport() || !core::sync_keyed_lost(kind_, known, LocalJson())) {
      meeting_ = false;
      known_ = known;
      awaited_ = "{}";
      Export();
      Apply();
      return;
    }
    // What the model had is gone from it, though nobody removed it: it comes back.
    SyncService::Get().ForgetBase(kind_, kScopeField, JsonString(scope_.id()));
  }
  // After joining a group to replace this device's copy, the records' items are all there is.
  replacing_ = !SyncService::Get().SendsOwnCopy(ReplacingName(), scope_.id());
  SyncService::Get().MirrorTarget(
      kind_, kScopeField, JsonString(scope_.id()),
      base::BindOnce(&KeyedMirror::OnTarget, weak_.GetWeakPtr(), scope_.id(), /*meeting=*/true));
}

std::string KeyedMirror::ReplacingName() const {
  return std::string(kind_) + ":" + scope_.id();
}

std::vector<std::string> KeyedMirror::RecordIds(const std::vector<std::string>& keys) const {
  std::vector<std::string> ids;
  for (const std::string& key : keys) {
    ids.push_back(std::string(core::sync_keyed_id(kind_, scope_.id(), key)));
  }
  return ids;
}

void KeyedMirror::Export() {
  export_timer_.Stop();
  if (!Ready() || !start_.started() || meeting_) {
    return;
  }
  if (TakeNewScope()) {
    Sync();
    return;
  }
  // Only what changed here: an item unchanged here never writes over a newer one from another
  // device that hasn't arrived yet.
  const std::string local = LocalJson();
  const std::optional<base::DictValue> model = Model();
  const core::SyncSettingsChanged changed =
      core::sync_keyed_changed(kind_, known_, local, model ? ItemsJson(*model) : local, awaited_,
                               NowMs());
  std::vector<std::string> gone;
  for (const rust::String& key : changed.gone) {
    if (Removed(std::string(key))) {
      gone.push_back(std::string(key));
    }
  }
  SyncService::Get().DeleteRecords(RecordIds(gone), kind_);
  // An item added here may be one deleted before, here or elsewhere: it comes back.
  SyncService::Get().Revive(RecordIds(AddedKeys(known_, local)), kind_);
  Know(local);
  Exported();
  SyncService::Get().MirrorLocal(kind_, kScopeField, JsonString(scope_.id()),
                                 NodesOf(std::string(changed.set_json)));
}

void KeyedMirror::Apply() {
  if (TakeNewScope()) {
    Sync();
    return;
  }
  if (!Ready() || !start_.started() || meeting_) {
    return;
  }
  // A change not exported yet goes first, so applying keeps it.
  if (export_timer_.IsRunning()) {
    Export();
  }
  SyncService::Get().MirrorTarget(
      kind_, kScopeField, JsonString(scope_.id()),
      base::BindOnce(&KeyedMirror::OnTarget, weak_.GetWeakPtr(), scope_.id(), /*meeting=*/false));
}

void KeyedMirror::OnTarget(const std::string& asked, bool meeting, std::string json) {
  if (asked != scope_.id()) {
    return;  // another id's answer, from before this one's was asked for
  }
  if (!scope_.current()) {
    Sync();  // the profile took another id meanwhile, or was deleted: then this does nothing
    return;
  }
  if (meeting) {
    meeting_ = false;
  } else if (export_timer_.IsRunning()) {
    Apply();  // the user changed something meanwhile: export it, then apply again
    return;
  }
  if (!Ready()) {
    return;
  }
  const std::string local = LocalJson();
  // Replacing meets the records as any later sync does: what they don't have goes here.
  const bool keeps = meeting && !replacing_;
  const core::SyncKeyedPlan plan = core::sync_keyed_plan(kind_, local, json, keeps, NowMs());
  VLOG(1) << kind_ << " " << scope_.id() << (meeting ? " meet" : " apply") << ": set "
          << std::string(plan.apply_json).size() << " bytes; remove " << plan.remove.size()
          << "; up " << std::string(plan.upload_json).size() << " bytes; twins "
          << plan.twins.size();
  if (keeps) {
    SyncService::Get().MirrorLocal(kind_, kScopeField, JsonString(scope_.id()),
                                   NodesOf(std::string(plan.upload_json)));
  }
  SyncService::Get().DeleteRecords(
      RecordIds(std::vector<std::string>(plan.twins.begin(), plan.twins.end())), kind_);
  applying_ = true;
  // First what goes: Chromium adds no address equal to one it still has.
  for (const rust::String& key : plan.remove) {
    Remove(std::string(key));
  }
  std::optional<base::Value> apply =
      base::JSONReader::Read(std::string(plan.apply_json), base::JSON_PARSE_RFC);
  if (apply && apply->is_dict()) {
    SetAll(apply->GetDict());
  }
  applying_ = false;
  // What the model has now becomes the base: what came from elsewhere never goes back up.
  const std::string base = Know(LocalJson());
  SyncService::Get().MirrorLocal(kind_, kScopeField, JsonString(scope_.id()), NodesOf(base),
                                 /*applied=*/true);
  if (std::exchange(replacing_, false)) {
    SyncService::Get().TookGroupsCopy(ReplacingName());
  }
}

KeyedMirrors::KeyedMirrors(Make make) : make_(std::move(make)) {}

KeyedMirrors::~KeyedMirrors() = default;

void KeyedMirrors::Start() {
  if (started_) {
    return;
  }
  started_ = true;
  ProfileManager* manager = g_browser_process->profile_manager();
  if (!manager) {
    return;
  }
  for (Profile* profile : manager->GetLoadedProfiles()) {
    Add(profile);
  }
  manager_observation_.Observe(manager);
}

void KeyedMirrors::OnProfileAdded(Profile* profile) {
  Add(profile);
}

// Shutdown: every profile's mirror goes before the profiles do.
void KeyedMirrors::OnProfileManagerDestroying() {
  mirrors_.clear();
  manager_observation_.Reset();
}

void KeyedMirrors::Add(Profile* profile) {
  if (profile->IsOffTheRecord() || mirrors_.contains(profile)) {
    return;
  }
  std::unique_ptr<KeyedMirror> mirror =
      make_.Run(profile, base::BindOnce(&KeyedMirrors::Remove, base::Unretained(this)));
  if (mirror) {
    mirrors_[profile] = std::move(mirror);
  }
}

void KeyedMirrors::Remove(Profile* profile) {
  mirrors_.erase(profile);
}

}  // namespace lb
