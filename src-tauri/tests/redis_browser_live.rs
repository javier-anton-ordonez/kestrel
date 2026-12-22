//! Live Redis suite for the KES-11 key browser and per-type editor.
//!
//! Every case is `#[ignore]`d (KES-30 convention: no server counts as ignored,
//! never as passed) and opt-in:
//!
//! ```sh
//! cargo test --test redis_browser_live -- --ignored
//! ```
//!
//! The DSN comes from `KESTREL_TEST_REDIS_URL` — `redis://127.0.0.1:6379/0`
//! for the docker `kestrel-redis-test` container (recipe in
//! `docs/adr-002-connectors.md` §4) — and a missing variable is a hard failure
//! with that recipe rather than a silent pass.
//!
//! Each case seeds only keys under [`PREFIX`] and deletes them on the way out,
//! so a shared logical DB stays usable after a run.

use std::collections::HashSet;

use kestrel_lib::config::{ConnectionEntry, EngineKind};
use kestrel_lib::db::redis_browser::{
    RedisEditAction, RedisEditRequest, RedisInspectRequest, RedisScalar, RedisScanRequest,
    RedisValueView, load_edit_page, load_inspect_page, load_scan_page,
};

const REDIS_URL_ENV: &str = "KESTREL_TEST_REDIS_URL";
const START_REDIS: &str = "docker run -d --name kestrel-redis-test -p 6379:6379 redis:7-alpine\nexport KESTREL_TEST_REDIS_URL=redis://127.0.0.1:6379/0";
const PREFIX: &str = "kestrel:live:kes11:";

fn live() -> (ConnectionEntry, redis::Connection) {
    let dsn = std::env::var(REDIS_URL_ENV).unwrap_or_else(|_| {
        panic!(
            "{REDIS_URL_ENV} is not set: this test needs a live server.\n{START_REDIS}\n\
             Recipes: docs/adr-002-connectors.md §4"
        )
    });
    let parts = Dsn::parse(&dsn);
    let entry = ConnectionEntry {
        id: String::new(),
        name: "redis-live".to_string(),
        engine: EngineKind::Redis,
        host: parts.host,
        port: Some(parts.port),
        username: None,
        password: parts.password,
        password_stored: false,
        database: Some(parts.db),
        path: None,
    };
    let conn = redis::Client::open(dsn.as_str())
        .expect("a valid Redis DSN")
        .get_connection()
        .expect("a live Redis connection");
    (entry, conn)
}

fn set(conn: &mut redis::Connection, key: &str, value: &str) {
    let _: () = redis::cmd("SET")
        .arg(key)
        .arg(value)
        .query(conn)
        .expect("seed a string");
}

fn cleanup(conn: &mut redis::Connection, pattern: &str) {
    let (keys, _): (Vec<Vec<u8>>, u64) = (
        {
            let reply: redis::Value = redis::cmd("SCAN")
                .arg(0)
                .arg("MATCH")
                .arg(pattern)
                .arg("COUNT")
                .arg(1000)
                .query(conn)
                .expect("scan the seeded keys");
            match reply {
                redis::Value::Array(mut parts) => {
                    let keys = match parts.pop() {
                        Some(redis::Value::Array(items)) => items,
                        _ => Vec::new(),
                    };
                    keys.into_iter()
                        .filter_map(|item| match item {
                            redis::Value::BulkString(bytes) => Some(bytes),
                            _ => None,
                        })
                        .collect()
                }
                _ => Vec::new(),
            }
        },
        0,
    );
    if !keys.is_empty() {
        let _: () = redis::cmd("DEL")
            .arg(keys)
            .query(conn)
            .expect("delete the seeded keys");
    }
}

fn inspect(entry: &ConnectionEntry, key: &str) -> kestrel_lib::db::redis_browser::RedisInspectPage {
    load_inspect_page(
        entry,
        &RedisInspectRequest {
            key: RedisScalar::text(key),
            cursor: None,
            limit: None,
        },
    )
    .expect("a value page")
}

fn edit(
    entry: &ConnectionEntry,
    key: &str,
    action: RedisEditAction,
) -> Result<kestrel_lib::db::redis_browser::RedisEditResult, String> {
    load_edit_page(
        entry,
        &RedisEditRequest {
            key: RedisScalar::text(key),
            action,
        },
    )
}

