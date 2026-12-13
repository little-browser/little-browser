// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! The AWS storage against DynamoDB Local and MinIO (CI starts both as job services):
//!
//! ```bash
//! docker run -d --rm -p 8000:8000 amazon/dynamodb-local
//! docker run -d --rm -p 9000:9000 minio/minio server /data
//! SYNC_STORE_TEST_DYNAMODB=http://localhost:8000 SYNC_STORE_TEST_S3=http://localhost:9000 \
//!   cargo test -p sync-store-aws --test local_aws
//! ```
//!
//! Without those variables the tests say so and pass, so a plain `cargo test` works anywhere;
//! CI sets them, and `SYNC_STORE_TEST_REQUIRED=1` makes their absence a failure.

use aws_sdk_dynamodb::types::{
    AttributeDefinition, BillingMode, KeySchemaElement, KeyType, ScalarAttributeType,
};
use bytes::Bytes;
use serde_json::json;
use sync_store::ids::{BlobKey, FileName, GroupId};
use sync_store::storage::{Commit, CommitOutcome, Group, Storage};
use sync_store_aws::{AwsStorage, clean_up, cleanup, s3_client};

const TABLE: &str = "sync-store-test";
const BUCKET: &str = "sync-store-test";
/// A bucket no test makes, so every object call fails.
const MISSING: &str = "no-such-bucket";
const NOW: u64 = 1_800_000_000;
const GROUP_BYTES: u64 = 200 * 1024 * 1024;

async fn storage() -> Option<AwsStorage> {
    storage_in(BUCKET).await
}

/// Unix seconds by the real clock, as the local S3 server dates objects.
fn real_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs()
}

/// The storage with this bucket name (`MISSING` makes every object call fail).
async fn storage_in(bucket: &str) -> Option<AwsStorage> {
    storage_at(TABLE, bucket).await
}

/// The storage in this table and bucket, made if they aren't there (but never `MISSING`).
async fn storage_at(table: &str, bucket: &str) -> Option<AwsStorage> {
    let (Ok(dynamo_url), Ok(s3_url)) = (
        std::env::var("SYNC_STORE_TEST_DYNAMODB"),
        std::env::var("SYNC_STORE_TEST_S3"),
    ) else {
        assert!(
            std::env::var("SYNC_STORE_TEST_REQUIRED").is_err(),
            "SYNC_STORE_TEST_DYNAMODB and SYNC_STORE_TEST_S3 aren't set"
        );
        eprintln!("skipped: SYNC_STORE_TEST_DYNAMODB and SYNC_STORE_TEST_S3 aren't set");
        return None;
    };
    let credentials =
        aws_sdk_dynamodb::config::Credentials::new("minioadmin", "minioadmin", None, None, "test");
    let region = aws_sdk_dynamodb::config::Region::new("eu-west-1");
    let dynamo = aws_sdk_dynamodb::Client::from_conf(
        aws_sdk_dynamodb::config::Builder::new()
            .behavior_version_latest()
            .region(region.clone())
            .credentials_provider(credentials.clone())
            .endpoint_url(dynamo_url)
            .build(),
    );
    let s3 = s3_client(
        aws_sdk_s3::config::Builder::new()
            .behavior_version_latest()
            .region(region)
            .credentials_provider(credentials)
            .endpoint_url(s3_url)
            .force_path_style(true),
    );
    // The table and bucket as the sync stack makes them; already there from an earlier test
    // is fine.
    let _ = dynamo
        .create_table()
        .table_name(table)
        .billing_mode(BillingMode::PayPerRequest)
        .attribute_definitions(attribute("pk"))
        .attribute_definitions(attribute("sk"))
        .key_schema(key("pk", KeyType::Hash))
        .key_schema(key("sk", KeyType::Range))
        .send()
        .await;
    if bucket != MISSING {
        let _ = s3.create_bucket().bucket(bucket).send().await;
    }
    Some(AwsStorage::new(dynamo, s3, table, bucket, 1024 * 1024))
}

fn attribute(name: &str) -> AttributeDefinition {
    AttributeDefinition::builder()
        .attribute_name(name)
        .attribute_type(ScalarAttributeType::S)
        .build()
        .unwrap()
}

fn key(name: &str, kind: KeyType) -> KeySchemaElement {
    KeySchemaElement::builder()
        .attribute_name(name)
        .key_type(kind)
        .build()
        .unwrap()
}

#[tokio::test]
async fn conformance() {
    let Some(storage) = storage().await else {
        return;
    };
    sync_store::conformance::run(&storage).await;
}

