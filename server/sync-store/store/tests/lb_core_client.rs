// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Little Browser's own client of the protocol (`lb_core::sync::store`) against this store's
//! service, in process: every request the browser builds, and how it reads each answer,
//! including the refusals it acts on. `live.rs` checks the protocol over HTTP; this checks
//! that the browser speaks it.

use bytes::Bytes;
use lb_core::sync::crypto::{Crypto, Key};
use lb_core::sync::store::{
    self, Challenge, Code, Download, Group, Purpose, Request, Response, StoreError,
};
use sha2::{Digest, Sha256};
use std::sync::Arc;
use sync_store::fs::FsStorage;
use sync_store::limits::Limits;
use sync_store::service::{Service, SystemClock};
use sync_store::signed::Secret;

/// Only what the store client uses: SHA-256 and random bytes.
struct TestCrypto;

impl Crypto for TestCrypto {
    fn random(&self, out: &mut [u8]) {
        getrandom::fill(out).unwrap();
    }
    fn sha256(&self, data: &[u8]) -> Key {
        Sha256::digest(data).into()
    }
    fn hkdf_sha256(&self, _: &[u8], _: &[u8], _: &[u8], _: &mut [u8]) {
        unreachable!("not used by the store client")
    }
    fn aead_seal(&self, _: &Key, _: &[u8; 12], _: &[u8], _: &[u8]) -> Vec<u8> {
        unreachable!("not used by the store client")
    }
    fn aead_open(&self, _: &Key, _: &[u8; 12], _: &[u8], _: &[u8]) -> Option<Vec<u8>> {
        unreachable!("not used by the store client")
    }
    fn x25519_public(&self, _: &Key) -> Key {
        unreachable!("not used by the store client")
    }
    fn x25519(&self, _: &Key, _: &Key) -> Option<Key> {
        unreachable!("not used by the store client")
    }
}

const C: &TestCrypto = &TestCrypto;

struct Store {
    service: Service<FsStorage>,
    _dir: tempfile::TempDir,
}

impl Store {
    async fn start(limits: Limits) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let storage = FsStorage::open(dir.path()).await.unwrap();
        let service = Service::new(
            storage,
            limits,
            Secret::new(&sync_store::ids::random()),
            Arc::new(SystemClock),
        );
        Self { service, _dir: dir }
    }

    /// Sends a request as the shell does: a relative path joins the store's address.
    async fn send(&self, request: Request) -> Response {
        assert!(
            !request.path.starts_with("http"),
            "this store gives relative addresses"
        );
        let mut builder = http::Request::builder()
            .method(request.method.as_str())
            .uri(format!("/{}", request.path));
        for (name, value) in &request.headers {
            builder = builder.header(name, value);
        }
        let handled = self
            .service
            .handle(builder.body(Bytes::from(request.body)).unwrap())
            .await;
        let response = handled.response;
        Response {
            status: response.status().as_u16(),
            headers: response
                .headers()
                .iter()
                .map(|(n, v)| (n.to_string(), v.to_str().unwrap().to_string()))
                .collect(),
            body: response.into_body().to_vec(),
        }
    }

    async fn solved(&self, purpose: Purpose) -> (Challenge, u64) {
        let challenge = store::read_challenge(&self.send(store::challenge(purpose)).await).unwrap();
        let nonce = store::solve(C, &challenge).unwrap();
        (challenge, nonce)
    }
}

fn easy_limits() -> Limits {
    Limits {
        group_pow_bits: 8,
        pairing_pow_bits: 4,
        ..Limits::default()
    }
}

fn new_group() -> Group {
    let mut token = [0; 32];
    C.random(&mut token);
    Group {
        id: store::new_group_id(C),
        token,
    }
}

async fn created(store: &Store) -> Group {
    let group = new_group();
    let (challenge, nonce) = store.solved(Purpose::Group).await;
    let answer = store
        .send(group.create(C, &challenge.challenge, nonce, &[]))
        .await;
    assert!(store::read_created(&answer).unwrap().is_some());
    group
}

