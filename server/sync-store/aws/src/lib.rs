// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Little Browser's sync store on AWS: the `Storage` over one DynamoDB table and one S3
//! bucket, and what the two Lambda functions (`src/bin/`) share.
//!
//! | Item | `pk` | `sk` | Fields |
//! |---|---|---|---|
//! | Group | `G#<group>` | `META` | `tokens` (a binary set of token hashes), `m_<token hash, hex>` for each token another let in (that token's hash, then when, 8 bytes big-endian), `cursor`, `bytes`, `uploads_hour`, `hour`, `download_bytes_day`, `day`, `seen_day`, `expires`, `incarnation` (16 random bytes per creation; none on groups made before) |
//! | File, by cursor | `G#<group>` | `F#<cursor, 20 digits>` | `file`, `size`, `key` |
//! | File, by name | `G#<group>` | `N#<file>` | `cursor`, `size`, `key` |
//! | Pairing slot | `P#<slot>` | `P` | `body`, `expires` |
//! | Spent challenge | `W#<challenge id>` | `W` | `expires` |
//! | Pairing slots by an address | `A#<keyed hash of the address and window>` | `A` | `count`, `expires` (the window's end) |
//!
//! Bodies are `g/<group>/<key>` in the bucket, uploads not yet committed `u/<group>/<key>`
//! (the bucket's lifecycle removes those after a day). `expires` is the table's TTL attribute;
//! a group's `META` disappearing (TTL or `DELETE /v1/groups/…`) reaches the cleanup function
//! through the table's stream, which removes the rest of the group (`purge_group`). Once a day
//! the cleanup function also purges any gone group the stream left (`sweep`).

pub mod published;

use aws_sdk_dynamodb::Client as Dynamo;
use aws_sdk_dynamodb::error::ProvideErrorMetadata;
use aws_sdk_dynamodb::types::{
    AttributeValue, ConditionCheck, Delete, Put, TransactWriteItem, Update,
};
use aws_sdk_s3::Client as S3;
use aws_sdk_s3::presigning::PresigningConfig;
use aws_sdk_s3::primitives::ByteStream;
use aws_sdk_s3::types::{Delete as S3Delete, ObjectIdentifier};
use bytes::Bytes;
use std::collections::{BTreeMap, HashMap};
use std::net::IpAddr;
use std::time::Duration;
use sync_store::ids::{BlobKey, FileName, GroupId, SlotId, b64, hex};
use sync_store::limits::Limits;
use sync_store::rate::ClientAddress;
use sync_store::service::{Metric, Report};
use sync_store::storage::{
    Address, Commit, CommitOutcome, FileEntry, Group, Minted, Result, Slot, Storage, StorageError,
};

type Item = HashMap<String, AttributeValue>;

const CCF: &str = "ConditionalCheckFailedException";

/// An error's service code only: messages can quote keys.
fn fail<E: ProvideErrorMetadata>(what: &str, err: &E) -> StorageError {
    StorageError(format!(
        "{what}: {}",
        err.code().unwrap_or("no service response")
    ))
}

fn is_ccf<E: ProvideErrorMetadata>(err: &E) -> bool {
    err.code() == Some(CCF)
}

fn s(text: impl Into<String>) -> AttributeValue {
    AttributeValue::S(text.into())
}

fn n(number: impl ToString) -> AttributeValue {
    AttributeValue::N(number.to_string())
}

fn group_pk(id: &GroupId) -> String {
    format!("G#{id}")
}

fn file_sk(cursor: u64) -> String {
    format!("F#{cursor:020}")
}

fn name_sk(name: &FileName) -> String {
    format!("N#{name}")
}

fn get_n(item: &Item, name: &str) -> Result<u64> {
    item.get(name)
        .and_then(|v| v.as_n().ok())
        .and_then(|v| v.parse().ok())
        .ok_or_else(|| StorageError(format!("item without number {name}")))
}

fn get_s<'a>(item: &'a Item, name: &str) -> Result<&'a str> {
    item.get(name)
        .and_then(|v| v.as_s().ok())
        .map(String::as_str)
        .ok_or_else(|| StorageError(format!("item without string {name}")))
}

fn get_b<'a>(item: &'a Item, name: &str) -> Result<&'a [u8]> {
    item.get(name)
        .and_then(|v| v.as_b().ok())
        .map(|b| b.as_ref())
        .ok_or_else(|| StorageError(format!("item without bytes {name}")))
}

/// A binary set's members as token hashes; a missing set is empty (DynamoDB has no empty sets).
fn get_hashes(item: &Item, name: &str) -> Result<Vec<[u8; 32]>> {
    let Some(value) = item.get(name) else {
        return Ok(Vec::new());
    };
    let set = value
        .as_bs()
        .map_err(|_| StorageError(format!("item {name} isn't a binary set")))?;
    let mut hashes = set
        .iter()
        .map(|b| {
            <[u8; 32]>::try_from(b.as_ref())
                .map_err(|_| StorageError("token hash isn't 32 bytes".into()))
        })
        .collect::<Result<Vec<_>>>()?;
    hashes.sort();
    Ok(hashes)
}

/// The attribute of a group's `META` that says how a token came (its `Minted`).
fn minted_attribute(token: &[u8; 32]) -> String {
    format!("m_{}", hex(token))
}

fn minted_value(minted: &Minted) -> AttributeValue {
    let mut bytes = minted.by.to_vec();
    bytes.extend(minted.at.to_be_bytes());
    AttributeValue::B(bytes.into())
}

/// The `Minted` of each of `tokens` that has one.
fn get_minted(item: &Item, tokens: &[[u8; 32]]) -> Result<BTreeMap<[u8; 32], Minted>> {
    let mut out = BTreeMap::new();
    for token in tokens {
        let Some(value) = item.get(&minted_attribute(token)) else {
            continue;
        };
        let bytes = value
            .as_b()
            .map_err(|_| StorageError("minted isn't bytes".into()))?
            .as_ref();
        let (by, at) = bytes
            .split_first_chunk::<32>()
            .and_then(|(by, at)| Some((*by, u64::from_be_bytes(at.try_into().ok()?))))
            .ok_or_else(|| StorageError("minted isn't 40 bytes".into()))?;
        out.insert(*token, Minted { by, at });
    }
    Ok(out)
}

fn hash_set(hash: &[u8; 32]) -> AttributeValue {
    AttributeValue::Bs(vec![hash.to_vec().into()])
}

fn built<T, E>(result: std::result::Result<T, E>) -> Result<T> {
    result.map_err(|_| StorageError("request builder".into()))
}

/// How a group's `META` shows the group is gone, for removing what it left.
#[derive(Clone, Copy, Debug)]
enum Gone {
    /// Removed (deleted, or expired and removed by TTL).
    Removed,
    /// Removed, or expired by this time (Unix seconds): TTL removes items days late.
    ExpiredBy(u64),
}

pub struct AwsStorage {
    dynamo: Dynamo,
    s3: S3,
    table: String,
    bucket: String,
    inline_download: u64,
}

impl AwsStorage {
    /// `inline_download` is the largest file answered in the response: Lambda's response limit
    /// is 6 MB, base64 encoding included.
    pub fn new(dynamo: Dynamo, s3: S3, table: &str, bucket: &str, inline_download: u64) -> Self {
        Self {
            dynamo,
            s3,
            table: table.to_owned(),
            bucket: bucket.to_owned(),
            inline_download,
        }
    }

    fn blob(id: &GroupId, key: &BlobKey) -> String {
        format!("g/{id}/{key}")
    }

    fn pending(id: &GroupId, key: &BlobKey) -> String {
        format!("u/{id}/{key}")
    }

    async fn get(&self, pk: String, sk: &str) -> Result<Option<Item>> {
        let out = self
            .dynamo
            .get_item()
            .table_name(&self.table)
            .key("pk", s(pk))
            .key("sk", s(sk))
            .consistent_read(true)
            .send()
            .await
            .map_err(|e| fail("get item", &e))?;
        Ok(out.item)
    }

    fn parse_group(id: GroupId, item: &Item) -> Result<Group> {
        let tokens = get_hashes(item, "tokens")?;
        Ok(Group {
            id,
            minted: get_minted(item, &tokens)?,
            tokens,
            cursor: get_n(item, "cursor")?,
            bytes: get_n(item, "bytes")?,
            uploads_hour: get_n(item, "uploads_hour")? as u32,
            hour: get_n(item, "hour")?,
            download_bytes_day: get_n(item, "download_bytes_day")?,
            day: get_n(item, "day")?,
            seen_day: get_n(item, "seen_day")?,
            expires: get_n(item, "expires")?,
            incarnation: match item.get("incarnation") {
                None => None,
                Some(_) => Some(
                    get_b(item, "incarnation")?
                        .try_into()
                        .map_err(|_| StorageError("incarnation isn't 16 bytes".into()))?,
                ),
            },
        })
    }

