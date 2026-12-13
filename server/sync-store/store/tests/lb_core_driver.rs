// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Little Browser's whole sync check (`lb_core::sync::driver`) against this store's service, in
//! process, with real encryption: two devices make the group, pair by a typed code (the group's
//! device through `lb_core::sync::typed`, the new one through `lb_core::sync::join`), sync both
//! ways, and one removes the other; a computer that types the code another shows joins its group,
//! step by step; and an upload whose answer was lost isn't sent again.

use bytes::Bytes;
use chacha20poly1305::ChaCha20Poly1305;
use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use hkdf::Hkdf;
use lb_core::sync::crypto::{Crypto, Key, Pake, known_answers};
use lb_core::sync::driver::{Driver, Step, new_device_token};
use lb_core::sync::engine::Engine;
use lb_core::sync::join::{JoinStep, Joining};
use lb_core::sync::keys::{DeviceKey, EpochKeys};
use lb_core::sync::records::Kind;
use lb_core::sync::schedule::Outcome;
use lb_core::sync::store::{self, Group, Request, Response};
use lb_core::sync::typed::{OfferStep, Offering, TypedCode};
use serde_json::json;
use sha2_10::{Digest, Sha256};
use std::sync::Arc;
use sync_store::fs::FsStorage;
use sync_store::limits::Limits;
use sync_store::service::{Service, SystemClock};
use sync_store::signed::Secret;
use x25519_dalek::{PublicKey, StaticSecret};

struct RustCrypto;

impl Crypto for RustCrypto {
    fn random(&self, out: &mut [u8]) {
        getrandom::fill(out).unwrap();
    }
    fn sha256(&self, data: &[u8]) -> Key {
        Sha256::digest(data).into()
    }
    fn hkdf_sha256(&self, ikm: &[u8], salt: &[u8], info: &[u8], out: &mut [u8]) {
        Hkdf::<Sha256>::new(Some(salt), ikm)
            .expand(info, out)
            .unwrap();
    }
    fn aead_seal(&self, key: &Key, nonce: &[u8; 12], aad: &[u8], plaintext: &[u8]) -> Vec<u8> {
        ChaCha20Poly1305::new(key.into())
            .encrypt(
                nonce.into(),
                Payload {
                    msg: plaintext,
                    aad,
                },
            )
            .unwrap()
    }
    fn aead_open(&self, key: &Key, nonce: &[u8; 12], aad: &[u8], sealed: &[u8]) -> Option<Vec<u8>> {
        ChaCha20Poly1305::new(key.into())
            .decrypt(nonce.into(), Payload { msg: sealed, aad })
            .ok()
    }
    fn x25519_public(&self, private: &Key) -> Key {
        PublicKey::from(&StaticSecret::from(*private)).to_bytes()
    }
    fn x25519(&self, private: &Key, peer: &Key) -> Option<Key> {
        let shared = StaticSecret::from(*private).diffie_hellman(&PublicKey::from(*peer));
        shared.was_contributory().then(|| shared.to_bytes())
    }
    fn pake(&self, initiator: bool, password: &[u8], channel: &[u8]) -> Option<Box<dyn Pake>> {
        let mut message = vec![0; 32];
        self.random(&mut message);
        let mut secret = password.to_vec();
        secret.extend(channel);
        Some(Box::new(StandInPake {
            initiator,
            secret,
            message,
        }))
    }
}

/// Stands in for CPace, which no RustCrypto crate has, to carry the store's side: the same
/// password gives the same key, and it protects nothing (the browsers use BoringSSL's).
struct StandInPake {
    initiator: bool,
    secret: Vec<u8>,
    message: Vec<u8>,
}

impl Pake for StandInPake {
    fn message(&self) -> Vec<u8> {
        self.message.clone()
    }
    fn finish(self: Box<Self>, peer: &[u8]) -> Option<Vec<u8>> {
        let (a, b) = if self.initiator {
            (&self.message[..], peer)
        } else {
            (peer, &self.message[..])
        };
        Some(Sha256::digest([&self.secret[..], a, b].concat()).to_vec())
    }
}

