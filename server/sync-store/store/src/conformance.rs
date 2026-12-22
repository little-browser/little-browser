// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! What every `Storage` must do, as checks each storage's tests run (`run`). Every check uses
//! fresh random ids, so they can share a table or a bucket with anything else.

use crate::ids::{BlobKey, FileName, GroupId, SlotId};
use crate::storage::{Commit, CommitOutcome, Group, Minted, Slot, Storage};
use bytes::Bytes;
use std::collections::BTreeMap;

const NOW: u64 = 1_800_000_000;

fn name(text: &str) -> FileName {
    FileName::parse(text).unwrap()
}

async fn new_group<S: Storage>(storage: &S) -> Group {
    let group = Group::new(GroupId::random(), [7; 32], NOW, NOW + 1_000);
    assert!(storage.create_group(&group, NOW).await.unwrap());
    group
}

fn commit(file: &str, key: BlobKey, size: u64, after: u64) -> Commit {
    Commit {
        name: name(file),
        key,
        size,
        after_cursor: after,
        hour: NOW / 3600,
        uploads_hour: after as u32 + 1,
        max_bytes: 1_000,
        now: NOW,
    }
}

/// Stores a body and commits it as the group's next file.
async fn add<S: Storage>(storage: &S, id: &GroupId, file: &str, body: &'static [u8]) -> BlobKey {
    let group = storage.group(id, NOW).await.unwrap().unwrap();
    let key = BlobKey::random();
    storage
        .put_blob(id, &key, Bytes::from_static(body))
        .await
        .unwrap();
    let outcome = storage
        .commit_file(id, &commit(file, key, body.len() as u64, group.cursor))
        .await
        .unwrap();
    assert_eq!(outcome, CommitOutcome::Committed);
    key
}

pub async fn run<S: Storage>(storage: &S) {
    groups(storage).await;
    expiry(storage).await;
    tokens(storage).await;
    replacing_tokens(storage).await;
    files(storage).await;
    commits(storage).await;
    removal(storage).await;
    downloads(storage).await;
    pending(storage).await;
    deleting(storage).await;
    slots(storage).await;
    challenges(storage).await;
    address_counts(storage).await;
}

/// A storage that counts pairing slots per address (`count_pairing_address`) counts each key
/// up to `max`, apart from every other key. One that doesn't answers `None` every time.
async fn address_counts<S: Storage>(storage: &S) {
    let key: [u8; 16] = crate::ids::random();
    let ends = NOW + 300;
    let Some(first) = storage
        .count_pairing_address(&key, 2, ends, NOW)
        .await
        .unwrap()
    else {
        assert_eq!(
            storage
                .count_pairing_address(&key, 2, ends, NOW)
                .await
                .unwrap(),
            None
        );
        return;
    };
    assert!(first);
    let count = |key, max, now| storage.count_pairing_address(key, max, ends, now);
    assert_eq!(count(&key, 2, NOW + 1).await.unwrap(), Some(true));
    assert_eq!(count(&key, 2, NOW + 2).await.unwrap(), Some(false));
    // Refusals aren't counted: a higher limit lets exactly one more through.
    assert_eq!(count(&key, 3, NOW + 3).await.unwrap(), Some(true));
    assert_eq!(count(&key, 3, NOW + 4).await.unwrap(), Some(false));
    let other: [u8; 16] = crate::ids::random();
    assert_eq!(count(&other, 1, NOW).await.unwrap(), Some(true));
    assert_eq!(count(&other, 1, NOW).await.unwrap(), Some(false));
    assert_eq!(count(&key, 0, NOW).await.unwrap(), Some(false));
}