#[test]
#[ignore = "needs a live server: KESTREL_TEST_REDIS_URL and the docker recipe in docs/adr-002-connectors.md §4"]
fn live_scan_paginates_without_repeating_or_losing_keys() {
    let (entry, mut conn) = live();
    let prefix = format!("{PREFIX}scan:");
    cleanup(&mut conn, &format!("{prefix}*"));
    for index in 0..25 {
        set(&mut conn, &format!("{prefix}{index:02}"), "v");
    }

    let mut seen: Vec<Vec<u8>> = Vec::new();
    let mut cursor: Option<String> = None;
    let mut pages = 0;
    loop {
        let page = load_scan_page(
            &entry,
            &RedisScanRequest {
                cursor: cursor.clone(),
                limit: Some(10),
                pattern: Some(format!("{prefix}*")),
                key_type: None,
            },
        )
        .expect("a scan page");
        assert!(
            page.keys.len() <= 10,
            "the backend never serializes more keys than the page asked for"
        );
        for key in &page.keys {
            assert_eq!(key.kind, "string", "TYPE is resolved per key of the page");
            assert_eq!(key.ttl, -1, "a key with no TTL reports -1");
            seen.push(key.key.to_bytes().expect("a text key"));
        }
        pages += 1;
        if page.done {
            break;
        }
        let next = page
            .next_cursor
            .expect("a page that is not done has a cursor");
        assert_ne!(Some(next.clone()), cursor, "the cursor must advance");
        cursor = Some(next);
    }

    assert!(pages > 1, "25 keys over pages of 10 is more than one page");
    let unique: HashSet<&Vec<u8>> = seen.iter().collect();
    assert_eq!(unique.len(), seen.len(), "no key repeats across pages");
    assert_eq!(seen.len(), 25, "every key is returned exactly once");

    cleanup(&mut conn, &format!("{prefix}*"));
}

#[test]
#[ignore = "needs a live server: KESTREL_TEST_REDIS_URL and the docker recipe in docs/adr-002-connectors.md §4"]
fn live_reads_each_value_type_including_binary() {
    let (entry, mut conn) = live();
    let prefix = format!("{PREFIX}read:");
    cleanup(&mut conn, &format!("{prefix}*"));

    set(&mut conn, &format!("{prefix}str"), "hello");
    let _: i64 = redis::cmd("HSET")
        .arg(format!("{prefix}hash"))
        .arg("field")
        .arg("value")
        .query(&mut conn)
        .unwrap();
    let _: i64 = redis::cmd("RPUSH")
        .arg(format!("{prefix}list"))
        .arg("a")
        .arg("b")
        .query(&mut conn)
        .unwrap();
    let _: i64 = redis::cmd("SADD")
        .arg(format!("{prefix}set"))
        .arg("member")
        .query(&mut conn)
        .unwrap();
    let _: i64 = redis::cmd("ZADD")
        .arg(format!("{prefix}zset"))
        .arg("1.5")
        .arg("alpha")
        .query(&mut conn)
        .unwrap();
    let _: String = redis::cmd("XADD")
        .arg(format!("{prefix}stream"))
        .arg("1-0")
        .arg("field")
        .arg("value")
        .query(&mut conn)
        .unwrap();
    let _: () = redis::cmd("SET")
        .arg(format!("{prefix}binary"))
        .arg(&[0xffu8, 0x00, 0xfe][..])
        .query(&mut conn)
        .unwrap();

    let scalar = inspect(&entry, &format!("{prefix}str")).view;
    assert_eq!(
        scalar,
        RedisValueView::Scalar {
            value: RedisScalar::text("hello")
        }
    );

    let hash = inspect(&entry, &format!("{prefix}hash")).view;
    match hash {
        RedisValueView::Hash { entries, total } => {
            assert_eq!(total, 1);
            assert_eq!(entries[0].field, RedisScalar::text("field"));
            assert_eq!(entries[0].value, RedisScalar::text("value"));
        }
        other => panic!("expected a hash, got {other:?}"),
    }

    match inspect(&entry, &format!("{prefix}list")).view {
        RedisValueView::List { items, total } => {
            assert_eq!(total, 2);
            assert_eq!(items[0].index, 0);
            assert_eq!(items[1].value, RedisScalar::text("b"));
        }
        other => panic!("expected a list, got {other:?}"),
    }

    match inspect(&entry, &format!("{prefix}set")).view {
        RedisValueView::Set { members, total } => {
            assert_eq!(total, 1);
            assert_eq!(members[0], RedisScalar::text("member"));
        }
        other => panic!("expected a set, got {other:?}"),
    }

    match inspect(&entry, &format!("{prefix}zset")).view {
        RedisValueView::ZSet { members, total } => {
            assert_eq!(total, 1);
            assert_eq!(members[0].member, RedisScalar::text("alpha"));
            assert_eq!(members[0].score, "1.5", "the server formats the score");
        }
        other => panic!("expected a zset, got {other:?}"),
    }

    match inspect(&entry, &format!("{prefix}stream")).view {
        RedisValueView::Stream { entries, total } => {
            assert_eq!(total, 1);
            assert_eq!(entries[0].id, "1-0");
            assert_eq!(entries[0].fields[0].value, RedisScalar::text("value"));
        }
        other => panic!("expected a stream, got {other:?}"),
    }

    match inspect(&entry, &format!("{prefix}binary")).view {
        RedisValueView::Scalar {
            value:
                RedisScalar::Binary {
                    byte_length,
                    hex,
                    truncated,
                },
        } => {
            assert_eq!(byte_length, 3);
            assert_eq!(hex, "ff00fe");
            assert!(!truncated);
        }
        other => panic!("a non-utf8 value must be binary, got {other:?}"),
    }

    cleanup(&mut conn, &format!("{prefix}*"));
}

