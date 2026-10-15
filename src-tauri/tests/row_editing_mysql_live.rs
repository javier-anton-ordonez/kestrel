//! Optional live coverage for the row-editing path on MySQL/MariaDB.
//!
//! These tests are `#[ignore]`d and opt-in — `cargo test` reports them as
//! ignored, so a green baseline never stands for "the live coverage ran":
//!
//! ```sh
//! cargo test --test row_editing_mysql_live -- --ignored
//! ```
//!
//! `KESTREL_TEST_MYSQL_URL` must point at a reachable MySQL/MariaDB; without one
//! the run fails instead of skipping. Container recipe:
//! `docs/adr-002-connectors.md` §4.
//!
//! What only a live server can prove: that MySQL's `information_schema`
//! reports a view as `VIEW` so the write is refused, that the driver hands back
//! the affected count from the OK packet, that a keyless anchor is checked
//! against real collation equality, and that its error text is MySQL's own.
//!
//! Every test uses its own table name because the suite runs in parallel.
//!
//! Two contracts these assertions lean on live where they are implemented:
//!
//! - compare-and-set and the refusal of an opaque, unknown or unparseable
//!   column (`docs/adr-012-null-binary-and-no-op-writes.md`);
//! - the atomic delete, whose keyless uniqueness proof runs inside the same
//!   transaction (`src-tauri/src/db/write.rs`'s module doc).

use kestrel_lib::db::{
    Cell, ConnectionConfig, Connector, ConnectorError, DeleteRowsRequest, EditValue,
    InsertRowRequest, TableCell, UpdateRowRequest, connect,
};

const MYSQL_URL_ENV: &str = "KESTREL_TEST_MYSQL_URL";

const START_MYSQL: &str = "\
docker run -d --name kestrel-mysql-test \
  -e MYSQL_ROOT_PASSWORD=kestrel -e MYSQL_DATABASE=kestrel_test \
  -e MYSQL_USER=kestrel -e MYSQL_PASSWORD=kestrel \
  -p 3307:3306 mysql:8";

const MYSQL_DSN: &str = "mysql://kestrel:kestrel@127.0.0.1:3307/kestrel_test";

fn url_to_config(url: &str) -> Option<ConnectionConfig> {
    let rest = url.strip_prefix("mysql://")?;
    let (auth, hostport_db) = rest.split_once('@').unwrap_or(("", rest));
    let hostport_db = hostport_db.strip_suffix('/').unwrap_or(hostport_db);
    let (hostport, database) = hostport_db.split_once('/')?;
    let (host, port) = match hostport.rsplit_once(':') {
        Some((host, port)) => (host.to_string(), port.parse().ok()?),
        None => (hostport.to_string(), 3306),
    };
    let (user, password) = match auth.split_once(':') {
        Some((user, password)) => (user.to_string(), password.to_string()),
        None => (auth.to_string(), String::new()),
    };
    Some(ConnectionConfig::MySql {
        host,
        port,
        user,
        password,
        database: database.to_string(),
    })
}

/// These DSNs end up in panic messages and, from there, in pasted bug reports,
/// so a panic may echo the endpoint but never the credentials.
fn redact_password(url: &str) -> String {
    match url.rsplit_once('@') {
        Some((_, endpoint)) => format!("mysql://***@{endpoint}"),
        None => "no @ in it".to_string(),
    }
}

/// Only reachable from `#[ignore]`d tests, so a missing engine must fail the run
/// the caller explicitly asked for instead of quietly counting as a pass.
fn live_connector() -> Box<dyn Connector> {
    let Ok(url) = std::env::var(MYSQL_URL_ENV) else {
        panic!(
            "{MYSQL_URL_ENV} is not set: this suite needs a live server.\n\
             {START_MYSQL}\n\
             export {MYSQL_URL_ENV}={MYSQL_DSN}\n\
             MariaDB: same, on port 3308. Exact command: docs/adr-002-connectors.md §4"
        );
    };
    let Some(config) = url_to_config(&url) else {
        panic!(
            "cannot parse {MYSQL_URL_ENV} ({}): expected mysql://user:pass@host:port/db",
            redact_password(&url)
        );
    };
    connect(config).unwrap_or_else(|err| {
        panic!(
            "MySQL/MariaDB at {MYSQL_URL_ENV} is unreachable: {err}\n\
             (a DSN without a port defaults to 3306; the containers of ADR-002 §4 are 3307 and 3308)"
        )
    })
}