async fn groups<S: Storage>(storage: &S) {
    let group = new_group(storage).await;
    assert_eq!(
        storage.group(&group.id, NOW).await.unwrap(),
        Some(group.clone())
    );
    // A live group's id can't be taken again.
    let again = Group::new(group.id, [8; 32], NOW, NOW + 5);
    assert!(!storage.create_group(&again, NOW).await.unwrap());
    assert_eq!(
        storage.group(&group.id, NOW).await.unwrap().unwrap().tokens,
        [[7; 32]]
    );
    assert_eq!(storage.group(&GroupId::random(), NOW).await.unwrap(), None);

    storage
        .touch_group(&group.id, NOW / 86_400 + 3, NOW + 9_000, NOW)
        .await
        .unwrap();
    let touched = storage.group(&group.id, NOW).await.unwrap().unwrap();
    assert_eq!(touched.seen_day, NOW / 86_400 + 3);
    assert_eq!(touched.expires, NOW + 9_000);

    // A group made again with its other tokens keeps them all, and its incarnation; one from
    // before incarnations has none.
    assert!(group.incarnation.is_some());
    let mut several = Group::new(GroupId::random(), [7; 32], NOW, NOW + 1_000);
    several.tokens = vec![[1; 32], [7; 32], [9; 32]];
    assert!(storage.create_group(&several, NOW).await.unwrap());
    assert_eq!(
        storage.group(&several.id, NOW).await.unwrap(),
        Some(several)
    );
    let old = Group {
        incarnation: None,
        ..Group::new(GroupId::random(), [7; 32], NOW, NOW + 1_000)
    };
    assert!(storage.create_group(&old, NOW).await.unwrap());
    assert_eq!(storage.group(&old.id, NOW).await.unwrap(), Some(old));
}

async fn expiry<S: Storage>(storage: &S) {
    let group = new_group(storage).await;
    add(storage, &group.id, "old", b"old body").await;
    // Gone the moment it expires, whatever the storage has deleted yet.
    assert!(storage.group(&group.id, NOW + 999).await.unwrap().is_some());
    assert_eq!(storage.group(&group.id, NOW + 1_000).await.unwrap(), None);
    // Nor can anything write to it: none of these brings it back or changes it.
    let gone = NOW + 1_000;
    let old = storage
        .file(&group.id, &name("old"))
        .await
        .unwrap()
        .unwrap();
    storage
        .touch_group(&group.id, gone / 86_400, gone + 5_000, gone)
        .await
        .unwrap();
    assert!(
        !storage
            .add_token(&group.id, &[8; 32], &[7; 32], 16, gone)
            .await
            .unwrap()
    );
    assert_eq!(
        storage
            .remove_token(&group.id, &[7; 32], gone)
            .await
            .unwrap(),
        None
    );
    assert_eq!(
        storage
            .replace_tokens(&group.id, &[[7; 32]], &[[8; 32]], gone)
            .await
            .unwrap(),
        None
    );
    assert!(!storage.remove_file(&group.id, &old, gone).await.unwrap());
    assert!(
        !storage
            .charge_download(&group.id, gone / 86_400, 1, 1_000, gone)
            .await
            .unwrap()
    );
    let late = Commit {
        now: gone,
        ..commit("late", BlobKey::random(), 1, 1)
    };
    assert_eq!(
        storage.commit_file(&group.id, &late).await.unwrap(),
        CommitOutcome::MetaChanged
    );
    let still = storage.group(&group.id, NOW).await.unwrap().unwrap();
    assert_eq!(
        (still.expires, still.tokens, still.cursor),
        (NOW + 1_000, vec![[7; 32]], 1)
    );
    // An expired group's id can be used again, and nothing of the old group shows: it is another
    // incarnation, which devices read from the start.
    let later = NOW + 2_000;
    let new = Group::new(group.id, [9; 32], later, later + 1_000);
    assert!(storage.create_group(&new, later).await.unwrap());
    let read = storage.group(&group.id, later).await.unwrap().unwrap();
    assert_eq!(
        (read.tokens, read.cursor, read.bytes),
        (vec![[9; 32]], 0, 0)
    );
    assert!(read.incarnation.is_some());
    assert_ne!(read.incarnation, still.incarnation);
    assert!(
        storage
            .list_files(&group.id, 0, 10)
            .await
            .unwrap()
            .is_empty()
    );
    assert_eq!(storage.file(&group.id, &name("old")).await.unwrap(), None);
}

