//! The expressions are those of programs that read the logs of NGINX today: attack-monitor
//! (`backend/parsers.py`, `backend/visits.py`) and its filters for fail2ban.

use regex::Regex;
use time::{Date, Month, UtcOffset};

use super::*;

const IPV4: &str = r"(?:\d{1,3}\.){3}\d{1,3}";

/// A usual record after this change.
pub fn record(change: impl FnOnce(&mut Record)) -> Record {
    let mut record = Record {
        time: "2026-12-18T08:05:00Z".into(),
        client: [192, 0, 2, 1].into(),
        listener: "https".into(),
        tls: None,
        protocol: "HTTP/1.1".into(),
        method: "GET".into(),
        host: Some("3lis.de".into()),
        path: "/".into(),
        query: None,
        site: "3lis.de".into(),
        upstream: None,
        status: Some(200),
        cache: None,
        bytes: 12,
        duration_ms: 3,
        complete: true,
        error: None,
        referer: None,
        user_agent: None,
        log_query: true,
        min_rate: crate::pace::MinRate::default(),
        idle: std::time::Duration::ZERO,
        is_personal: false,
        admission: None,
        slot: None,
        started: Instant::now(),
        metrics: Metrics::new(crate::clients::Clients::default()),
        logs: Arc::default(),
    };
    change(&mut record);
    record
}

fn time(offset_hours: i8) -> OffsetDateTime {
    let date = Date::from_calendar_date(2026, Month::December, 8).unwrap();
    let offset = UtcOffset::from_hms(offset_hours, 0, 0).unwrap();
    date.with_hms(9, 5, 0).unwrap().assume_offset(offset)
}

/// What a client sends to break the line.
fn hostile() -> Record {
    record(|record| {
        record.path = "/a\"b".into();
        record.query = Some("id=1'%20union%20select&token=geheim".into());
        record.referer = Some("https://a.example/\"?sid=geheim".into());
        record.user_agent = Some("x\" 200 \"\\\r\n192.0.2.9 - - ü".into());
        record.status = None;
    })
}

#[test]
fn combined_lines_are_those_of_nginx() {
    let line = |mut record: Record, offset| {
        record.hide_secrets();
        format::combined(&record, time(offset))
    };
    assert_eq!(
        line(record(|_| {}), 1),
        "192.0.2.1 - - [08/Dec/2026:09:05:00 +0100] \"GET / HTTP/1.1\" 200 12 \"-\" \"-\""
    );
    assert_eq!(
        line(hostile(), -5),
        "192.0.2.1 - - [08/Dec/2026:09:05:00 -0500] \
         \"GET /a\\x22b?id=1'%20union%20select&token=*** HTTP/1.1\" 499 12 \
         \"https://a.example/\\x22?sid=***\" \
         \"x\\x22 200 \\x22\\x5C\\x0D\\x0A192.0.2.9 - - \\xC3\\xBC\""
    );
}

#[test]
fn json_lines_stay_single_lines() {
    let mut record = hostile();
    record.hide_secrets();
    let line = serde_json::to_string(&record).unwrap();
    assert_eq!(
        line,
        "{\"time\":\"2026-12-18T08:05:00Z\",\"client\":\"192.0.2.1\",\"listener\":\"https\",\
         \"protocol\":\"HTTP/1.1\",\"method\":\"GET\",\"host\":\"3lis.de\",\"path\":\"/a\\\"b\",\
         \"query\":\"id=1'%20union%20select&token=***\",\"upstream\":null,\"status\":null,\
         \"bytes\":12,\"duration_ms\":3,\"complete\":true,\
         \"referer\":\"https://a.example/\\\"?sid=***\",\
         \"user_agent\":\"x\\\" 200 \\\"\\\\\\r\\n192.0.2.9 - - ü\"}"
    );
}