const C: &RustCrypto = &RustCrypto;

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

    async fn send(&self, request: Request) -> Response {
        let mut builder = http::Request::builder()
            .method(request.method.as_str())
            .uri(format!("/{}", request.path));
        for (name, value) in &request.headers {
            builder = builder.header(name, value);
        }
        let response = self
            .service
            .handle(builder.body(Bytes::from(request.body)).unwrap())
            .await
            .response;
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

    /// One whole check of a device.
    async fn check(&self, d: &mut Driver, now: u64) -> Step {
        d.start();
        let mut answer = None;
        loop {
            match d.next(C, answer.take(), now) {
                Step::Send(request) => answer = Some(self.send(request).await),
                done => return done,
            }
        }
    }
}

fn millis() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as u64
}

#[tokio::test]
async fn two_devices_pair_sync_and_part_through_the_store() {
    known_answers(C).unwrap();
    let store = Store::start(Limits {
        group_pow_bits: 8,
        pairing_pow_bits: 4,
        inline_upload_bytes: 6000,
        ..Limits::default()
    })
    .await;
    let now = millis();

    // The laptop turns sync on.
    let laptop_key = DeviceKey::generate(C);
    let (laptop_token, laptop_hash) = new_device_token(C);
    let mut engine = Engine::new("laptop", laptop_key, EpochKeys::generate(C, 1));
    engine.register("MacBook", "macos", &laptop_hash, now);
    let group = Group {
        id: store::new_group_id(C),
        token: laptop_token,
    };
    let mut laptop = Driver::new(engine, group.clone(), false);
    assert_eq!(
        store.check(&mut laptop, now).await,
        Step::Done(Outcome::Uploaded)
    );
    laptop
        .engine_mut()
        .edit("b1", Kind::Bookmark, "title", json!("From the laptop"), now);
    store.check(&mut laptop, now).await;

    // The laptop shows a code; the phone's user types it, and the laptop lets the phone in.
    let route = "https://sync.example";
    let mut offering = Offering::new(C, route, now).unwrap();
    let mut answer = None;
    let digits = loop {
        match offering.next(C, &mut laptop, answer.take(), now) {
            OfferStep::Send(request) => answer = Some(store.send(request).await),
            OfferStep::Show(digits) => break digits,
            other => panic!("showing failed: {other:?}"),
        }
    };
    let mut joining = Joining::typed(C, &digits, route, "phone", "Pixel", "android", now).unwrap();
    let mut answer = None;
    let mut asked = false;
    let mut phone = loop {
        match joining.next(C, answer.take(), now) {
            JoinStep::Send(request) => answer = Some(store.send(request).await),
            JoinStep::Wait(_) if !asked => {
                // The phone's answer is in the slot: the laptop reads it, asks and lets it in.
                let mut answer = None;
                loop {
                    match offering.next(C, &mut laptop, answer.take(), now) {
                        OfferStep::Send(request) => answer = Some(store.send(request).await),
                        OfferStep::Ask => {
                            assert_eq!(
                                (offering.name(), offering.platform()),
                                ("Pixel".into(), "android")
                            );
                            asked = true;
                            offering.approve();
                        }
                        OfferStep::Admitted => break,
                        other => panic!("letting in failed: {other:?}"),
                    }
                }
                store.check(&mut laptop, now).await;
            }
            JoinStep::Wait(_) => panic!("the welcome is in the slot"),
            JoinStep::Joined(driver) => break *driver,
            JoinStep::Failed(why) => panic!("joining failed: {why:?}"),
        }
    };
    // The phone cleared the slot.
    let slot = TypedCode::parse(&digits).unwrap().slot(C);
    assert_eq!(store.send(store::get_slot(&slot)).await.status, 404);
    store.check(&mut phone, now + 1).await;
    assert!(phone.take_changed());
    let title = |d: &Driver, id: &str| {
        d.engine()
            .records()
            .get(id)
            .and_then(|r| r.text("title"))
            .map(str::to_string)
    };
    assert_eq!(title(&phone, "b1").as_deref(), Some("From the laptop"));

    // A large file goes through an upload address (the store takes 6000 bytes inline).
    for i in 0..60 {
        phone.engine_mut().edit(
            &format!("p{i}"),
            Kind::Bookmark,
            "title",
            json!(format!("From the phone, bookmark number {i}")),
            now + 2,
        );
    }
    store.check(&mut phone, now + 2).await;
    store.check(&mut laptop, now + 3).await;
    assert_eq!(
        title(&laptop, "p59").as_deref(),
        Some("From the phone, bookmark number 59")
    );
    assert_eq!(laptop.engine().devices(now).len(), 2);

    // The laptop removes the phone: its token goes, and a new epoch starts without it.
    let hash = laptop.engine_mut().remove("phone", now + 4).unwrap();
    assert_eq!(hash, store::token_hash(C, &phone.group().token));
    store::read_done(&store.send(group.remove_token(&hash)).await).unwrap();
    store.check(&mut laptop, now + 5).await;
    assert_eq!(laptop.engine().current_keys().epoch, 2);
    assert_eq!(store.check(&mut phone, now + 6).await, Step::Removed);
}