#[tokio::test]
async fn a_group_syncs_through_the_browsers_client() {
    let store = Store::start(easy_limits()).await;
    let group = created(&store).await;

    let head = store::read_head(&store.send(group.head()).await).unwrap();
    assert_eq!((head.cursor, head.bytes), (0, 0));
    assert_eq!(head.max_bytes, Limits::default().group_bytes);

    // A change file in the request, and the same upload again.
    let change = store::new_file_name(C);
    let body = vec![7u8; 5000];
    let put = store.send(group.put_file(C, &change, body.clone())).await;
    assert_eq!(store::read_cursor(&put), Ok(1));
    let again = store.send(group.put_file(C, &change, body.clone())).await;
    assert_eq!(store::read_cursor(&again), Ok(1));

    // A snapshot through an upload address.
    let snapshot = store::new_file_name(C);
    let big = vec![9u8; 20_000];
    let address = store::read_upload_address(
        &store
            .send(group.upload_address(C, &snapshot, big.len() as u64))
            .await,
    )
    .unwrap();
    store::read_done(&store.send(store::upload(&address, big.clone())).await).unwrap();
    let committed = store
        .send(group.commit(C, &snapshot, &address.upload))
        .await;
    assert_eq!(store::read_cursor(&committed), Ok(2));
    // Asking for an address again (the commit's answer was lost): the store says where it is.
    let exists = store
        .send(group.upload_address(C, &snapshot, big.len() as u64))
        .await;
    assert_eq!(
        store::read_upload_address(&exists).unwrap_err().code(),
        Some(&Code::FileExists)
    );
    assert_eq!(store::existing_cursor(&exists), Some(2));
    assert_eq!(store::existing_cursor(&committed), None);

    // Another device catches up, a page at a time.
    let head = store::read_head(&store.send(group.head()).await).unwrap();
    assert_eq!(head.cursor, 2);
    let page = store::read_list(&store.send(group.list(0, Some(1), true)).await).unwrap();
    assert!(page.more);
    assert_eq!(page.files[0].name, change);
    assert_eq!(page.files[0].size, body.len() as u64);
    let page = store::read_list(
        &store
            .send(group.list(page.files[0].cursor, None, true))
            .await,
    )
    .unwrap();
    assert!(!page.more);
    assert_eq!(page.files.len(), 1);
    assert_eq!(page.files[0].name, snapshot);

    for (name, want) in [(&change, &body), (&snapshot, &big)] {
        let got = match store::read_download(&store.send(group.get_file(name)).await).unwrap() {
            Download::File(bytes) => bytes,
            Download::Fetch(location) => {
                store::read_bytes(&store.send(store::fetch(&location)).await).unwrap()
            }
        };
        assert_eq!(&got, want);
    }

    store::read_done(&store.send(group.delete_file(&change)).await).unwrap();
    let gone = store.send(group.get_file(&change)).await;
    assert_eq!(
        store::read_download(&gone).unwrap_err().code(),
        Some(&Code::NoFile)
    );

    // A second device joins with its own token and removes the first: only the first is
    // refused, as a removed device.
    let phone = Group {
        token: store::new_token(C),
        ..group.clone()
    };
    let added = store.send(group.add_token(C, &phone.token)).await;
    assert_eq!(added.status, 201);
    store::read_done(&added).unwrap();
    let again = store.send(phone.add_token(C, &phone.token)).await;
    assert_eq!(again.status, 200);
    store::read_done(
        &store
            .send(phone.remove_token(&store::token_hash(C, &group.token)))
            .await,
    )
    .unwrap();
    let refused = store::read_head(&store.send(group.head()).await).unwrap_err();
    assert_eq!(refused.code(), Some(&Code::WrongToken));
    let group = phone;
    assert_eq!(
        store::read_head(&store.send(group.head()).await)
            .unwrap()
            .cursor,
        2
    );

    // The last device turns sync off.
    let first = store::read_head(&store.send(group.head()).await)
        .unwrap()
        .incarnation;
    store::read_done(&store.send(group.delete()).await).unwrap();
    let missing = store::read_head(&store.send(group.head()).await).unwrap_err();
    assert_eq!(missing.code(), Some(&Code::NoGroup));

    // Made again by another device of the group, with this one's token hash: it is let in, to
    // another incarnation.
    let laptop = Group {
        token: store::new_token(C),
        ..group.clone()
    };
    let (challenge, nonce) = store.solved(Purpose::Group).await;
    let hashes = [store::token_hash(C, &group.token)];
    let made = store
        .send(laptop.create(C, &challenge.challenge, nonce, &hashes))
        .await;
    let again = store::read_created(&made).unwrap();
    assert!(again.is_some() && again != first);
    let head = store::read_head(&store.send(group.head()).await).unwrap();
    assert_eq!((head.cursor, head.incarnation), (0, again));
}