fn values(pairs: &[(&str, EditValue)]) -> std::collections::BTreeMap<String, EditValue> {
    pairs
        .iter()
        .map(|(name, value)| (name.to_string(), value.clone()))
        .collect()
}

fn text(value: &str) -> EditValue {
    EditValue::Text(value.to_string())
}

/// `COUNT(*)` reaches the client as a string-typed protocol value, so the display
/// form is the only one that names the count for every engine.
fn count(connector: &mut dyn Connector, sql: &str) -> i64 {
    connector.execute(sql).expect("count rows").rows[0][0]
        .display()
        .parse()
        .expect("a COUNT(*) is a number")
}

fn display(cell: &TableCell) -> String {
    match cell {
        TableCell::Null => "NULL".to_string(),
        TableCell::Integer(value) => value.to_string(),
        TableCell::Real(value) => value.to_string(),
        TableCell::Text(value) => value.clone(),
        TableCell::Blob { byte_length } => format!("<blob: {byte_length} bytes>"),
    }
}

/// The first cell of every row of a single-column read, as text: what a table
/// held, read back instead of trusted from a count.
fn text_column(connector: &mut dyn Connector, sql: &str) -> Vec<String> {
    connector
        .execute(sql)
        .expect("read a text column")
        .rows
        .iter()
        .map(|row| match &row[0] {
            Cell::Text(value) => value.clone(),
            other => panic!("a text column, got {other:?}"),
        })
        .collect()
}

#[test]
#[ignore = "requires a live MySQL/MariaDB (KESTREL_TEST_MYSQL_URL)"]
fn mysql_writes_are_anchored_to_the_primary_key() {
    let mut connector = live_connector();
    let table = "kes6_write_t";
    connector
        .execute(&format!("DROP TABLE IF EXISTS {table}"))
        .expect("drop old table");
    connector
        .execute(&format!(
            "CREATE TABLE {table} (
                 id INT NOT NULL AUTO_INCREMENT PRIMARY KEY,
                 name VARCHAR(255) NOT NULL,
                 score DOUBLE,
                 quota INT NOT NULL DEFAULT 7,
                 UNIQUE KEY name_uq (name)
             )"
        ))
        .expect("create table");
    connector
        .execute(&format!(
            "INSERT INTO {table} (name, score) VALUES ('Ada', 1.5), ('Grace', 2.5)"
        ))
        .expect("seed rows");

    // Omitted columns are not written: the autoincrement key and the DEFAULT
    // are the engine's business, and the typed text is read as the column's type.
    let inserted = connector
        .insert_row(&InsertRowRequest {
            table: table.to_string(),
            values: values(&[("name", text("Edsger")), ("score", text("3.5"))]),
        })
        .expect("insert a keyed row");
    assert_eq!(inserted, 1);
    assert_eq!(
        count(&mut *connector, &format!("SELECT COUNT(*) FROM {table}")),
        3
    );
    assert_eq!(
        count(
            &mut *connector,
            &format!(
                "SELECT COUNT(*) FROM {table} WHERE name = 'Edsger' AND score = 3.5 AND quota = 7"
            )
        ),
        1
    );

    // The anchor is the key the grid showed, and it reaches exactly one row.
    let updated = connector
        .update_row(&UpdateRowRequest {
            table: table.to_string(),
            values: values(&[
                ("name", text("Ada Lovelace")),
                ("score", EditValue::Integer(9)),
            ]),
            anchor: values(&[("id", EditValue::Integer(1))]),
        })
        .expect("update by primary key");
    assert_eq!(updated, 1);
    assert_eq!(
        count(
            &mut *connector,
            &format!("SELECT COUNT(*) FROM {table} WHERE name = 'Ada Lovelace' AND score = 9")
        ),
        1
    );
    assert_eq!(
        count(
            &mut *connector,
            &format!("SELECT COUNT(*) FROM {table} WHERE name = 'Grace'")
        ),
        1,
        "the other row was not touched"
    );

    // A key that names nothing is a count of zero, not a failure.
    assert_eq!(
        connector
            .update_row(&UpdateRowRequest {
                table: table.to_string(),
                values: values(&[("name", text("ghost"))]),
                anchor: values(&[("id", EditValue::Integer(404))]),
            })
            .expect("update of an absent row"),
        0
    );

    // One statement per row, so the count is what the server really removed.
    let deleted = connector
        .delete_rows(&DeleteRowsRequest {
            table: table.to_string(),
            anchors: vec![
                values(&[("id", EditValue::Integer(1))]),
                values(&[("id", EditValue::Integer(2))]),
            ],
        })
        .expect("delete two rows by primary key");
    assert_eq!(deleted, 2);
    assert_eq!(
        count(&mut *connector, &format!("SELECT COUNT(*) FROM {table}")),
        1
    );

    connector
        .execute(&format!("DROP TABLE {table}"))
        .expect("drop table");
}

