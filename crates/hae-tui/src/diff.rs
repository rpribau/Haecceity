//! The `/diff` view (CM5): the reply of the engine's `/diff` command, coloured as a diff, every
//! line kept (the engine already caps it). `wrap_chars` drops control and bidi characters.

use ratatui::text::{Line, Span};

use crate::markdown::wrap_chars;
use crate::theme;

pub(crate) fn lines(diff: &str, width: usize) -> Vec<Line<'static>> {
    let gutter = Span::raw("  ");
    let mut out = Vec::new();
    for l in diff.lines() {
        let style = if l.starts_with("diff --git") || l.starts_with("=== ") {
            theme::heading()
        } else if l.starts_with("+++") || l.starts_with("---") || l.starts_with("index ") {
            theme::dim()
        } else {
            match l.as_bytes().first() {
                Some(b'+') => theme::success(),
                Some(b'-') => theme::error(),
                Some(b'@') => theme::diff_hunk(),
                _ => theme::dim(),
            }
        };
        out.extend(wrap_chars(
            vec![Span::styled(l.to_owned(), style)],
            width,
            gutter.clone(),
            gutter.clone(),
        ));
    }
    out
}

#[cfg(test)]
mod tests {
    use hae_config::TuiConfig;
    use hae_protocol::AgentEvent;

    use super::*;
    use crate::AppState;
    use crate::app::Block;

    fn reply(name: &str, text: &str, data: serde_json::Value) -> AgentEvent {
        AgentEvent::CommandReply {
            name: name.into(),
            format: Default::default(),
            text: text.into(),
            is_error: false,
            data,
        }
    }

    #[test]
    fn a_diff_reply_becomes_a_coloured_diff_block_and_a_message_stays_a_notice() {
        let mut s = AppState::new(TuiConfig::default());
        let diff = "diff --git a/x b/x\n--- a/x\n+++ b/x\n@@ -1 +1 @@\n-old\n+new\n ctx\u{1b}[2J";
        s.apply(&reply(
            "diff",
            diff,
            serde_json::json!({"diff": "unstaged"}),
        ));
        assert!(matches!(&s.entries.last().unwrap().block, Block::Diff(t) if t == diff));
        s.apply(&reply(
            "diff",
            "no changes (staged)",
            serde_json::Value::Null,
        ));
        assert!(matches!(
            &s.entries.last().unwrap().block,
            Block::Notice { .. }
        ));

        let out = lines(diff, 80);
        let style = |i: usize| out[i].spans.last().unwrap().style;
        assert_eq!(style(0), theme::heading());
        assert_eq!(style(1), theme::dim());
        assert_eq!(style(3), theme::diff_hunk());
        assert_eq!(style(4), theme::error());
        assert_eq!(style(5), theme::success());
        let last: String = out[6].spans.iter().map(|s| s.content.as_ref()).collect();
        assert!(
            !last.contains('\u{1b}'),
            "control characters are dropped: {last:?}"
        );
    }
}
