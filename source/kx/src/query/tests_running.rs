//! An evaluation on a thread of its own: waited for a little at a time, cancelled, dropped.

use std::thread;
use std::time::{Duration, Instant};

use super::{Hit, HostTree, HostTreeBuilder, Query, QueryOptions, RunOptions};

/// Never ends of itself: a million million steps.
const ENDLESS: &str = "some $i in 1 to 1000000, $j in 1 to 1000000 satisfies $i * $j = 0";

/// A book of n paragraphs.
fn book(n: u64) -> HostTree {
    let mut b = HostTreeBuilder::new(0);
    b.start_element("book", 1).unwrap();
    for i in 0..n {
        b.start_element("p", 10 + 2 * i).unwrap();
        b.text("x", 11 + 2 * i).unwrap();
        b.end_element().unwrap();
    }
    b.end_element().unwrap();
    b.finish().unwrap()
}

fn query(text: &str) -> Query {
    Query::compile(text, &QueryOptions::default()).unwrap()
}

/// The code of an error, or the hits.
fn outcome(result: Option<Result<Vec<Hit>, super::QueryError>>) -> Option<Result<Vec<Hit>, String>> {
    result.map(|r| r.map_err(|e| e.code))
}

#[test]
fn wait_gives_nothing_until_the_end() {
    let mut run = query(ENDLESS).start(&book(3), &RunOptions::default());
    assert_eq!(run.wait(Duration::ZERO), None);
    assert_eq!(run.wait(Duration::from_millis(20)), None);
    run.cancel();
    assert_eq!(outcome(run.wait(Duration::from_secs(2))), Some(Err("KXLM0002".into())));
}

#[test]
fn cancel_stops_within_a_second() {
    let mut run = query(ENDLESS).start(&book(3), &RunOptions::default());
    thread::sleep(Duration::from_millis(50));
    let asked = Instant::now();
    run.cancel();
    assert_eq!(outcome(run.wait(Duration::from_secs(5))), Some(Err("KXLM0002".into())));
    assert!(asked.elapsed() < Duration::from_secs(1), "{:?}", asked.elapsed());
}

#[test]
fn dropping_stops_the_thread() {
    let run = query(ENDLESS).start(&book(3), &RunOptions::default());
    thread::sleep(Duration::from_millis(50));
    let asked = Instant::now();
    drop(run);
    assert!(asked.elapsed() < Duration::from_secs(1), "{:?}", asked.elapsed());
}

#[test]
fn the_time_limit_stops_it() {
    let started = Instant::now();
    let mut run = query(ENDLESS).start(&book(3), &RunOptions { time_limit_ms: 200, ..RunOptions::default() });
    assert_eq!(outcome(run.wait(Duration::from_secs(5))), Some(Err("KXLM0002".into())));
    assert!(started.elapsed() < Duration::from_secs(1), "{:?}", started.elapsed());
}

#[test]
fn the_result_is_kept() {
    let mut run = query("count(//p)").start(&book(3), &RunOptions::default());
    let first = loop {
        if let Some(result) = run.wait(Duration::from_millis(100)) {
            break result;
        }
    };
    assert_eq!(first, Ok(vec![Hit::Value("3".into())]));
    assert_eq!(run.wait(Duration::ZERO), Some(first.clone()));
    run.cancel();
    run.cancel();
    assert_eq!(run.wait(Duration::ZERO), Some(first.clone()));
    assert_eq!(run.wait(Duration::from_secs(1)), Some(first));
}

#[test]
fn the_tree_may_be_dropped_while_it_runs() {
    let tree = book(1000);
    let clone = tree.clone();
    let mut run = query("count(//p[. = //p])").start(&clone, &RunOptions::default());
    drop(tree);
    drop(clone);
    assert_eq!(run.wait(Duration::from_secs(30)), Some(Ok(vec![Hit::Value("1000".into())])));
}

#[test]
fn one_query_many_trees_many_threads() {
    let count = query("count(//p)");
    thread::scope(|scope| {
        let handles: Vec<_> = [10, 20, 30, 40]
            .into_iter()
            .map(|n| {
                let count = &count;
                scope.spawn(move || (n, count.evaluate(&book(n), &RunOptions::default())))
            })
            .collect();
        for handle in handles {
            let (n, result) = handle.join().unwrap();
            assert_eq!(result, Ok(vec![Hit::Value(n.to_string())]));
        }
    });
}

#[test]
fn evaluate_waits_for_the_end() {
    let tree = book(5);
    let q = query("//p[last()], count(//p)");
    let mut run = q.start(&tree, &RunOptions::default());
    let waited = run.wait(Duration::from_secs(30)).expect("it ends");
    assert_eq!(q.evaluate(&tree, &RunOptions::default()), waited);
    assert_eq!(waited, Ok(vec![Hit::Node(18), Hit::Value("5".into())]));
}