#[tokio::test]
async fn keeping_only_the_groups_tokens_through_the_browsers_client() {
    let with_token = |group: &Group, token: Key| Group {
        token,
        ..group.clone()
    };
    // Tokens kept for being new only for no time at all: a token goes unless named.
    let store = Store::start(Limits {
        token_grace_seconds: 0,
        ..easy_limits()
    })
    .await;
    let laptop = created(&store).await;
    let phone = with_token(&laptop, store::new_token(C));
    let stolen = with_token(&laptop, store::new_token(C));
    let hidden = with_token(&laptop, store::new_token(C));
    for (by, new) in [(&laptop, &phone), (&laptop, &stolen), (&stolen, &hidden)] {
        store::read_done(&store.send(by.add_token(C, &new.token)).await).unwrap();
    }
    let named = [store::token_hash(C, &phone.token)];
    let answer = store.send(laptop.keep_tokens(C, &named)).await;
    assert_eq!(store::read_kept(&answer), Ok(None));
    for (device, reaches) in [
        (&laptop, true),
        (&phone, true),
        (&stolen, false),
        (&hidden, false),
    ] {
        let head = store::read_head(&store.send(device.head()).await);
        assert_eq!(head.is_ok(), reaches);
    }

    // By default a device just let in stays a day, and the answer says when to ask again.
    let store = Store::start(easy_limits()).await;
    let laptop = created(&store).await;
    let joining = with_token(&laptop, store::new_token(C));
    store::read_done(&store.send(laptop.add_token(C, &joining.token)).await).unwrap();
    let answer = store.send(laptop.keep_tokens(C, &[])).await;
    let again = store::read_kept(&answer).unwrap().unwrap();
    assert!((86_000..=86_400).contains(&again), "{again}");
    assert!(store::read_head(&store.send(joining.head()).await).is_ok());

    // A store from before the call has no such path under …/tokens, as this one has no
    // `…/tokens/kept`: the browser takes its answer for that.
    let mut old = laptop.keep_tokens(C, &[]);
    old.path = old.path.replace("/tokens/keep", "/tokens/kept");
    let err = store::read_kept(&store.send(old).await).unwrap_err();
    assert!(store::is_unsupported(&err), "{err:?}");
}