    fn parse_file(item: &Item, name: FileName, cursor: u64) -> Result<FileEntry> {
        Ok(FileEntry {
            name,
            cursor,
            size: get_n(item, "size")?,
            key: BlobKey::parse(get_s(item, "key")?)
                .ok_or_else(|| StorageError("bad blob key".into()))?,
        })
    }

    /// Deletes what is left of a group that is gone (`while_gone` says how `META` shows that:
    /// see `Gone`), unless the group comes back meanwhile (then `false`, and a group made again
    /// keeps everything of its own).
    ///
    /// The items go in transactions that check `META` as they delete, so none of a group made
    /// again is deleted. Bodies go by the keys the deleted file items name (a group made again
    /// has bodies under keys of its own), and bodies no file names, such as an upload whose
    /// commit failed, go only if older than `orphans_before` (Unix seconds), which a group made
    /// again can't have.
    async fn delete_leftovers(
        &self,
        id: &GroupId,
        while_gone: Gone,
        orphans_before: u64,
    ) -> Result<bool> {
        let pk = group_pk(id);
        let mut start: Option<Item> = None;
        loop {
            let out = self
                .dynamo
                .query()
                .table_name(&self.table)
                .key_condition_expression("pk = :pk")
                .expression_attribute_values(":pk", s(&pk))
                .projection_expression("pk, sk, #k")
                .expression_attribute_names("#k", "key")
                .consistent_read(true)
                .set_exclusive_start_key(start.take())
                .send()
                .await
                .map_err(|e| fail("query group", &e))?;
            let items: Vec<&Item> = out
                .items()
                .iter()
                .filter(|item| {
                    item.get("sk")
                        .and_then(|v| v.as_s().ok())
                        .map(String::as_str)
                        != Some("META")
                })
                .collect();
            // One transaction holds 100 actions: the check and 99 deletes.
            for chunk in items.chunks(99) {
                // Read before the bodies go: these items were read earlier still, so if the
                // group is gone now they are all left from before.
                if !self.is_gone(id, while_gone).await? {
                    return Ok(false);
                }
                let keys: Vec<String> = chunk
                    .iter()
                    .filter_map(|item| item.get("key")?.as_s().ok())
                    .filter_map(|key| BlobKey::parse(key))
                    .map(|key| Self::blob(id, &key))
                    .collect();
                self.delete_objects(keys).await?;
                if !self.delete_items_while_gone(id, while_gone, chunk).await? {
                    return Ok(false);
                }
            }
            match out.last_evaluated_key {
                Some(key) => start = Some(key),
                None => break,
            }
        }
        for prefix in [format!("g/{id}/"), format!("u/{id}/")] {
            self.delete_older(&prefix, orphans_before).await?;
        }
        Ok(true)
    }

    /// Whether the group's `META` shows it gone, as `delete_leftovers` means it.
    async fn is_gone(&self, id: &GroupId, while_gone: Gone) -> Result<bool> {
        let meta = self.get(group_pk(id), "META").await?;
        Ok(match (meta, while_gone) {
            (None, _) => true,
            (Some(_), Gone::Removed) => false,
            (Some(item), Gone::ExpiredBy(now)) => get_n(&item, "expires")? <= now,
        })
    }

    /// Deletes these items of the group in one transaction that checks `META` still shows the
    /// group gone (`false`: it doesn't).
    async fn delete_items_while_gone(
        &self,
        id: &GroupId,
        while_gone: Gone,
        items: &[&Item],
    ) -> Result<bool> {
        let mut check = ConditionCheck::builder()
            .table_name(&self.table)
            .key("pk", s(group_pk(id)))
            .key("sk", s("META"));
        check = match while_gone {
            Gone::Removed => check.condition_expression("attribute_not_exists(pk)"),
            Gone::ExpiredBy(now) => check
                .condition_expression("attribute_not_exists(pk) OR #e <= :now")
                .expression_attribute_names("#e", "expires")
                .expression_attribute_values(":now", n(now)),
        };
        let mut actions = vec![
            TransactWriteItem::builder()
                .condition_check(built(check.build())?)
                .build(),
        ];
        for item in items {
            let delete = Delete::builder()
                .table_name(&self.table)
                .set_key(Some(
                    item.iter()
                        .filter(|(name, _)| *name == "pk" || *name == "sk")
                        .map(|(name, value)| (name.clone(), value.clone()))
                        .collect(),
                ))
                .build();
            actions.push(TransactWriteItem::builder().delete(built(delete)?).build());
        }
        // A conflicting transaction or a busy table cancels it: send it again.
        for _ in 0..8 {
            let result = self
                .dynamo
                .transact_write_items()
                .set_transact_items(Some(actions.clone()))
                .send()
                .await;
            let err = match result {
                Ok(_) => return Ok(true),
                Err(err) => err,
            };
            match err.as_service_error() {
                Some(aws_sdk_dynamodb::operation::transact_write_items::TransactWriteItemsError::TransactionCanceledException(cancel)) => {
                    if cancel
                        .cancellation_reasons()
                        .first()
                        .is_some_and(|r| r.code() == Some("ConditionalCheckFailed"))
                    {
                        return Ok(false);
                    }
                }
                _ => return Err(fail("delete items", &err)),
            }
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
        Err(StorageError("delete items: table too busy".into()))
    }

    /// Deletes these objects (a missing one is no error).
    async fn delete_objects(&self, keys: Vec<String>) -> Result<()> {
        for chunk in keys.chunks(1000) {
            let objects = chunk
                .iter()
                .map(|key| built(ObjectIdentifier::builder().key(key).build()))
                .collect::<Result<Vec<_>>>()?;
            let delete = built(
                S3Delete::builder()
                    .set_objects(Some(objects))
                    .quiet(true)
                    .build(),
            )?;
            let result = self
                .s3
                .delete_objects()
                .bucket(&self.bucket)
                .delete(delete)
                .send()
                .await
                .map_err(|e| fail("delete objects", &e))?;
            if !result.errors().is_empty() {
                return Err(StorageError("delete objects: some refused".into()));
            }
        }
        Ok(())
    }

    /// Deletes the objects under `prefix` last written before `before` (Unix seconds).
    async fn delete_older(&self, prefix: &str, before: u64) -> Result<()> {
        let mut token: Option<String> = None;
        loop {
            let out = self
                .s3
                .list_objects_v2()
                .bucket(&self.bucket)
                .prefix(prefix)
                .max_keys(1000)
                .set_continuation_token(token.take())
                .send()
                .await
                .map_err(|e| fail("list objects", &e))?;
            let old: Vec<String> = out
                .contents()
                .iter()
                .filter(|o| {
                    o.last_modified()
                        .is_some_and(|t| t.secs() >= 0 && (t.secs() as u64) < before)
                })
                .filter_map(|o| o.key().map(str::to_owned))
                .collect();
            self.delete_objects(old).await?;
            match out.next_continuation_token {
                Some(next) if out.is_truncated == Some(true) => token = Some(next),
                _ => return Ok(()),
            }
        }
    }

    /// Removes what is left of a group whose `META` was removed at `removed` (Unix seconds:
    /// the cleanup function, on the table's stream). `false` if the group exists again; then
    /// what is its own stays, and what was left from before goes when it is gone again.
    pub async fn purge_group(&self, id: &GroupId, removed: u64) -> Result<bool> {
        // A group made again was made after `removed`: an hour's room for clocks and for
        // the last uploads before the removal (the file items name those).
        self.delete_leftovers(id, Gone::Removed, removed.saturating_sub(3600))
            .await
    }

    /// Purges every group that is gone but left something behind: items with no `META`, or
    /// bodies under `g/<group>/`. The cleanup function's daily run, for removals whose stream
    /// record it never purged (the stream gives up on a record after its retries, and keeps
    /// none for more than a day). A group that fails stays for the next run, and the run ends
    /// in an error once the others are done. Returns how many groups it purged.
    pub async fn sweep(&self, now: u64) -> Result<u64> {
        let mut groups = self.groups_in_table().await?;
        for id in self.groups_in_bucket().await? {
            groups.entry(id).or_insert(false);
        }
        let (mut purged, mut failed) = (0u64, 0u64);
        for (id, has_meta) in groups {
            if has_meta {
                continue;
            }
            // Read again: one made since the scan keeps everything (and purging checks too).
            let result = match self.get(group_pk(&id), "META").await {
                Ok(Some(_)) => continue,
                Ok(None) => self.purge_group(&id, now).await,
                Err(err) => Err(err),
            };
            match result {
                Ok(true) => purged += 1,
                Ok(false) => {}
                Err(err) => {
                    eprintln!("sync-store sweep: {err}");
                    failed += 1;
                }
            }
        }
        if failed > 0 {
            return Err(StorageError(format!(
                "sweep: {failed} groups failed, {purged} purged"
            )));
        }
        Ok(purged)
    }

    /// The daily report on every group in the table, against the store's limit of
    /// `group_bytes` a group; `now` in Unix seconds.
    pub async fn group_report(&self, now: u64, group_bytes: u64) -> Result<GroupReport> {
        let mut report = GroupReport::default();
        let today = now / 86_400;
        let mut start: Option<Item> = None;
        loop {
            let out = self
                .dynamo
                .scan()
                .table_name(&self.table)
                .projection_expression("#b, seen_day, tokens")
                // A group past its expiry is gone, though DynamoDB's TTL removes it later.
                .filter_expression("begins_with(pk, :g) AND sk = :m AND #e > :now")
                .expression_attribute_names("#b", "bytes")
                .expression_attribute_names("#e", "expires")
                .expression_attribute_values(":g", s("G#"))
                .expression_attribute_values(":m", s("META"))
                .expression_attribute_values(":now", n(now))
                .set_exclusive_start_key(start.take())
                .send()
                .await
                .map_err(|e| fail("scan groups", &e))?;
            for item in out.items() {
                report.add(
                    get_n(item, "bytes")?,
                    get_hashes(item, "tokens")?.len() as u64,
                    get_n(item, "seen_day")?,
                    today,
                    group_bytes,
                );
            }
            match out.last_evaluated_key {
                Some(key) => start = Some(key),
                None => return Ok(report),
            }
        }
    }

    /// Every group with an item in the table, and whether one of them is its `META`.
    async fn groups_in_table(&self) -> Result<HashMap<GroupId, bool>> {
        let mut groups: HashMap<GroupId, bool> = HashMap::new();
        let mut start: Option<Item> = None;
        loop {
            let out = self
                .dynamo
                .scan()
                .table_name(&self.table)
                .projection_expression("pk, sk")
                .filter_expression("begins_with(pk, :g)")
                .expression_attribute_values(":g", s("G#"))
                .consistent_read(true)
                .set_exclusive_start_key(start.take())
                .send()
                .await
                .map_err(|e| fail("scan table", &e))?;
            for item in out.items() {
                let id = item
                    .get("pk")
                    .and_then(|v| v.as_s().ok())
                    .and_then(|pk| GroupId::parse(pk.strip_prefix("G#")?));
                let Some(id) = id else { continue };
                let meta = item
                    .get("sk")
                    .and_then(|v| v.as_s().ok())
                    .map(String::as_str)
                    == Some("META");
                *groups.entry(id).or_default() |= meta;
            }
            match out.last_evaluated_key {
                Some(key) => start = Some(key),
                None => return Ok(groups),
            }
        }
    }

    /// Every group with a body in the bucket (`g/<group>/`).
    async fn groups_in_bucket(&self) -> Result<Vec<GroupId>> {
        let mut groups = vec![];
        let mut token: Option<String> = None;
        loop {
            let out = self
                .s3
                .list_objects_v2()
                .bucket(&self.bucket)
                .prefix("g/")
                .delimiter("/")
                .set_continuation_token(token.take())
                .send()
                .await
                .map_err(|e| fail("list groups", &e))?;
            groups.extend(
                out.common_prefixes()
                    .iter()
                    .filter_map(|p| p.prefix()?.strip_prefix("g/")?.strip_suffix('/'))
                    .filter_map(GroupId::parse),
            );
            match out.next_continuation_token {
                Some(next) if out.is_truncated == Some(true) => token = Some(next),
                _ => return Ok(groups),
            }
        }
    }

    fn update(&self, pk: String, sk: &str) -> aws_sdk_dynamodb::types::builders::UpdateBuilder {
        Update::builder()
            .table_name(&self.table)
            .key("pk", s(pk))
            .key("sk", s(sk))
    }

    async fn put_object(&self, key: String, body: Bytes) -> Result<()> {
        self.s3
            .put_object()
            .bucket(&self.bucket)
            .key(key)
            .body(ByteStream::from(body))
            .send()
            .await
            .map_err(|e| fail("put object", &e))?;
        Ok(())
    }

    async fn delete_object(&self, key: String) -> Result<()> {
        self.s3
            .delete_object()
            .bucket(&self.bucket)
            .key(key)
            .send()
            .await
            .map_err(|e| fail("delete object", &e))?;
        Ok(())
    }
}

fn presigning(seconds: u64) -> Result<PresigningConfig> {
    built(PresigningConfig::expires_in(Duration::from_secs(seconds)))
}

impl Storage for AwsStorage {
    async fn group(&self, id: &GroupId, now: u64) -> Result<Option<Group>> {
        match self.get(group_pk(id), "META").await? {
            Some(item) => {
                let group = Self::parse_group(*id, &item)?;
                Ok((group.expires > now).then_some(group))
            }
            None => Ok(None),
        }
    }