async fn token_hashes<S: Storage>(storage: &S, id: &GroupId) -> Vec<[u8; 32]> {
    storage.group(id, NOW).await.unwrap().unwrap().tokens
}

async fn tokens<S: Storage>(storage: &S) {
    let group = new_group(storage).await;
    assert!(group.minted.is_empty());
    assert!(
        storage
            .add_token(&group.id, &[2; 32], &[7; 32], 3, NOW)
            .await
            .unwrap()
    );
    assert!(
        storage
            .add_token(&group.id, &[1; 32], &[2; 32], 3, NOW + 5)
            .await
            .unwrap()
    );
    // Sorted, whatever the order they came in, each with which let it in and when.
    let read = storage.group(&group.id, NOW).await.unwrap().unwrap();
    assert_eq!(read.tokens, [[1; 32], [2; 32], [7; 32]]);
    let minted = |by, at| Minted { by, at };
    assert_eq!(
        read.minted,
        BTreeMap::from([
            ([1; 32], minted([2; 32], NOW + 5)),
            ([2; 32], minted([7; 32], NOW)),
        ])
    );
    // Full, but adding one it has still succeeds, and keeps when it came first.
    assert!(
        !storage
            .add_token(&group.id, &[3; 32], &[7; 32], 3, NOW)
            .await
            .unwrap()
    );
    assert!(
        storage
            .add_token(&group.id, &[2; 32], &[1; 32], 3, NOW + 9)
            .await
            .unwrap()
    );
    let read = storage.group(&group.id, NOW).await.unwrap().unwrap();
    assert_eq!(read.tokens.len(), 3);
    assert_eq!(read.minted[&[2; 32]], minted([7; 32], NOW));

    assert_eq!(
        storage
            .remove_token(&group.id, &[2; 32], NOW)
            .await
            .unwrap(),
        Some(2)
    );
    assert_eq!(
        storage
            .remove_token(&group.id, &[2; 32], NOW)
            .await
            .unwrap(),
        Some(2)
    );
    let read = storage.group(&group.id, NOW).await.unwrap().unwrap();
    assert_eq!(read.tokens, [[1; 32], [7; 32]]);
    assert_eq!(read.minted.keys().collect::<Vec<_>>(), [&[1; 32]]);
    assert_eq!(
        storage
            .remove_token(&group.id, &[1; 32], NOW)
            .await
            .unwrap(),
        Some(1)
    );
    assert_eq!(
        storage
            .remove_token(&group.id, &[7; 32], NOW)
            .await
            .unwrap(),
        Some(0)
    );
    let other = GroupId::random();
    assert!(
        !storage
            .add_token(&other, &[2; 32], &[7; 32], 3, NOW)
            .await
            .unwrap()
    );
    assert_eq!(
        storage.remove_token(&other, &[2; 32], NOW).await.unwrap(),
        None
    );
    assert_eq!(
        storage
            .replace_tokens(&other, &[[2; 32]], &[[3; 32]], NOW)
            .await
            .unwrap(),
        None
    );
}