#[test]
#[ignore = "needs a live server: KESTREL_TEST_REDIS_URL and the docker recipe in docs/adr-002-connectors.md §4"]
fn live_edits_each_type_and_anchors_the_write() {
    let (entry, mut conn) = live();
    let prefix = format!("{PREFIX}edit:");
    cleanup(&mut conn, &format!("{prefix}*"));

    let string_key = format!("{prefix}str");
    set(&mut conn, &string_key, "old");
    edit(
        &entry,
        &string_key,
        RedisEditAction::SetString {
            anchor: Some(RedisScalar::text("old")),
            value: "new".to_string(),
        },
    )
    .expect("an anchored string write");
    assert_eq!(
        inspect(&entry, &string_key).view,
        RedisValueView::Scalar {
            value: RedisScalar::text("new")
        }
    );
    let refused = edit(
        &entry,
        &string_key,
        RedisEditAction::SetString {
            anchor: Some(RedisScalar::text("old")),
            value: "again".to_string(),
        },
    )
    .expect_err("a stale anchor is refused");
    assert!(
        refused.contains("changed on the server"),
        "readable refusal, got: {refused}"
    );

    let hash_key = format!("{prefix}hash");
    edit(
        &entry,
        &hash_key,
        RedisEditAction::SetField {
            field: RedisScalar::text("f"),
            value: "v".to_string(),
            anchor: None,
        },
    )
    .expect("create a hash field");
    match inspect(&entry, &hash_key).view {
        RedisValueView::Hash { entries, .. } => {
            assert_eq!(entries[0].value, RedisScalar::text("v"))
        }
        other => panic!("expected a hash, got {other:?}"),
    }
    edit(
        &entry,
        &hash_key,
        RedisEditAction::DeleteField {
            field: RedisScalar::text("f"),
            anchor: RedisScalar::text("v"),
        },
    )
    .expect("delete the field");

    let list_key = format!("{prefix}list");
    edit(
        &entry,
        &list_key,
        RedisEditAction::AppendItem {
            value: "x".to_string(),
        },
    )
    .expect("append to a new list");
    edit(
        &entry,
        &list_key,
        RedisEditAction::SetListItem {
            index: 0,
            value: "y".to_string(),
            anchor: RedisScalar::text("x"),
        },
    )
    .expect("replace item 0 anchored to x");
    edit(
        &entry,
        &list_key,
        RedisEditAction::RemoveListItem {
            index: 0,
            anchor: RedisScalar::text("y"),
        },
    )
    .expect("remove item 0");

    let set_key = format!("{prefix}set");
    edit(
        &entry,
        &set_key,
        RedisEditAction::AddMember {
            member: RedisScalar::text("m"),
            score: None,
        },
    )
    .expect("add a set member");
    edit(
        &entry,
        &set_key,
        RedisEditAction::RemoveMember {
            member: RedisScalar::text("m"),
            anchor: None,
        },
    )
    .expect("remove the set member");

    let zset_key = format!("{prefix}zset");
    edit(
        &entry,
        &zset_key,
        RedisEditAction::AddMember {
            member: RedisScalar::text("m"),
            score: Some("2".to_string()),
        },
    )
    .expect("add a zset member");
    let bad_score = edit(
        &entry,
        &zset_key,
        RedisEditAction::AddMember {
            member: RedisScalar::text("n"),
            score: Some("not-a-number".to_string()),
        },
    )
    .expect_err("a non-numeric score is refused");
    assert!(bad_score.contains("valid score"), "{bad_score}");
    edit(
        &entry,
        &zset_key,
        RedisEditAction::RemoveMember {
            member: RedisScalar::text("m"),
            anchor: Some(RedisScalar::text("2")),
        },
    )
    .expect("remove the zset member anchored to its score");

    let ttl_key = format!("{prefix}ttl");
    set(&mut conn, &ttl_key, "v");
    assert_eq!(inspect(&entry, &ttl_key).ttl, -1);
    edit(&entry, &ttl_key, RedisEditAction::Expire { seconds: 120 }).expect("set a TTL");
    assert!(inspect(&entry, &ttl_key).ttl > 0);
    edit(&entry, &ttl_key, RedisEditAction::Persist).expect("clear the TTL");
    assert_eq!(inspect(&entry, &ttl_key).ttl, -1);

    let deleted = edit(&entry, &ttl_key, RedisEditAction::Delete).expect("delete the key");
    assert_eq!(deleted.affected, 1);
    assert_eq!(deleted.page.view, RedisValueView::Missing);

    cleanup(&mut conn, &format!("{prefix}*"));
}