#[test]
#[ignore = "requires a live MySQL/MariaDB (KESTREL_TEST_MYSQL_URL)"]
fn mysql_counts_the_rows_an_update_matched_not_the_rows_it_changed() {
    let mut connector = live_connector();
    let table = "kes33_found_rows";
    connector
        .execute(&format!("DROP TABLE IF EXISTS {table}"))
        .expect("drop old table");
    connector
        .execute(&format!(
            "CREATE TABLE {table} (
                 id INT NOT NULL AUTO_INCREMENT PRIMARY KEY,
                 ratio DOUBLE NOT NULL
             )"
        ))
        .expect("create table");
    connector
        .execute(&format!("INSERT INTO {table} (ratio) VALUES (1.5)"))
        .expect("seed row");

    // The same number written another way. The write is correct and the stored
    // value is untouched, so a server counting *changed* rows answers 0 here —
    // and a 0 is what the UI turns into "nothing was saved".
    let updated = connector
        .update_row(&UpdateRowRequest {
            table: table.to_string(),
            values: values(&[("ratio", text("1.50"))]),
            anchor: values(&[("id", EditValue::Integer(1))]),
        })
        .expect("update a row to the value it already holds");
    assert_eq!(
        updated, 1,
        "an UPDATE reports the rows it matched, so re-writing the same value still counts"
    );
    assert_eq!(
        count(
            &mut *connector,
            &format!("SELECT COUNT(*) FROM {table} WHERE ratio = 1.5")
        ),
        1,
        "the write really did store the value: a 0 above must not be a silent no-op"
    );

    // A row the anchor names nothing for is still a 0, which is what lets the UI
    // tell "the row is gone" apart from "the write did not land".
    assert_eq!(
        connector
            .update_row(&UpdateRowRequest {
                table: table.to_string(),
                values: values(&[("ratio", text("2.5"))]),
                anchor: values(&[("id", EditValue::Integer(404))]),
            })
            .expect("update of an absent row"),
        0
    );

    connector
        .execute(&format!("DROP TABLE {table}"))
        .expect("drop table");
}

