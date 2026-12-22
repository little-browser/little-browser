// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#include "lb/browser/sync/settings_sync.h"

#include <map>
#include <memory>
#include <optional>
#include <string>
#include <string_view>
#include <utility>

#include "base/functional/bind.h"
#include "base/json/json_reader.h"
#include "base/json/json_writer.h"
#include "base/logging.h"
#include "base/memory/raw_ptr.h"
#include "base/memory/weak_ptr.h"
#include "base/no_destructor.h"
#include "base/scoped_observation.h"
#include "base/strings/string_util.h"
#include "base/strings/utf_string_conversions.h"
#include "base/time/time.h"
#include "base/timer/timer.h"
#include "base/values.h"
#include "chrome/browser/browser_process.h"
#include "chrome/browser/content_settings/host_content_settings_map_factory.h"
#include "chrome/browser/profiles/profile.h"
#include "chrome/browser/profiles/profile_manager.h"
#include "chrome/browser/profiles/profile_manager_observer.h"
#include "chrome/browser/profiles/profile_observer.h"
#include "chrome/browser/search_engines/template_url_service_factory.h"
#include "components/content_settings/core/browser/content_settings_observer.h"
#include "components/content_settings/core/browser/host_content_settings_map.h"
#include "components/content_settings/core/common/content_settings.h"
#include "components/content_settings/core/common/content_settings_pattern.h"
#include "components/content_settings/core/common/content_settings_types.h"
#include "components/prefs/pref_change_registrar.h"
#include "components/prefs/pref_service.h"
#include "components/search_engines/template_url.h"
#include "components/search_engines/template_url_service.h"
#include "components/search_engines/template_url_service_observer.h"
#include "lb/browser/prefs/lb_prefs.h"
#include "lb/browser/rust_strings.h"
#include "lb/browser/search/search_engine_choice.h"
#include "lb/browser/spaces/archive_store.h"
#include "lb/browser/sync/mirror_rules.h"
#include "lb/browser/sync/sync_data.h"
#include "lb/browser/sync/sync_profiles.h"
#include "lb/browser/sync/sync_service.h"
#include "lb/browser/sync/sync_start.h"
#include "lb/browser/sync/synced_content_settings.h"
#include "lb/core_bridge/sync.rs.h"