    async fn create_group(&self, group: &Group, now: u64) -> Result<bool> {
        // What a group of this id left: an expired one TTL hasn't removed yet (every body it
        // has is older than its expiry), or one whose cleanup hasn't run.
        let orphans_before = match self.get(group_pk(&group.id), "META").await? {
            Some(item) => {
                let expires = get_n(&item, "expires")?;
                if expires > now {
                    return Ok(false);
                }
                expires.saturating_sub(3600)
            }
            None => now.saturating_sub(3600),
        };
        if !self
            .delete_leftovers(&group.id, Gone::ExpiredBy(now), orphans_before)
            .await?
        {
            return Ok(false);
        }
        let mut put = self.dynamo.put_item();
        if let Some(incarnation) = group.incarnation {
            put = put.item(
                "incarnation",
                AttributeValue::B(incarnation.to_vec().into()),
            );
        }
        let result = put
            .table_name(&self.table)
            .item("pk", s(group_pk(&group.id)))
            .item("sk", s("META"))
            .item(
                "tokens",
                AttributeValue::Bs(group.tokens.iter().map(|t| t.to_vec().into()).collect()),
            )
            .item("cursor", n(group.cursor))
            .item("bytes", n(group.bytes))
            .item("uploads_hour", n(group.uploads_hour))
            .item("hour", n(group.hour))
            .item("download_bytes_day", n(group.download_bytes_day))
            .item("day", n(group.day))
            .item("seen_day", n(group.seen_day))
            .item("expires", n(group.expires))
            .condition_expression("attribute_not_exists(pk) OR #e <= :now")
            .expression_attribute_names("#e", "expires")
            .expression_attribute_values(":now", n(now))
            .send()
            .await;
        match result {
            Ok(_) => Ok(true),
            Err(e) if is_ccf(&e) => Ok(false),
            Err(e) => Err(fail("create group", &e)),
        }
    }

    async fn touch_group(&self, id: &GroupId, seen_day: u64, expires: u64, now: u64) -> Result<()> {
        let result = self
            .dynamo
            .update_item()
            .table_name(&self.table)
            .key("pk", s(group_pk(id)))
            .key("sk", s("META"))
            .update_expression("SET seen_day = :d, #e = :e")
            .condition_expression("attribute_exists(pk) AND #e > :now")
            .expression_attribute_names("#e", "expires")
            .expression_attribute_values(":now", n(now))
            .expression_attribute_values(":d", n(seen_day))
            .expression_attribute_values(":e", n(expires))
            .send()
            .await;
        match result {
            Err(e) if !is_ccf(&e) => Err(fail("touch group", &e)),
            _ => Ok(()),
        }
    }

    async fn add_token(
        &self,
        id: &GroupId,
        token_sha256: &[u8; 32],
        by: &[u8; 32],
        max: usize,
        now: u64,
    ) -> Result<bool> {
        let minted = Minted { by: *by, at: now };
        let result = self
            .dynamo
            .update_item()
            .table_name(&self.table)
            .key("pk", s(group_pk(id)))
            .key("sk", s("META"))
            .update_expression("ADD tokens :t SET #m = if_not_exists(#m, :m)")
            .condition_expression(
                "attribute_exists(pk) AND #e > :now AND (attribute_not_exists(tokens) \
                 OR size(tokens) < :max OR contains(tokens, :h))",
            )
            .expression_attribute_names("#e", "expires")
            .expression_attribute_values(":now", n(now))
            .expression_attribute_values(":t", hash_set(token_sha256))
            .expression_attribute_values(":h", AttributeValue::B(token_sha256.to_vec().into()))
            .expression_attribute_values(":max", n(max))
            .expression_attribute_names("#m", minted_attribute(token_sha256))
            .expression_attribute_values(":m", minted_value(&minted))
            .send()
            .await;
        match result {
            Ok(_) => Ok(true),
            Err(e) if is_ccf(&e) => Ok(false),
            Err(e) => Err(fail("add token", &e)),
        }
    }

