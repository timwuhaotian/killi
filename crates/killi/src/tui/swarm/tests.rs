use super::*;

fn unstyled(line: &str) -> String {
    let mut out = String::new();
    let mut chars = line.chars();
    while let Some(c) = chars.next() {
        if c == '\x1b' {
            chars.by_ref().find(char::is_ascii_alphabetic);
        } else {
            out.push(c);
        }
    }
    out
}

fn swarm(count: usize) -> Swarm {
    Swarm::new(
        "call_1".into(),
        "Review PRs batch 1".into(),
        (1..=count).map(|n| format!("PR {}", 1500 + n)).collect(),
    )
}

#[test]
fn paused_swarm_keeps_member_progress_and_freezes_timers() {
    let mut s = swarm(4);
    s.finish(0, false);
    s.call(1, "bash make");
    s.call(1, "bash make test");
    s.retry(1, 2, Duration::from_secs(32), "HTTP 429");
    s.call(2, "read src/lib.rs");
    s.finish(2, true);
    s.pause();
    let paused = s.paused_at.unwrap();
    s.started = paused - Duration::from_secs(75);
    s.members[1].started = Some(paused - Duration::from_secs(12));
    s.pause();
    assert!(s.unfinished());
    assert_eq!(s.paused_at, Some(paused));
    assert_eq!(s.members[1].ended, Some(paused));
    for width in [60, 80, 118] {
        let rows = s.rows(width, 0, 12);
        assert_eq!(rows, s.rows(width, 1, 12));
        assert_eq!(rows.len(), 5);
        assert!(rows.iter().all(|r| text::width(r) <= width));
        let rows: Vec<_> = rows.iter().map(|r| unstyled(r)).collect();
        assert!(rows[0].contains("swarm paused · /swarm resume"));
        assert!(rows[0].contains("2/4 done"));
        assert!(!rows[0].contains("running"));
        assert!(rows[1].starts_with("  ✓ PR 1501"));
        assert!(rows[2].starts_with("  Ⅱ PR 1502"));
        assert!(rows[2].contains("12s · 2 calls"));
        assert!(rows[2].ends_with("$ make test"));
        assert!(!rows[2].contains("retry"));
        assert!(rows[3].starts_with("  ✗ PR 1503"));
        assert!(rows[4].starts_with("  ○ PR 1504"));
    }
    let header = unstyled(&s.rows(118, 0, 12)[0]);
    assert!(header.contains("Review PRs batch 1"));
    assert!(header.contains("1 failed · 1m15s"));
}

#[test]
fn paused_big_swarm_keeps_the_strip_and_overflow_static() {
    let mut s = swarm(128);
    s.finish(0, false);
    for n in 1..20 {
        s.call(n, "bash make");
    }
    s.pause();
    for width in [60, 80, 118] {
        let rows = s.rows(width, 0, 8);
        assert_eq!(rows, s.rows(width, 3, 8));
        assert_eq!(rows.len(), 8);
        assert!(rows.iter().all(|r| text::width(r) <= width));
        let header = unstyled(&rows[0]);
        assert!(header.contains("/swarm resume") && header.contains("1/128 done"));
        assert!(unstyled(&rows[1]).starts_with("  ✓ⅡⅡ"));
        assert!(unstyled(&rows[6]).ends_with("$ make"));
        assert!(unstyled(&rows[7]).ends_with("more paused"));
    }
}

#[test]
fn header_counts_what_has_started_finished_and_failed() {
    let mut s = swarm(5);
    assert!(unstyled(&s.rows(100, 0, 12)[0]).contains("0/5 done · 5 queued"));
    s.call(0, "bash cargo test");
    s.call(1, "read src/lib.rs");
    s.call(2, "grep -n x");
    s.finish(0, false);
    s.finish(1, true);
    let header = unstyled(&s.rows(100, 0, 12)[0]);
    assert!(
        header.contains("2/5 done · 1 running · 2 queued · 1 failed"),
        "{header}"
    );
    assert!(header.contains("swarm Review PRs batch 1"), "{header}");
    let narrower = unstyled(&s.rows(80, 0, 12)[0]);
    assert!(
        narrower.contains("swarm Review PRs batch 1")
            && narrower.contains("2/5 done · 1 running · 1 failed"),
        "{narrower}"
    );
}