namespace lb {
namespace {

constexpr char kKind[] = "setting";
constexpr char kScopeField[] = "profile";
constexpr base::TimeDelta kExportAfter = base::Seconds(1);
// lb-core's sync/settings.rs keys.
constexpr char kSearchEngine[] = "search_engine";
constexpr char kAutoArchive[] = "auto_archive";
// settings::BROWSER: the scope of the browser's own settings.
constexpr char kBrowserScope[] = "";

std::string JsonString(const std::string& s) {
  return base::WriteJson(base::Value(s)).value_or("\"\"");
}

std::optional<base::DictValue> ReadDict(const std::string& json) {
  std::optional<base::Value> value = base::JSONReader::Read(json, base::JSON_PARSE_RFC);
  if (!value || !value->is_dict()) {
    return std::nullopt;
  }
  return std::move(*value).TakeDict();
}

// One profile's settings and their records.
class ProfileSettings : public TemplateURLServiceObserver,
                        public content_settings::Observer,
                        public SyncObserver,
                        public ProfileObserver {
 public:
  ProfileSettings(Profile* profile,
                  TemplateURLService* templates,
                  HostContentSettingsMap* map,
                  base::OnceCallback<void(Profile*)> gone)
      : profile_(profile),
        templates_(templates),
        map_(map),
        scope_(*g_browser_process->local_state(), profile->GetBaseName().AsUTF8Unsafe()),
        gone_(std::move(gone)) {
    templates_observation_.Observe(templates);
    map_observation_.Observe(map);
    profile_observation_.Observe(profile);
    SyncService::Get().AddObserver(this);
    // Loading tells only these callbacks, not the observers.
    templates_loaded_ = templates_->RegisterOnLoadedCallback(
        base::BindOnce(&ProfileSettings::Sync, base::Unretained(this)));
    templates_->Load();
    Sync();
  }

  ~ProfileSettings() override { SyncService::Get().RemoveObserver(this); }

 private:
  // TemplateURLServiceObserver:
  void OnTemplateURLServiceChanged() override { Changed(); }
  void OnTemplateURLServiceShuttingDown() override { templates_observation_.Reset(); }

  // content_settings::Observer:
  void OnContentSettingChanged(const ContentSettingsPattern&,
                               const ContentSettingsPattern&,
                               ContentSettingsTypeSet types) override {
    for (const SyncedContentSetting& setting : SyncedContentSettings()) {
      if (types.Contains(setting.type)) {
        Changed();
        return;
      }
    }
  }

  // SyncObserver:
  void OnSyncStateChanged() override { Sync(); }
  void OnSyncRecordsChanged() override { Apply(); }

  // ProfileObserver:
  void OnProfileWillBeDestroyed(Profile*) override {
    // Deletes this.
    std::move(gone_).Run(profile_);
  }

  bool Ready() const {
    return !scope_.gone() && templates_observation_.IsObserving() && templates_->loaded() &&
           SyncService::Get().ready(SyncData::kSettings);
  }

  // Whether the profile's sync id changed (it took the group's): its settings meet the records
  // again under the new one.
  bool TakeNewScope() {
    if (!scope_.Take()) {
      return false;
    }
    start_ = SyncStart();
    return true;
  }

  void Changed() {
    if (!applying_ && start_.started()) {
      export_timer_.Start(FROM_HERE, kExportAfter,
                          base::BindOnce(&ProfileSettings::Export, base::Unretained(this)));
    }
  }

  // The settings here, as lb-core's sync/settings.rs keys them.
  base::DictValue Local() {
    base::DictValue settings;
    if (templates_observation_.IsObserving()) {
      const TemplateURL* engine = templates_->GetDefaultSearchProvider();
      if (templates_->is_default_search_managed() ||
          (engine && engine->type() != TemplateURL::NORMAL)) {
        // A policy's or an extension's: the user's own is there again after it.
        if (std::optional<base::DictValue> held = ReadDict(std::string(core::sync_setting_held()))) {
          settings.Set(kSearchEngine, *std::move(held));
        }
      } else if (engine && !NoSearchEngineChosen(*templates_)) {
        settings.Set(kSearchEngine, base::DictValue()
                                        .Set("name", base::UTF16ToUTF8(engine->short_name()))
                                        .Set("keyword", base::UTF16ToUTF8(engine->keyword()))
                                        .Set("url", engine->url())
                                        .Set("prepopulate_id", engine->prepopulate_id()));
      }
    }
    AddSyncedContentSettings(*map_, settings);
    return settings;
  }

  std::string LocalJson() { return base::WriteJson(Local()).value_or("{}"); }

  // The keys of those here that nobody chose.
  rust::Vec<rust::String> Unchosen() { return ToRustStrings(UnchosenContentSettings(*map_)); }

  std::string NodesOf(const std::string& settings_json) {
    return std::string(core::sync_setting_nodes(scope_.id(), settings_json));
  }

  // The first sync of this profile each time sync is on: the records' settings come here, and
  // the others go up.
  void Sync() {
    TakeNewScope();
    if (!start_.Update(Ready())) {
      return;
    }
    // Waits for the base: nothing goes up or comes down meanwhile.
    meeting_ = true;
    SyncService::Get().MirrorBase(
        kKind, kScopeField, JsonString(scope_.id()),
        base::BindOnce(&ProfileSettings::OnBase, weak_.GetWeakPtr(), scope_.id()));
  }

  // With a base, the settings go on from it as after being offline; without one (sync turned on,
  // or a group joined), the records' settings come and only the others go up.
  void OnBase(const std::string& asked, std::string base_json) {
    if (asked != scope_.id() || !start_.started()) {
      return;
    }
    // Without the profile's preferences, its settings are Chromium's defaults, which the user
    // didn't choose: the group's come back, once.
    const bool lost = std::exchange(prefs_lost_, false);
    if (base_json != "null") {
      if (!lost) {
        meeting_ = false;
        known_ = std::string(core::sync_keyed_items(kKind, base_json));
        Export();
        Apply();
        return;
      }
      SyncService::Get().ForgetBase(kKind, kScopeField, JsonString(scope_.id()));
    }
    SyncService::Get().MirrorTarget(kKind, kScopeField, JsonString(scope_.id()),
                                    base::BindOnce(&ProfileSettings::OnTarget, weak_.GetWeakPtr(),
                                                   scope_.id(), /*meeting=*/true));
  }

  void Export() {
    export_timer_.Stop();
    if (!Ready() || !start_.started() || meeting_) {
      return;
    }
    if (TakeNewScope()) {
      Sync();
      return;
    }
    // Only what changed here: a setting unchanged here never writes over a newer one from
    // another device that hasn't arrived yet.
    const std::string local = LocalJson();
    const core::SyncSettingsChanged changed = core::sync_settings_changed(known_, local, Unchosen());
    SyncService::Get().DeleteRecords(
        RecordIds(std::vector<std::string>(changed.gone.begin(), changed.gone.end())), kKind);
    // A site's ads choice set again after it was removed (here or elsewhere) comes back.
    SyncService::Get().Revive(RecordIds(AddedKeys(known_, local)), kKind);
    const bool engine_again = core::sync_settings_show_again(known_, local);
    known_ = local;
    VLOG(1) << "settings " << scope_.id() << " up: " << std::string(changed.set_json);
    SyncService::Get().MirrorLocal(kKind, kScopeField, JsonString(scope_.id()),
                                   NodesOf(std::string(changed.set_json)));
    if (engine_again) {
      Apply();  // the user's engine from before a policy or an extension set one: the group's wins
    }
  }

  std::vector<std::string> RecordIds(const std::vector<std::string>& keys) {
    std::vector<std::string> ids;
    for (const std::string& key : keys) {
      ids.push_back(std::string(core::sync_setting_id(scope_.id(), key)));
    }
    return ids;
  }

  void Apply() {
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
    SyncService::Get().MirrorTarget(kKind, kScopeField, JsonString(scope_.id()),
                                    base::BindOnce(&ProfileSettings::OnTarget, weak_.GetWeakPtr(),
                                                   scope_.id(), /*meeting=*/false));
  }

  // The records under profile id `asked`.
  void OnTarget(const std::string& asked, bool meeting, std::string json) {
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
    const core::SyncSettingsPlan plan = core::sync_settings_plan(local, json, meeting, Unchosen());
    VLOG(1) << "settings " << scope_.id() << (meeting ? " meet" : " apply") << ": here " << local
            << "; set " << std::string(plan.apply_json) << "; up " << std::string(plan.upload_json)
            << "; remove " << plan.remove.size();
    // One the group doesn't have yet goes up at any time, not only as they meet.
    if (meeting || std::string(plan.upload_json) != "{}") {
      SyncService::Get().MirrorLocal(kKind, kScopeField, JsonString(scope_.id()),
                                     NodesOf(std::string(plan.upload_json)));
    }
    applying_ = true;
    if (std::optional<base::DictValue> apply = ReadDict(std::string(plan.apply_json))) {
      for (const auto [key, value] : *apply) {
        Set(key, value);
      }
    }
    for (const rust::String& key : plan.remove) {
      RemoveSite(std::string(key));
    }
    applying_ = false;
    known_ = LocalJson();
    // What the settings are now becomes the base.
    SyncService::Get().MirrorLocal(kKind, kScopeField, JsonString(scope_.id()), NodesOf(known_),
                                   /*applied=*/true);
  }

  void Set(const std::string& key, const base::Value& value) {
    if (key == kSearchEngine) {
      if (const base::DictValue* engine = value.GetIfDict()) {
        SetSearchEngine(*engine);
      }
      return;
    }
    SetSyncedContentSetting(*map_, key, value);
  }

  void RemoveSite(const std::string& key) { RemoveSyncedSite(*map_, key); }

  // The engine the records name becomes the default: one this profile has (the same prepopulated
  // engine, or one with the same address), else one added from the record.
  void SetSearchEngine(const base::DictValue& wanted) {
    if (!templates_observation_.IsObserving() || templates_->is_default_search_managed()) {
      return;
    }
    const int prepopulate_id = wanted.FindInt("prepopulate_id").value_or(0);
    const std::string* url = wanted.FindString("url");
    if (!url || url->empty()) {
      return;
    }
    TemplateURL* engine = nullptr;
    for (TemplateURL* t : templates_->GetTemplateURLs()) {
      if (t->type() != TemplateURL::NORMAL || IsNoSearchEngine(*t)) {
        continue;  // "No Search" has the id Chromium's Google has on Android
      }
      if (prepopulate_id != 0 && t->prepopulate_id() == prepopulate_id) {
        engine = t;
        break;
      }
      if (!engine && t->url() == *url) {
        engine = t;
      }
    }
    if (!engine) {
      const std::string* name = wanted.FindString("name");
      const std::string* keyword = wanted.FindString("keyword");
      TemplateURLData data;
      data.SetShortName(base::UTF8ToUTF16(name && !name->empty() ? *name : *url));
      data.SetKeyword(base::UTF8ToUTF16(keyword ? *keyword : std::string()));
      data.SetURL(*url);
      engine = templates_->Add(std::make_unique<TemplateURL>(data));
    }
    if (engine && engine != templates_->GetDefaultSearchProvider() &&
        templates_->CanMakeDefault(engine)) {
      templates_->SetUserSelectedDefaultSearchProvider(engine);
    }
  }

  const raw_ptr<Profile> profile_;
  const raw_ptr<TemplateURLService> templates_;
  const raw_ptr<HostContentSettingsMap> map_;
  // The base may be of preferences lost since: until it was asked for.
  bool prefs_lost_ = PrefsLost(*profile_->GetPrefs());
  SyncScope scope_;
  base::OnceCallback<void(Profile*)> gone_;
  SyncStart start_;
  bool meeting_ = false;
  bool applying_ = false;
  // The settings as they last went up or came down (settings::to_json's format): only what
  // changed since goes up.
  std::string known_ = "{}";
  base::OneShotTimer export_timer_;
  base::CallbackListSubscription templates_loaded_;
  base::ScopedObservation<TemplateURLService, TemplateURLServiceObserver> templates_observation_{
      this};
  base::ScopedObservation<HostContentSettingsMap, content_settings::Observer> map_observation_{
      this};
  base::ScopedObservation<Profile, ProfileObserver> profile_observation_{this};
  base::WeakPtrFactory<ProfileSettings> weak_{this};
};

// The browser's own settings (auto-archive, in Local State): one record for the whole browser,
// in lb-core's settings::BROWSER scope, whatever profile, so a profile loaded later never brings
// an older value back. Mirrored as a profile's settings are.
class BrowserSettings : public SyncObserver {
 public:
  void Start() {
    if (started_) {
      return;
    }
    started_ = true;
    registrar_.Init(g_browser_process->local_state());
    registrar_.Add(kAutoArchivePref,
                   base::BindRepeating(&BrowserSettings::Changed, base::Unretained(this)));
    SyncService::Get().AddObserver(this);
    Sync();
  }

