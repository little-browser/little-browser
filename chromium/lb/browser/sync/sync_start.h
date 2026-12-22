// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#ifndef LB_BROWSER_SYNC_SYNC_START_H_
#define LB_BROWSER_SYNC_SYNC_START_H_

#include <map>
#include <string>

namespace lb {

// When a mirror (bookmarks, spaces) sends this device's copy up before taking the group's back:
// the first time sync is on and the mirror is ready, and again every time after sync was off,
// since turning sync on again or joining a group is a new group that has never seen this
// device's copy. Taking the group's copy first would remove what only this device has. Unit
// tested in sync_start_unittest.cc.
class SyncStart {
 public:
  // Called whenever sync's state or the mirror's readiness changes, with whether sync is on and
  // the mirror ready. True when the local copy goes up now.
  bool Update(bool ready);

  // Whether the local copy went up since sync was last off: only then is the group's copy
  // applied.
  bool started() const { return started_; }

 private:
  bool started_ = false;
};

// Whether a mirror's target, when it comes back, has what this device's copy last sent up. The
// sync worker works targets out in turn with what goes up, so a target asked for before the
// mirror's copy last went up doesn't have it, and applying it would undo it: a tab opened here
// (a page sent from another device) would close again. Such a target is asked for again. A
// mirror is its kinds and scope. Unit tested in sync_start_unittest.cc.
class MirrorTargets {
 public:
  MirrorTargets();
  MirrorTargets(const MirrorTargets&) = delete;
  MirrorTargets& operator=(const MirrorTargets&) = delete;
  ~MirrorTargets();

  // The mirror's copy went up.
  void Exported(const std::string& mirror);

  // Records were deleted by their ids, of whatever mirror: a target asked for before has them, and
  // applying it would bring them back.
  void Deleted();

  // What a target of the mirror asked for now keeps, for Current.
  int Asked(const std::string& mirror) const;

  // Whether a target of the mirror asked for at `asked` has what its copy last sent up, deletes
  // included.
  bool Current(const std::string& mirror, int asked) const;

 private:
  std::map<std::string, int> exports_;
  int deletes_ = 0;
};

}  // namespace lb

#endif  // LB_BROWSER_SYNC_SYNC_START_H_