#[test]
fn every_subagent_has_a_row_with_its_state_and_work() {
    let mut s = swarm(4);
    s.call(0, "bash cargo test");
    s.call(0, "bash npm run build");
    s.call(1, "read src/lib.rs");
    s.finish(1, false);
    let rows: Vec<String> = s.rows(80, 0, 12).iter().map(|r| unstyled(r)).collect();
    assert_eq!(rows.len(), 5);
    assert!(
        rows[1].starts_with("  ◐ PR 1501")
            && rows[1].contains("2 calls")
            && rows[1].ends_with("$ npm run build"),
        "{}",
        rows[1]
    );
    assert!(
        rows[2].starts_with("  ✓ PR 1502")
            && rows[2].contains("1 call")
            && !rows[2].contains("read"),
        "{}",
        rows[2]
    );
    assert!(
        rows[3].starts_with("  ○ PR 1503") && !rows[3].contains("call"),
        "{}",
        rows[3]
    );
}

#[test]
fn a_waiting_member_shows_the_retry_it_waits_on() {
    let mut s = swarm(3);
    s.call(0, "read src/lib.rs");
    s.retry(
        0,
        2,
        Duration::from_secs(32),
        "HTTP 429 Too Many Requests: {\"error\":{\"message\":\"slow down\"}}",
    );
    for width in [118, 80, 60] {
        let rows: Vec<String> = s.rows(width, 0, 12).iter().map(|r| unstyled(r)).collect();
        assert!(rows[1].contains("⚠ retry 2 in 32s"), "{width}: {}", rows[1]);
        assert!(text::width(&rows[1]) <= width, "{width}: {}", rows[1]);
    }

    let row = unstyled(&s.rows(118, 0, 12)[1]);
    assert!(
        row.contains("⚠ retry 2 in 32s · HTTP 429: slow down"),
        "{row}"
    );

    s.call(0, "bash make");
    let row = unstyled(&s.rows(100, 0, 12)[1]);
    assert!(row.contains("$ make") && !row.contains("retry"), "{row}");
}

#[test]
fn a_big_swarm_is_a_strip_and_the_working_rows_within_the_budget() {
    let mut s = swarm(128);
    for n in 0..20 {
        s.call(n, "bash make");
        if n < 6 {
            s.finish(n, false);
        }
    }
    for width in [118, 80, 60] {
        let rows = s.rows(width, 1, 12);
        assert!(rows.len() <= 12, "{width}: {} rows", rows.len());
        assert!(rows.iter().all(|r| text::width(r) <= width), "{width}");
        let strip: usize = rows[1..]
            .iter()
            .map(|r| unstyled(r))
            .take_while(|r| !r.contains(" call"))
            .map(|r| r.trim().chars().count())
            .sum();
        assert_eq!(strip, 128.min((width - 4) * STRIP_ROWS), "{width}");
        let last = unstyled(rows.last().unwrap());
        assert!(last.contains("more working"), "{width}: {last}");
    }
}

#[test]
fn the_header_keeps_its_count_in_a_narrow_window() {
    let mut s = swarm(30);
    s.call(0, "bash make");
    s.finish(0, true);
    let header = unstyled(&s.rows(60, 0, 8)[0]);
    assert!(
        text::width(&header) <= 60 && header.contains("1/30 done"),
        "{header}"
    );
}

#[test]
fn a_long_name_keeps_its_end() {
    assert_eq!(
        clip_middle("packages/service-09", 19),
        "packages/service-09"
    );
    let cut = clip_middle("packages/service-09", 12);
    assert!(
        text::width(&cut) <= 12 && cut.contains('…') && cut.ends_with("e-09"),
        "{cut}"
    );
    assert!(text::width(&clip_middle("日本語のとても長い名前です", 9)) <= 9);
}

#[test]
fn a_subagent_leaves_one_line_when_it_ends() {
    let row = unstyled(&finished_row(
        "PR 1581",
        false,
        12,
        Duration::from_secs(182),
        80,
    ));
    assert_eq!(row, "  ↳ ✓ PR 1581 · 3m02s · 12 calls");
    let row = unstyled(&finished_row(
        "PR 1594",
        true,
        1,
        Duration::from_secs(5),
        80,
    ));
    assert_eq!(row, "  ↳ ✗ PR 1594 failed · 5s · 1 call");
}
