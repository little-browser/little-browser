// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! What a joining device does with what it already has (docs/ux.md "Joining", docs/design.md
//! §8.6). A device with nothing of its own just joins. One with its own bookmarks, spaces or tabs
//! asks first: keep them and add them to the group's, or replace them with the group's.
//!
//! Keeping is how every mirror meets the group anyway: its copy goes up first, then the group's
//! comes back (profiles and spaces with the same name become one). Replacing skips that once per
//! mirror: the mirror's first sync after joining takes the group's copy as it is, which removes
//! what only this device had. Profiles stay (they hold passwords and site logins, which sync
//! doesn't carry); what sync carries inside them is replaced. [`Replacing`] remembers which
//! mirrors have taken the group's copy, so a mirror that starts later (a profile opened later)
//! replaces too, and one that starts again doesn't replace twice. A space made after joining has
//! nothing to replace. Settings meet the same way either way: the group's value wins where it has
//! one.

use std::collections::BTreeSet;

use serde_json::{json, Value};

/// What a device has of its own, counted before it joins.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct OwnData {
    /// Its profiles; a new browser has one.
    pub profiles: u32,
    /// Its spaces; a new browser has one per profile.
    pub spaces: u32,
    /// Its bookmarks and bookmark folders.
    pub bookmarks: u32,
    /// Its pinned tabs and pinned groups.
    pub pinned: u32,
    /// The tabs in its archive.
    pub archived: u32,
}

/// Whether joining asks what to do with this device's own data: not for a device with nothing
/// of its own (one profile, one space each, no bookmarks, pinned tabs or archive). Today tabs
/// don't count: a new browser has its first tab.
pub fn asks(data: &OwnData) -> bool {
    data.profiles > 1
        || data.spaces > data.profiles.max(1)
        || data.bookmarks > 0
        || data.pinned > 0
        || data.archived > 0
}

/// A device replacing its copy: the profiles the group had when it joined, and the mirrors that
/// took the group's copy since.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Replacing {
    /// The group's profile ids, once this device's profiles met them (`None` before).
    profiles: Option<BTreeSet<String>>,
    /// The spaces this device had then, under the ids they took.
    spaces: Option<BTreeSet<String>>,
    taken: BTreeSet<String>,
}

impl Replacing {
    /// This device's profiles met the group's, which has `profiles` (their ids). Noted once: a
    /// profile this device sends up afterwards is its own.
    pub fn met_profiles(&mut self, profiles: &[String]) {
        if self.profiles.is_none() {
            self.profiles = Some(profiles.iter().cloned().collect());
        }
    }

    /// This device's spaces met the group's: it has `spaces` (their ids). Noted once: a space
    /// made here afterwards is its own.
    pub fn met_spaces(&mut self, spaces: &[String]) {
        if self.spaces.is_none() {
            self.spaces = Some(spaces.iter().cloned().collect());
        }
    }

    /// Whether the group had profile `id` when this device joined.
    pub fn group_had(&self, id: &str) -> bool {
        self.profiles.as_ref().is_some_and(|p| p.contains(id))
    }

    /// Whether `mirror` (its kinds and scope, as the shell names it), of profile `profile` (its
    /// id; `None` for a mirror of every profile) and space `space` (`None` for a mirror of no one
    /// space), sends this device's copy up at its first sync. While replacing, the first sync of
    /// a mirror in a profile the group had takes the group's copy instead, until it has
    /// ([`Replacing::took_groups_copy`]). A profile of this device's own is kept whole, and a
    /// space made here since is its own, so their mirrors send up.
    pub fn sends_own_copy(&self, mirror: &str, profile: Option<&str>, space: Option<&str>) -> bool {
        let own_space = |id: &str| {
            self.spaces
                .as_ref()
                .is_some_and(|spaces| !spaces.contains(id))
        };
        profile.is_some_and(|p| !self.group_had(p))
            || space.is_some_and(own_space)
            || self.taken.contains(mirror)
    }

    /// `mirror` has taken the group's copy: from now on it sends up as usual. Not before it has,
    /// as the browser may end in between.
    pub fn took_groups_copy(&mut self, mirror: &str) {
        self.taken.insert(mirror.to_owned());
    }

    /// As the shell keeps it: `{"profiles": null | [ids], "spaces": null | [ids], "taken":
    /// [mirrors]}`.
    pub fn to_json(&self) -> String {
        json!({"profiles": self.profiles, "spaces": self.spaces, "taken": self.taken}).to_string()
    }