#[test]
#[ignore = "requires a live MySQL/MariaDB (KESTREL_TEST_MYSQL_URL)"]
fn mysql_reports_its_own_constraint_message_and_refuses_views() {
    let mut connector = live_connector();
    let table = "kes6_write_v";
    let view = "kes6_write_v_view";
    connector
        .execute(&format!("DROP VIEW IF EXISTS {view}"))
        .expect("drop old view");
    connector
        .execute(&format!("DROP TABLE IF EXISTS {table}"))
        .expect("drop old table");
    connector
        .execute(&format!(
            "CREATE TABLE {table} (
                 id INT NOT NULL AUTO_INCREMENT PRIMARY KEY,
                 name VARCHAR(255) NOT NULL,
                 UNIQUE KEY name_uq (name)
             )"
        ))
        .expect("create table");
    connector
        .execute(&format!("INSERT INTO {table} VALUES (1, 'Ada')"))
        .expect("seed row");
    connector
        .execute(&format!(
            "CREATE VIEW {view} AS SELECT id, name FROM {table}"
        ))
        .expect("create view");

    // The engine's own words, not a rewritten generic failure.
    let duplicate = connector
        .insert_row(&InsertRowRequest {
            table: table.to_string(),
            values: values(&[("name", text("Ada"))]),
        })
        .expect_err("the unique name is taken")
        .to_string();
    assert!(
        duplicate.contains("Duplicate entry") || duplicate.contains("1062"),
        "{duplicate}"
    );
    assert!(duplicate.contains("name_uq"), "{duplicate}");

    let not_null = connector
        .insert_row(&InsertRowRequest {
            table: table.to_string(),
            values: values(&[("name", EditValue::Null)]),
        })
        .expect_err("name is NOT NULL")
        .to_string();
    assert!(
        not_null.contains("Column 'name' cannot be null") || not_null.contains("1048"),
        "{not_null}"
    );

    // `information_schema` reports the view as a view, so the write is refused
    // before a statement is built.
    for message in [
        connector
            .insert_row(&InsertRowRequest {
                table: view.to_string(),
                values: values(&[("name", text("nope"))]),
            })
            .expect_err("insert into a view")
            .to_string(),
        connector
            .update_row(&UpdateRowRequest {
                table: view.to_string(),
                values: values(&[("name", text("nope"))]),
                anchor: values(&[("id", EditValue::Integer(1))]),
            })
            .expect_err("update a view")
            .to_string(),
        connector
            .delete_rows(&DeleteRowsRequest {
                table: view.to_string(),
                anchors: vec![values(&[("id", EditValue::Integer(1))])],
            })
            .expect_err("delete from a view")
            .to_string(),
    ] {
        assert!(message.contains("views are read-only"), "{message}");
    }

    assert_eq!(
        count(&mut *connector, &format!("SELECT COUNT(*) FROM {table}")),
        1
    );

    connector
        .execute(&format!("DROP VIEW {view}"))
        .expect("drop view");
    connector
        .execute(&format!("DROP TABLE {table}"))
        .expect("drop table");
}

#[test]
#[ignore = "requires a live MySQL/MariaDB (KESTREL_TEST_MYSQL_URL)"]
fn mysql_keyless_rows_are_only_written_when_the_whole_row_is_unique() {
    let mut connector = live_connector();
    let table = "kes6_write_k";
    connector
        .execute(&format!("DROP TABLE IF EXISTS {table}"))
        .expect("drop old table");
    connector
        .execute(&format!(
            "CREATE TABLE {table} (
                 label VARCHAR(255) NOT NULL,
                 value DOUBLE,
                 note VARCHAR(255)
             )"
        ))
        .expect("create table");
    connector
        .execute(&format!(
            "INSERT INTO {table} VALUES
                 ('dup', 2.0, NULL),
                 ('dup', 2.0, NULL),
                 ('unique', 3.0, NULL)"
        ))
        .expect("seed rows");

    let duplicate: &[(&str, EditValue)] = &[
        ("label", text("dup")),
        ("value", EditValue::Integer(2)),
        ("note", EditValue::Null),
    ];
    let message = connector
        .update_row(&UpdateRowRequest {
            table: table.to_string(),
            values: values(&[("note", text("rewritten"))]),
            anchor: values(duplicate),
        })
        .expect_err("a keyless anchor matching two rows must be refused")
        .to_string();
    assert!(message.contains("more than one row"), "{message}");

    // A row that is unique is writable, NULL included: the anchor names its NULL
    // columns with `IS NULL`, which is the spelling MySQL does have.
    let unique: &[(&str, EditValue)] = &[
        ("label", text("unique")),
        ("value", EditValue::Integer(3)),
        ("note", EditValue::Null),
    ];
    assert_eq!(
        connector
            .update_row(&UpdateRowRequest {
                table: table.to_string(),
                values: values(&[("note", text("written"))]),
                anchor: values(unique),
            })
            .expect("update the unique keyless row"),
        1
    );
    assert_eq!(
        count(
            &mut *connector,
            &format!("SELECT COUNT(*) FROM {table} WHERE note = 'written'")
        ),
        1
    );

    let written: &[(&str, EditValue)] = &[
        ("label", text("unique")),
        ("value", EditValue::Integer(3)),
        ("note", text("written")),
    ];
    assert_eq!(
        connector
            .delete_rows(&DeleteRowsRequest {
                table: table.to_string(),
                anchors: vec![values(written)],
            })
            .expect("delete the unique keyless row"),
        1
    );
    assert_eq!(
        count(&mut *connector, &format!("SELECT COUNT(*) FROM {table}")),
        2
    );

    connector
        .execute(&format!("DROP TABLE {table}"))
        .expect("drop table");
}

