// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#include "lb/browser/sync/keyed_sync.h"

#include <optional>
#include <string>
#include <utility>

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
  return base::WriteJson(Local()).value_or("{}");
}

std::string KeyedMirror::NodesOf(const std::string& items_json) const {
  return std::string(core::sync_keyed_nodes(kind_, scope_.id(), items_json));
}

void KeyedMirror::Changed() {
  if (!applying_ && start_.started() && !model_gone_) {
    export_timer_.Start(FROM_HERE, export_after_,
                        base::BindOnce(&KeyedMirror::Export, base::Unretained(this)));
  }
}

// The first sync of this profile each time sync is on: the records' items come here, and the
// others go up.
void KeyedMirror::Sync() {
  TakeNewScope();
  if (!start_.Update(Ready())) {
    return;
  }
  meeting_ = true;
  // After joining a group to replace this device's copy, the records' items are all there is.
  replacing_ =
      !SyncService::Get().SendsOwnCopy(std::string(kind_) + ":" + scope_.id(), scope_.id());
  SyncService::Get().MirrorTarget(
      kind_, kScopeField, JsonString(scope_.id()),
      base::BindOnce(&KeyedMirror::OnTarget, weak_.GetWeakPtr(), scope_.id(), /*meeting=*/true));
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
  const core::SyncSettingsChanged changed = core::sync_settings_changed(known_, local);
  for (const rust::String& key : changed.gone) {
    SyncService::Get().DeleteRecord(std::string(core::sync_keyed_id(kind_, scope_.id(), key)),
                                    kind_);
  }
  // An item added here may be one deleted before, here or elsewhere: it comes back.
  for (const std::string& key : AddedKeys(known_, local)) {
    SyncService::Get().Revive(std::string(core::sync_keyed_id(kind_, scope_.id(), key)), kind_);
  }
  known_ = local;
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
  replacing_ = false;
  const core::SyncKeyedPlan plan = core::sync_keyed_plan(kind_, local, json, keeps, NowMs());
  VLOG(1) << kind_ << " " << scope_.id() << (meeting ? " meet" : " apply") << ": set "
          << std::string(plan.apply_json).size() << " bytes; remove " << plan.remove.size()
          << "; up " << std::string(plan.upload_json).size() << " bytes; expired "
          << plan.expired.size();
  if (keeps) {
    SyncService::Get().MirrorLocal(kind_, kScopeField, JsonString(scope_.id()),
                                   NodesOf(std::string(plan.upload_json)));
  }
  for (const rust::String& key : plan.expired) {
    SyncService::Get().DeleteRecord(std::string(core::sync_keyed_id(kind_, scope_.id(), key)),
                                    kind_);
  }
  applying_ = true;
  std::optional<base::Value> apply =
      base::JSONReader::Read(std::string(plan.apply_json), base::JSON_PARSE_RFC);
  if (apply && apply->is_dict()) {
    SetAll(apply->GetDict());
  }
  for (const rust::String& key : plan.remove) {
    Remove(std::string(key));
  }
  applying_ = false;
  known_ = LocalJson();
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