    /// Reads [`Replacing::to_json`]'s format; `None` for anything else.
    pub fn from_json(text: &str) -> Option<Replacing> {
        let value: Value = serde_json::from_str(text).ok()?;
        let strings = |v: &Value| -> Option<BTreeSet<String>> {
            v.as_array()?
                .iter()
                .map(|s| s.as_str().map(str::to_owned))
                .collect()
        };
        let noted = |name: &str| match value.get(name) {
            None | Some(Value::Null) => Some(None),
            Some(v) => strings(v).map(Some),
        };
        Some(Replacing {
            profiles: noted("profiles")?,
            spaces: noted("spaces")?,
            taken: strings(value.get("taken")?)?,
        })
    }
}

/// [`Replacing`] over the shell's kept state, `None` when this device isn't replacing (it kept
/// its copy, or joined with nothing of its own); one that can't be read starts over. Each answers
/// the state to keep.
fn with_state<T>(state: Option<&str>, f: impl FnOnce(&mut Replacing) -> T) -> Option<(T, String)> {
    let mut replacing = Replacing::from_json(state?).unwrap_or_default();
    let answer = f(&mut replacing);
    Some((answer, replacing.to_json()))
}

/// [`Replacing::sends_own_copy`]: true when not replacing.
pub fn sends_own_copy(
    state: Option<&str>,
    mirror: &str,
    profile: Option<&str>,
    space: Option<&str>,
) -> bool {
    with_state(state, |r| r.sends_own_copy(mirror, profile, space)).is_none_or(|(sends, _)| sends)
}

/// [`Replacing::took_groups_copy`].
pub fn took_groups_copy(state: Option<&str>, mirror: &str) -> Option<String> {
    with_state(state, |r| r.took_groups_copy(mirror)).map(|((), kept)| kept)
}

/// [`Replacing::met_spaces`].
pub fn met_spaces(state: Option<&str>, spaces: &[String]) -> Option<String> {
    with_state(state, |r| r.met_spaces(spaces)).map(|((), kept)| kept)
}

/// [`Replacing::met_profiles`].
pub fn met_profiles(state: Option<&str>, profiles: &[String]) -> Option<String> {
    with_state(state, |r| r.met_profiles(profiles)).map(|((), kept)| kept)
}

/// [`met_profiles`] with the profile mirror's target (the group's profiles, as
/// [`super::mirror::nodes_to_json`] writes them); a target that can't be read names none.
pub fn met_profiles_in(state: Option<&str>, target_json: &str) -> Option<String> {
    let ids: Vec<String> = super::mirror::nodes_from_json(target_json)
        .unwrap_or_default()
        .into_iter()
        .map(|node| node.id)
        .collect();
    met_profiles(state, &ids)
}