#[tokio::test]
async fn a_pairing_slot_round() {
    let store = Store::start(easy_limits()).await;
    let mut slot = [0; 32];
    C.random(&mut slot);

    let unsolved = store
        .send(store::put_slot(C, &slot, b"hi".to_vec(), None))
        .await;
    let err = store::read_done(&unsolved).unwrap_err();
    assert!(err.code().unwrap().needs_new_challenge(), "{err:?}");

    let (challenge, nonce) = store.solved(Purpose::Pairing).await;
    let solved = Some((challenge.challenge.as_str(), nonce));
    let created = store
        .send(store::put_slot(C, &slot, b"hello".to_vec(), solved))
        .await;
    assert_eq!(created.status, 201);
    let replaced = store
        .send(store::put_slot(C, &slot, b"keys".to_vec(), None))
        .await;
    assert_eq!(replaced.status, 204);
    let read = store::read_bytes(&store.send(store::get_slot(&slot)).await).unwrap();
    assert_eq!(read, b"keys");
    store::read_done(&store.send(store::delete_slot(&slot)).await).unwrap();
    let gone = store::read_bytes(&store.send(store::get_slot(&slot)).await).unwrap_err();
    assert_eq!(gone.code(), Some(&Code::NoSlot));

    // A solution works once.
    let spent = store
        .send(store::put_slot(C, &slot, b"again".to_vec(), solved))
        .await;
    assert_eq!(
        store::read_done(&spent).unwrap_err().code(),
        Some(&Code::ChallengeSpent)
    );
}

#[tokio::test]
async fn refusals_the_browser_acts_on() {
    let limits = Limits {
        inline_upload_bytes: 1000,
        uploads_per_hour: 2,
        ..easy_limits()
    };
    let store = Store::start(limits).await;
    let group = created(&store).await;

    // The same group again.
    let (challenge, nonce) = store.solved(Purpose::Group).await;
    let again = store
        .send(group.create(C, &challenge.challenge, nonce, &[]))
        .await;
    assert_eq!(
        store::read_created(&again).unwrap_err().code(),
        Some(&Code::GroupExists)
    );

    // A store with a smaller inline limit: the browser goes through an upload address instead.
    let name = store::new_file_name(C);
    let too_big = store.send(group.put_file(C, &name, vec![1; 1001])).await;
    assert!(matches!(
        store::read_cursor(&too_big),
        Err(StoreError::Refused {
            status: 413,
            code: Code::TooLarge,
            ..
        })
    ));

    // The hourly upload limit, with when to try again.
    for _ in 0..2 {
        let name = store::new_file_name(C);
        store::read_cursor(&store.send(group.put_file(C, &name, vec![1; 10])).await).unwrap();
    }
    let name = store::new_file_name(C);
    let limited =
        store::read_cursor(&store.send(group.put_file(C, &name, vec![1; 10])).await).unwrap_err();
    match limited {
        StoreError::Refused {
            status: 429,
            code,
            retry_after: Some(seconds),
        } => {
            assert_eq!(code, Code::TooManyUploads);
            assert!(code.is_temporary());
            assert!(seconds <= 3600);
        }
        other => panic!("{other:?}"),
    }

    // A group that doesn't exist (gone, or never made).
    let stranger = new_group();
    let missing = store::read_head(&store.send(stranger.head()).await).unwrap_err();
    assert_eq!(missing.code(), Some(&Code::NoGroup));
}

/// The client header Little Browser sends is one the store counts as its release, once that is
/// published, and as a build that isn't a release otherwise.
#[test]
fn the_client_header_lb_core_makes_is_one_the_store_reads() {
    use sync_store::releases::Releases;
    use sync_store::service::{CLIENT_HEADER, Client};
    let releases = Releases::from_json(
        br#"{"releases": [{"version": "159.0.8154.112-1", "files": [{"platform": "macos"}]}]}"#,
    )
    .unwrap();
    for (platform, release, counted) in [
        ("macos", "159.0.8154.112-1", "159.0.8154.112-1"),
        ("android", "159.0.8154.112", "dev"),
    ] {
        let (name, value) =
            lb_core::sync::store::client_header("v1/groups/g/head", platform, release).unwrap();
        assert_eq!(name, CLIENT_HEADER);
        let client = Client::from_header(Some(&value));
        assert_eq!(
            releases.counted_as(&client),
            (platform.to_string(), counted.to_string())
        );
    }
}