#[test]
#[ignore = "requires a live MySQL/MariaDB (KESTREL_TEST_MYSQL_URL)"]
fn mysql_column_types_drive_the_parse_and_odd_identifiers_stay_quoted() {
    let mut connector = live_connector();
    let table = "kes6_write_t_types";
    let odd = "kes6_write_odd\"table";
    // The odd table and column names carry MySQL's own quote character: a name
    // that ends the identifier it is written into unless the quote is doubled.
    let odd_id = "odd`\"id";
    let odd_name = "odd`\"name";
    connector
        .execute(&format!("DROP TABLE IF EXISTS `{odd}`"))
        .expect("drop old odd table");
    connector
        .execute(&format!("DROP TABLE IF EXISTS {table}"))
        .expect("drop old table");
    connector
        .execute(&format!(
            "CREATE TABLE {table} (
                 id INT NOT NULL AUTO_INCREMENT PRIMARY KEY,
                 label VARCHAR(255) NOT NULL,
                 point POINT,
                 ratio DECIMAL(10,3),
                 count_a BIGINT(20),
                 payload VARBINARY(255)
             )"
        ))
        .expect("create table");
    connector
        .execute(&format!(
            "CREATE TABLE `{odd}` (`odd``\"id` INT NOT NULL AUTO_INCREMENT PRIMARY KEY, `odd``\"name` VARCHAR(255) NOT NULL)"
        ))
        .expect("create odd table");

    // `VARCHAR` is text even when the value arrives as a number and `DECIMAL` is a
    // real. `BIGINT` takes the largest `i64` the wire model can carry, which is a
    // value a JavaScript number could not hold. The column is signed `BIGINT(20)`,
    // so the token it is compared against below is `i64::MAX` and not the unsigned
    // spelling of it.
    assert_eq!(
        connector
            .insert_row(&InsertRowRequest {
                table: table.to_string(),
                values: values(&[
                    ("label", EditValue::Integer(7)),
                    ("ratio", text("2.500")),
                    ("count_a", EditValue::Integer(i64::MAX)),
                ]),
            })
            .expect("insert typed values"),
        1
    );
    assert_eq!(
        count(
            &mut *connector,
            &format!(
                "SELECT COUNT(*) FROM {table} WHERE label = '7' AND count_a = 9223372036854775807"
            )
        ),
        1
    );
    assert_eq!(
        count(
            &mut *connector,
            &format!("SELECT COUNT(*) FROM {table} WHERE ratio = 2.5")
        ),
        1
    );

    // A value the column cannot hold is refused by the parse, naming the column.
    let wrong_type = connector
        .update_row(&UpdateRowRequest {
            table: table.to_string(),
            values: values(&[("count_a", text("not a number"))]),
            anchor: values(&[("id", EditValue::Integer(1))]),
        })
        .expect_err("count_a is an integer")
        .to_string();
    assert!(wrong_type.contains("'count_a'"), "{wrong_type}");
    assert!(wrong_type.contains("an integer"), "{wrong_type}");

    let spatial = connector
        .update_row(&UpdateRowRequest {
            table: table.to_string(),
            values: values(&[("point", text("not a point"))]),
            anchor: values(&[("id", EditValue::Integer(1))]),
        })
        .expect_err("a spatial column cannot be written")
        .to_string();
    assert!(spatial.contains("'point'"), "{spatial}");
    assert!(spatial.contains("binary/spatial column"), "{spatial}");

    connector
        .execute(&format!(
            "UPDATE {table} SET payload = 'plain text' WHERE id = 1"
        ))
        .expect("seed a varbinary holding valid utf-8");
    let tree = connector.schema().expect("introspect the types table");
    let types = tree
        .objects
        .iter()
        .find(|object| object.name == table)
        .expect("the types table");
    let payload = types
        .columns
        .iter()
        .find(|column| column.name == "payload")
        .expect("the payload column");
    assert!(
        payload.binary,
        "a VARBINARY is opaque whatever it holds: {payload:?}"
    );
    assert_eq!(payload.data_type, "varbinary(255)");
    assert!(
        types
            .columns
            .iter()
            .find(|column| column.name == "point")
            .expect("the point column")
            .binary,
        "a spatial column is opaque too"
    );

    let refused_binary = connector
        .update_row(&UpdateRowRequest {
            table: table.to_string(),
            values: values(&[("payload", text("more text"))]),
            anchor: values(&[("id", EditValue::Integer(1))]),
        })
        .expect_err("a varbinary column cannot be written")
        .to_string();
    assert!(refused_binary.contains("'payload'"), "{refused_binary}");
    assert!(
        refused_binary.contains("binary/spatial column"),
        "{refused_binary}"
    );

    // The embedded quote in the table and column names is data, not syntax.
    assert_eq!(
        connector
            .insert_row(&InsertRowRequest {
                table: odd.to_string(),
                values: values(&[(odd_name, text("quoted value"))]),
            })
            .expect("insert through embedded quotes"),
        1
    );
    assert_eq!(
        connector
            .update_row(&UpdateRowRequest {
                table: odd.to_string(),
                values: values(&[(odd_name, text("renamed"))]),
                anchor: values(&[(odd_id, EditValue::Integer(1))]),
            })
            .expect("update through embedded quotes"),
        1
    );
    assert_eq!(
        connector
            .delete_rows(&DeleteRowsRequest {
                table: odd.to_string(),
                anchors: vec![values(&[(odd_id, EditValue::Integer(1))])],
            })
            .expect("delete through embedded quotes"),
        1
    );
    assert!(
        connector
            .list_objects()
            .expect("list objects")
            .contains(&odd.to_string()),
        "the odd name is still one table"
    );

    // The grid's own view of the table, to prove the stored values are what the
    // grid will report back. Compared by display form: the page read goes through
    // the text protocol, which decodes every column to bytes, so MySQL hands an
    // `INT` back as text where SQLite hands back a typed cell.
    let page = connector
        .table_page(&kestrel_lib::db::TablePageRequest {
            table: table.to_string(),
            offset: 0,
            limit: 10,
            sort: None,
            filters: Vec::new(),
        })
        .expect("page after the writes");
    assert_eq!(page.total_rows, 1);
    assert_eq!(display(&page.rows[0][0]), "1");
    assert_eq!(display(&page.rows[0][1]), "7");
    assert_eq!(
        display(&page.rows[0][5]),
        "plain text",
        "the page read hands a VARBINARY's valid UTF-8 back as text: the value cannot decide editability"
    );

    connector
        .execute(&format!("DROP TABLE `{odd}`"))
        .expect("drop odd table");
    connector
        .execute(&format!("DROP TABLE {table}"))
        .expect("drop table");
}