 private:
  // SyncObserver:
  void OnSyncStateChanged() override { Sync(); }
  void OnSyncRecordsChanged() override { Apply(); }

  bool Ready() const { return SyncService::Get().ready(SyncData::kSettings); }

  base::DictValue Local() {
    return base::DictValue().Set(
        kAutoArchive, static_cast<int>(GetAutoArchive(*g_browser_process->local_state())));
  }

  std::string LocalJson() { return base::WriteJson(Local()).value_or("{}"); }

  // Auto-archive's key while nobody chose it.
  static rust::Vec<rust::String> Unchosen() {
    const PrefService::Preference* pref =
        g_browser_process->local_state()->FindPreference(kAutoArchivePref);
    return pref && pref->IsDefaultValue() ? ToRustStrings({kAutoArchive})
                                          : rust::Vec<rust::String>();
  }

  std::string NodesOf(const std::string& settings_json) {
    return std::string(core::sync_setting_nodes(kBrowserScope, settings_json));
  }

  void Changed() {
    if (!applying_ && start_.started()) {
      export_timer_.Start(FROM_HERE, kExportAfter,
                          base::BindOnce(&BrowserSettings::Export, base::Unretained(this)));
    }
  }

  void Sync() {
    if (!start_.Update(Ready())) {
      return;
    }
    meeting_ = true;
    SyncService::Get().MirrorBase(kKind, kScopeField, JsonString(kBrowserScope),
                                  base::BindOnce(&BrowserSettings::OnBase, weak_.GetWeakPtr()));
  }

