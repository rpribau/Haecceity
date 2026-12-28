//! The `/resume` place (CM6, TD4 §4.16): core's `/resume` reply lists this project's saved
//! sessions in `data.sessions`; the TUI shows them as a place instead of text. Typing filters by
//! any word of a title, ↑/↓ select, Enter sends `Op::LoadSession`, Esc closes.

use crossterm::event::{KeyCode, KeyEvent};
use hae_protocol::Op;
use ratatui::text::Line;

use crate::AppState;
use crate::chrome::{Grid, L, MARGIN, cut, lead, lr, pad, pad_to, place, styled, title};
use crate::keymap::Action;
use crate::render::visible;
use crate::theme::Role;

/// One saved session in the picker.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Row {
    pub(crate) id: String,
    pub(crate) title: Option<String>,
    /// Seconds since the epoch, when the reply carries it.
    pub(crate) updated_at: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ResumePicker {
    pub(crate) rows: Vec<Row>,
    /// Among the rows the filter shows.
    pub(crate) selected: usize,
    pub(crate) filter: String,
}

impl ResumePicker {
    /// The picker for a `/resume` reply's `data`; `None` without sessions in it.
    pub(crate) fn from_data(data: &serde_json::Value) -> Option<Self> {
        let rows: Vec<Row> = data["sessions"]
            .as_array()?
            .iter()
            .filter_map(|s| {
                Some(Row {
                    id: s["id"].as_str()?.to_owned(),
                    // an empty title is none: the row shows the id (T99-011)
                    title: (s["title"].as_str())
                        .filter(|t| !t.trim().is_empty())
                        .map(str::to_owned),
                    updated_at: s["updated_at"].as_u64(),
                })
            })
            .collect();
        (!rows.is_empty()).then_some(Self {
            rows,
            selected: 0,
            filter: String::new(),
        })
    }

    /// The rows the filter keeps (every word in the title or the id).
    pub(crate) fn shown(&self) -> Vec<&Row> {
        (self.rows.iter())
            .filter(|r| {
                let text = format!("{} {}", r.title.as_deref().unwrap_or(""), r.id);
                crate::places::matches(&text, &self.filter)
            })
            .collect()
    }
}

/// When a session was last used, in words: `today`, `yesterday`, `Dec 16`, `Dec 16 2025` (UTC).
pub(crate) fn when(then: u64, now: u64) -> String {
    let (day, today) = (then / 86_400, now / 86_400);
    if day == today {
        return "today".to_owned();
    }
    if day + 1 == today {
        return "yesterday".to_owned();
    }
    let (y, m, d) = civil(day as i64);
    let month = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ][(m - 1) as usize];
    if y == civil(today as i64).0 {
        format!("{month} {d}")
    } else {
        format!("{month} {d} {y}")
    }
}

/// Year, month, day of a day count since 1970-01-01 (Howard Hinnant's `civil_from_days`).
fn civil(z: i64) -> (i64, i64, i64) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (yoe + era * 400 + i64::from(m <= 2), m, d)
}

impl AppState {
    /// A key for the open resume picker; `None` when it is closed.
    pub(crate) fn resume_key(
        &mut self,
        key: &KeyEvent,
        action: Option<Action>,
    ) -> Option<Option<Op>> {
        let picker = self.resume.as_mut()?;
        if action == Some(Action::Exit) {
            return Some(self.shutdown());
        }
        if crate::places::edit_filter(&mut picker.filter, key) {
            picker.selected = 0;
            self.dirty = true;
            return Some(None);
        }
        let count = picker.shown().len();
        match key.code {
            _ if !key.modifiers.is_empty() && action != Some(Action::InputClear) => {}
            _ if action == Some(Action::InputClear) => self.resume = None,
            KeyCode::Esc => self.resume = None,
            _ if count == 0 => {}
            KeyCode::Up => picker.selected = (picker.selected + count - 1) % count,
            KeyCode::Down => picker.selected = (picker.selected + 1) % count,
            KeyCode::Enter => {
                let id = picker.shown()[picker.selected.min(count - 1)].id.clone();
                self.resume = None;
                return Some(Some(Op::LoadSession { id }));
            }
            _ => {}
        }
        self.dirty = true;
        Some(None)
    }

    /// The resume place (§4.16): the sessions, newest first, a window around the selection;
    /// title and when (titles are the person's prompts or the model's summary: escaped, cut).
    pub(crate) fn resume_place(&self, g: Grid, h: usize) -> Vec<L> {
        let Some(picker) = self.resume.as_ref() else {
            return Vec::new();
        };
        let rows = picker.shown();
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        let name_w = (g.inner() * 3 / 5).min(40);
        let mut body = Vec::new();
        let selected = picker.selected.min(rows.len().saturating_sub(1));
        let room = h.saturating_sub(6).max(1);
        let top = (selected + 1).saturating_sub(room);
        for (i, row) in rows.iter().enumerate().skip(top).take(room) {
            let label = visible(row.title.as_deref().unwrap_or(&row.id));
            let mut spans = lead(i == selected);
            let at = row.updated_at.map(|t| when(t, now)).unwrap_or_default();
            if g.narrow {
                let room = g.inner().saturating_sub(at.chars().count() + 2);
                spans.push(styled(pad_to(&cut(&label, room), room + 2), Role::Ink));
            } else {
                spans.push(styled(pad_to(&cut(&label, name_w), name_w + 2), Role::Ink));
            }
            spans.push(styled(at, Role::Quiet));
            body.push(Line::from(spans));
        }
        if rows.is_empty() {
            let text = format!("no session matches {}", visible(&picker.filter));
            body.push(Line::from(vec![
                pad(MARGIN),
                styled(cut(&text, g.inner()), Role::Quiet),
            ]));
        }
        let n = picker.rows.len();
        let count = match &self.project {
            Some(p) => format!(
                "{n} session{} in {}",
                if n == 1 { "" } else { "s" },
                visible(&p.name)
            ),
            None => format!("{n} session{}", if n == 1 { "" } else { "s" }),
        };
        let typing = if picker.filter.is_empty() {
            "type to filter by any word of a session".to_owned()
        } else {
            format!("filter: {}", visible(&picker.filter))
        };
        let keys = lr(
            vec![
                pad(MARGIN),
                styled(cut(&typing, g.inner().saturating_sub(15)), Role::Quiet),
            ],
            vec![styled("enter resumes", Role::Quiet)],
            g.w,
        );
        let head = title(g, "Resume", vec![styled(count, Role::Quiet)]);
        place(h, head, body, vec![keys], self.status_line(g))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn when_in_words() {
        let day = 86_400;
        assert_eq!(when(10 * day + 5, 10 * day + 80), "today");
        assert_eq!(when(9 * day, 10 * day + 5), "yesterday");
        // 2026-12-16 and 2026-12-20, 2025-12-16
        assert_eq!(when(20_803 * day, 20_807 * day), "Dec 16");
        assert_eq!(when(20_438 * day, 20_807 * day), "Dec 16 2025");
        assert_eq!(when(0, 20_807 * day), "Jan 1 1970");
    }
}