#[test]
#[ignore = "requires a live MySQL/MariaDB (KESTREL_TEST_MYSQL_URL)"]
fn mysql_strict_mode_refuses_a_value_its_column_type_cannot_hold() {
    let mut connector = live_connector();
    let table = "kes28_strict_t";
    connector
        .execute(&format!("DROP TABLE IF EXISTS {table}"))
        .expect("drop old table");
    connector
        .execute(&format!(
            "CREATE TABLE {table} (
                 id INT NOT NULL PRIMARY KEY,
                 mood ENUM('happy','sad') NOT NULL,
                 tags SET('a','b'),
                 doc JSON
             )"
        ))
        .expect("create table");
    connector
        .execute(&format!(
            "INSERT INTO {table} (id, mood, tags, doc) VALUES (1, 'happy', 'a', '{{\"k\": 1}}')"
        ))
        .expect("seed row");

    for (column, invalid) in [("mood", "angry"), ("tags", "z"), ("doc", "not json")] {
        let error = connector
            .update_row(&UpdateRowRequest {
                table: table.to_string(),
                values: values(&[(column, text(invalid))]),
                anchor: values(&[("id", EditValue::Integer(1))]),
            })
            .expect_err("strict mode refuses the value");
        assert!(
            matches!(error, ConnectorError::MySql(_)),
            "the engine's own error travels, not a rewritten one: {error:?}"
        );
        assert!(
            error.to_string().contains(column),
            "'{column}' names the column that refused the value: {error}"
        );
    }

    let stored: Vec<String> = connector
        .execute(&format!("SELECT mood, tags, doc FROM {table} WHERE id = 1"))
        .expect("read the row back")
        .rows
        .iter()
        .flat_map(|row| row.iter().map(|cell| cell.display()))
        .collect();
    assert_eq!(stored[0], "happy", "no silent NULL or text: {stored:?}");
    assert_eq!(stored[1], "a", "no silent NULL or text: {stored:?}");
    assert!(
        stored[2].contains('k') && !stored[2].contains("not json"),
        "the stored JSON is the one that was there: {stored:?}"
    );

    connector
        .execute(&format!("DROP TABLE {table}"))
        .expect("drop table");
}

