# Sync store

Little Browser's sync store (`docs/design.md` §8.8): it keeps each sync group's
end-to-end-encrypted files and pairing slots, and can read none of them. Not part of the browser
build, so not limited to the crates Chromium vendors.

| Crate | What |
|---|---|
| `store/` (`sync-store`) | The protocol (`service.rs`) over the `Storage` trait (`storage.rs`); storage in a folder (`fs.rs`); the standalone server (`server.rs`, `main.rs`); the storage conformance checks (`conformance.rs`) |
| `aws/` (`sync-store-aws`) | Storage on DynamoDB and S3 (`lib.rs`, with the table layout), and Little Browser's two Lambda functions: `store` behind CloudFront, `cleanup` on the table's stream |

How Little Browser runs it on AWS (CloudFront, WAF, budgets and the breaker) lives in the
infrastructure repository; CI deploys the code (`scripts/deploy.sh`, `.gitlab-ci.yml`). The store
function counts the pairing slots each address makes in the table, since its instances share
nothing else: it reads the address from `CloudFront-Viewer-Address`, which the distribution's
origin request policy must forward (with `X-Sync-Client`, which the store counts checks by), and
counts under a keyed hash of the address and the 5-minute window (`A#…` items, which expire with
the window). The cleanup function answers which stream record failed (`batchItemFailures`), so its event source
mapping needs `ReportBatchItemFailures`. A daily schedule invokes it too: any event that isn't a
batch of stream records makes it sweep, purging every gone group the stream left (one whose
record ran out of retries, or was older than the stream's day). The sweep scans the table's keys
and lists the bucket's `g/` prefixes, so its role needs `dynamodb:Scan` besides what purging
needs; a sweep that can't purge every group ends in an error, which Lambda counts. Each daily run
then logs a report over the groups the sweep left (`GroupReport`: groups, their write tokens
(devices and recovery phrases), groups used today or yesterday, in the last 7 days and in the last
30, groups holding half and 90% of the limit, and bytes stored) as a JSON line, and as CloudWatch
metrics in `METRICS_NAMESPACE` when the function has it, even when the sweep failed. Each figure
is a count at that moment, so a dashboard reads them with the Maximum statistic over a day. Give
the function the store function's `SYNC_STORE_GROUP_BYTES` too, if that sets one.

The store function logs what each request counted (`service::Metric`: checks, lists, uploads and
downloads with their bytes, deletions, groups made and gone, pairing slots, failed proofs of work,
storage errors, refusals by limit) as one CloudWatch embedded-metric line in `METRICS_NAMESPACE`,
with no dimensions, and each check once more as `ChecksByClient` with the dimensions `Platform`
and `Version` from its `X-Sync-Client` header: the release it names when Little Browser published
it for that platform, as the `releases.json` at `RELEASES_URL` lists them (read when the function
starts and every 5 minutes after); `dev` for a known platform's build that names a Chromium version
alone; `other` for any other version (and for both when the platform is unknown or the header
isn't plain); `legacy` for both when there is no header, from a release before it. Each is a
count, so a dashboard sums them; `ChecksByClient` by version shows which releases devices still
run. Each platform and version pair is a metric of its own in CloudWatch, which is why only
published releases count as themselves: whatever clients send, there are no more of them than
releases.

## Checks

```bash
cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test
```

`cargo test` runs the protocol's tests, the folder storage against the conformance checks, a
whole sync and pairing round over HTTP against a standalone server it starts
(`store/tests/live.rs`), and Little Browser's own client (`lb_core::sync::store` in
`core/lb-core`) against the service: each request (`store/tests/lb_core_client.rs`), and two
devices pairing, syncing and parting with real encryption (`store/tests/lb_core_driver.rs`). The AWS storage's tests (`aws/tests/local_aws.rs`) need DynamoDB Local
and an S3-compatible server, as CI provides:

```bash
docker run -d --rm -p 8000:8000 amazon/dynamodb-local:3.3.0
docker run -d --rm -p 9000:9000 -e RUSTFS_ACCESS_KEY=minioadmin -e RUSTFS_SECRET_KEY=minioadmin rustfs/rustfs:1.0.6
SYNC_STORE_TEST_DYNAMODB=http://localhost:8000 SYNC_STORE_TEST_S3=http://localhost:9000 cargo test
```

The same HTTP round against a running store: `SYNC_STORE_URL=https://… cargo test --release
--test live` (CI runs it against the dev store after each deploy).

The Lambda build: `cargo lambda build --release --arm64 -p sync-store-aws --output-format zip`
([cargo-lambda](https://www.cargo-lambda.info)), giving `target/lambda/{store,cleanup}/bootstrap.zip`.

## Running your own

```bash
cargo build --release -p sync-store
target/release/sync-store --data /var/lib/sync-store --listen 127.0.0.1:8080
```

Plain HTTP: put it behind a reverse proxy that terminates HTTPS. Little Browser's settings have no
other store's address: a browser started with `--lb-sync-store=https://…` syncs through it. It keeps
everything in the `--data` folder, including its secret (`secret`, made on the first start; or set
`SYNC_STORE_SECRET` to 64 hex digits). Limits come from `SYNC_STORE_GROUP_BYTES`,
`SYNC_STORE_INLINE_UPLOAD_BYTES`, `SYNC_STORE_UPLOADS_PER_HOUR`,
`SYNC_STORE_DOWNLOAD_BYTES_PER_DAY`, `SYNC_STORE_RETENTION_DAYS`, `SYNC_STORE_GROUP_POW_BITS`,
`SYNC_STORE_PAIRING_POW_BITS` and `SYNC_STORE_PAIRING_SLOTS_PER_ADDRESS` (defaults in
`store/src/limits.rs`). One process per folder. It logs nothing about requests. A group folder
without its `meta.json` is what a deletion left, and goes at the next start; one whose `meta.json`
is damaged is left as it is and logged, and one that can't be read stops the start, so a disk
problem never deletes a group.

Pairing slots are shared by every group on a store, so it lets each client address make at most
30 of them in 5 minutes (`SYNC_STORE_PAIRING_SLOTS_PER_ADDRESS`; 0 turns it off), counted in
memory and never written down; an IPv6 address counts by its /64. Addresses of the machine itself
and of private networks aren't counted: behind a proxy, the store sees only the proxy's. If the
proxy names each request's client in a header that clients can't set themselves (nginx:
`proxy_set_header X-Real-IP $remote_addr;`), set `SYNC_STORE_ADDRESS_HEADER` to that header
(`X-Real-IP`) and the store counts by it; it reads the header's last address. Without that, limit
`PUT /v1/pairing/…` per address at the proxy. Any other rate limit per address is the proxy's
job.

## Protocol

JSON over HTTPS under `/v1/`. Binary values are unpadded base64url: a group id is 16 bytes, a
token 32, a pairing slot id 32, an upload id 16. File names are 1 to 64 characters of
`A–Z a–z 0–9 - _`, random per file. Every response has `Cache-Control: no-store`.

**Headers.** `X-Sync-Token`: the device's write token, on every `/v1/groups/{group}/…` call. Each
device of a group has a token of its own (and the recovery key one too), up to 16; the store keeps
only their SHA-256. `X-Sync-Client`: the client's platform and release, `macos/159.0.8154.112-1`, on
every request to the store from Little Browser; optional. Little Browser's store counts each check
under it (`ChecksByClient`, above); the standalone one ignores it. `x-amz-content-sha256`: the
body's SHA-256 in hex, on every request with a body (Little Browser's store needs it; every store
checks it when present). Not `Authorization`: CloudFront signs requests to Little Browser's store
with it. Answers have a `Date`, as HTTP servers send: devices go by it for how old something is when
their own clock runs ahead.

**Proof of work.** `GET /v1/challenge?for=group|pairing` answers
`{"challenge", "difficulty", "expires"}`. Solve it by finding a `nonce` (unsigned 64-bit) for which
SHA-256(challenge bytes ‖ nonce as 8 bytes big-endian) starts with `difficulty` zero bits
(`signed::solve` is the reference). Each solution works once, until `expires` (Unix seconds).

| Request | Body | Answer |
|---|---|---|
| `POST /v1/groups` | `{"group", "token", "challenge", "nonce", "tokens"}`; `tokens`, optional: the hashes of tokens to let in with it (a group made again after the store lost it), 16 tokens in all with the caller's at most (409 `too_many_tokens`) | 201 `{"incarnation"}`: 16 random bytes, new each time a group is made |
| `GET /v1/groups/{g}/head` | | 200 `{"cursor", "bytes", "max_bytes", "incarnation"}`: `cursor` is the newest file's, 0 for none; `incarnation` the group's (none for a group made before the store kept one): another one than a device read means the group was made again, so the device reads it from the start |
| `GET /v1/groups/{g}/files?after={cursor}&limit={n}&bodies=1` | | 200 `{"files": [{"name", "cursor", "size", "body"}], "more"}` in cursor order; with `bodies=1`, `body` (base64url) is the file itself for the first files of up to 64 KB each, up to 1 MB in all, counted as downloads (none once the group is past its daily downloads) |
| `PUT /v1/groups/{g}/files/{name}` | the file, up to 4 MB | 201 `{"cursor"}`; the same upload again (same size) 200 `{"cursor"}`; another file of the name, 409 `file_exists` with the listed file's `cursor` |
| `POST /v1/groups/{g}/files/{name}/upload` | `{"size"}` | 200 `{"upload", "url", "headers", "expires"}`: `PUT` the file to `url` (absolute, or relative to the store's address) with exactly `headers`. A name already listed: 409 `file_exists` with its `cursor` |
| `POST /v1/groups/{g}/files/{name}/commit` | `{"upload"}` | 201 `{"cursor"}`; again, 200 `{"cursor"}`; another upload for a name already listed, 409 `file_exists` with its `cursor`. An address works for one commit: a body sent to it again isn't committed |
| `GET /v1/groups/{g}/files/{name}` | | 200 the file, or 307 to `Location`: fetch it there **without** the token |
| `DELETE /v1/groups/{g}/files/{name}` | | 204, also when there was no such file |
| `POST /v1/groups/{g}/tokens` | `{"token"}`: another device's | 201 `{}`, the store keeping which token let it in and when; one the group has, 200 `{}` |
| `DELETE /v1/groups/{g}/tokens/{hash}` | | 204, also when the group has no such token: `hash` is the token's SHA-256 (base64url). The group's last token going deletes the group |
| `POST /v1/groups/{g}/tokens/keep` | `{"tokens": [hash, …]}`, at most 64 | 200 `{"removed", "again_after"}`: every token goes but the caller's, those named and those a token that stays let in less than a day ago, so a token that goes takes the ones it let in with it. `again_after`, when a token stayed only for being new: in how many seconds keeping the same tokens would take more off. 503 `busy` when tokens kept changing meanwhile |
| `DELETE /v1/groups/{g}` | | 204 |
| `PUT /v1/pairing/{slot}` | the message, up to 4 KB | 201 created (needs `X-Sync-Challenge` and `X-Sync-Nonce` with a solved pairing challenge; 409 `slot_taken` if the slot exists), 204 replaced (without them) |
| `GET /v1/pairing/{slot}` | | 200 the message |
| `DELETE /v1/pairing/{slot}` | | 204 |

A pairing slot can be read and written for 10 minutes after it was created; replacing its message
doesn't make it last longer. A client address can create 30 slots in 5 minutes; more are refused
with 429 `rate_limited` and `Retry-After`. A group is deleted a
year after a device last connected (30 days on the dev store).

**Errors** are `{"error": "<code>"}`; `file_exists` also carries the listed file's `"cursor"`:
file names are random, so it is an earlier send of the same file whose answer was lost.

| Status | Codes |
|---|---|
| 400 | `bad_request`, `bad_group`, `bad_token`, `bad_file`, `bad_slot`, `bad_upload`, `body_hash`, `wrong_size` |
| 401 | `token_required` |
| 403 | `wrong_token` (this device was removed: its token isn't the group's any more), `challenge_invalid`, `challenge_expired`, `challenge_unsolved`, `challenge_required`, `bad_upload_address` |
| 404 | `no_group` (gone: a device that used it in the last year makes it again, with the tokens of the group's devices, and uploads a snapshot; one that was away longer stops syncing), `no_file`, `no_upload`, `no_slot`, `not_found` |
| 405 | `method_not_allowed` |
| 408 | `timeout`: the request's body took too long to arrive (the standalone store) |
| 409 | `group_exists`, `file_exists`, `challenge_spent`, `too_many_tokens`, `slot_taken` (another pairing has these digits) |
| 413 | `too_large` |
| 429 | `too_many_uploads`, `download_limit`, `rate_limited`, with `Retry-After` when the store knows it; `rate_limited` is a limit per address: on creating pairing slots from the store or its firewall, on other requests from a proxy or firewall in front of the store |
| 503 | `storage_unavailable`, `busy` |
| 507 | `group_full`: the upload doesn't fit in the group's `max_bytes` |

Any other answer, a 403, 429 or 5xx without an `error` (a firewall in front of the store, such as
Little Browser's, may answer a plain 403 when an address sends too many requests), or no answer: the
store can't be reached right now. Keep the data and check again after 15 seconds, then a minute,
then 5 minutes, then every 30 minutes.
