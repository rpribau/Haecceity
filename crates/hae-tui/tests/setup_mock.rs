//! The 0.3.1 first-run mock (examples/setup_mock, docs/design/V0.3.1.md §5.2): every state fits
//! every size, theme, colour depth and glyph set; one lit cell; no Unicode in ASCII mode; no frame
//! holds a character of a key; the written frames are current; random keys never break a frame.

#[path = "../examples/design_mock.rs"]
#[allow(dead_code)]
mod mock;

use crossterm::event::KeyCode;
use mock::setup::{FRAME_SIZES, FX, Setup, draw, states};
use mock::{Depth, P, SIZES, Theme};

fn check(name: &str, s: &Setup, w: u16, h: u16, p: &P) {
    let lines = draw(p, s, w, h);
    assert_eq!(lines.len(), usize::from(h), "{name} at {w}x{h}: rows");
    for (y, l) in lines.iter().enumerate() {
        assert!(
            l.width() <= usize::from(w),
            "{name} at {w}x{h}: line {y} is {} wide: {:?}",
            l.width(),
            mock::plain(std::slice::from_ref(l))
        );
    }
    let text = mock::plain(&lines);
    if p.ascii {
        let chrome: Vec<char> = text
            .chars()
            .filter(|c| "▌┃✓✗…○·›−─↓•‹“”".contains(*c))
            .collect();
        assert!(
            chrome.is_empty(),
            "{name} at {w}x{h}: Unicode in ASCII mode: {chrome:?}"
        );
    } else {
        assert_eq!(text.matches('▌').count(), 1, "{name} at {w}x{h}: lit cells");
    }
}

#[test]
fn every_state_fits_every_size() {
    let mut frames = 0;
    for (id, _, s) in states() {
        for (w, h) in SIZES.into_iter().chain([(60, 20), (100, 30), (200, 60)]) {
            for theme in [Theme::Dark, Theme::Light] {
                for depth in [Depth::True, Depth::C256, Depth::C16, Depth::None] {
                    for ascii in [false, true] {
                        check(
                            id,
                            &s,
                            w,
                            h,
                            &P {
                                theme,
                                depth,
                                ascii,
                            },
                        );
                        frames += 1;
                    }
                }
            }
        }
    }
    assert_eq!(frames, states().len() * 6 * 16);
}

#[test]
fn the_written_frames_are_current() {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/design/tui-mock"); // public-tree: optional
    if !std::path::Path::new(dir).is_dir() {
        eprintln!("skipped: {dir} is not in this tree");
        return;
    }
    for (i, (id, _, s)) in states().iter().enumerate() {
        for (w, h) in FRAME_SIZES {
            for ascii in [false, true] {
                let suffix = if ascii { "-ascii" } else { "" };
                let path = format!("{dir}/setup-{:02}-{id}-{w}x{h}{suffix}.txt", i + 1);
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

#[test]
fn random_keys_never_break_a_frame() {
    let keys = [
        KeyCode::Down,
        KeyCode::Up,
        KeyCode::Enter,
        KeyCode::Esc,
        KeyCode::Backspace,
        KeyCode::Char('5'),
        KeyCode::Char('2'),
        KeyCode::Char('s'),
        KeyCode::Char('x'),
        KeyCode::PageDown,
        KeyCode::Char('\u{202e}'),
    ];
    let mut s = Setup::new(FX);
    let mut seed: u64 = 11;
    for i in 0..3000 {
        seed = seed
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        if !s.key(keys[(seed >> 33) as usize % keys.len()]) {
            s = Setup::new(FX); // left the screen: hae exits; start again
        }
        if i % 3 == 0 {
            s.settle();
        }
        if i % 7 == 0 {
            s.paste(if i % 2 == 0 { "sk-ant-xxxx" } else { "xx\nxx" });
        }
        for (w, h) in FRAME_SIZES {
            check(&format!("step {i}"), &s, w, h, &P::PLAIN);
        }
    }
}

#[test]
fn no_frame_shows_a_character_of_the_key() {
    // a planted key, typed and pasted, through every step that holds it
    let planted = "PLANTED-SECRET-q7Zk";
    let mut s = Setup::new(FX);
    s.key(KeyCode::Char('2'));
    for c in planted.chars() {
        s.key(KeyCode::Char(c));
    }
    s.paste("Zq7-PLANTED");
    for k in [KeyCode::Enter, KeyCode::Down, KeyCode::Up, KeyCode::Enter] {
        for (w, h) in FRAME_SIZES {
            let text = mock::plain(&draw(&P::PLAIN, &s, w, h));
            assert!(!text.contains("PLANTED") && !text.contains("q7Z"), "{text}");
        }
        s.key(k);
        s.settle();
    }
}