  // As ProfileSettings::OnBase.
  void OnBase(std::string base_json) {
    if (!start_.started()) {
      return;
    }
    if (base_json != "null") {
      meeting_ = false;
      known_ = std::string(core::sync_keyed_items(kKind, base_json));
      Export();
      Apply();
      return;
    }
    SyncService::Get().MirrorTarget(kKind, kScopeField, JsonString(kBrowserScope),
                                    base::BindOnce(&BrowserSettings::OnTarget, weak_.GetWeakPtr(),
                                                   /*meeting=*/true));
  }

  void Export() {
    export_timer_.Stop();
    if (!Ready() || !start_.started() || meeting_) {
      return;
    }
    const std::string local = LocalJson();
    const core::SyncSettingsChanged changed =
        core::sync_settings_changed(known_, local, Unchosen());
    known_ = local;
    SyncService::Get().MirrorLocal(kKind, kScopeField, JsonString(kBrowserScope),
                                   NodesOf(std::string(changed.set_json)));
  }

  void Apply() {
    if (!Ready() || !start_.started() || meeting_) {
      return;
    }
    if (export_timer_.IsRunning()) {
      Export();
    }
    SyncService::Get().MirrorTarget(kKind, kScopeField, JsonString(kBrowserScope),
                                    base::BindOnce(&BrowserSettings::OnTarget, weak_.GetWeakPtr(),
                                                   /*meeting=*/false));
  }

