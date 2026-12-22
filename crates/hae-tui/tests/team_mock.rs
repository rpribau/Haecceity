//! The 0.3.1 Team start mock (examples/team_mock, docs/design/V0.3.1.md §12, TS0): every state fits every size,
//! theme, colour depth and glyph set; one lit cell; no Unicode chrome in ASCII mode; no frame holds an e-mail
//! address; hostile names are escaped; the written frames are current.

#[path = "../examples/design_mock.rs"]
#[allow(dead_code)]
mod mock;

use mock::team::{FRAME_SIZES, draw, states};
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
                            let chrome: Vec<char> = text
                                .chars()
                                .filter(|c| "▌┃✓✗…○·›−─↓•‹“”".contains(*c))
                                .collect();
                            assert!(
                                chrome.is_empty(),
                                "{id} at {w}x{h}: Unicode in ASCII mode: {chrome:?}"
                            );
                        } else {
                            assert_eq!(text.matches('▌').count(), 1, "{id} at {w}x{h}: lit cells");
                        }
                        // the engine never reads an author's e-mail, so no frame can show one
                        assert!(!text.contains('@'), "{id} at {w}x{h}: an address: {text}");
                        frames += 1;
                    }
                }
            }
        }
    }
    assert_eq!(frames, states().len() * 6 * 16);
}

#[test]
fn hostile_names_are_escaped() {
    let (_, s) = states()
        .into_iter()
        .find(|(id, _)| *id == "hostile-names")
        .unwrap();
    let text = mock::plain(&draw(&P::PLAIN, &s, 120, 40));
    assert!(
        !text.contains('\u{202e}') && !text.contains('\u{200b}'),
        "{text}"
    );
    assert!(text.contains("Mallory \\u{202e}redael"), "{text}");
    assert!(text.contains("Trent\\nRole: lead"), "{text}");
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
                let path = format!("{dir}/team-{:02}-{id}-{w}x{h}{suffix}.txt", i + 1);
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
