//! Q-042 step 8 (spec §7): the preview budget of the router sessions – 600 scripted preview updates per session
//! kind (route, pair route, drag segment, drag via pair, tune, pair tune, skew) on the dense synthetic board, each
//! through the per-frame function the board canvas calls. Every kind must make its updates and do real work; the
//! 95th percentile must stay under 16 ms (× `TR_PERF_SLACK`, Q-304) in a RELEASE build (`cargo test --release -p tr-ui --test route_budget
//! -- --nocapture` prints the numbers; a debug build only checks that the sessions run – the installed-app test runs
//! the same measurement in the shipped binary with `tracetium --route-budget`).
use tr_ui::route::budget;

#[test]
fn timing_every_router_session_previews_within_the_budget_on_the_dense_board() {
    let release = !cfg!(debug_assertions);
    // a debug build is 10–30 × slower: fewer updates, no time limit
    let updates = if release { budget::UPDATES } else { 60 };
    let b = budget::run(updates);
    for l in b.lines() {
        println!("{l}");
    }
    let kinds: Vec<&str> = b.rows.iter().map(|r| r.kind).collect();
    assert_eq!(
        kinds,
        [
            "route",
            "pair route",
            "drag segment",
            "drag via pair",
            "tune",
            "pair tune",
            "skew"
        ]
    );
    assert!(b.items > 10_000, "the dense board: {} items", b.items);
    for r in &b.rows {
        assert_eq!(r.updates, updates, "{}: timed updates", r.kind);
        // the scripted path makes the session work: most cursors give a preview that changes the board
        assert!(
            r.with_preview * 2 >= updates,
            "{}: only {} of {updates} cursors gave a preview",
            r.kind,
            r.with_preview
        );
        assert!(r.p50_ms <= r.p95_ms && r.p95_ms <= r.max_ms && r.max_ms > 0.0);
        if release {
            // the product budget (16 ms) × `TR_PERF_SLACK` of a shared build machine (Q-304); the installed
            // `--route-budget` check keeps the bare 16 ms
            let limit = tr_3d::perf::budget_ms(budget::BUDGET_MS);
            assert!(
                r.p95_ms < limit,
                "{}: p95 {:.2} ms over the {:.1} ms budget",
                r.kind,
                r.p95_ms,
                limit
            );
        }
    }
    let json = b.to_json(updates);
    assert!(json.contains("\"kind\":\"drag via pair\""));
    assert_eq!(json.contains("\"ok\":false"), !b.ok(updates));
}