  void OnTarget(bool meeting, std::string json) {
    if (meeting) {
      meeting_ = false;
    } else if (export_timer_.IsRunning()) {
      Apply();
      return;
    }
    if (!Ready() || !start_.started()) {
      return;
    }
    const core::SyncSettingsPlan plan =
        core::sync_settings_plan(LocalJson(), json, meeting, Unchosen());
    if (meeting || std::string(plan.upload_json) != "{}") {
      SyncService::Get().MirrorLocal(kKind, kScopeField, JsonString(kBrowserScope),
                                     NodesOf(std::string(plan.upload_json)));
    }
    applying_ = true;
    if (std::optional<base::DictValue> apply = ReadDict(std::string(plan.apply_json))) {
      if (const std::optional<int> setting = apply->FindInt(kAutoArchive);
          setting && *setting >= static_cast<int>(AutoArchive::kDay) &&
          *setting <= static_cast<int>(AutoArchive::kNever)) {
        SetAutoArchive(*g_browser_process->local_state(), static_cast<AutoArchive>(*setting));
      }
    }
    applying_ = false;
    known_ = LocalJson();
    SyncService::Get().MirrorLocal(kKind, kScopeField, JsonString(kBrowserScope), NodesOf(known_),
                                   /*applied=*/true);
  }

  bool started_ = false;
  SyncStart start_;
  bool meeting_ = false;
  bool applying_ = false;
  std::string known_ = "{}";
  base::OneShotTimer export_timer_;
  PrefChangeRegistrar registrar_;
  base::WeakPtrFactory<BrowserSettings> weak_{this};
};

class SettingsSyncManager : public ProfileManagerObserver {
 public:
  void Start() {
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

 private:
  void OnProfileAdded(Profile* profile) override { Add(profile); }

  // Shutdown: every profile's observer goes before the profiles do.
  void OnProfileManagerDestroying() override {
    profiles_.clear();
    manager_observation_.Reset();
  }

  void Add(Profile* profile) {
    if (profile->IsOffTheRecord() || profiles_.contains(profile)) {
      return;
    }
    TemplateURLService* templates = TemplateURLServiceFactory::GetForProfile(profile);
    HostContentSettingsMap* map = HostContentSettingsMapFactory::GetForProfile(profile);
    if (!templates || !map) {
      return;
    }
    profiles_[profile] = std::make_unique<ProfileSettings>(
        profile, templates, map,
        base::BindOnce(&SettingsSyncManager::Remove, base::Unretained(this)));
  }

  void Remove(Profile* profile) { profiles_.erase(profile); }

  bool started_ = false;
  std::map<Profile*, std::unique_ptr<ProfileSettings>> profiles_;
  base::ScopedObservation<ProfileManager, ProfileManagerObserver> manager_observation_{this};
};

}  // namespace

void StartSettingsSync() {
  static base::NoDestructor<SettingsSyncManager> manager;
  manager->Start();
  static base::NoDestructor<BrowserSettings> browser;
  browser->Start();
}

}  // namespace lb