#[test]
fn sites_can_keep_queries_out_of_the_log() {
    let mut record = hostile();
    record.log_query = false;
    record.hide_secrets();
    assert_eq!(record.query, None);
    assert_eq!(record.referer.as_deref(), Some("https://a.example/\""));
}

#[test]
fn long_texts_are_cut_off() {
    assert_eq!(shortened(b"abc", 3), "abc");
    assert_eq!(shortened(b"abcd", 3), "abc...");
    assert_eq!(shortened("aü".as_bytes(), 2), "a\u{fffd}...");

    let request = Request::builder()
        .uri(format!("/{0}?{0}", "x".repeat(20_000)))
        .header(USER_AGENT, "u".repeat(20_000))
        .header(REFERER, "r".repeat(20_000));
    let request = request.body(()).unwrap();
    let cut = |text: &str, most: usize| text.len() == most + 3 && text.ends_with("...");
    let uri = request.uri();
    assert!(cut(
        &shortened(uri.path().as_bytes(), LONGEST_ADDRESS),
        LONGEST_ADDRESS
    ));
    let agent = request.headers()[USER_AGENT].as_bytes();
    assert!(cut(&shortened(agent, LONGEST_HEADER), LONGEST_HEADER));
}

#[test]
fn attack_monitor_understands_the_access_log() {
    let access = Regex::new(&format!(
        r#"^({IPV4}) \S+ \S+ \[([^\]]+)\] "(\S+) (\S+)[^"]*" (\d{{3}}) \S+ "[^"]*" "([^"]*)""#
    ));
    let visits = Regex::new(
        r#"^(\S+) \S+ \S+ \[([^\]]+)\] "(\S+) (\S+)[^"]*" (\d{3}) \S+ "([^"]*)" "([^"]*)""#,
    );
    let line = format::combined(&hostile(), time(1));
    let found = access.unwrap().captures(&line).unwrap();
    assert_eq!(&found[1], "192.0.2.1");
    assert_eq!(&found[2], "08/Dec/2026:09:05:00 +0100");
    assert_eq!(&found[3], "GET");
    assert!(found[4].contains("union%20select"));
    assert_eq!(&found[5], "499");
    assert!(found[6].starts_with("x\\x22 200 ") && found[6].ends_with("\\xC3\\xBC"));
    let found = visits.unwrap().captures(&line).unwrap();
    assert!(found[6].starts_with("https://a.example/"));

    let botsearch = Regex::new(&format!(
        r#"^{IPV4} .*"(GET|POST|HEAD).*(?:\.env|\.git|union.*select).*""#
    ));
    assert!(botsearch.unwrap().is_match(&line));
}

#[test]
fn attack_monitor_and_fail2ban_understand_the_error_log() {
    let errors = format!(r"^(\d{{4}}/\d\d/\d\d \d\d:\d\d:\d\d) .*client: ({IPV4})");
    let errors = Regex::new(&errors).unwrap();
    let fields = |line: &str| {
        let found = errors.captures(line).unwrap();
        (found[1].to_owned(), found[2].to_owned())
    };
    let expected = ("2026/12/08 09:05:00".to_owned(), "192.0.2.1".to_owned());

    let record = record(|record| {
        record.path = "/client:%20192.0.2.9".into();
        record.referer = Some("client: 192.0.2.9".into());
        record.host = Some("client: 192.0.2.9".into());
    });
    let line = format::limited(&record, time(1));
    assert_eq!(fields(&line), expected);
    assert!(!line.contains("192.0.2.9"));
    let filter = format!("limiting requests, excess:.* by zone.*client: {IPV4}");
    assert!(Regex::new(&filter).unwrap().is_match(&line), "{line}");

    let line = format::handshake_failed("got (nothing)\n", record.client, time(1));
    assert_eq!(fields(&line), expected);
    assert!(line.contains("SSL_do_handshake") && !line.contains('\n'));
    let reason = Regex::new(r"routines::([^)]+)\)").unwrap();
    assert_eq!(&reason.captures(&line).unwrap()[1], "got nothing\\x0A");
}