/// A group with `count` committed one-byte files, and their keys.
async fn group_with_files(storage: &AwsStorage, id: GroupId, count: u64) -> Vec<BlobKey> {
    assert!(
        storage
            .create_group(&Group::new(id, [1; 32], NOW, NOW + 1_000), NOW)
            .await
            .unwrap()
    );
    let mut keys = vec![];
    for i in 0..count {
        let key = BlobKey::random();
        storage
            .put_blob(&id, &key, Bytes::from_static(b"x"))
            .await
            .unwrap();
        let commit = Commit {
            name: FileName::parse(&format!("f{i}")).unwrap(),
            key,
            size: 1,
            after_cursor: i,
            hour: 0,
            uploads_hour: 1,
            max_bytes: 1_000,
            now: NOW,
        };
        assert_eq!(
            storage.commit_file(&id, &commit).await.unwrap(),
            CommitOutcome::Committed
        );
        keys.push(key);
    }
    keys
}

/// The cleanup function's work: everything of a deleted group goes.
#[tokio::test]
async fn purging_a_deleted_group() {
    let Some(storage) = storage().await else {
        return;
    };
    let id = GroupId::random();
    // More files than one transaction deletes.
    let keys = group_with_files(&storage, id, 120).await;
    let pending = BlobKey::random();
    storage
        .put_pending(&id, &pending, Bytes::from_static(b"p"))
        .await
        .unwrap();
    let orphan = BlobKey::random();
    storage
        .put_blob(&id, &orphan, Bytes::from_static(b"o"))
        .await
        .unwrap();

    // Still there: nothing to purge.
    assert!(!storage.purge_group(&id, real_now()).await.unwrap());
    assert_eq!(storage.list_files(&id, 0, 1000).await.unwrap().len(), 120);

    storage.delete_group(&id).await.unwrap();
    // Removed just now: the files and their bodies go, a body no file names stays (it might
    // be a group's made again a moment later).
    assert!(storage.purge_group(&id, real_now()).await.unwrap());
    assert!(storage.list_files(&id, 0, 1000).await.unwrap().is_empty());
    for key in &keys {
        assert_eq!(storage.read_blob(&id, key).await.unwrap(), None);
    }
    assert!(storage.read_blob(&id, &orphan).await.unwrap().is_some());
    // Removed long after the orphans were written: they go too.
    assert!(storage.purge_group(&id, real_now() + 7_200).await.unwrap());
    assert_eq!(storage.read_blob(&id, &orphan).await.unwrap(), None);
    assert_eq!(storage.promote_pending(&id, &pending).await.unwrap(), None);
}

/// A group made again with the same id keeps everything of its own, whenever the cleanup of
/// the one before runs.
#[tokio::test]
async fn a_group_made_again_keeps_its_files() {
    let Some(storage) = storage().await else {
        return;
    };
    let id = GroupId::random();
    let old = group_with_files(&storage, id, 3).await;
    storage.delete_group(&id).await.unwrap();
    // Made again before the cleanup ran: creating it removes what the old one left.
    let new = group_with_files(&storage, id, 2).await;
    for key in &old {
        assert_eq!(storage.read_blob(&id, key).await.unwrap(), None);
    }
    // The old group's cleanup, late: the new group stays whole.
    assert!(!storage.purge_group(&id, real_now() + 7_200).await.unwrap());
    let files = storage.list_files(&id, 0, 100).await.unwrap();
    assert_eq!(files.iter().map(|f| f.key).collect::<Vec<_>>(), new.clone());
    for key in &new {
        assert!(storage.read_blob(&id, key).await.unwrap().is_some());
    }

    // An expired group that TTL hasn't removed yet: made again, its files go.
    let id = GroupId::random();
    let old = group_with_files(&storage, id, 2).await;
    let later = NOW + 2_000;
    assert!(
        storage
            .create_group(&Group::new(id, [2; 32], later, later + 1_000), later)
            .await
            .unwrap()
    );
    assert!(storage.list_files(&id, 0, 100).await.unwrap().is_empty());
    for key in &old {
        assert_eq!(storage.read_blob(&id, key).await.unwrap(), None);
    }
}