    async fn remove_token(
        &self,
        id: &GroupId,
        token_sha256: &[u8; 32],
        now: u64,
    ) -> Result<Option<usize>> {
        let result = self
            .dynamo
            .update_item()
            .table_name(&self.table)
            .key("pk", s(group_pk(id)))
            .key("sk", s("META"))
            .update_expression("DELETE tokens :t REMOVE #m")
            .condition_expression("attribute_exists(pk) AND #e > :now")
            .expression_attribute_names("#e", "expires")
            .expression_attribute_names("#m", minted_attribute(token_sha256))
            .expression_attribute_values(":now", n(now))
            .expression_attribute_values(":t", hash_set(token_sha256))
            .return_values(aws_sdk_dynamodb::types::ReturnValue::AllNew)
            .send()
            .await;
        match result {
            Ok(out) => {
                let item = out.attributes.unwrap_or_default();
                Ok(Some(get_hashes(&item, "tokens")?.len()))
            }
            Err(e) if is_ccf(&e) => Ok(None),
            Err(e) => Err(fail("remove token", &e)),
        }
    }

    async fn replace_tokens(
        &self,
        id: &GroupId,
        expected: &[[u8; 32]],
        tokens: &[[u8; 32]],
        now: u64,
    ) -> Result<Option<bool>> {
        // The set is the expected one: as many members, each of them there.
        let mut condition = String::from("attribute_exists(pk) AND #e > :now AND ");
        if expected.is_empty() {
            condition.push_str("attribute_not_exists(tokens)");
        } else {
            condition.push_str("size(tokens) = :count");
            for i in 0..expected.len() {
                condition.push_str(&format!(" AND contains(tokens, :h{i})"));
            }
        }
        let gone: Vec<&[u8; 32]> = expected.iter().filter(|t| !tokens.contains(t)).collect();
        let mut update = String::from("SET tokens = :new");
        if !gone.is_empty() {
            let names: Vec<String> = (0..gone.len()).map(|i| format!("#m{i}")).collect();
            update.push_str(&format!(" REMOVE {}", names.join(", ")));
        }
        let mut request = self
            .dynamo
            .update_item()
            .table_name(&self.table)
            .key("pk", s(group_pk(id)))
            .key("sk", s("META"))
            .update_expression(update)
            .condition_expression(condition)
            .expression_attribute_names("#e", "expires")
            .expression_attribute_values(":now", n(now))
            .expression_attribute_values(
                ":new",
                AttributeValue::Bs(tokens.iter().map(|t| t.to_vec().into()).collect()),
            );
        if !expected.is_empty() {
            request = request.expression_attribute_values(":count", n(expected.len()));
        }
        for (i, hash) in expected.iter().enumerate() {
            request = request.expression_attribute_values(
                format!(":h{i}"),
                AttributeValue::B(hash.to_vec().into()),
            );
        }
        for (i, token) in gone.iter().enumerate() {
            request = request.expression_attribute_names(format!("#m{i}"), minted_attribute(token));
        }
        match request.send().await {
            Ok(_) => Ok(Some(true)),
            // Changed since, or gone: which, the group says.
            Err(e) if is_ccf(&e) => Ok(self.group(id, now).await?.map(|_| false)),
            Err(e) => Err(fail("replace tokens", &e)),
        }
    }

    async fn delete_group(&self, id: &GroupId) -> Result<()> {
        self.dynamo
            .delete_item()
            .table_name(&self.table)
            .key("pk", s(group_pk(id)))
            .key("sk", s("META"))
            .send()
            .await
            .map_err(|e| fail("delete group", &e))?;
        Ok(())
    }

    async fn list_files(&self, id: &GroupId, after: u64, limit: usize) -> Result<Vec<FileEntry>> {
        let mut files = Vec::new();
        let mut start: Option<Item> = None;
        while files.len() < limit {
            let out = self
                .dynamo
                .query()
                .table_name(&self.table)
                .key_condition_expression("pk = :pk AND sk BETWEEN :from AND :to")
                .expression_attribute_values(":pk", s(group_pk(id)))
                .expression_attribute_values(":from", s(file_sk(after.saturating_add(1))))
                .expression_attribute_values(":to", s(file_sk(u64::MAX)))
                .consistent_read(true)
                .limit((limit - files.len()) as i32)
                .set_exclusive_start_key(start.take())
                .send()
                .await
                .map_err(|e| fail("list files", &e))?;
            for item in out.items() {
                let cursor = get_s(item, "sk")?
                    .strip_prefix("F#")
                    .and_then(|c| c.parse().ok())
                    .ok_or_else(|| StorageError("bad file item".into()))?;
                let name = FileName::parse(get_s(item, "file")?)
                    .ok_or_else(|| StorageError("bad file name".into()))?;
                files.push(Self::parse_file(item, name, cursor)?);
            }
            match out.last_evaluated_key {
                Some(key) => start = Some(key),
                None => break,
            }
        }
        Ok(files)
    }

    async fn file(&self, id: &GroupId, name: &FileName) -> Result<Option<FileEntry>> {
        match self.get(group_pk(id), &name_sk(name)).await? {
            Some(item) => {
                let cursor = get_n(&item, "cursor")?;
                Ok(Some(Self::parse_file(&item, name.clone(), cursor)?))
            }
            None => Ok(None),
        }
    }

    async fn put_blob(&self, id: &GroupId, key: &BlobKey, body: Bytes) -> Result<()> {
        self.put_object(Self::blob(id, key), body).await
    }

    async fn read_blob(&self, id: &GroupId, key: &BlobKey) -> Result<Option<Bytes>> {
        let result = self
            .s3
            .get_object()
            .bucket(&self.bucket)
            .key(Self::blob(id, key))
            .send()
            .await;
        match result {
            Ok(out) => {
                let data = out
                    .body
                    .collect()
                    .await
                    .map_err(|_| StorageError("read object body".into()))?;
                Ok(Some(data.into_bytes()))
            }
            Err(e) if e.as_service_error().is_some_and(|e| e.is_no_such_key()) => Ok(None),
            Err(e) => Err(fail("get object", &e)),
        }
    }

    async fn delete_blob(&self, id: &GroupId, key: &BlobKey) -> Result<()> {
        self.delete_object(Self::blob(id, key)).await
    }

    async fn commit_file(&self, id: &GroupId, commit: &Commit) -> Result<CommitOutcome> {
        if commit.size > commit.max_bytes {
            return Ok(CommitOutcome::MetaChanged);
        }
        let pk = group_pk(id);
        let cursor = commit.after_cursor + 1;
        let meta = built(
            self.update(pk.clone(), "META")
                .update_expression("SET #c = :new, #uh = :uh, #h = :h ADD #b :size")
                .condition_expression(
                    "attribute_exists(pk) AND #e > :now AND #c = :old AND #b <= :room",
                )
                .expression_attribute_names("#e", "expires")
                .expression_attribute_values(":now", n(commit.now))
                .expression_attribute_names("#c", "cursor")
                .expression_attribute_names("#uh", "uploads_hour")
                .expression_attribute_names("#h", "hour")
                .expression_attribute_names("#b", "bytes")
                .expression_attribute_values(":new", n(cursor))
                .expression_attribute_values(":old", n(commit.after_cursor))
                .expression_attribute_values(":uh", n(commit.uploads_hour))
                .expression_attribute_values(":h", n(commit.hour))
                .expression_attribute_values(":size", n(commit.size))
                .expression_attribute_values(":room", n(commit.max_bytes - commit.size))
                .build(),
        )?;
        let by_cursor = built(
            Put::builder()
                .table_name(&self.table)
                .item("pk", s(&pk))
                .item("sk", s(file_sk(cursor)))
                .item("file", s(commit.name.as_str()))
                .item("size", n(commit.size))
                .item("key", s(commit.key.to_string()))
                .condition_expression("attribute_not_exists(pk)")
                .build(),
        )?;
        let by_name = built(
            Put::builder()
                .table_name(&self.table)
                .item("pk", s(&pk))
                .item("sk", s(name_sk(&commit.name)))
                .item("cursor", n(cursor))
                .item("size", n(commit.size))
                .item("key", s(commit.key.to_string()))
                .condition_expression("attribute_not_exists(pk)")
                .build(),
        )?;
        let result = self
            .dynamo
            .transact_write_items()
            .transact_items(TransactWriteItem::builder().update(meta).build())
            .transact_items(TransactWriteItem::builder().put(by_cursor).build())
            .transact_items(TransactWriteItem::builder().put(by_name).build())
            .send()
            .await;
        let err = match result {
            Ok(_) => return Ok(CommitOutcome::Committed),
            Err(err) => err,
        };
        let failed: Vec<bool> = match err.as_service_error() {
            Some(service) if service.is_transaction_canceled_exception() => {
                let aws_sdk_dynamodb::operation::transact_write_items::TransactWriteItemsError::TransactionCanceledException(cancel) = service else {
                    unreachable!()
                };
                cancel
                    .cancellation_reasons()
                    .iter()
                    .map(|r| r.code() == Some("ConditionalCheckFailed"))
                    .collect()
            }
            _ => return Err(fail("commit file", &err)),
        };
        match failed.as_slice() {
            [false, false, true] => Ok(CommitOutcome::NameTaken),
            [true, ..] | [_, true, _] => Ok(CommitOutcome::MetaChanged),
            // Cancelled for another reason (a conflicting transaction): try again.
            _ => Ok(CommitOutcome::MetaChanged),
        }
    }

