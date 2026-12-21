//! T45R2: the WE11 per-address table of refused requests, which T45R could not attack (one loopback source
//! address). Two real sources without a host change: 127.0.0.1 and ::1, each with its own listener on one server;
//! the table's 10,000 slots are filled through `Keys::take_unauth`, the function the server calls.

use std::net::{IpAddr, Ipv6Addr, SocketAddr};
use std::sync::Arc;
use std::time::{Duration, Instant};

use hae_index::{IndexLimits, LocalIndex};
use hae_net::Lists;
use hae_search::api::{self, App, Withheld};
use hae_search::keys::{Key, Keys, UNAUTH_PER_MINUTE};

/// `t45r-test-key`, hashed with SHA-256.
const KEY: &str = "t45r-test-key";
const KEY_SHA256: &str = "4049f38383fe518458344c39af6d239d8f2034a700afeaa055a7b53e7e3230aa";

fn keys() -> Keys {
    Keys::new(vec![Key::new("t".into(), KEY_SHA256, 1000, false).unwrap()])
}

/// One app served on 127.0.0.1 and on ::1; the base URLs.
async fn serve() -> (String, String) {
    let dir = tempfile::tempdir().unwrap();
    let index =
        Arc::new(LocalIndex::open(&dir.path().join("index"), IndexLimits::default()).unwrap());
    std::mem::forget(dir);
    let app = Arc::new(App {
        index,
        crawler: None,
        keys: keys(),
        lists: Lists::default(),
        withheld: Withheld::parse(""),
        operator_contact: None,
    });
    let mut bases = Vec::new();
    for bind in ["127.0.0.1:0", "[::1]:0"] {
        let listener = tokio::net::TcpListener::bind(bind).await.unwrap();
        let addr = listener.local_addr().unwrap();
        let app = app.clone();
        tokio::spawn(async move {
            axum::serve(
                listener,
                api::router(app).into_make_service_with_connect_info::<SocketAddr>(),
            )
            .await
            .unwrap();
        });
        bases.push(format!("http://{addr}"));
    }
    (bases.remove(0), bases.remove(0))
}

async fn status(base: &str, key: Option<&str>) -> u16 {
    let client = reqwest::Client::builder().no_proxy().build().unwrap();
    let mut req = client.get(format!("{base}/v1/stats"));
    if let Some(k) = key {
        req = req.bearer_auth(k);
    }
    req.send().await.unwrap().status().as_u16()
}

/// Held (WE11 \[A18\]): refused requests are counted per source address. 127.0.0.1 over its limit is answered
/// 429, while ::1 is still answered 401, and a valid key from 127.0.0.1 is served.
#[tokio::test]
async fn held_we11_refused_requests_are_limited_per_source_address() {
    let (v4, v6) = serve().await;
    let mut got = Vec::new();
    for _ in 0..UNAUTH_PER_MINUTE {
        got.push(status(&v4, Some("wrong")).await);
    }
    let over = status(&v4, None).await;
    let other = status(&v6, None).await;
    let keyed = status(&v4, Some(KEY)).await;
    assert!(got.iter().all(|s| *s == 401), "{got:?}");
    assert_eq!((over, other, keyed), (429, 401, 200));
}

/// Held (WE11): the table is bounded. 10,000 IPv6 /64s fill it; a new source is then limited (429) until the
/// window passes, a source already in the table keeps its own count, and a valid key is never limited by it.
/// Limit (not filed): one holder of a /48 can fill it, after which every unkeyed caller reads 429 instead of
/// 401 for a minute; nothing is served to them either way.
#[test]
fn held_we11_the_address_table_is_bounded_and_spares_keys() {
    let k = keys();
    let now = Instant::now();
    for i in 0..10_000u16 {
        let a = IpAddr::V6(Ipv6Addr::new(0x2001, 0xdb8, 1, i, 0, 0, 0, 1));
        assert!(k.take_unauth(a, now).is_ok(), "{a}");
    }
    let first = IpAddr::V6(Ipv6Addr::new(0x2001, 0xdb8, 1, 0, 0, 0, 0, 9));
    assert!(
        k.take_unauth(first, now).is_ok(),
        "same /64 as a tracked one"
    );
    let new: IpAddr = "192.0.2.7".parse().unwrap();
    assert!(k.take_unauth(new, now).is_err(), "table full");
    assert!(k.take(0, now).is_ok(), "a key is not limited by the table");
    assert!(
        k.take_unauth(new, now + Duration::from_secs(61)).is_ok(),
        "expired entries make room"
    );
}