/// The cleanup function's batches: removed groups are purged, other records skipped, and a
/// record that fails is reported as the batch's first failure.
#[tokio::test]
async fn cleanup_batches() {
    let (Some(storage), Some(broken)) = (storage().await, storage_in(MISSING).await) else {
        return;
    };
    let record = |name: &str, id: &GroupId, sequence: &str| {
        json!({
            "eventName": name,
            "dynamodb": {
                "Keys": { "pk": { "S": format!("G#{id}") }, "sk": { "S": "META" } },
                "ApproximateCreationDateTime": real_now() as f64,
                "SequenceNumber": sequence,
            }
        })
    };
    let gone = GroupId::random();
    let keys = group_with_files(&storage, gone, 1).await;
    storage.delete_group(&gone).await.unwrap();
    let live = GroupId::random();
    group_with_files(&storage, live, 1).await;
    let event = json!({ "Records": [
        record("MODIFY", &live, "1"),
        record("REMOVE", &live, "2"),
        record("REMOVE", &gone, "3"),
    ] });
    assert_eq!(
        clean_up(&storage, &event, real_now()).await,
        json!({ "purged": 1, "batchItemFailures": [] })
    );
    assert_eq!(storage.read_blob(&gone, &keys[0]).await.unwrap(), None);

    // The second removed group can't be purged (its bucket is missing): the batch stops there.
    let other = GroupId::random();
    group_with_files(&storage, other, 1).await;
    storage.delete_group(&other).await.unwrap();
    let event = json!({ "Records": [record("REMOVE", &other, "7"), record("REMOVE", &gone, "8")] });
    assert_eq!(
        clean_up(&broken, &event, real_now()).await,
        json!({ "purged": 0, "batchItemFailures": [{ "itemIdentifier": "7" }] })
    );
}

/// The cleanup function's daily run: gone groups the stream left are purged, whether they
/// left items and bodies or bodies only, and live groups keep everything. A table and bucket
/// of its own, since it sweeps everything in them.
#[tokio::test]
async fn sweeping_what_the_stream_left() {
    const SWEPT: &str = "sync-store-sweep";
    let (Some(storage), Some(broken)) = (
        storage_at(SWEPT, SWEPT).await,
        storage_at(SWEPT, MISSING).await,
    ) else {
        return;
    };
    let schedule = json!({ "source": "aws.events", "detail-type": "Scheduled Event" });
    let later = real_now() + 7_200;
    // A sweep before this test's groups exist: whatever an earlier run left goes.
    cleanup(&storage, &schedule, later, GROUP_BYTES, |_| {})
        .await
        .unwrap();

    // Deleted, and its stream record never purged: its items and bodies are left.
    let dropped = GroupId::random();
    let dropped_keys = group_with_files(&storage, dropped, 3).await;
    storage.delete_group(&dropped).await.unwrap();
    // Deleted and purged, but too soon for its body no file names: that body is left.
    let bodies = GroupId::random();
    group_with_files(&storage, bodies, 1).await;
    let orphan = BlobKey::random();
    storage
        .put_blob(&bodies, &orphan, Bytes::from_static(b"o"))
        .await
        .unwrap();
    storage.delete_group(&bodies).await.unwrap();
    assert!(storage.purge_group(&bodies, real_now()).await.unwrap());
    assert!(storage.read_blob(&bodies, &orphan).await.unwrap().is_some());
    // Deleted, and purged up to its bodies but not its items: only items are left.
    let items = GroupId::random();
    for key in group_with_files(&storage, items, 2).await {
        storage.delete_blob(&items, &key).await.unwrap();
    }
    storage.delete_group(&items).await.unwrap();
    // Live, with a body no file names too.
    let live = GroupId::random();
    let live_keys = group_with_files(&storage, live, 2).await;
    let live_orphan = BlobKey::random();
    storage
        .put_blob(&live, &live_orphan, Bytes::from_static(b"o"))
        .await
        .unwrap();

    assert_eq!(
        cleanup(&storage, &schedule, later, GROUP_BYTES, |_| {})
            .await
            .unwrap(),
        json!({ "purged": 3 })
    );
    assert!(
        storage
            .list_files(&dropped, 0, 100)
            .await
            .unwrap()
            .is_empty()
    );
    for key in &dropped_keys {
        assert_eq!(storage.read_blob(&dropped, key).await.unwrap(), None);
    }
    assert_eq!(storage.read_blob(&bodies, &orphan).await.unwrap(), None);
    assert!(storage.list_files(&items, 0, 100).await.unwrap().is_empty());
    let files = storage.list_files(&live, 0, 100).await.unwrap();
    assert_eq!(files.iter().map(|f| f.key).collect::<Vec<_>>(), live_keys);
    for key in live_keys.iter().chain([&live_orphan]) {
        assert!(storage.read_blob(&live, key).await.unwrap().is_some());
    }
    // Nothing left to purge.
    assert_eq!(
        cleanup(&storage, &schedule, later, GROUP_BYTES, |_| {})
            .await
            .unwrap(),
        json!({ "purged": 0 })
    );

    // A sweep that can't finish is an error, so Lambda counts it as one.
    let dropped = GroupId::random();
    group_with_files(&storage, dropped, 1).await;
    storage.delete_group(&dropped).await.unwrap();
    assert!(
        cleanup(&broken, &schedule, later, GROUP_BYTES, |_| {})
            .await
            .is_err()
    );
}