#[test]
#[ignore = "needs a live server: KESTREL_TEST_REDIS_URL and the docker recipe in docs/adr-002-connectors.md §4"]
fn live_missing_key_is_not_a_fatal_error() {
    let (entry, _conn) = live();
    let page = inspect(&entry, &format!("{PREFIX}gone:{}", std::process::id()));
    assert_eq!(page.ttl, -2, "a missing key reports TTL -2");
    assert_eq!(page.view, RedisValueView::Missing);
}

/// A `redis://[user[:password]@]host[:port][/db]` DSN taken apart into the
/// fields the connection entry holds. Hand-rolled because the tree has no `url`
/// crate, mirroring the parse `connections_e2e.rs` uses.
struct Dsn {
    host: String,
    port: u16,
    password: Option<String>,
    db: String,
}

impl Dsn {
    fn parse(url: &str) -> Dsn {
        let rest = url
            .strip_prefix("redis://")
            .unwrap_or_else(|| panic!("{url} is not a redis:// DSN"));
        let (auth, endpoint) = match rest.rsplit_once('@') {
            Some((auth, endpoint)) => (Some(auth), endpoint),
            None => (None, rest),
        };
        let endpoint = endpoint.trim_end_matches('/');
        let (hostport, db) = match endpoint.split_once('/') {
            Some((hostport, db)) => (hostport, db.to_string()),
            None => (endpoint, "0".to_string()),
        };
        let (host, port) = match hostport.rsplit_once(':') {
            Some((host, port)) => (
                host.to_string(),
                port.parse()
                    .unwrap_or_else(|_| panic!("{port:?} is not a port")),
            ),
            None => (hostport.to_string(), 6379),
        };
        let password = auth.map(|auth| match auth.split_once(':') {
            Some((_user, password)) => password.to_string(),
            None => auth.to_string(),
        });
        Dsn {
            host,
            port,
            password,
            db,
        }
    }
}
