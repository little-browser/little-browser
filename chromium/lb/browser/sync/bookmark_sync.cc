// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#include "lb/browser/sync/bookmark_sync.h"

#include <map>
#include <memory>
#include <optional>
#include <set>
#include <string>
#include <utility>
#include <vector>

#include "base/functional/bind.h"
#include "base/json/json_reader.h"
#include "base/json/json_writer.h"
#include "base/memory/raw_ptr.h"
#include "base/memory/weak_ptr.h"
#include "base/no_destructor.h"
#include "base/scoped_observation.h"
#include "base/strings/utf_string_conversions.h"
#include "base/time/time.h"
#include "base/timer/timer.h"
#include "base/uuid.h"
#include "base/values.h"
#include "build/build_config.h"
#include "chrome/browser/bookmarks/bookmark_model_factory.h"
#include "chrome/browser/browser_process.h"
#include "chrome/browser/profiles/profile.h"
#include "chrome/browser/profiles/profile_manager.h"
#include "chrome/browser/profiles/profile_manager_observer.h"
#include "chrome/browser/profiles/profile_observer.h"
#include "components/bookmarks/browser/base_bookmark_model_observer.h"
#include "components/bookmarks/browser/bookmark_model.h"
#include "components/bookmarks/browser/bookmark_node.h"
#include "lb/browser/sync/sync_profiles.h"
#include "lb/browser/sync/sync_service.h"
#include "lb/browser/sync/sync_start.h"
#include "url/gurl.h"

