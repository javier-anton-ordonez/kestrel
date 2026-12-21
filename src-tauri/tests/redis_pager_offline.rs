//! Offline pager tests for the Redis connector: a fake RESP server on an
//! ephemeral localhost port answers the connection handshake and one command,
//! so the "a page click must never re-run a write" gate runs without a
//! redis-server (none is installed on the dev machine; the live suites stay
//! `#[ignore]`). The live recipe is in `docs/adr-002-connectors.md` §4.

use std::io::{Read, Write};
use std::net::TcpListener;
use std::thread;
use std::time::Duration;

use kestrel_lib::db::{ConnectionConfig, Connector, connect};

const ELEMENTS: usize = 1500;

fn array_reply() -> String {
    let mut reply = format!("*{ELEMENTS}\r\n");
    for index in 0..ELEMENTS {
        let value = index.to_string();
        reply.push_str(&format!("${}\r\n{value}\r\n", value.len()));
    }
    reply
}

fn parse_line<'a>(buffer: &'a [u8], cursor: &mut usize) -> Option<&'a str> {
    let rest = buffer.get(*cursor..)?;
    let end = rest.windows(2).position(|pair| pair == b"\r\n")?;
    let line = std::str::from_utf8(&rest[..end]).ok()?;
    *cursor += end + 2;
    Some(line)
}

fn parse_command(buffer: &[u8]) -> Option<(Vec<String>, usize)> {
    if buffer.first() != Some(&b'*') {
        return None;
    }
    let mut cursor = 0usize;
    let count: usize = parse_line(buffer, &mut cursor)?
        .strip_prefix('*')?
        .parse()
        .ok()?;
    let mut tokens = Vec::with_capacity(count);
    for _ in 0..count {
        let length: usize = parse_line(buffer, &mut cursor)?
            .strip_prefix('$')?
            .parse()
            .ok()?;
        let start = cursor;
        let end = start.checked_add(length)?;
        if buffer.len() < end + 2 {
            return None;
        }
        tokens.push(String::from_utf8_lossy(&buffer[start..end]).into_owned());
        cursor = end + 2;
    }
    Some((tokens, cursor))
}

fn serve_once() -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind ephemeral port");
    let port = listener.local_addr().expect("local addr").port();
    thread::spawn(move || {
        let (mut stream, _) = listener.accept().expect("accept");
        let _ = stream.set_read_timeout(Some(Duration::from_secs(10)));
        let reply = array_reply();
        let mut buffer: Vec<u8> = Vec::new();
        let mut chunk = [0u8; 4096];
        loop {
            let read = match stream.read(&mut chunk) {
                Ok(0) | Err(_) => return,
                Ok(read) => read,
            };
            buffer.extend_from_slice(&chunk[..read]);
            while let Some((command, consumed)) = parse_command(&buffer) {
                buffer.drain(..consumed);
                let answer = if command[0].eq_ignore_ascii_case("CLIENT") {
                    "+OK\r\n".to_string()
                } else {
                    reply.clone()
                };
                if stream.write_all(answer.as_bytes()).is_err() {
                    return;
                }
            }
        }
    });
    port
}

fn connector_on(port: u16) -> Box<dyn Connector> {
    connect(ConnectionConfig::Redis {
        host: "127.0.0.1".to_string(),
        port,
        password: None,
        db_index: 0,
    })
    .expect("the fake server accepts the connection")
}

#[test]
fn a_mutating_command_that_returns_an_array_reports_no_next_block() {
    let mut connector = connector_on(serve_once());

    let window = connector
        .execute_window("LPOP queue 1500", 0, 1000)
        .expect("the fake server answers");

    assert_eq!(
        window.result.rows.len(),
        1000,
        "the first block holds one page"
    );
    assert!(
        !window.has_more,
        "the elements were popped by this very run, so a next page would pop again"
    );
}

#[test]
fn a_read_command_that_returns_an_array_still_reports_its_next_block() {
    let mut connector = connector_on(serve_once());

    let window = connector
        .execute_window("LRANGE queue 0 -1", 0, 1000)
        .expect("the fake server answers");

    assert_eq!(
        window.result.rows.len(),
        1000,
        "the first block holds one page"
    );
    assert!(
        window.has_more,
        "a read-only command keeps its next block, so the read pager does not regress"
    );
}
