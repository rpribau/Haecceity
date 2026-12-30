//! SIDEBAR.md R21: which engines a parent runs, starts and ends. No process is started here.
#![cfg(unix)]

use std::time::{Duration, Instant};

use hae_config::places::{Carry, Ended, Engines, HOME, PROJECTS_AT_ONCE, SLEEPS_AFTER};

const START: Carry = Carry::Start { end: None };

/// The home engine and every project it may have beside it, `p0` first.
fn full(now: Instant) -> Engines {
    let mut engines = Engines::default();
    assert_eq!(engines.line(HOME, now), START);
    for n in 0..PROJECTS_AT_ONCE {
        assert_eq!(engines.line(&format!("p{n}"), now), START);
        assert_eq!(engines.line(&format!("p{n}"), now), Carry::Send);
    }
    engines
}

#[test]
fn a_sixth_engine_is_refused() {
    let now = Instant::now();
    let mut engines = full(now);
    let later = now + Duration::from_secs(3600);
    // The lobby makes no room, idle or not.
    engines.said(HOME, true, now);
    for again in [Engines::line, Engines::start] {
        assert_eq!(again(&mut engines, "new", later), Carry::Full);
    }
    assert_eq!(engines.line("p0", later), Carry::Send, "the others go on");
    // One that ended by itself leaves its place free.
    assert!(!engines.gone("p1", Ended::Stopped));
    assert_eq!(engines.line("new", later), START);
    // The lobby is started again whatever runs.
    engines.gone(HOME, Ended::Stopped);
    assert_eq!(engines.start(HOME, later), START);
}

#[test]
fn the_engine_longest_idle_makes_room() {
    let now = Instant::now();
    let at = |s: u64| now + Duration::from_secs(s);
    let mut engines = full(now);
    engines.said("p0", true, at(1));
    engines.said("p1", true, at(2));
    engines.said("p2", true, at(3));
    engines.said("p2", false, at(4));
    // A line carried to the one idle longest: it is not that any more.
    assert_eq!(engines.line("p0", at(5)), Carry::Send);
    let end = |id: &str| Carry::Start {
        end: Some(id.into()),
    };
    assert_eq!(engines.line("a", at(10)), end("p1"));
    // Two engines never have one chat: its next line waits for the end.
    assert_eq!(engines.line("p1", at(10)), Carry::Wait);
    assert!(engines.gone("p1", Ended::Stopped), "ended by its parent");
    assert_eq!(engines.line("p1", at(10)), end("p0"));
    // `p2` works again, and the new ones never rested.
    assert_eq!(engines.line("b", at(10)), Carry::Full);
}

/// The parent's half: what it just sent may be on its way when `idle` comes.
#[test]
fn an_engine_that_was_just_sent_a_line_is_not_ended() {
    let now = Instant::now();
    let mut engines = full(now);
    engines.said("p0", true, now);
    let sent = now + SLEEPS_AFTER;
    assert_eq!(engines.line("p0", sent), Carry::Send);
    assert_eq!(engines.line("new", sent), Carry::Full);
    assert!(engines.sleepy(sent).is_empty());
    let after = sent + SLEEPS_AFTER;
    assert_eq!(engines.sleepy(after), ["p0"]);
    assert!(engines.sleepy(after).is_empty(), "ended once");
    // The lobby never sleeps.
    engines.said(HOME, true, now);
    assert!(engines.sleepy(after + SLEEPS_AFTER).is_empty());
}

#[test]
fn a_line_does_not_start_a_dead_engine_again() {
    let now = Instant::now();
    let mut engines = full(now);
    engines.gone("p0", Ended::Stopped);
    for _ in 0..3 {
        assert_eq!(engines.line("p0", now), Carry::Ended(Ended::Stopped));
    }
    assert_eq!(engines.start("p0", now), START);
    assert_eq!(engines.line("p0", now), Carry::Send);
    // Refused at the limit, it is as dead as before.
    engines.gone("p1", Ended::Stopped);
    assert_eq!(engines.line("new", now), START);
    assert_eq!(engines.start("p1", now), Carry::Full);
    assert_eq!(engines.line("p1", now), Carry::Ended(Ended::Stopped));
    // Started already.
    assert_eq!(engines.start("p0", now), Carry::Send);
}

#[test]
fn a_child_of_another_version_is_told_for_its_place_alone() {
    let now = Instant::now();
    let mut engines = full(now);
    engines.gone("p2", Ended::Version);
    assert_eq!(engines.line("p2", now), Carry::Ended(Ended::Version));
    for other in [HOME, "p0", "p1"] {
        assert_eq!(engines.line(other, now), Carry::Send, "{other}");
    }
}

/// The engine of a lost folder, once the folder was found.
#[test]
fn an_engine_its_parent_ends_is_started_by_the_next_line() {
    let now = Instant::now();
    let mut engines = full(now);
    assert!(engines.end("p0"));
    assert!(!engines.end("p0"), "ended once");
    assert!(!engines.end("nobody"));
    assert_eq!(engines.line("p0", now), Carry::Wait);
    assert!(engines.gone("p0", Ended::Stopped));
    assert_eq!(engines.line("p0", now), START);
}