async fn replacing_tokens<S: Storage>(storage: &S) {
    let group = new_group(storage).await;
    for (token, by) in [([1; 32], [7; 32]), ([2; 32], [1; 32])] {
        assert!(
            storage
                .add_token(&group.id, &token, &by, 16, NOW)
                .await
                .unwrap()
        );
    }
    // Not the tokens the group has any more: nothing changes.
    assert_eq!(
        storage
            .replace_tokens(&group.id, &[[1; 32], [7; 32]], &[[7; 32]], NOW)
            .await
            .unwrap(),
        Some(false)
    );
    assert_eq!(token_hashes(storage, &group.id).await.len(), 3);
    // The ones that stay keep how they came; a new one comes with none.
    assert_eq!(
        storage
            .replace_tokens(
                &group.id,
                &[[1; 32], [2; 32], [7; 32]],
                &[[2; 32], [7; 32], [9; 32]],
                NOW
            )
            .await
            .unwrap(),
        Some(true)
    );
    let read = storage.group(&group.id, NOW).await.unwrap().unwrap();
    assert_eq!(read.tokens, [[2; 32], [7; 32], [9; 32]]);
    let minted = Minted {
        by: [1; 32],
        at: NOW,
    };
    assert_eq!(read.minted, BTreeMap::from([([2; 32], minted)]));
    // The same tokens again changes nothing.
    assert_eq!(
        storage
            .replace_tokens(&group.id, &read.tokens, &read.tokens, NOW)
            .await
            .unwrap(),
        Some(true)
    );
    assert_eq!(storage.group(&group.id, NOW).await.unwrap().unwrap(), read);
}

async fn files<S: Storage>(storage: &S) {
    let group = new_group(storage).await;
    let a = add(storage, &group.id, "a", b"first").await;
    let b = add(storage, &group.id, "b", b"second").await;
    let c = add(storage, &group.id, "c", b"third!").await;
    let read = storage.group(&group.id, NOW).await.unwrap().unwrap();
    assert_eq!((read.cursor, read.bytes), (3, 17));
    assert_eq!(read.uploads_hour, 3);
    assert_eq!(read.hour, NOW / 3600);

    let all = storage.list_files(&group.id, 0, 10).await.unwrap();
    let names: Vec<_> = all
        .iter()
        .map(|f| (f.name.as_str(), f.cursor, f.size))
        .collect();
    assert_eq!(names, [("a", 1, 5), ("b", 2, 6), ("c", 3, 6)]);
    assert_eq!(all[1].key, b);
    let after = storage.list_files(&group.id, 1, 1).await.unwrap();
    assert_eq!(after.len(), 1);
    assert_eq!(after[0].name.as_str(), "b");
    assert!(
        storage
            .list_files(&group.id, 3, 10)
            .await
            .unwrap()
            .is_empty()
    );
    assert!(
        storage
            .list_files(&GroupId::random(), 0, 10)
            .await
            .unwrap()
            .is_empty()
    );

    let file = storage.file(&group.id, &name("c")).await.unwrap().unwrap();
    assert_eq!((file.cursor, file.size, file.key), (3, 6, c));
    assert_eq!(storage.file(&group.id, &name("zz")).await.unwrap(), None);
    assert_eq!(
        storage.read_blob(&group.id, &a).await.unwrap(),
        Some(Bytes::from_static(b"first"))
    );
    assert_eq!(
        storage
            .read_blob(&group.id, &BlobKey::random())
            .await
            .unwrap(),
        None
    );
    storage.delete_blob(&group.id, &a).await.unwrap();
    assert_eq!(storage.read_blob(&group.id, &a).await.unwrap(), None);
    // Deleting what isn't there succeeds.
    storage.delete_blob(&group.id, &a).await.unwrap();
}

async fn commits<S: Storage>(storage: &S) {
    let group = new_group(storage).await;
    add(storage, &group.id, "a", b"12345").await;
    // A stale cursor: someone else committed since the group was read.
    let stale = storage
        .commit_file(&group.id, &commit("b", BlobKey::random(), 1, 0))
        .await
        .unwrap();
    assert_eq!(stale, CommitOutcome::MetaChanged);
    // The same name again.
    let taken = storage
        .commit_file(&group.id, &commit("a", BlobKey::random(), 1, 1))
        .await
        .unwrap();
    assert_eq!(taken, CommitOutcome::NameTaken);
    // Past the byte limit.
    let mut big = commit("b", BlobKey::random(), 996, 1);
    big.max_bytes = 1_000;
    let full = storage.commit_file(&group.id, &big).await.unwrap();
    assert_eq!(full, CommitOutcome::MetaChanged);
    // Exactly at the limit is fine.
    big.size = 995;
    assert_eq!(
        storage.commit_file(&group.id, &big).await.unwrap(),
        CommitOutcome::Committed
    );
    let read = storage.group(&group.id, NOW).await.unwrap().unwrap();
    assert_eq!((read.cursor, read.bytes), (2, 1_000));
    // A group that doesn't exist.
    let missing = storage
        .commit_file(&GroupId::random(), &commit("x", BlobKey::random(), 1, 0))
        .await
        .unwrap();
    assert_eq!(missing, CommitOutcome::MetaChanged);
}

