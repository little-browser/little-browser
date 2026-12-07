// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! The cleanup function, on the table's stream (filtered to removed `META` items): deletes
//! the rest of each removed group, its file items and its objects (`clean_up`).
//!
//! Environment: `TABLE`, `BUCKET`. A record that fails is reported back as the batch's first
//! failure, so the stream retries from it and the others aren't blocked behind a whole
//! failed batch; deleting twice is harmless.

use lambda_runtime::{Error, LambdaEvent, service_fn};
use serde_json::Value;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};
use sync_store_aws::{AwsStorage, clean_up, from_env};

#[tokio::main]
async fn main() -> Result<(), Error> {
    let config = aws_config::load_from_env().await;
    let storage: Arc<AwsStorage> = Arc::new(from_env(&config, 0)?);
    lambda_runtime::run(service_fn(move |event: LambdaEvent<Value>| {
        let storage = storage.clone();
        async move {
            let now = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or(0);
            Ok::<Value, Error>(clean_up(&storage, &event.payload, now).await)
        }
    }))
    .await
}
