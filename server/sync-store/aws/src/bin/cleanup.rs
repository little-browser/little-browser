// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! The cleanup function. On the table's stream (filtered to removed `META` items) it deletes
//! the rest of each removed group, its file items and its objects (`clean_up`); a record that
//! fails is reported back as the batch's first failure, so the stream retries from it and the
//! others aren't blocked behind a whole failed batch. Once a day, on a schedule, it purges
//! whatever gone groups the stream left (`AwsStorage::sweep`). Deleting twice is harmless.
//!
//! Each daily run also logs a report on all groups (`GroupReport`): a JSON line, and with
//! `METRICS_NAMESPACE` set, the same counts as CloudWatch metrics.
//!
//! Environment: `TABLE`, `BUCKET`; `METRICS_NAMESPACE` for the report's metrics, and
//! `SYNC_STORE_GROUP_BYTES` when the store function sets it, so "full" means the same.

use lambda_runtime::{Error, LambdaEvent, service_fn};
use serde_json::Value;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};
use sync_store_aws::{AwsStorage, cleanup, from_env, report_group_bytes};

#[tokio::main]
async fn main() -> Result<(), Error> {
    let config = aws_config::load_from_env().await;
    let storage: Arc<AwsStorage> = Arc::new(from_env(&config, 0)?);
    let group_bytes = report_group_bytes(|name| std::env::var(name).ok());
    let namespace = std::env::var("METRICS_NAMESPACE").ok();
    lambda_runtime::run(service_fn(move |event: LambdaEvent<Value>| {
        let storage = storage.clone();
        let namespace = namespace.clone();
        async move {
            let now = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or(0);
            cleanup(&storage, &event.payload, now, group_bytes, |report| {
                for line in report.log_lines(namespace.as_deref(), now.saturating_mul(1000)) {
                    println!("{line}");
                }
            })
            .await
            .map_err(Error::from)
        }
    }))
    .await
}