namespace lb {
namespace {

using bookmarks::BookmarkModel;
using bookmarks::BookmarkNode;

constexpr char kKinds[] = "bookmark,bookmark_folder";
constexpr char kBookmark[] = "bookmark";
constexpr char kFolder[] = "bookmark_folder";
constexpr char kScopeField[] = "profile";
constexpr base::TimeDelta kExportAfter = base::Seconds(1);

// What sync calls the top level.
const BookmarkNode* TopNode(BookmarkModel* model) {
#if BUILDFLAG(IS_ANDROID)
  return model->mobile_node();
#else
  return model->bookmark_bar_node();
#endif
}

bool IsUnder(const BookmarkNode* node, const BookmarkNode* top) {
  for (const BookmarkNode* n = node; n; n = n->parent()) {
    if (n == top) {
      return true;
    }
  }
  return false;
}

std::string JsonString(const std::string& s) {
  return base::WriteJson(base::Value(s)).value_or("\"\"");
}

// One profile's bookmark model and its records.
class ProfileBookmarks : public bookmarks::BaseBookmarkModelObserver,
                         public SyncObserver,
                         public ProfileObserver {
 public:
  ProfileBookmarks(Profile* profile, BookmarkModel* model, base::OnceCallback<void(Profile*)> gone)
      : profile_(profile),
        model_(model),
        scope_(*g_browser_process->local_state(), profile->GetBaseName().AsUTF8Unsafe()),
        gone_(std::move(gone)) {
    model_observation_.Observe(model);
    profile_observation_.Observe(profile);
    SyncService::Get().AddObserver(this);
    Sync();
  }

  ~ProfileBookmarks() override { SyncService::Get().RemoveObserver(this); }

 private:
  // bookmarks::BaseBookmarkModelObserver:
  void BookmarkModelLoaded(bool) override { Sync(); }

  void BookmarkModelChanged() override {
    if (!applying_ && Ready()) {
      export_timer_.Start(FROM_HERE, kExportAfter,
                          base::BindOnce(&ProfileBookmarks::Export, base::Unretained(this)));
    }
  }

  void BookmarkNodeRemoved(const BookmarkNode* parent,
                           size_t,
                           const BookmarkNode* node,
                           const std::set<GURL>&,
                           const base::Location&) override {
    // Its record goes when the tree is next reported without it (lb-core deletes what the base
    // has and the tree doesn't), as does one moved out of the synced folder.
    BookmarkModelChanged();
  }

  void BookmarkModelBeingDeleted() override { model_observation_.Reset(); }

  // SyncObserver:
  void OnSyncStateChanged() override { Sync(); }
  void OnSyncRecordsChanged() override { Apply(); }

  // ProfileObserver:
  void OnProfileWillBeDestroyed(Profile*) override {
    // Deletes this.
    std::move(gone_).Run(profile_);
  }

  bool Ready() const {
    return !scope_.gone() && SyncService::Get().ready(SyncData::kBookmarks);
  }

  // Whether the profile's sync id changed since its records were last read or written (it took
  // the group's, profile_sync.h): its tree goes up again under the new one, as at a first sync.
  bool TakeNewScope() {
    if (!scope_.Take()) {
      return false;
    }
    start_ = SyncStart();
    return true;
  }

  // The first sync of this profile each time sync is on: its tree goes up, then the merged tree
  // comes back. After joining a group to replace this device's copy, or being away for over a year,
  // only the group's comes.
  void Sync() {
    TakeNewScope();
    if (!start_.Update(model_observation_.IsObserving() && model_->loaded() && Ready())) {
      return;
    }
    replacing_ = !SyncService::Get().SendsOwnCopy(ReplacingName(), scope_.id());
    Export();
    Apply();
  }

  // The mirror's name while a joining device's copy is replaced (SendsOwnCopy).
  std::string ReplacingName() const {
    return std::string(kKinds) + ":" + JsonString(scope_.id());
  }

  void AddNodes(const BookmarkNode* parent, const BookmarkNode* top, base::ListValue& out) {
    for (const auto& child : parent->children()) {
      const BookmarkNode* node = child.get();
      if (!node->is_folder() && !node->is_url()) {
        continue;
      }
      base::DictValue fields;
      fields.Set("title", base::UTF16ToUTF8(node->GetTitle()));
      if (node->is_url()) {
        fields.Set("url", node->url().spec());
      }
      fields.Set(kScopeField, scope_.id());
      base::DictValue item;
      item.Set("id", node->uuid().AsLowercaseString());
      item.Set("kind", node->is_folder() ? kFolder : kBookmark);
      if (parent == top) {
        item.Set("parent", base::Value());
      } else {
        item.Set("parent", parent->uuid().AsLowercaseString());
      }
      item.Set("fields", std::move(fields));
      out.Append(std::move(item));
      if (node->is_folder()) {
        AddNodes(node, top, out);
      }
    }
  }

  void Export() {
    export_timer_.Stop();
    if (!model_->loaded() || !Ready()) {
      return;
    }
    if (TakeNewScope()) {
      Sync();
      return;
    }
    if (replacing_) {
      return;  // the group's tree comes first, and replaces this one
    }
    Report(/*applied=*/false);
  }

  // The tree under the top node, after a change here or after applying the records.
  void Report(bool applied) {
    const BookmarkNode* top = TopNode(model_);
    base::ListValue nodes;
    AddNodes(top, top, nodes);
    SyncService::Get().MirrorLocal(kKinds, kScopeField, JsonString(scope_.id()),
                                   base::WriteJson(nodes).value_or("[]"), applied);
  }

  void Apply() {
    if (TakeNewScope()) {
      Sync();
      return;
    }
    if (!start_.started() || !model_->loaded() || scope_.gone()) {
      return;
    }
    // A change not exported yet goes first, so applying keeps it.
    if (export_timer_.IsRunning()) {
      Export();
    }
    SyncService::Get().MirrorTarget(
        kKinds, kScopeField, JsonString(scope_.id()),
        base::BindOnce(&ProfileBookmarks::OnTarget, weak_.GetWeakPtr(), scope_.id()));
  }

  // The records under profile id `asked`.
  void OnTarget(const std::string& asked, std::string json) {
    if (asked != scope_.id()) {
      return;  // another id's answer, from before this one's was asked for
    }
    if (!scope_.current()) {
      Sync();  // the profile took another id meanwhile, or was deleted: then this does nothing
      return;
    }
    // Sync went off meanwhile: the target is of no group any more (an empty one would empty
    // the bookmarks).
    if (!model_observation_.IsObserving() || !start_.started()) {
      return;
    }
    if (export_timer_.IsRunning()) {
      // The user changed something meanwhile: export it, then apply again.
      Apply();
      return;
    }
    std::optional<base::Value> value = base::JSONReader::Read(json, base::JSON_PARSE_RFC);
    if (!value || !value->is_list()) {
      return;
    }
    applying_ = true;
    ApplyTarget(value->GetList());
    applying_ = false;
    // What the tree has now becomes the base: what came from elsewhere never goes back up.
    Report(/*applied=*/true);
    if (std::exchange(replacing_, false)) {
      SyncService::Get().TookGroupsCopy(ReplacingName());
    }
  }

  const BookmarkNode* ByUuid(const std::string& id) {
    const base::Uuid uuid = base::Uuid::ParseLowercase(id);
    if (!uuid.is_valid()) {
      return nullptr;
    }
    const BookmarkNode* node =
        model_->GetNodeByUuid(uuid, BookmarkModel::NodeTypeForUuidLookup::kLocalOrSyncableNodes);
    return node && IsUnder(node, TopNode(model_)) && node != TopNode(model_) ? node : nullptr;
  }

  // Makes the tree under the top node what `target` lists: parents before children, siblings
  // in order.
  void ApplyTarget(const base::ListValue& target) {
    const BookmarkNode* top = TopNode(model_);
    std::set<const BookmarkNode*> wanted;
    std::map<const BookmarkNode*, size_t> next_index;
    for (const base::Value& item : target) {
      const base::DictValue* dict = item.GetIfDict();
      const std::string* id = dict ? dict->FindString("id") : nullptr;
      const std::string* kind = dict ? dict->FindString("kind") : nullptr;
      const base::DictValue* fields = dict ? dict->FindDict("fields") : nullptr;
      if (!id || !kind || !fields) {
        continue;
      }
      const base::Uuid uuid = base::Uuid::ParseLowercase(*id);
      if (!uuid.is_valid()) {
        continue;
      }
      const base::Value* parent_id = dict->Find("parent");
      const BookmarkNode* parent = top;
      if (parent_id && parent_id->is_string()) {
        parent = ByUuid(parent_id->GetString());
        if (!parent || !parent->is_folder() || !wanted.contains(parent)) {
          continue;
        }
      }
      const std::string* title = fields->FindString("title");
      const std::u16string title16 = base::UTF8ToUTF16(title ? *title : std::string());
      const bool folder = *kind == kFolder;
      const std::string* url_text = fields->FindString("url");
      const GURL url(url_text ? *url_text : std::string());
      if (!folder && !url.is_valid()) {
        continue;
      }
      size_t& index = next_index[parent];
      index = std::min(index, parent->children().size());
      const BookmarkNode* node = ByUuid(*id);
      if (!node) {
        if (model_->GetNodeByUuid(uuid,
                                  BookmarkModel::NodeTypeForUuidLookup::kLocalOrSyncableNodes)) {
          continue;  // Chromium has this UUID elsewhere (another permanent folder).
        }
        node = folder ? model_->AddFolder(parent, index, title16, nullptr, std::nullopt, uuid)
                      : model_->AddURL(parent, index, title16, url, nullptr, std::nullopt, uuid);
      } else if (node->is_folder() != folder) {
        continue;
      } else {
        if (node->GetTitle() != title16) {
          model_->SetTitle(node, title16, bookmarks::metrics::BookmarkEditSource::kOther);
        }
        if (!folder && node->url() != url) {
          model_->SetURL(node, url, bookmarks::metrics::BookmarkEditSource::kOther);
        }
        if (node->parent() != parent || parent->GetIndexOf(node) != index) {
          model_->Move(node, parent, index);
        }
      }
      wanted.insert(node);
      ++index;
    }
    // What no device has any more.
    RemoveUnwanted(top, wanted);
  }

  void RemoveUnwanted(const BookmarkNode* parent, const std::set<const BookmarkNode*>& wanted) {
    std::vector<const BookmarkNode*> remove;
    for (const auto& child : parent->children()) {
      if (!wanted.contains(child.get())) {
        remove.push_back(child.get());
      } else if (child->is_folder()) {
        RemoveUnwanted(child.get(), wanted);
      }
    }
    for (const BookmarkNode* node : remove) {
      model_->Remove(node, bookmarks::metrics::BookmarkEditSource::kOther, FROM_HERE);
    }
  }

  const raw_ptr<Profile> profile_;
  const raw_ptr<BookmarkModel> model_;
  SyncScope scope_;
  base::OnceCallback<void(Profile*)> gone_;
  SyncStart start_;
  bool applying_ = false;
  // This first sync takes the group's tree in place of this device's (SendsOwnCopy).
  bool replacing_ = false;
  base::OneShotTimer export_timer_;
  base::ScopedObservation<BookmarkModel, bookmarks::BookmarkModelObserver> model_observation_{this};
  base::ScopedObservation<Profile, ProfileObserver> profile_observation_{this};
  base::WeakPtrFactory<ProfileBookmarks> weak_{this};
};

class BookmarkSyncManager : public ProfileManagerObserver {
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
    BookmarkModel* model = BookmarkModelFactory::GetForBrowserContext(profile);
    if (!model) {
      return;
    }
    profiles_[profile] = std::make_unique<ProfileBookmarks>(
        profile, model, base::BindOnce(&BookmarkSyncManager::Remove, base::Unretained(this)));
  }

  void Remove(Profile* profile) { profiles_.erase(profile); }

  bool started_ = false;
  std::map<Profile*, std::unique_ptr<ProfileBookmarks>> profiles_;
  base::ScopedObservation<ProfileManager, ProfileManagerObserver> manager_observation_{this};
};

int CountUnder(const BookmarkNode* node) {
  int count = 0;
  for (const auto& child : node->children()) {
    if (child->is_folder() || child->is_url()) {
      count += 1 + CountUnder(child.get());
    }
  }
  return count;
}

}  // namespace

int CountSyncedBookmarks() {
  int count = 0;
  ProfileManager* manager = g_browser_process->profile_manager();
  if (!manager) {
    return 0;
  }
  for (Profile* profile : manager->GetLoadedProfiles()) {
    if (profile->IsOffTheRecord()) {
      continue;
    }
    BookmarkModel* model = BookmarkModelFactory::GetForBrowserContext(profile);
    if (model && model->loaded()) {
      count += CountUnder(TopNode(model));
    }
  }
  return count;
}

void StartBookmarkSync() {
  static base::NoDestructor<BookmarkSyncManager> manager;
  manager->Start();
}

}  // namespace lb