async fn removal<S: Storage>(storage: &S) {
    let group = new_group(storage).await;
    add(storage, &group.id, "a", b"12345").await;
    add(storage, &group.id, "b", b"123").await;
    let a = storage.file(&group.id, &name("a")).await.unwrap().unwrap();
    assert!(storage.remove_file(&group.id, &a, NOW).await.unwrap());
    assert!(!storage.remove_file(&group.id, &a, NOW).await.unwrap());
    assert_eq!(storage.file(&group.id, &name("a")).await.unwrap(), None);
    let read = storage.group(&group.id, NOW).await.unwrap().unwrap();
    // The cursor stays: devices only ever look forward from it.
    assert_eq!((read.cursor, read.bytes), (2, 3));
    let listed = storage.list_files(&group.id, 0, 10).await.unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].name.as_str(), "b");
    // The name is free again.
    add(storage, &group.id, "a", b"1").await;
    assert!(
        !storage
            .remove_file(&GroupId::random(), &a, NOW)
            .await
            .unwrap()
    );
}

async fn downloads<S: Storage>(storage: &S) {
    let group = new_group(storage).await;
    let day = NOW / 86_400;
    assert!(
        storage
            .charge_download(&group.id, day, 600, 1_000, NOW)
            .await
            .unwrap()
    );
    assert!(
        storage
            .charge_download(&group.id, day, 400, 1_000, NOW)
            .await
            .unwrap()
    );
    assert!(
        !storage
            .charge_download(&group.id, day, 1, 1_000, NOW)
            .await
            .unwrap()
    );
    let read = storage.group(&group.id, NOW).await.unwrap().unwrap();
    assert_eq!((read.day, read.download_bytes_day), (day, 1_000));
    // A new day starts again.
    assert!(
        storage
            .charge_download(&group.id, day + 1, 900, 1_000, NOW)
            .await
            .unwrap()
    );
    assert!(
        !storage
            .charge_download(&group.id, day + 1, 101, 1_000, NOW)
            .await
            .unwrap()
    );
    let read = storage.group(&group.id, NOW).await.unwrap().unwrap();
    assert_eq!((read.day, read.download_bytes_day), (day + 1, 900));
    // One file larger than a day's allowance never downloads.
    assert!(
        !storage
            .charge_download(&group.id, day + 2, 1_001, 1_000, NOW)
            .await
            .unwrap()
    );
    assert!(
        !storage
            .charge_download(&GroupId::random(), day, 1, 1_000, NOW)
            .await
            .unwrap()
    );
}

async fn pending<S: Storage>(storage: &S) {
    let group = new_group(storage).await;
    let key = BlobKey::random();
    assert_eq!(
        storage.promote_pending(&group.id, &key).await.unwrap(),
        None
    );
    storage
        .put_pending(&group.id, &key, Bytes::from_static(b"large body"))
        .await
        .unwrap();
    // Not readable as a stored body until promoted.
    assert_eq!(storage.read_blob(&group.id, &key).await.unwrap(), None);
    assert_eq!(
        storage.promote_pending(&group.id, &key).await.unwrap(),
        Some(10)
    );
    assert_eq!(
        storage.read_blob(&group.id, &key).await.unwrap(),
        Some(Bytes::from_static(b"large body"))
    );
    // Promoting twice finds nothing the second time.
    assert_eq!(
        storage.promote_pending(&group.id, &key).await.unwrap(),
        None
    );
    // An upload address used again after the commit never replaces the stored body.
    storage
        .put_pending(&group.id, &key, Bytes::from_static(b"other body"))
        .await
        .unwrap();
    assert_eq!(
        storage.promote_pending(&group.id, &key).await.unwrap(),
        None
    );
    assert_eq!(
        storage.read_blob(&group.id, &key).await.unwrap(),
        Some(Bytes::from_static(b"large body"))
    );
    assert!(storage.inline_download_bytes() >= 1024 * 1024);
}

