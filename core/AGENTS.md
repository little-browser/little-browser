# core/ — lb-core (Rust)

The shared library for every platform: data model, sync, the readers for importing from other
browsers, and the element-hiding and tracking-parameter rules. Background: `docs/design.md` §4.4,
§5, §7.6 and §8.

```bash
cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test   # what CI runs
cargo test -p lb-core model::tests::<name>                                     # one test
scripts/coverage.sh       # CI gate: line coverage of at least 95% (LB_MIN_LINE_COVERAGE)
```

`coverage.sh` needs rustup's `llvm-tools` component, or `LB_LLVM_BIN` set to a directory with
`llvm-cov` and `llvm-profdata` of rustc's LLVM version (the Chromium tree's
`third_party/llvm-build/Release+Asserts/bin` works).

- **Tests.** They sit in a `#[cfg(test)] mod tests` block at the end of each module. Every
  behaviour change comes with a test, including edge cases (empty lists, unknown ids,
  ordering). No `#[should_panic]`: Chromium's official builds abort at once on a panic, so
  such a test fails in `lb_core_unittests`; test a function that returns the error instead
  (`check_lb_tests.py` checks it).
- **Model.** `model.rs` mirrors `docs/ux.md` §5 and §6: profiles, browser-wide spaces,
  pinned and today tabs. Change the spec and the model together.
- **Rules.** `spaces.rs`, `tabs.rs`, `pinned_groups.rs`, `archive.rs`, `load_progress.rs`,
  `command_bar.rs`, `adblock.rs`, `search_choice.rs`, `password_manager.rs` and `browser_lock.rs`
  hold the rules every shell needs (docs/ux.md §4–§6, §12, §16; docs/design.md §5, §7.14), as plain
  functions over plain data: ids, flags, hues, text, URL specs. A shell keeps its saved form and its
  own types around them (the Chromium builds' are in `chromium/lb`, through `core_bridge/rules.rs`
  and `core_bridge/tabs.rs`). A rule that only one shell has stays in that shell.
- **Sync.** `sync/` has the rules of `docs/design.md` §8:
  - Records (§8.3): clock stamps (`clock.rs`), records and their merge (`records.rs`), reading
    parents and order from them (`tree.rs`), position keys (`position.rs`) and ids (`ids.rs`).
  - Mirrors, a platform's own models into records and back (§8.3): an ordered tree against its base
    (`mirror.rs`); a space's tabs and tab groups (`tabs.rs`), and the kinds they had in groups with
    a device of an older version (`pinned.rs`, whose tab format every shell uses, and `today.rs`);
    profiles, how they meet the group's and are deleted (`profiles.rs`), and spaces (`spaces.rs`);
    the kinds kept by key (`keyed.rs`), with settings (`settings.rs`) and history (`history.rs`);
    what a joining device does with its own data (`own_copy.rs`); and a page sent to another device
    (`sent.rs`).
  - Encryption (§8.5): the platform's primitives as the `Crypto` trait with the known-answer vectors
    every implementation runs (`crypto.rs`), keys and the epoch's key file (`keys.rs`), which keys
    the group goes by (`keyring.rs`), and the encrypted file (`file.rs`).
  - One device's side of a route (§8.4, §8.7): `engine.rs`, with change files, read markers,
    snapshots, device records, leaving, removing, new epochs, mirrors' bases and the state the shell
    saves; when it checks again (`schedule.rs`); and what the status card says (`status.rs`).
  - The sync store (§8.8): its client (`store.rs`), which builds requests and reads answers for the
    shell to send, and a whole check, request by request (`driver.rs`).
    `server/sync-store/store/tests/lb_core_client.rs` and `lb_core_driver.rs` run both against the
    store itself; their tests here run against an in-memory one (`fake_store.rs`, tests only).
  - Pairing by an 8-digit code over CPace (§8.6): the group device's side (`typed.rs`, the
    platform's CPace through `Crypto::pake`), the new device's (`join.rs`), and the slot's two
    messages, the hello and the welcome, with letting the new device in (`pairing.rs`, `LettingIn`).
  - The recovery phrase (§8.7: `recovery.rs`, on the BIP-39 English word list in
    `bip39_english.txt`, which the `lb_core` target lists as an input) and restoring a group from it
    (`restore.rs`); which phrase and devices the user knows of, and so which notices are due
    (`told.rs`).

  Unit tests use a stand-in `Crypto` that protects nothing, since the Chromium build compiles them
  without RustCrypto; the real primitives and the format's own vectors are in `tests/crypto.rs`. A
  change to the format, a key label or the padding changes those vectors: that breaks every existing
  group, so it needs a new format version instead. The core is sans-IO: the shell passes in the time
  and carries out what the engine asks of the route (our sync store, the user's own storage).
  Merging is our own record merge, not a CRDT library; any change to it keeps the merge commutative,
  associative and idempotent, with a test for each merge order.
- **Import.** `import/` mirrors `docs/ux.md` §13: it parses other browsers' files from their text
  and their SQLite rows as plain structs, and decides what comes along and where it goes. It does
  no file or SQLite access, so tests use inline strings; never put real browser data in a test.
- **Element hiding.** `element_hiding.rs` parses the filter lists' CSS hiding rules and their
  exceptions and answers which selectors a page on a site gets: its site's rules and the generic
  rules with no class or id first up front, the other generic rules by the names the page uses.
  Only plain CSS: never accept a rule that needs script or could break out of its CSS rule.
- **Tracking parameters.** `tracking_params.rs` is the built-in list of parameters that only
  track and strips them from an address (`docs/design.md` §5). Add a parameter only if it never
  changes what a page shows: there is no per-site exception.
- **Dependencies.** Only `serde_json` and `flate2` (its `rust_backend`, for compressed sync
  files), pinned to the versions and features Chromium vendors, because the desktop build
  compiles the core with Chromium's crates. Any other crate (uniffi,
  adblock-rust, rusqlite, a CRDT library, iroh) needs a justification in `docs/design.md` before
  it goes into `Cargo.toml`, and for desktop it must be one Chromium vendors. Crypto comes from
  the platform through a trait (`docs/design.md` §8.5); RustCrypto crates are dev-dependencies for
  `tests/crypto.rs`, never normal dependencies, and no unit test in `src/` may use them.
- **Bindings.** Desktop and Android link lb-core through `chromium/lb/core_bridge` (`cxx` bridges:
  `lib.rs` for import, `rules.rs` and `tabs.rs` for the rules; built with Chromium's toolchain,
  which also runs these tests as `lb_core_unittests`), Android's Java through Chromium's JNI on
  top; iOS will use UniFFI (`docs/android-ui.md`). A new `.rs` file
  goes in the `lb_core` target's sources in `chromium/lb/BUILD.gn`. Keep the public API small and
  easy to bind: plain data types, no lifetimes in public signatures.