    async fn remove_file(&self, id: &GroupId, file: &FileEntry, now: u64) -> Result<bool> {
        let pk = group_pk(id);
        let by_cursor = built(
            Delete::builder()
                .table_name(&self.table)
                .key("pk", s(&pk))
                .key("sk", s(file_sk(file.cursor)))
                .condition_expression("#k = :k")
                .expression_attribute_names("#k", "key")
                .expression_attribute_values(":k", s(file.key.to_string()))
                .build(),
        )?;
        let by_name = built(
            Delete::builder()
                .table_name(&self.table)
                .key("pk", s(&pk))
                .key("sk", s(name_sk(&file.name)))
                .condition_expression("attribute_exists(pk)")
                .build(),
        )?;
        let meta = built(
            self.update(pk.clone(), "META")
                .update_expression("ADD #b :minus")
                .condition_expression("attribute_exists(pk) AND #e > :now")
                .expression_attribute_names("#b", "bytes")
                .expression_attribute_names("#e", "expires")
                .expression_attribute_values(":now", n(now))
                .expression_attribute_values(":minus", n(-(file.size as i128)))
                .build(),
        )?;
        let result = self
            .dynamo
            .transact_write_items()
            .transact_items(TransactWriteItem::builder().delete(by_cursor).build())
            .transact_items(TransactWriteItem::builder().delete(by_name).build())
            .transact_items(TransactWriteItem::builder().update(meta).build())
            .send()
            .await;
        let err = match result {
            Ok(_) => return Ok(true),
            Err(err) => err,
        };
        // Not listed (any more) only if a condition failed; a transaction cancelled for
        // another reason (one conflicting on META, throttling) changed nothing.
        if let Some(aws_sdk_dynamodb::operation::transact_write_items::TransactWriteItemsError::TransactionCanceledException(cancel)) = err.as_service_error()
            && cancel
                .cancellation_reasons()
                .iter()
                .any(|r| r.code() == Some("ConditionalCheckFailed"))
        {
            return Ok(false);
        }
        Err(fail("remove file", &err))
    }

    async fn charge_download(
        &self,
        id: &GroupId,
        day: u64,
        size: u64,
        max: u64,
        now: u64,
    ) -> Result<bool> {
        if size > max {
            return Ok(false);
        }
        // Two tries: another download may start the new day between our two updates.
        for _ in 0..2 {
            // Today's count, if today is the group's day…
            let today = self
                .dynamo
                .update_item()
                .table_name(&self.table)
                .key("pk", s(group_pk(id)))
                .key("sk", s("META"))
                .update_expression("ADD #db :size")
                .condition_expression(
                    "attribute_exists(pk) AND #e > :now AND #d = :day AND #db <= :room",
                )
                .expression_attribute_names("#e", "expires")
                .expression_attribute_values(":now", n(now))
                .expression_attribute_names("#d", "day")
                .expression_attribute_names("#db", "download_bytes_day")
                .expression_attribute_values(":size", n(size))
                .expression_attribute_values(":day", n(day))
                .expression_attribute_values(":room", n(max - size))
                .send()
                .await;
            match today {
                Ok(_) => return Ok(true),
                Err(e) if is_ccf(&e) => {}
                Err(e) => return Err(fail("charge download", &e)),
            }
            // … else a new day starts the count.
            let new_day = self
                .dynamo
                .update_item()
                .table_name(&self.table)
                .key("pk", s(group_pk(id)))
                .key("sk", s("META"))
                .update_expression("SET #d = :day, #db = :size")
                .condition_expression("attribute_exists(pk) AND #e > :now AND #d <> :day")
                .expression_attribute_names("#e", "expires")
                .expression_attribute_values(":now", n(now))
                .expression_attribute_names("#d", "day")
                .expression_attribute_names("#db", "download_bytes_day")
                .expression_attribute_values(":size", n(size))
                .expression_attribute_values(":day", n(day))
                .send()
                .await;
            match new_day {
                Ok(_) => return Ok(true),
                Err(e) if is_ccf(&e) => {}
                Err(e) => return Err(fail("charge download", &e)),
            }
        }
        // Today is the group's day and today's count has no room (or the group is gone).
        Ok(false)
    }

    async fn upload_address(
        &self,
        id: &GroupId,
        key: &BlobKey,
        size: u64,
        seconds: u64,
    ) -> Result<Option<Address>> {
        let presigned = self
            .s3
            .put_object()
            .bucket(&self.bucket)
            .key(Self::pending(id, key))
            .content_length(size as i64)
            .presigned(presigning(seconds)?)
            .await
            .map_err(|e| fail("presign upload", &e))?;
        Ok(Some(Address {
            url: presigned.uri().to_owned(),
            headers: presigned
                .headers()
                .map(|(k, v)| (k.to_owned(), v.to_owned()))
                .collect(),
        }))
    }

    async fn put_pending(&self, id: &GroupId, key: &BlobKey, body: Bytes) -> Result<()> {
        self.put_object(Self::pending(id, key), body).await
    }

    async fn promote_pending(&self, id: &GroupId, key: &BlobKey) -> Result<Option<u64>> {
        let pending = Self::pending(id, key);
        let head = self
            .s3
            .head_object()
            .bucket(&self.bucket)
            .key(&pending)
            .send()
            .await;
        let size = match head {
            Ok(out) => match out.content_length() {
                Some(length) if length >= 0 => length as u64,
                _ => return Err(StorageError("head object: no length".into())),
            },
            Err(e) if e.as_service_error().is_some_and(|e| e.is_not_found()) => return Ok(None),
            Err(e) => return Err(fail("head object", &e)),
        };
        // Already stored: the upload address was used again after its commit.
        let stored = self
            .s3
            .head_object()
            .bucket(&self.bucket)
            .key(Self::blob(id, key))
            .send()
            .await;
        match stored {
            Ok(_) => {
                self.delete_object(pending).await?;
                return Ok(None);
            }
            Err(e) if e.as_service_error().is_some_and(|e| e.is_not_found()) => {}
            Err(e) => return Err(fail("head object", &e)),
        }
        let copied = self
            .s3
            .copy_object()
            .bucket(&self.bucket)
            .copy_source(format!("{}/{pending}", self.bucket))
            .key(Self::blob(id, key))
            .send()
            .await;
        match copied {
            Ok(_) => {}
            // Promoted by a request racing this one.
            Err(e) if e.code() == Some("NoSuchKey") => return Ok(None),
            Err(e) => return Err(fail("copy object", &e)),
        }
        self.delete_object(pending).await?;
        Ok(Some(size))
    }

    fn inline_download_bytes(&self) -> u64 {
        self.inline_download
    }

    async fn download_address(&self, id: &GroupId, key: &BlobKey, seconds: u64) -> Result<String> {
        let presigned = self
            .s3
            .get_object()
            .bucket(&self.bucket)
            .key(Self::blob(id, key))
            .presigned(presigning(seconds)?)
            .await
            .map_err(|e| fail("presign download", &e))?;
        Ok(presigned.uri().to_owned())
    }

    async fn slot(&self, id: &SlotId, now: u64) -> Result<Option<Slot>> {
        let Some(item) = self.get(format!("P#{id}"), "P").await? else {
            return Ok(None);
        };
        let expires = get_n(&item, "expires")?;
        if expires <= now {
            return Ok(None);
        }
        Ok(Some(Slot {
            id: *id,
            body: Bytes::copy_from_slice(get_b(&item, "body")?),
            expires,
        }))
    }

    async fn create_slot(&self, slot: &Slot, now: u64) -> Result<bool> {
        let result = self
            .dynamo
            .put_item()
            .table_name(&self.table)
            .item("pk", s(format!("P#{}", slot.id)))
            .item("sk", s("P"))
            .item("body", AttributeValue::B(slot.body.to_vec().into()))
            .item("expires", n(slot.expires))
            .condition_expression("attribute_not_exists(pk) OR #e <= :now")
            .expression_attribute_names("#e", "expires")
            .expression_attribute_values(":now", n(now))
            .send()
            .await;
        match result {
            Ok(_) => Ok(true),
            Err(e) if is_ccf(&e) => Ok(false),
            Err(e) => Err(fail("create slot", &e)),
        }
    }