#[tokio::test]
async fn a_computer_types_the_code_another_shows_and_joins_its_group() {
    let store = Store::start(Limits {
        group_pow_bits: 8,
        pairing_pow_bits: 4,
        ..Limits::default()
    })
    .await;
    let now = millis();
    const ROUTE: &str = "https://sync.example/";

    // The Mac has the group, and shows a code.
    let (token, hash) = new_device_token(C);
    let mut engine = Engine::new("mac", DeviceKey::generate(C), EpochKeys::generate(C, 1));
    engine.register("MacBook", "macos", &hash, now);
    let mut mac = Driver::new(
        engine,
        Group {
            id: store::new_group_id(C),
            token,
        },
        false,
    );
    mac.engine_mut()
        .edit("b1", Kind::Bookmark, "title", json!("From the Mac"), now);
    store.check(&mut mac, now).await;
    let mut offering = Offering::new(C, ROUTE, now).unwrap();
    let mut answer = None;
    let digits = loop {
        match offering.next(C, &mut mac, answer.take(), now) {
            OfferStep::Send(request) => answer = Some(store.send(request).await),
            OfferStep::Show(digits) => break digits,
            other => panic!("showing failed: {other:?}"),
        }
    };

    // The laptop's user types it; the laptop answers in the slot.
    let mut laptop = Joining::typed(C, &digits, ROUTE, "laptop", "ThinkPad", "linux", now).unwrap();
    let mut answer = None;
    loop {
        match laptop.next(C, answer.take(), now) {
            JoinStep::Send(request) => answer = Some(store.send(request).await),
            JoinStep::Wait(_) => break,
            other => panic!("answering failed: {other:?}"),
        }
    }

    // The Mac reads it, asks, and lets the laptop in.
    let mut answer = None;
    loop {
        match offering.next(C, &mut mac, answer.take(), now) {
            OfferStep::Send(request) => answer = Some(store.send(request).await),
            OfferStep::Ask => {
                assert_eq!(offering.name(), "ThinkPad");
                offering.approve();
            }
            OfferStep::Admitted => break,
            other => panic!("letting in failed: {other:?}"),
        }
    }
    store.check(&mut mac, now + 1).await;

    let mut answer = None;
    let mut laptop = loop {
        match laptop.next(C, answer.take(), now + 2) {
            JoinStep::Send(request) => answer = Some(store.send(request).await),
            JoinStep::Joined(driver) => break *driver,
            other => panic!("joining failed: {other:?}"),
        }
    };
    assert_eq!(
        store.check(&mut laptop, now + 3).await,
        Step::Done(Outcome::Uploaded)
    );
    assert_eq!(
        laptop
            .engine()
            .records()
            .get("b1")
            .and_then(|r| r.text("title")),
        Some("From the Mac")
    );
    store.check(&mut mac, now + 4).await;
    assert_eq!(mac.engine().devices(now + 4).len(), 2);
}