async fn deleting<S: Storage>(storage: &S) {
    let group = new_group(storage).await;
    let key = add(storage, &group.id, "a", b"body").await;
    storage.delete_group(&group.id).await.unwrap();
    assert_eq!(storage.group(&group.id, NOW).await.unwrap(), None);
    storage.delete_group(&group.id).await.unwrap();
    storage.delete_group(&GroupId::random()).await.unwrap();
    // The same id again starts empty, whether or not the storage has removed the old files yet.
    let new = Group::new(group.id, [1; 32], NOW, NOW + 1_000);
    assert!(storage.create_group(&new, NOW).await.unwrap());
    assert!(
        storage
            .list_files(&group.id, 0, 10)
            .await
            .unwrap()
            .is_empty()
    );
    assert_eq!(storage.read_blob(&group.id, &key).await.unwrap(), None);
    assert_eq!(
        storage.group(&group.id, NOW).await.unwrap().unwrap().bytes,
        0
    );
}

async fn slots<S: Storage>(storage: &S) {
    let slot = Slot {
        id: SlotId::random(),
        body: Bytes::from_static(b"hello"),
        expires: NOW + 600,
    };
    assert_eq!(storage.slot(&slot.id, NOW).await.unwrap(), None);
    assert!(
        !storage
            .update_slot(&slot.id, Bytes::new(), NOW)
            .await
            .unwrap()
    );
    assert!(storage.create_slot(&slot, NOW).await.unwrap());
    assert!(!storage.create_slot(&slot, NOW).await.unwrap());
    assert_eq!(
        storage.slot(&slot.id, NOW).await.unwrap(),
        Some(slot.clone())
    );
    assert!(
        storage
            .update_slot(&slot.id, Bytes::from_static(b"reply"), NOW + 1)
            .await
            .unwrap()
    );
    let read = storage.slot(&slot.id, NOW + 1).await.unwrap().unwrap();
    assert_eq!(read.body, Bytes::from_static(b"reply"));
    assert_eq!(read.expires, NOW + 600);
    // Expired: unreadable and unwritable, and its id can start a new slot.
    assert_eq!(storage.slot(&slot.id, NOW + 600).await.unwrap(), None);
    assert!(
        !storage
            .update_slot(&slot.id, Bytes::new(), NOW + 600)
            .await
            .unwrap()
    );
    let again = Slot {
        expires: NOW + 1_300,
        ..slot.clone()
    };
    assert!(storage.create_slot(&again, NOW + 700).await.unwrap());
    storage.delete_slot(&slot.id).await.unwrap();
    assert_eq!(storage.slot(&slot.id, NOW + 700).await.unwrap(), None);
    storage.delete_slot(&slot.id).await.unwrap();
}

async fn challenges<S: Storage>(storage: &S) {
    let id: [u8; 16] = crate::ids::random();
    assert!(storage.spend_challenge(&id, NOW + 600, NOW).await.unwrap());
    assert!(
        !storage
            .spend_challenge(&id, NOW + 600, NOW + 1)
            .await
            .unwrap()
    );
    let other: [u8; 16] = crate::ids::random();
    assert!(
        storage
            .spend_challenge(&other, NOW + 600, NOW)
            .await
            .unwrap()
    );
}
