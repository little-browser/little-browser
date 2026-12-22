// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! The sync store's Lambda function, behind a function URL that only CloudFront can call.
//!
//! Environment: `TABLE`, `BUCKET`, `SECRET_PARAMETER` (the SSM SecureString with the store's
//! secret, 64 hex digits), `METRICS_NAMESPACE`, `RELEASES_URL` (the published `releases.json`,
//! read at the start and every 5 minutes; without it, or until it is read, no version counts as a
//! release), and any `SYNC_STORE_*` limit. It logs only errors and the metrics lines (a check's
//! second one counts it by the client's platform and release), never a request's address, path
//! or ids.

use lambda_http::{Body, Error, Request, Response, service_fn};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};
use sync_store::limits::Limits;
use sync_store::service::{Service, SystemClock};
use sync_store::signed::Secret;
use sync_store_aws::published::{self, Published};
use sync_store_aws::{AwsStorage, emf_client_line, emf_line, from_env};

/// Lambda's response limit is 6 MB after base64: larger files are fetched from S3 directly.
const INLINE_DOWNLOAD: u64 = 4 * 1024 * 1024;

fn var(name: &str) -> Result<String, Error> {
    std::env::var(name).map_err(|_| format!("{name} isn't set").into())
}

/// The secret from SSM; or, to run the function locally, from `SECRET` itself.
async fn secret(config: &aws_config::SdkConfig) -> Result<Secret, Error> {
    if let Ok(hex) = std::env::var("SECRET") {
        return Ok(Secret::from_hex(&hex).ok_or("SECRET: not 64 hex digits")?);
    }
    let parameter = aws_sdk_ssm::Client::new(config)
        .get_parameter()
        .name(var("SECRET_PARAMETER")?)
        .with_decryption(true)
        .send()
        .await
        .map_err(|e| {
            format!(
                "secret parameter: {}",
                aws_sdk_ssm::error::ProvideErrorMetadata::code(&e).unwrap_or("unreachable")
            )
        })?;
    Ok(parameter
        .parameter()
        .and_then(|p| p.value())
        .and_then(Secret::from_hex)
        .ok_or("secret parameter: not 64 hex digits")?)
}

#[tokio::main]
async fn main() -> Result<(), Error> {
    // Read beside the rest, so a cold start doesn't wait for one after the other.
    let releases_url = std::env::var("RELEASES_URL").ok();
    let published = Arc::new(Published::new(releases_url, published::EVERY));
    let loading = async {
        let config = aws_config::load_from_env().await;
        let secret = secret(&config).await;
        (config, secret)
    };
    let ((config, secret), ()) = tokio::join!(loading, published.refresh());
    let secret = secret?;
    let limits = Limits::from_env(|name| std::env::var(name).ok())?;
    let storage: AwsStorage = from_env(&config, INLINE_DOWNLOAD)?;
    let namespace = var("METRICS_NAMESPACE")?;
    let service = Arc::new(Service::new(storage, limits, secret, Arc::new(SystemClock)));

    lambda_http::run(service_fn(move |request: Request| {
        let service = service.clone();
        let namespace = namespace.clone();
        let published = published.clone();
        async move {
            let handled = published
                .beside(service.handle(sync_store_aws::from_lambda(request)))
                .await;
            let now_ms = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_millis() as u64)
                .unwrap_or(0);
            if let Some(line) = emf_line(&namespace, &handled.metrics, now_ms) {
                println!("{line}");
            }
            if let Some(client) = &handled.checked_by {
                let counted = published.counted_as(client);
                println!("{}", emf_client_line(&namespace, &counted, now_ms));
            }
            Ok::<Response<Body>, Error>(sync_store_aws::to_lambda(handled.response))
        }
    }))
    .await
}
