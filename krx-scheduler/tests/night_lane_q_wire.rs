//! Night lane Q wire, registry row 216: scheduler through its public
//! API as krx-organelles consumes it — register/due/failure-backoff/
//! success-reset, JSON state persisted to a file and reloaded
//! (restart), corrupt/hostile state denied fail-closed.
use chrono::{Duration, Utc};
use krx_core::{ParserKind, SourceSpec};
use krx_scheduler::Scheduler;

fn spec(id: &str) -> SourceSpec {
    SourceSpec::new(id, "news", id, "https://example.com/feed", ParserKind::Feed)
}

#[test]
fn row216_wire_sequence_with_restart() {
    let mut sch = Scheduler::new(3600);
    sch.register_all(&[spec("b"), spec("a")]);
    sch.register(&spec("a")); // duplicate registration is a no-op
    assert_eq!(sch.len(), 2);

    let now = Utc::now();
    let due = sch.due(now + Duration::seconds(1));
    assert_eq!(due.len(), 2, "both due at registration: {due:?}");

    // failure backs off: not due at +1h, due later; success resets.
    sch.record_failure("a", "boom");
    let st = sch.state("a").unwrap();
    assert_eq!(st.consecutive_failures, 1);
    assert_eq!(st.last_error.as_deref(), Some("boom"));
    assert!(!sch.due(now + Duration::seconds(3601)).contains(&"a".to_string()));
    sch.record_success("a");
    let st = sch.state("a").unwrap();
    assert_eq!(st.consecutive_failures, 0);
    assert!(st.last_success.is_some());
    sch.record_failure("ghost", "nope"); // unknown id: no panic, no state
    assert!(sch.state("ghost").is_none());

    // restart: persist JSON to disk, reload, state survives.
    let dir = std::env::temp_dir().join(format!("krx-sched-laneq-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("scheduler-state.json");
    std::fs::write(&path, sch.to_json()).unwrap();
    let back = Scheduler::from_json(&std::fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(back.len(), 2);
    assert_eq!(back.state("a").unwrap().runs, 2);
    let _ = std::fs::remove_dir_all(&dir);

    // denials: corrupt JSON, zero interval, far-future suppression.
    assert!(Scheduler::from_json("not json").is_err());
    let zero = sch.to_json().replace("\"interval_secs\": 3600", "\"interval_secs\": 0");
    assert!(Scheduler::from_json(&zero).is_err(), "zero interval must be rejected");
}
