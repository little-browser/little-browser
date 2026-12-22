# server/sync-store/ — the sync store (Rust)

Little Browser's sync store: `README.md` has the layout, the checks and the protocol reference;
`docs/design.md` §8.8 says what it is for and what it may see.

```bash
cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test   # what CI runs
```

CI also runs `aws/tests/local_aws.rs` against DynamoDB Local and an S3-compatible server; run
them locally as `README.md` shows before changing `aws/`.

- **Decisions in `service.rs`.** Every protocol decision (auth, limits, retries) is in the service,
  over `Storage`. A storage only makes each operation atomic. A new storage behaviour goes into the
  trait's docs and into `conformance.rs`, which both storages run.
- **Nothing identifying in logs or metrics.** Never log or count by an IP address, group id, slot
  id, token, file name, path or user agent. `StorageError` messages carry an error code only, and
  ids print as `GroupId(…)`. Metrics have no dimensions but `ChecksByClient`'s, the platform and
  release a check's `X-Sync-Client` names, which say nothing of who sent it.
- **Protocol changes** update `README.md`'s reference, `store/tests/live.rs`, and the browser's
  client (`core/lb-core/src/sync/store.rs`) with `store/tests/lb_core_client.rs`, and stay
  compatible with released browsers: add fields and endpoints, don't change existing ones.
- **serde_json** stays at a version lb-core can share (it pins Chromium's), since the client
  tests link lb-core into this workspace.
- **The privacy policy** (`site/privacy/`) describes what the store keeps and for how long;
  change it in the same commit as anything that changes that.
- New source files start with the MPL-2.0 header (`CONTRIBUTING.md`).