#[test]
#[ignore = "requires a live MySQL/MariaDB (KESTREL_TEST_MYSQL_URL)"]
fn mysql_multi_row_delete_is_all_or_nothing_when_a_foreign_key_refuses_it() {
    let mut connector = live_connector();
    let table = "kes29_p";
    let child = "kes29_c";
    for statement in [
        format!("DROP TABLE IF EXISTS {child}"),
        format!("DROP TABLE IF EXISTS {table}"),
        format!("CREATE TABLE {table} (id INT NOT NULL PRIMARY KEY, name VARCHAR(255) NOT NULL)"),
        format!(
            "CREATE TABLE {child} (
                 id INT NOT NULL PRIMARY KEY,
                 parent_id INT NOT NULL,
                 CONSTRAINT {child}_fk FOREIGN KEY (parent_id) REFERENCES {table}(id)
             )"
        ),
        format!("INSERT INTO {table} VALUES (1, 'p1'), (2, 'p2'), (3, 'p3')"),
        format!("INSERT INTO {child} VALUES (1, 2)"),
    ] {
        connector.execute(&statement).expect("seed the keyed pair");
    }

    let message = connector
        .delete_rows(&DeleteRowsRequest {
            table: table.to_string(),
            anchors: vec![
                values(&[("id", EditValue::Integer(1))]),
                values(&[("id", EditValue::Integer(2))]),
                values(&[("id", EditValue::Integer(3))]),
            ],
        })
        .expect_err("a child row blocks the delete of its parent")
        .to_string();
    assert!(message.contains("no row was deleted"), "{message}");
    assert_eq!(
        message.matches("no row was deleted").count(),
        1,
        "the rollback prefix reads once, not once per wrapping layer: {message}"
    );
    assert!(
        message.contains("foreign key") || message.contains("1451"),
        "the engine's own reason: {message}"
    );
    assert_eq!(
        text_column(
            &mut *connector,
            &format!("SELECT name FROM {table} ORDER BY id")
        ),
        vec!["p1".to_string(), "p2".to_string(), "p3".to_string()],
        "the whole delete rolled back, content read back rather than counted"
    );

    assert_eq!(
        connector
            .delete_rows(&DeleteRowsRequest {
                table: table.to_string(),
                anchors: vec![
                    values(&[("id", EditValue::Integer(1))]),
                    values(&[("id", EditValue::Integer(3))]),
                ],
            })
            .expect("delete the two unreferenced parents"),
        2
    );
    assert_eq!(
        count(&mut *connector, &format!("SELECT COUNT(*) FROM {table}")),
        1
    );

    connector
        .execute(&format!("DROP TABLE {child}"))
        .expect("drop child");
    connector
        .execute(&format!("DROP TABLE {table}"))
        .expect("drop table");
}