/// The daily report counts every group in the table, from its `META` item alone. A table of
/// its own, since it counts everything in it.
#[tokio::test]
async fn reporting_on_every_group() {
    const REPORTED: &str = "sync-store-report";
    let Some(storage) = storage_at(REPORTED, REPORTED).await else {
        return;
    };
    let schedule = json!({ "source": "aws.events", "detail-type": "Scheduled Event" });
    let today = NOW / 86_400;
    let before = storage.group_report(NOW, GROUP_BYTES).await.unwrap();
    // Two devices, checked today, nearly full; one device, last checked 20 days ago, with
    // files; an empty one never checked since its first day, two months ago.
    let full = GroupId::random();
    let mut group = Group::new(full, [1; 32], NOW, NOW + 1_000);
    group.tokens.push([2; 32]);
    group.bytes = GROUP_BYTES - 1;
    assert!(storage.create_group(&group, NOW).await.unwrap());
    let quiet = GroupId::random();
    group_with_files(&storage, quiet, 3).await;
    storage
        .touch_group(&quiet, today - 20, NOW + 1_000, NOW)
        .await
        .unwrap();
    let old = GroupId::random();
    let mut group = Group::new(old, [3; 32], NOW, NOW + 1_000);
    group.seen_day = today - 60;
    assert!(storage.create_group(&group, NOW).await.unwrap());
    // Past its expiry, which DynamoDB's TTL hasn't removed yet: gone, not counted.
    let expired = GroupId::random();
    let mut group = Group::new(expired, [4; 32], NOW - 2_000, NOW - 1_000);
    group.bytes = GROUP_BYTES;
    assert!(storage.create_group(&group, NOW - 2_000).await.unwrap());

    let mut reported = None;
    cleanup(&storage, &schedule, NOW, GROUP_BYTES, |r| {
        reported = Some(r.clone());
    })
    .await
    .unwrap();
    let report = reported.expect("the daily run reports");
    assert_eq!(report.groups - before.groups, 3);
    assert_eq!(report.tokens - before.tokens, 4);
    assert_eq!(report.active_day - before.active_day, 1);
    assert_eq!(report.active_week - before.active_week, 1);
    assert_eq!(report.active_month - before.active_month, 2);
    assert_eq!(report.half_full - before.half_full, 1);
    assert_eq!(report.full - before.full, 1);
    assert_eq!(report.bytes - before.bytes, GROUP_BYTES - 1 + 3);
    // A batch of stream records reports nothing.
    let mut called = false;
    cleanup(
        &storage,
        &json!({ "Records": [] }),
        NOW,
        GROUP_BYTES,
        |_| called = true,
    )
    .await
    .unwrap();
    assert!(!called);
    for id in [full, quiet, old, expired] {
        storage.delete_group(&id).await.unwrap();
        storage.purge_group(&id, real_now()).await.unwrap();
    }
}

/// A client uploads to the presigned address with exactly the headers it was given, and
/// downloads from the presigned download address with none.
#[tokio::test]
async fn presigned_addresses_work() {
    let Some(storage) = storage().await else {
        return;
    };
    let id = GroupId::random();
    storage
        .create_group(&Group::new(id, [1; 32], NOW, NOW + 1_000), NOW)
        .await
        .unwrap();
    let key = BlobKey::random();
    let body = vec![7u8; 2 * 1024 * 1024];
    let address = storage
        .upload_address(&id, &key, body.len() as u64, 300)
        .await
        .unwrap()
        .unwrap();
    let client = reqwest::Client::new();
    let mut upload = client.put(&address.url).body(body.clone());
    for (name, value) in &address.headers {
        upload = upload.header(name, value);
    }
    let response = upload.send().await.unwrap();
    assert!(response.status().is_success(), "{}", response.status());
    assert_eq!(
        storage.promote_pending(&id, &key).await.unwrap(),
        Some(body.len() as u64)
    );

    let url = storage.download_address(&id, &key, 300).await.unwrap();
    let response = client.get(&url).send().await.unwrap();
    assert!(response.status().is_success());
    assert_eq!(response.bytes().await.unwrap().as_ref(), &body[..]);

    // A body longer than the address allows is refused.
    let other = BlobKey::random();
    let address = storage
        .upload_address(&id, &other, 10, 300)
        .await
        .unwrap()
        .unwrap();
    let mut upload = client.put(&address.url).body(vec![0u8; 11]);
    for (name, value) in &address.headers {
        if name != "content-length" {
            upload = upload.header(name, value);
        }
    }
    let response = upload.send().await.unwrap();
    assert!(!response.status().is_success(), "{}", response.status());
    assert_eq!(storage.inline_download_bytes(), 1024 * 1024);
}