/// [`Replacing::group_had`]: false when not replacing.
pub fn group_had(state: Option<&str>, profile: &str) -> bool {
    with_state(state, |r| r.group_had(profile)).is_some_and(|(had, _)| had)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_browser_just_joins() {
        let new = OwnData {
            profiles: 1,
            spaces: 1,
            ..OwnData::default()
        };
        assert!(!asks(&new));
        assert!(!asks(&OwnData::default()));
    }

    #[test]
    fn anything_of_its_own_asks_first() {
        let new = OwnData {
            profiles: 1,
            spaces: 1,
            ..OwnData::default()
        };
        for data in [
            OwnData {
                profiles: 2,
                spaces: 2,
                ..new
            },
            OwnData { spaces: 2, ..new },
            OwnData {
                bookmarks: 1,
                ..new
            },
            OwnData { pinned: 1, ..new },
            OwnData { archived: 1, ..new },
        ] {
            assert!(asks(&data), "{data:?}");
        }
        // Two profiles with a space each still ask: the second profile is its own.
        assert!(asks(&OwnData {
            profiles: 2,
            spaces: 2,
            ..OwnData::default()
        }));
    }

    fn met(profiles: &[&str]) -> Replacing {
        let mut r = Replacing::default();
        r.met_profiles(&profiles.iter().map(|p| p.to_string()).collect::<Vec<_>>());
        r
    }

    #[test]
    fn replacing_takes_the_groups_copy_once_per_mirror() {
        let mut r = met(&["p1", "p2"]);
        let bookmarks = |r: &Replacing, p: &str| {
            r.sends_own_copy(&format!("bookmark,folder:{p}"), Some(p), None)
        };
        // Asked again before it took the group's copy (the browser ended in between), it still
        // replaces.
        assert!(!bookmarks(&r, "p1"));
        assert!(!bookmarks(&r, "p1"));
        r.took_groups_copy("bookmark,folder:p1");
        assert!(bookmarks(&r, "p1"));
        // Another mirror, or the same kinds in another profile the group had, replaces too.
        assert!(!bookmarks(&r, "p2"));
        assert!(!r.sends_own_copy("space", None, None));
    }

    #[test]
    fn a_space_made_after_joining_keeps_its_tabs() {
        let mut r = met(&["p1"]);
        // Kept by a version that didn't note the spaces: as if each was there.
        assert!(!r.sends_own_copy("tabs:new", Some("p1"), Some("new")));
        r.met_spaces(&["s".to_owned()]);
        assert!(!r.sends_own_copy("tabs:s", Some("p1"), Some("s")));
        assert!(r.sends_own_copy("tabs:new", Some("p1"), Some("new")));
        r.met_spaces(&["s".to_owned(), "new".to_owned()]);
        assert!(r.sends_own_copy("tabs:new", Some("p1"), Some("new")));
    }

    #[test]
    fn a_profile_the_group_didnt_have_is_kept_whole() {
        let mut r = met(&["p1"]);
        assert!(r.group_had("p1"));
        assert!(!r.group_had("mine"));
        assert!(r.sends_own_copy("bookmark,folder:mine", Some("mine"), None));
        // The group's profiles are the ones it had on meeting, not ones that went up since.
        r.met_profiles(&["p1".to_owned(), "mine".to_owned()]);
        assert!(!r.group_had("mine"));
        // Before meeting, no profile is the group's.
        assert!(!Replacing::default().group_had("p1"));
    }

    #[test]
    fn the_state_survives_the_shell_keeping_it() {
        let mut r = met(&["p1"]);
        r.took_groups_copy("space");
        r.met_spaces(&["s".to_owned()]);
        let back = Replacing::from_json(&r.to_json()).unwrap();
        assert_eq!(back, r);
        assert!(back.sends_own_copy("space", None, None));
        // As a version kept it that noted no spaces.
        let old = Replacing::from_json(r#"{"profiles": ["p1"], "taken": ["space"]}"#).unwrap();
        assert_eq!((old.spaces, old.taken), (None, r.taken));
        assert_eq!(Replacing::from_json(r#"{"spaces": 1, "taken": []}"#), None);
        assert_eq!(Replacing::from_json("not json"), None);
    }

    #[test]
    fn the_groups_profiles_come_from_the_profile_mirrors_target() {
        let target = r#"[{"id":"p1","kind":"profile","parent":null,"fields":{"name":"Personal"}}]"#;
        let state = met_profiles_in(Some("{}"), target).unwrap();
        assert!(group_had(Some(&state), "p1"));
        assert!(!group_had(Some(&state), "p2"));
        assert_eq!(met_profiles_in(None, target), None);
        let state = met_profiles_in(Some("{}"), "not json").unwrap();
        assert!(!group_had(Some(&state), "p1"));
    }

    #[test]
    fn keeping_always_sends_and_replacing_marks_what_it_took() {
        assert!(sends_own_copy(None, "space", None, None));
        assert_eq!(met_profiles(None, &["p1".to_owned()]), None);
        assert_eq!(met_spaces(None, &["s".to_owned()]), None);
        assert_eq!(took_groups_copy(None, "space"), None);
        assert!(!group_had(None, "p1"));

        let state = met_profiles(Some("{}"), &["p1".to_owned()]).unwrap();
        assert!(group_had(Some(&state), "p1"));
        assert!(!sends_own_copy(Some(&state), "space", None, None));
        let state = took_groups_copy(Some(&state), "space").unwrap();
        assert!(sends_own_copy(Some(&state), "space", None, None));
        let state = met_spaces(Some(&state), &["s".to_owned()]).unwrap();
        assert!(sends_own_copy(
            Some(&state),
            "tabs:t",
            Some("p1"),
            Some("t")
        ));
        // A state that can't be read starts over.
        assert!(!sends_own_copy(Some("not json"), "space", None, None));
    }
}
