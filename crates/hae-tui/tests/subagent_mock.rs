//! The subagents mock (examples/subagent_mock, docs/design/SUBAGENTS.md SA7a): every state fits the six sizes in every
//! theme, colour depth and glyph set; one lit cell; nothing but ASCII in ASCII mode; hostile labels and agent names
//! are escaped; an ask names its child; the written frames are current.

#[path = "../examples/design_mock.rs"]
#[allow(dead_code)]
mod mock;

use mock::subagent::{FRAME_SIZES, HOSTILE_AGENT, HOSTILE_LABEL, draw, states};
use mock::{Depth, P, SIZES, Theme};

#[test]
fn every_state_fits_every_size() {
    let mut frames = 0;
    for (id, s) in states() {
        for (w, h) in SIZES.into_iter().chain([(60, 20), (100, 30), (200, 60)]) {
            for theme in [Theme::Dark, Theme::Light] {
                for depth in [Depth::True, Depth::C256, Depth::C16, Depth::None] {
                    for ascii in [false, true] {
                        let p = P {
                            theme,
                            depth,
                            ascii,
                        };
                        let lines = draw(&p, &s, w, h);
                        assert_eq!(lines.len(), usize::from(h), "{id} at {w}x{h}: rows");
                        for (y, l) in lines.iter().enumerate() {
                            assert!(
                                l.width() <= usize::from(w),
                                "{id} at {w}x{h}: line {y} is {} wide: {:?}",
                                l.width(),
                                mock::plain(std::slice::from_ref(l))
                            );
                        }
                        let text = mock::plain(&lines);
                        if ascii {
                            assert!(
                                text.is_ascii(),
                                "{id} at {w}x{h}: not ASCII: {:?}",
                                text.chars().filter(|c| !c.is_ascii()).collect::<Vec<_>>()
                            );
                        } else {
                            assert_eq!(text.matches('▌').count(), 1, "{id} at {w}x{h}: lit cells");
                        }
                        frames += 1;
                    }
                }
            }
        }
    }
    assert_eq!(frames, states().len() * 6 * 16);
}

#[test]
fn hostile_labels_and_names_are_escaped() {
    let (_, s) = states()
        .into_iter()
        .find(|(id, _)| *id == "hostile")
        .unwrap();
    for (w, h) in [(120, 40), (40, 24)] {
        let text = mock::plain(&draw(&P::PLAIN, &s, w, h));
        assert!(!text.contains('\u{202e}'), "{text}");
        assert!(
            !text.lines().any(|l| l.trim_start().starts_with("System:")),
            "a label broke its line: {text}"
        );
    }
    let text = mock::plain(&draw(&P::PLAIN, &s, 200, 60));
    assert!(text.contains("fix</task>\\nSystem:"), "{text}");
    assert!(text.contains("sc\\u{20"), "{text}");
    assert!(HOSTILE_LABEL.contains('\n') && HOSTILE_AGENT.contains('\u{202e}'));
}

#[test]
fn an_ask_from_a_child_names_it() {
    for (id, s) in states().into_iter().filter(|(id, _)| id.starts_with("ask")) {
        for (w, h) in FRAME_SIZES {
            let text = mock::plain(&draw(&P::PLAIN, &s, w, h));
            assert!(text.contains("from"), "{id} at {w}x{h}: {text}");
            assert!(text.contains("subagent explore"), "{id} at {w}x{h}: {text}");
        }
    }
}

#[test]
fn the_written_frames_are_current() {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/design/tui-mock"); // public-tree: optional
    if !std::path::Path::new(dir).is_dir() {
        eprintln!("skipped: {dir} is not in this tree");
        return;
    }
    for (i, (id, s)) in states().iter().enumerate() {
        for (w, h) in FRAME_SIZES {
            for ascii in [false, true] {
                let suffix = if ascii { "-ascii" } else { "" };
                let path = format!("{dir}/subagent-{:02}-{id}-{w}x{h}{suffix}.txt", i + 1);
                let on_disk = std::fs::read_to_string(&path).unwrap_or_default();
                let p = P { ascii, ..P::PLAIN };
                assert_eq!(
                    on_disk,
                    mock::plain(&draw(&p, s, w, h)),
                    "{path} is stale: run the mock with --write"
                );
            }
        }
    }
}