#[tokio::test]
async fn a_device_reads_the_groups_small_files_from_its_list() {
    let store = Store::start(Limits {
        group_pow_bits: 8,
        ..Limits::default()
    })
    .await;
    let now = millis();
    let (token, hash) = new_device_token(C);
    let keys = EpochKeys::generate(C, 1);
    let mut engine = Engine::new("laptop", DeviceKey::generate(C), keys.clone());
    engine.register("MacBook", "macos", &hash, now);
    let group = Group {
        id: store::new_group_id(C),
        token,
    };
    let mut laptop = Driver::new(engine, group.clone(), false);
    store.check(&mut laptop, now).await;
    for i in 0..5 {
        laptop
            .engine_mut()
            .edit(&format!("b{i}"), Kind::Bookmark, "title", json!(i), now);
        store.check(&mut laptop, now).await;
    }

    // Another device of the same group, reading it from the start.
    let mut engine = Engine::new("laptop2", DeviceKey::generate(C), keys);
    engine.register("Mac", "macos", &hash, now);
    let mut other = Driver::new(engine, group, true);
    other.start();
    let (mut answer, mut downloads) = (None, 0);
    loop {
        match other.next(C, answer.take(), now) {
            Step::Send(request) => {
                downloads += usize::from(
                    request.method == store::Method::Get && request.path.contains("/files/"),
                );
                answer = Some(store.send(request).await);
            }
            done => {
                assert_eq!(done, Step::Done(Outcome::Uploaded));
                break;
            }
        }
    }
    for i in 0..5 {
        let title = other
            .engine()
            .records()
            .get(&format!("b{i}"))
            .and_then(|r| r.value("title").cloned());
        assert_eq!(title, Some(json!(i)));
    }
    assert_eq!(downloads, 0);
}

#[tokio::test]
async fn an_upload_whose_commit_answer_was_lost_is_not_sent_again() {
    // Every file goes through an upload address.
    let store = Store::start(Limits {
        group_pow_bits: 8,
        inline_upload_bytes: 10,
        ..Limits::default()
    })
    .await;
    let now = millis();
    let (token, hash) = new_device_token(C);
    let mut engine = Engine::new("mac", DeviceKey::generate(C), EpochKeys::generate(C, 1));
    engine.register("MacBook", "macos", &hash, now);
    let mut mac = Driver::new(
        engine,
        Group {
            id: store::new_group_id(C),
            token,
        },
        false,
    );
    store.check(&mut mac, now).await;
    mac.engine_mut()
        .edit("b1", Kind::Bookmark, "title", json!("Kept"), now + 1);
    // The commit lands; its answer doesn't come back.
    mac.start();
    let mut answer = None;
    let lost = loop {
        match mac.next(C, answer.take(), now + 1) {
            Step::Send(request) => {
                let commit = request.path.ends_with("/commit");
                let got = store.send(request).await;
                answer = Some(if commit { Response::default() } else { got });
            }
            done => break done,
        }
    };
    assert_eq!(lost, Step::Done(Outcome::Unreachable));
    // The store gives no second address for its name: the next check takes it as uploaded.
    assert_ne!(
        store.check(&mut mac, now + 2).await,
        Step::Done(Outcome::Unreachable)
    );
    mac.engine_mut()
        .edit("b2", Kind::Bookmark, "title", json!("Next"), now + 3);
    assert_eq!(
        store.check(&mut mac, now + 3).await,
        Step::Done(Outcome::Uploaded)
    );
}