    async fn update_slot(&self, id: &SlotId, body: Bytes, now: u64) -> Result<bool> {
        let result = self
            .dynamo
            .update_item()
            .table_name(&self.table)
            .key("pk", s(format!("P#{id}")))
            .key("sk", s("P"))
            .update_expression("SET body = :b")
            .condition_expression("attribute_exists(pk) AND #e > :now")
            .expression_attribute_names("#e", "expires")
            .expression_attribute_values(":b", AttributeValue::B(body.to_vec().into()))
            .expression_attribute_values(":now", n(now))
            .send()
            .await;
        match result {
            Ok(_) => Ok(true),
            Err(e) if is_ccf(&e) => Ok(false),
            Err(e) => Err(fail("update slot", &e)),
        }
    }

    async fn delete_slot(&self, id: &SlotId) -> Result<()> {
        self.dynamo
            .delete_item()
            .table_name(&self.table)
            .key("pk", s(format!("P#{id}")))
            .key("sk", s("P"))
            .send()
            .await
            .map_err(|e| fail("delete slot", &e))?;
        Ok(())
    }

    async fn spend_challenge(&self, id: &[u8; 16], expires: u64, now: u64) -> Result<bool> {
        let result = self
            .dynamo
            .put_item()
            .table_name(&self.table)
            .item("pk", s(format!("W#{}", b64(id))))
            .item("sk", s("W"))
            .item("expires", n(expires))
            .condition_expression("attribute_not_exists(pk) OR #e <= :now")
            .expression_attribute_names("#e", "expires")
            .expression_attribute_values(":now", n(now))
            .send()
            .await;
        match result {
            Ok(_) => Ok(true),
            Err(e) if is_ccf(&e) => Ok(false),
            Err(e) => Err(fail("spend challenge", &e)),
        }
    }

    /// Every instance of the function counts in the table, so the limit holds across them.
    async fn count_pairing_address(
        &self,
        key: &[u8; 16],
        max: u32,
        ends: u64,
        _now: u64,
    ) -> Result<Option<bool>> {
        let result = self
            .dynamo
            .update_item()
            .table_name(&self.table)
            .key("pk", s(format!("A#{}", b64(key))))
            .key("sk", s("A"))
            .update_expression("SET #e = :ends ADD #c :one")
            .condition_expression("attribute_not_exists(pk) OR #c < :max")
            .expression_attribute_names("#e", "expires")
            .expression_attribute_names("#c", "count")
            .expression_attribute_values(":ends", n(ends))
            .expression_attribute_values(":one", n(1))
            .expression_attribute_values(":max", n(max))
            .send()
            .await;
        match result {
            Ok(_) => Ok(Some(true)),
            Err(e) if is_ccf(&e) => Ok(Some(false)),
            Err(e) => Err(fail("count pairing address", &e)),
        }
    }
}

/// The S3 client the store uses. Checksums only where S3 requires them, so presigned
/// uploads need no checksum header from the client.
pub fn s3_client(builder: aws_sdk_s3::config::Builder) -> S3 {
    S3::from_conf(
        builder
            .request_checksum_calculation(
                aws_sdk_s3::config::RequestChecksumCalculation::WhenRequired,
            )
            .build(),
    )
}

/// The storage from `TABLE` and `BUCKET`.
pub fn from_env(
    config: &aws_config::SdkConfig,
    inline_download: u64,
) -> std::result::Result<AwsStorage, String> {
    let var = |name: &str| std::env::var(name).map_err(|_| format!("{name} isn't set"));
    Ok(AwsStorage::new(
        Dynamo::new(config),
        s3_client(aws_sdk_s3::config::Builder::from(config)),
        &var("TABLE")?,
        &var("BUCKET")?,
        inline_download,
    ))
}

/// A function URL request as the service takes it.
pub fn from_lambda(request: lambda_http::Request) -> http::Request<Bytes> {
    let (mut parts, body) = request.into_parts();
    if let Some(address) = viewer_address(&parts.headers) {
        parts.extensions.insert(ClientAddress(address));
    }
    let body = match body {
        lambda_http::Body::Empty => Bytes::new(),
        lambda_http::Body::Text(text) => Bytes::from(text),
        lambda_http::Body::Binary(data) => Bytes::from(data),
        // The crate's body type may grow; nothing else arrives from a function URL.
        #[allow(unreachable_patterns)]
        _ => Bytes::new(),
    };
    http::Request::from_parts(parts, body)
}

/// The client's address as CloudFront names it, in `CloudFront-Viewer-Address`: the address
/// and the port, `198.51.100.10:46532`, or for IPv6 `2001:db8::1:46532`, with no brackets. The
/// last value is the one CloudFront added (a function URL joins repeated headers with commas).
/// Without it nothing is counted: the request's own source is a CloudFront server.
fn viewer_address(headers: &http::HeaderMap) -> Option<IpAddr> {
    let value = headers
        .get_all("cloudfront-viewer-address")
        .iter()
        .next_back()?
        .to_str()
        .ok()?
        .rsplit(',')
        .next()?
        .trim();
    if let Ok(socket) = value.parse::<std::net::SocketAddr>() {
        return Some(socket.ip());
    }
    let (address, port) = value.rsplit_once(':')?;
    port.parse::<u16>().ok()?;
    address.parse().ok()
}

/// The service's response for the function URL: JSON as text, everything else as binary
/// (base64 on the wire, which Lambda decodes).
pub fn to_lambda(response: http::Response<Bytes>) -> http::Response<lambda_http::Body> {
    let json = response
        .headers()
        .get(http::header::CONTENT_TYPE)
        .is_some_and(|v| v == "application/json");
    response.map(|body| {
        if body.is_empty() {
            lambda_http::Body::Empty
        } else if json {
            lambda_http::Body::Text(String::from_utf8_lossy(&body).into_owned())
        } else {
            lambda_http::Body::Binary(body.to_vec())
        }
    })
}

/// One CloudWatch embedded-metric-format log line for a request's metrics (`None` if it
/// counted nothing). Lambda's log stream turns it into metrics in `namespace`, with no
/// dimensions: nothing in it identifies a group or a device.
pub fn emf_line(namespace: &str, metrics: &[(Metric, u64)], timestamp_ms: u64) -> Option<String> {
    if metrics.is_empty() {
        return None;
    }
    let mut totals: Vec<(Metric, u64)> = Vec::new();
    for (metric, value) in metrics {
        match totals.iter_mut().find(|(m, _)| m == metric) {
            Some((_, total)) => *total += value,
            None => totals.push((*metric, *value)),
        }
    }
    let definitions: Vec<serde_json::Value> = totals
        .iter()
        .map(|(m, _)| {
            serde_json::json!({ "Name": m.name(), "Unit": if m.is_bytes() { "Bytes" } else { "Count" } })
        })
        .collect();
    let mut line = serde_json::json!({
        "_aws": {
            "Timestamp": timestamp_ms,
            "CloudWatchMetrics": [{
                "Namespace": namespace,
                "Dimensions": [[]],
                "Metrics": definitions,
            }],
        },
    });
    for (metric, total) in totals {
        line[metric.name()] = serde_json::json!(total);
    }
    Some(line.to_string())
}

/// The metric a check is counted under once more, by the client it named.
pub const CHECKS_BY_CLIENT: &str = "ChecksByClient";

/// The EMF line counting one check under the platform and version its client is counted as
/// (`Platform`, `Version`, from [`sync_store::releases::Releases::counted_as`]): what releases
/// the groups' devices run, and how many of each check, summed over every group with nothing
/// about any one.
pub fn emf_client_line(namespace: &str, client: &(String, String), timestamp_ms: u64) -> String {
    serde_json::json!({
        "_aws": {
            "Timestamp": timestamp_ms,
            "CloudWatchMetrics": [{
                "Namespace": namespace,
                "Dimensions": [["Platform", "Version"]],
                "Metrics": [{ "Name": CHECKS_BY_CLIENT, "Unit": "Count" }],
            }],
        },
        "Platform": client.0,
        "Version": client.1,
        CHECKS_BY_CLIENT: 1,
    })
    .to_string()
}

/// The daily report on the store's groups: counts and sizes over all of them, nothing about
/// any one group (`docs/design.md` §8.8).
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct GroupReport {
    pub groups: u64,
    /// Write tokens in every group: one for each device, and one for a recovery phrase.
    pub tokens: u64,
    /// Groups a device checked today or yesterday.
    pub active_day: u64,
    /// ... within the last 7 days.
    pub active_week: u64,
    /// ... within the last 30 days.
    pub active_month: u64,
    /// Groups holding at least half of what a group may.
    pub half_full: u64,
    /// Groups holding at least 90% of it: their devices' changes may soon be refused.
    pub full: u64,
    pub bytes: u64,
}

impl GroupReport {
    /// Counts one group: `bytes` stored, `tokens` write tokens, last checked on day `seen_day`
    /// (days since 1970) when it is day `today`, under a limit of `group_bytes`.
    pub fn add(&mut self, bytes: u64, tokens: u64, seen_day: u64, today: u64, group_bytes: u64) {
        let ago = today.saturating_sub(seen_day);
        self.groups += 1;
        self.tokens += tokens;
        self.active_day += u64::from(ago <= 1);
        self.active_week += u64::from(ago <= 7);
        self.active_month += u64::from(ago <= 30);
        self.half_full += u64::from(bytes.saturating_mul(2) >= group_bytes);
        self.full += u64::from(bytes.saturating_mul(10) >= group_bytes.saturating_mul(9));
        self.bytes = self.bytes.saturating_add(bytes);
    }