#[test]
#[ignore = "requires a live MySQL/MariaDB (KESTREL_TEST_MYSQL_URL)"]
fn mysql_keyless_multi_row_delete_is_all_or_nothing_when_a_foreign_key_refuses_it() {
    let mut connector = live_connector();
    let table = "kes29_kp";
    let child = "kes29_kc";
    for statement in [
        format!("DROP TABLE IF EXISTS {child}"),
        format!("DROP TABLE IF EXISTS {table}"),
        format!("CREATE TABLE {table} (label VARCHAR(255) NOT NULL UNIQUE, note VARCHAR(255))"),
        format!(
            "CREATE TABLE {child} (
                 id INT NOT NULL PRIMARY KEY,
                 parent_label VARCHAR(255) NOT NULL,
                 CONSTRAINT {child}_fk FOREIGN KEY (parent_label) REFERENCES {table}(label)
             )"
        ),
        format!("INSERT INTO {table} VALUES ('p1', 'n1'), ('p2', 'n2'), ('p3', 'n3')"),
        format!("INSERT INTO {child} VALUES (1, 'p2')"),
    ] {
        connector
            .execute(&statement)
            .expect("seed the keyless pair");
    }

    let message = connector
        .delete_rows(&DeleteRowsRequest {
            table: table.to_string(),
            anchors: vec![
                values(&[("label", text("p1")), ("note", text("n1"))]),
                values(&[("label", text("p2")), ("note", text("n2"))]),
                values(&[("label", text("p3")), ("note", text("n3"))]),
            ],
        })
        .expect_err("a child row blocks the keyless delete")
        .to_string();
    assert!(message.contains("no row was deleted"), "{message}");
    assert_eq!(
        message.matches("no row was deleted").count(),
        1,
        "the rollback prefix reads once, not once per wrapping layer: {message}"
    );
    assert!(
        message.contains("foreign key") || message.contains("1451"),
        "the engine's own reason: {message}"
    );
    assert_eq!(
        text_column(
            &mut *connector,
            &format!("SELECT label FROM {table} ORDER BY label")
        ),
        vec!["p1".to_string(), "p2".to_string(), "p3".to_string()],
        "the whole keyless delete rolled back, read back by content"
    );

    assert_eq!(
        connector
            .delete_rows(&DeleteRowsRequest {
                table: table.to_string(),
                anchors: vec![
                    values(&[("label", text("p1")), ("note", text("n1"))]),
                    values(&[("label", text("p3")), ("note", text("n3"))]),
                ],
            })
            .expect("delete the two unreferenced keyless parents"),
        2
    );
    assert_eq!(
        count(&mut *connector, &format!("SELECT COUNT(*) FROM {table}")),
        1
    );

    connector
        .execute(&format!("DROP TABLE {child}"))
        .expect("drop child");
    connector
        .execute(&format!("DROP TABLE {table}"))
        .expect("drop table");
}

/// The locking uniqueness read runs inside the delete's transaction, so a later
/// anchor that matches two rows undoes the earlier anchor's delete.
#[test]
#[ignore = "requires a live MySQL/MariaDB (KESTREL_TEST_MYSQL_URL)"]
fn mysql_keyless_uniqueness_refusal_rolls_the_earlier_delete_back() {
    let mut connector = live_connector();
    let table = "kes29_kup";
    for statement in [
        format!("DROP TABLE IF EXISTS {table}"),
        format!("CREATE TABLE {table} (label VARCHAR(255) NOT NULL, note VARCHAR(255))"),
        format!("INSERT INTO {table} VALUES ('unique','n1'), ('dup','n2'), ('dup','n2')"),
    ] {
        connector
            .execute(&statement)
            .expect("seed the keyless table");
    }

    let message = connector
        .delete_rows(&DeleteRowsRequest {
            table: table.to_string(),
            anchors: vec![
                values(&[("label", text("unique")), ("note", text("n1"))]),
                values(&[("label", text("dup")), ("note", text("n2"))]),
            ],
        })
        .expect_err("the second anchor matches two rows")
        .to_string();
    assert!(message.contains("no row was deleted"), "{message}");
    assert!(message.contains("more than one row"), "{message}");
    assert_eq!(
        text_column(
            &mut *connector,
            &format!("SELECT label FROM {table} ORDER BY label")
        ),
        vec!["dup".to_string(), "dup".to_string(), "unique".to_string()],
        "the first anchor's row was rolled back with the second anchor's refusal"
    );

    connector
        .execute(&format!("DROP TABLE {table}"))
        .expect("drop table");
}