    pub fn metrics(&self) -> Vec<(Metric, u64)> {
        vec![
            (Metric::Report(Report::Groups), self.groups),
            (Metric::Report(Report::Tokens), self.tokens),
            (Metric::Report(Report::ActiveGroupsDay), self.active_day),
            (Metric::Report(Report::ActiveGroupsWeek), self.active_week),
            (Metric::Report(Report::ActiveGroupsMonth), self.active_month),
            (Metric::Report(Report::HalfFullGroups), self.half_full),
            (Metric::Report(Report::FullGroups), self.full),
            (Metric::Report(Report::StoredBytes), self.bytes),
        ]
    }

    /// The report's log lines: the report as JSON, then its metrics for CloudWatch when the
    /// function has a metrics namespace.
    pub fn log_lines(&self, namespace: Option<&str>, timestamp_ms: u64) -> Vec<String> {
        let report: serde_json::Map<String, serde_json::Value> = self
            .metrics()
            .into_iter()
            .map(|(metric, value)| (metric.name().to_string(), value.into()))
            .collect();
        let mut lines = vec![serde_json::json!({ "report": report }).to_string()];
        if let Some(line) = namespace.and_then(|n| emf_line(n, &self.metrics(), timestamp_ms)) {
            lines.push(line);
        }
        lines
    }
}

/// The cleanup function's work for one batch of stream records (Lambda's event JSON): purges
/// each removed group in turn. A record that fails stops the batch, and the answer reports it
/// as the batch's first failure (`batchItemFailures`), so the stream retries from that record
/// on and the records before it aren't purged again. The stream's event source mapping must
/// have `ReportBatchItemFailures` on (the infrastructure repository sets it).
pub async fn clean_up(
    storage: &AwsStorage,
    event: &serde_json::Value,
    now: u64,
) -> serde_json::Value {
    let empty = Vec::new();
    let records = event["Records"].as_array().unwrap_or(&empty);
    let mut purged = 0u64;
    for record in records {
        let Some(id) = removed_group(record) else {
            continue;
        };
        match storage
            .purge_group(&id, record_time(record).unwrap_or(now))
            .await
        {
            Ok(true) => purged += 1,
            Ok(false) => {}
            Err(err) => {
                eprintln!("sync-store cleanup: {err}");
                let sequence = record["dynamodb"]["SequenceNumber"].clone();
                return serde_json::json!({
                    "purged": purged,
                    "batchItemFailures": [{ "itemIdentifier": sequence }],
                });
            }
        }
    }
    serde_json::json!({ "purged": purged, "batchItemFailures": [] })
}

/// The cleanup function's answer to one invocation (Lambda's event JSON): a batch of stream
/// records goes to `clean_up`; anything else is the daily schedule, which hands the day's
/// `GroupReport` (against a limit of `group_bytes` a group) to `report`, then sweeps
/// (`AwsStorage::sweep`). A report or sweep that fails is an error, so Lambda counts it as one;
/// the sweep runs either way.
pub async fn cleanup(
    storage: &AwsStorage,
    event: &serde_json::Value,
    now: u64,
    group_bytes: u64,
    report: impl FnOnce(&GroupReport),
) -> Result<serde_json::Value> {
    if event.get("Records").is_some() {
        return Ok(clean_up(storage, event, now).await);
    }
    // The report counts what the sweep left, and comes whether or not the sweep failed.
    let purged = storage.sweep(now).await;
    let made = storage.group_report(now, group_bytes).await;
    if let Ok(made) = &made {
        report(made);
    }
    let purged = purged?;
    made?;
    Ok(serde_json::json!({ "purged": purged }))
}

/// What the daily report takes as a group's limit: the store function's
/// `SYNC_STORE_GROUP_BYTES` when set to a number, else the store's default. A value that isn't
/// a number doesn't stop the cleanup function, whose sweep matters more than the report.
pub fn report_group_bytes(var: impl Fn(&str) -> Option<String>) -> u64 {
    var("SYNC_STORE_GROUP_BYTES")
        .and_then(|v| v.trim().parse().ok())
        .filter(|bytes| *bytes > 0)
        .unwrap_or(Limits::default().group_bytes)
}

/// When a stream record's change was made (Unix seconds), if it says.
pub fn record_time(record: &serde_json::Value) -> Option<u64> {
    let seconds = record["dynamodb"]["ApproximateCreationDateTime"].as_f64()?;
    (seconds >= 0.0).then_some(seconds as u64)
}

/// The group in a DynamoDB stream record (Lambda's event JSON) whose `META` item was removed,
/// if that is what the record is.
pub fn removed_group(record: &serde_json::Value) -> Option<GroupId> {
    if record["eventName"] != "REMOVE" {
        return None;
    }
    let keys = &record["dynamodb"]["Keys"];
    if keys["sk"]["S"] != "META" {
        return None;
    }
    GroupId::parse(keys["pk"]["S"].as_str()?.strip_prefix("G#")?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const MIB: u64 = 1024 * 1024;

    #[test]
    fn a_report_counts_groups_by_when_they_were_checked_and_how_full_they_are() {
        let mut report = GroupReport::default();
        let today = 20_000;
        report.add(0, 1, today, today, 50 * MIB);
        report.add(25 * MIB, 2, today - 1, today, 50 * MIB);
        report.add(45 * MIB - 1, 1, today - 7, today, 50 * MIB);
        report.add(45 * MIB, 3, today - 30, today, 50 * MIB);
        report.add(50 * MIB, 1, today - 31, today, 50 * MIB);
        // A device whose day is ahead of the report's still counts as active today.
        report.add(1, 1, today + 1, today, 50 * MIB);
        assert_eq!(
            report,
            GroupReport {
                groups: 6,
                tokens: 9,
                active_day: 3,
                active_week: 4,
                active_month: 5,
                half_full: 4,
                full: 2,
                bytes: 165 * MIB,
            }
        );
        // A huge group doesn't overflow the total.
        report.add(u64::MAX, 0, today, today, 50 * MIB);
        assert_eq!(report.bytes, u64::MAX);
    }

    #[test]
    fn the_report_takes_the_stores_group_limit_and_never_fails_on_it() {
        let default = Limits::default().group_bytes;
        let env = |value: Option<&'static str>| {
            move |name: &str| {
                assert_eq!(name, "SYNC_STORE_GROUP_BYTES");
                value.map(String::from)
            }
        };
        assert_eq!(report_group_bytes(env(None)), default);
        assert_eq!(report_group_bytes(env(Some(" 1048576 "))), MIB);
        for bad in ["", "lots", "-1", "0"] {
            assert_eq!(report_group_bytes(env(Some(bad))), default, "{bad:?}");
        }
    }

    #[test]
    fn a_report_logs_as_json_and_as_metrics_with_a_namespace() {
        let mut report = GroupReport::default();
        report.add(10, 2, 5, 5, 100);
        let lines = report.log_lines(None, 1_700_000_000_000);
        assert_eq!(lines.len(), 1);
        let json: serde_json::Value = serde_json::from_str(&lines[0]).unwrap();
        assert_eq!(
            json,
            json!({ "report": {
                "Groups": 1, "Tokens": 2, "ActiveGroupsDay": 1, "ActiveGroupsWeek": 1,
                "ActiveGroupsMonth": 1, "HalfFullGroups": 0, "FullGroups": 0,
                "StoredBytes": 10,
            }})
        );
        let lines = report.log_lines(Some("LittleBrowser/SyncStore/dev"), 1_700_000_000_000);
        assert_eq!(lines.len(), 2);
        let emf: serde_json::Value = serde_json::from_str(&lines[1]).unwrap();
        assert_eq!(emf["Groups"], 1);
        assert_eq!(emf["StoredBytes"], 10);
        let spec = &emf["_aws"]["CloudWatchMetrics"][0];
        assert_eq!(spec["Namespace"], "LittleBrowser/SyncStore/dev");
        assert_eq!(spec["Metrics"].as_array().unwrap().len(), 8);
        assert_eq!(
            spec["Metrics"][7],
            json!({ "Name": "StoredBytes", "Unit": "Bytes" })
        );
    }

    #[test]
    fn sort_keys_sort_by_cursor() {
        assert_eq!(file_sk(42), "F#00000000000000000042");
        assert!(file_sk(9) < file_sk(10));
        assert!(file_sk(10) < file_sk(u64::MAX));
        assert_eq!(file_sk(u64::MAX).len(), 2 + 20);
    }

    #[test]
    fn emf_lines() {
        assert_eq!(emf_line("NS", &[], 1), None);
        let line = emf_line(
            "LittleBrowser/SyncStore/dev",
            &[
                (Metric::Uploads, 1),
                (Metric::UploadBytes, 10),
                (Metric::UploadBytes, 5),
            ],
            1_700_000_000_000,
        )
        .unwrap();
        let value: serde_json::Value = serde_json::from_str(&line).unwrap();
        assert_eq!(value["Uploads"], 1);
        assert_eq!(value["UploadBytes"], 15);
        let spec = &value["_aws"]["CloudWatchMetrics"][0];
        assert_eq!(spec["Namespace"], "LittleBrowser/SyncStore/dev");
        assert_eq!(spec["Dimensions"], json!([[]]));
        assert_eq!(
            spec["Metrics"],
            json!([{ "Name": "Uploads", "Unit": "Count" }, { "Name": "UploadBytes", "Unit": "Bytes" }])
        );
        assert_eq!(value["_aws"]["Timestamp"], 1_700_000_000_000u64);
        let client = ("macos".to_string(), "159.0.8154.112-1".to_string());
        let line = emf_client_line("LittleBrowser/SyncStore/dev", &client, 1_700_000_000_000);
        let value: serde_json::Value = serde_json::from_str(&line).unwrap();
        assert_eq!(value["ChecksByClient"], 1);
        assert_eq!(value["Platform"], "macos");
        assert_eq!(value["Version"], "159.0.8154.112-1");
        let spec = &value["_aws"]["CloudWatchMetrics"][0];
        assert_eq!(spec["Namespace"], "LittleBrowser/SyncStore/dev");
        assert_eq!(spec["Dimensions"], json!([["Platform", "Version"]]));
        assert_eq!(
            spec["Metrics"],
            json!([{ "Name": "ChecksByClient", "Unit": "Count" }])
        );
        assert_eq!(value["_aws"]["Timestamp"], 1_700_000_000_000u64);
    }

    /// A function URL event as CloudFront's signed request arrives (trimmed).
    fn function_url_event(
        method: &str,
        path: &str,
        query: &str,
        body: &str,
        base64: bool,
    ) -> String {
        json!({
            "version": "2.0",
            "routeKey": "$default",
            "rawPath": path,
            "rawQueryString": query,
            "headers": { "x-sync-token": "t", "host": "abc.lambda-url.eu-west-1.on.aws" },
            "requestContext": {
                "accountId": "anonymous",
                "apiId": "abc",
                "domainName": "abc.lambda-url.eu-west-1.on.aws",
                "domainPrefix": "abc",
                "http": { "method": method, "path": path, "protocol": "HTTP/1.1", "sourceIp": "192.0.2.1", "userAgent": "test" },
                "requestId": "id",
                "routeKey": "$default",
                "stage": "$default",
                "time": "01/Jan/2026:00:00:00 +0000",
                "timeEpoch": 1767225600000u64
            },
            "body": body,
            "isBase64Encoded": base64
        })
        .to_string()
    }

    #[test]
    fn lambda_requests() {
        let event = function_url_event("GET", "/v1/groups/abc/files", "after=7&limit=2", "", false);
        let request = from_lambda(lambda_http::request::from_str(&event).unwrap());
        assert_eq!(request.method(), http::Method::GET);
        assert_eq!(request.uri().path(), "/v1/groups/abc/files");
        assert_eq!(request.uri().query(), Some("after=7&limit=2"));
        assert_eq!(request.headers()["x-sync-token"], "t");
        assert!(request.body().is_empty());

        // "body" is base64 of three bytes 0, 1, 255.
        let event = function_url_event("PUT", "/v1/groups/abc/files/f", "", "AAH/", true);
        let request = from_lambda(lambda_http::request::from_str(&event).unwrap());
        assert_eq!(request.body().as_ref(), [0, 1, 255]);

        let event = function_url_event("POST", "/v1/groups", "", "{\"a\":1}", false);
        let request = from_lambda(lambda_http::request::from_str(&event).unwrap());
        assert_eq!(request.body().as_ref(), b"{\"a\":1}");
    }

    #[test]
    fn lambda_requests_carry_the_viewers_address() {
        // The function URL's source is CloudFront's: never taken for the client.
        let event = function_url_event("PUT", "/v1/pairing/x", "", "", false);
        let request = from_lambda(lambda_http::request::from_str(&event).unwrap());
        assert_eq!(request.extensions().get::<ClientAddress>(), None);

        let mut event: serde_json::Value = serde_json::from_str(&event).unwrap();
        event["headers"]["cloudfront-viewer-address"] = json!("198.51.100.10:46532");
        let request = from_lambda(lambda_http::request::from_str(&event.to_string()).unwrap());
        assert_eq!(
            request.extensions().get::<ClientAddress>(),
            Some(&ClientAddress("198.51.100.10".parse().unwrap()))
        );
    }

    #[test]
    fn viewer_addresses() {
        let address = |value: &str| {
            let mut headers = http::HeaderMap::new();
            headers.insert(
                "cloudfront-viewer-address",
                http::HeaderValue::from_str(value).unwrap(),
            );
            viewer_address(&headers).map(|a| a.to_string())
        };
        let some = |text: &str| Some(text.to_string());
        assert_eq!(address("198.51.100.10:46532"), some("198.51.100.10"));
        // IPv6 comes without brackets: the port is what follows the last colon, even where
        // the address would parse with it.
        assert_eq!(
            address("2001:0db8:85a3:0000:0000:8a2e:0370:7334:46532"),
            some("2001:db8:85a3::8a2e:370:7334")
        );
        assert_eq!(address("2001:db8::5:6:7:8:443"), some("2001:db8::5:6:7:8"));
        assert_eq!(address("[2001:db8::1]:443"), some("2001:db8::1"));
        // A value the viewer sent itself comes first; CloudFront's is the last.
        assert_eq!(
            address("192.0.2.66:1, 198.51.100.10:46532"),
            some("198.51.100.10")
        );
        assert_eq!(address("198.51.100.10"), None);
        assert_eq!(address("nonsense:80"), None);
        assert_eq!(address(""), None);
        assert_eq!(viewer_address(&http::HeaderMap::new()), None);
    }

    #[test]
    fn lambda_responses() {
        let json_response = http::Response::builder()
            .header("content-type", "application/json")
            .body(Bytes::from_static(b"{}"))
            .unwrap();
        assert!(matches!(to_lambda(json_response).body(), lambda_http::Body::Text(t) if t == "{}"));
        let binary = http::Response::builder()
            .header("content-type", "application/octet-stream")
            .body(Bytes::from_static(&[0, 255]))
            .unwrap();
        assert!(matches!(to_lambda(binary).body(), lambda_http::Body::Binary(b) if b == &[0, 255]));
        let empty = http::Response::builder()
            .status(204)
            .body(Bytes::new())
            .unwrap();
        let empty = to_lambda(empty);
        assert_eq!(empty.status(), 204);
        assert!(matches!(empty.body(), lambda_http::Body::Empty));
    }

    #[test]
    fn stream_records() {
        let id = GroupId::random();
        let record = |name: &str, pk: String, sk: &str| json!({ "eventName": name, "dynamodb": { "Keys": { "pk": { "S": pk }, "sk": { "S": sk } } } });
        assert_eq!(
            removed_group(&record("REMOVE", format!("G#{id}"), "META")),
            Some(id)
        );
        assert_eq!(
            removed_group(&record("MODIFY", format!("G#{id}"), "META")),
            None
        );
        assert_eq!(
            removed_group(&record("REMOVE", format!("G#{id}"), "F#1")),
            None
        );
        assert_eq!(
            removed_group(&record("REMOVE", format!("P#{id}"), "META")),
            None
        );
        assert_eq!(
            removed_group(&record("REMOVE", "G#short".into(), "META")),
            None
        );
        assert_eq!(removed_group(&json!({})), None);
        let at = |time: serde_json::Value| {
            record_time(&json!({ "dynamodb": { "ApproximateCreationDateTime": time } }))
        };
        assert_eq!(at(json!(1_800_000_000.0)), Some(1_800_000_000));
        assert_eq!(at(json!(1_800_000_000)), Some(1_800_000_000));
        assert_eq!(at(json!(-1.0)), None);
        assert_eq!(at(json!("soon")), None);
    }
}
