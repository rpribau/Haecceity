//! The table of settings (SETTINGS-UI.md D1, §6.2 as corrected by the audit): one row per key of
//! [`crate::Config`], with its kind (the control and the check of a value), its class (who may
//! write it and how), the direction in which a change only tightens, when a change applies, what
//! a project layer may do with it, and whether the page offers it yet (`page`, the audit's §4.1).
//! The host's `settings/*`, the engine's `/config set` and the page read this one table; the
//! test `every_config_key_has_a_settings_row` fails on a key with no row and on a row with no key.
//!
//! A pattern is dotted, with `*` for an entry id (`hooks.*.command`); it is matched **segment
//! by segment** against a path (`[A1]`): a forge host and a model id hold dots, so a dotted
//! string is never split to find a row.
//!
//! Who decides: [`Row::class_of`] is the class of one change, computed from the old and the new
//! **effective** value (`[A9]`), never from what a caller claims. A [`Guard`] names a condition
//! only the host can see (where a key comes from, a stored sign-in, a hook's event); the host
//! applies it (ST2). A row with `page: false` answers `never` to the page with
//! [`NOT_IN_PAGE`]; the terminal's `/config set` does not read `page`.

use hae_protocol::wire::{
    Applies, ProjectMay, SettingClass, SettingField, SettingIdKind, SettingKind, SettingUnit,
    SettingZero, SettingsLogChange, SettingsLogEntry, SettingsSurface,
};
use hae_protocol::{PermissionAction, PermissionRule};
use serde::Deserialize;
use serde_json::Value;

use crate::settings_log;

/// The words of a row the page does not offer yet (the audit's §4.1).
pub const NOT_IN_PAGE: &str = "Not in this page yet.";

/// The control a row takes, with its limits; [`Kind::wire`] is what the page is served.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Kind {
    Bool,
    Choice(&'static [&'static str]),
    Int {
        min: i64,
        max: i64,
        unit: SettingUnit,
        zero: Option<SettingZero>,
    },
    Float {
        min: f64,
        max: f64,
    },
    Text(u32),
    LongText(u32),
    Model {
        nullable: bool,
    },
    Models(u32),
    Agent,
    List {
        max: u32,
        item_max: u32,
    },
    Map(u32),
    SecretMap(u32),
    Words(u32),
    Path,
    Rules,
    Opaque,
}

/// Which change of a row only tightens (then it is direct, whatever the row's class).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Dir {
    /// No change tightens.
    None,
    /// A change to `true` (or `"on"`).
    On,
    /// A change to `false` (or `"off"`).
    Off,
    /// A smaller number; the kind's `zero` says what 0 is.
    Lower,
    /// Strictest first: a change to a value no later in the list.
    Order(&'static [&'static str]),
    /// A change to one of these values.
    Values(&'static [&'static str]),
    /// The new list holds every entry of the old one.
    Add,
    /// The new list holds no entry the old one did not.
    Remove,
    /// `web.allow_domains`: an empty list is "any public site" (`[A9]`).
    AllowList,
    /// Removing the value (`null`).
    Unset,
    /// A map whose names do not grow: a value for a name that exists (`[A16]`).
    SameNames,
    /// Permission rules: only denies, asks no deny comes before, and removed allows (`[A9]`).
    Rules,
}

/// A condition of a change only the host can see; it applies it on top of [`Row::class_of`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Guard {
    None,
    /// `[A5]`: never while this provider's key would come from the environment or the settings
    /// file; confirmed (weakening) when its key is a saved one or there is none.
    EnvKey,
    /// `[A11]`: only on a forge host with no stored sign-in; never for `github.com` or a host of
    /// kind GitHub.
    NoSignIn,
    /// `[A9]`: for a hook whose event is `pre_tool`, turning it off is confirmed (a guard the
    /// person built); the direction counts for the other hooks only.
    PreTool,
}

/// One row of the table.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Row {
    pub pattern: &'static str,
    pub kind: Kind,
    /// The class of a change that does not tighten.
    pub class: SettingClass,
    pub dir: Dir,
    pub guard: Guard,
    /// A confirmed change of this row is a weakening: said once at the next start (§6.5).
    pub weakening: bool,
    pub applies: Applies,
    pub project: ProjectMay,
    /// The page offers it in this release (the audit's §4.1).
    pub page: bool,
    /// What a confirmed change means, or why a `never` row is never: a fixed sentence.
    pub why: &'static str,
}

const fn row(pattern: &'static str, kind: Kind) -> Row {
    Row {
        pattern,
        kind,
        class: SettingClass::Direct,
        dir: Dir::None,
        guard: Guard::None,
        weakening: false,
        applies: Applies::NextChat,
        project: ProjectMay::No,
        page: false,
        why: "",
    }
}

impl Row {
    const fn c(self, why: &'static str) -> Self {
        Self {
            class: SettingClass::Confirmed,
            why,
            ..self
        }
    }
    const fn n(self, why: &'static str) -> Self {
        Self {
            class: SettingClass::Never,
            why,
            ..self
        }
    }
    const fn d(self, dir: Dir) -> Self {
        Self { dir, ..self }
    }
    const fn g(self, guard: Guard) -> Self {
        Self { guard, ..self }
    }
    const fn weak(self) -> Self {
        Self {
            weakening: true,
            ..self
        }
    }
    const fn now(self) -> Self {
        Self {
            applies: Applies::Now,
            ..self
        }
    }
    const fn start(self) -> Self {
        Self {
            applies: Applies::NextStart,
            ..self
        }
    }
    const fn p(self, project: ProjectMay) -> Self {
        Self { project, ..self }
    }
    const fn page(self) -> Self {
        Self { page: true, ..self }
    }

    /// The row's segments (`["hooks", "*", "command"]`).
    pub fn segments(&self) -> impl Iterator<Item = &'static str> {
        self.pattern.split('.')
    }

    /// Whether `path` names this row, segment by segment (`*` is any one id). A map of names
    /// ([`Kind::Map`], [`Kind::SecretMap`]) also matches one name under it.
    pub fn matches<S: AsRef<str>>(&self, path: &[S]) -> bool {
        let segs: Vec<&str> = self.segments().collect();
        let sub = matches!(self.kind, Kind::Map(_) | Kind::SecretMap(_));
        let len_ok = path.len() == segs.len() || (sub && path.len() == segs.len() + 1);
        len_ok
            && segs.iter().zip(path).all(|(p, s)| {
                let s = s.as_ref();
                !s.is_empty() && (*p == "*" || *p == s)
            })
    }

    /// The class of one change from `old` to `new` (effective values, `null` for none). A
    /// change that only tightens is direct; `[A2]`'s refusal and the kind are [`Row::check`].
    pub fn class_of(&self, old: &Value, new: &Value) -> SettingClass {
        self.class_after(&[], old, new)
    }

    /// [`Row::class_of`] for rules read after `prior` (an agent's own, after the general ones).
    pub fn class_after(&self, prior: &[PermissionRule], old: &Value, new: &Value) -> SettingClass {
        let tightens = match self.dir {
            Dir::Rules => rules_tighten_after(prior, old, new),
            _ => self.tightens(old, new),
        };
        if self.class == SettingClass::Direct || self.same(old, new) || tightens {
            SettingClass::Direct
        } else {
            self.class
        }
    }

    /// T143-001: nothing changed. The order of a rules list is part of what it says, and two
    /// JSON objects with the same entries are equal in any order, so rules compare as text.
    pub fn same(&self, old: &Value, new: &Value) -> bool {
        // Not `==` of the values: that is what ignores the order.
        let text = |v: &Value| serde_json::to_string(v).ok();
        old == new && (self.kind != Kind::Rules || text(old) == text(new))
    }

    /// Whether the change from `old` to `new` only tightens (D1, `[A9]`).
    pub fn tightens(&self, old: &Value, new: &Value) -> bool {
        let truth = |v: &Value| match v {
            Value::Bool(b) => Some(*b),
            Value::String(s) if s == "on" => Some(true),
            Value::String(s) if s == "off" => Some(false),
            _ => None,
        };
        let strings = |v: &Value| -> Option<Vec<String>> {
            match v {
                Value::Null => Some(Vec::new()),
                Value::Array(items) => items
                    .iter()
                    .map(|i| i.as_str().map(str::to_owned))
                    .collect(),
                _ => None,
            }
        };
        match self.dir {
            Dir::None => false,
            Dir::On => truth(new) == Some(true),
            Dir::Off => truth(new) == Some(false),
            Dir::Lower => {
                let zero = match self.kind {
                    Kind::Int { zero, .. } => zero,
                    _ => None,
                };
                let size = |v: &Value| {
                    let n = v.as_f64()?;
                    Some(if n == 0.0 && zero == Some(SettingZero::NoLimit) {
                        f64::INFINITY
                    } else {
                        n
                    })
                };
                matches!((size(old), size(new)), (Some(o), Some(n)) if n <= o)
            }
            Dir::Order(order) => {
                let at = |v: &Value| v.as_str().and_then(|s| order.iter().position(|o| *o == s));
                matches!((at(old), at(new)), (Some(o), Some(n)) if n <= o)
            }
            Dir::Values(values) => new.as_str().is_some_and(|s| values.contains(&s)),
            Dir::Add => match (strings(old), strings(new)) {
                (Some(o), Some(n)) => o.iter().all(|e| n.contains(e)),
                _ => false,
            },
            Dir::Remove => match (strings(old), strings(new)) {
                (Some(o), Some(n)) => n.iter().all(|e| o.contains(e)),
                _ => false,
            },
            Dir::AllowList => match (strings(old), strings(new)) {
                (Some(o), Some(n)) => {
                    !n.is_empty() && (o.is_empty() || n.iter().all(|e| o.contains(e)))
                }
                _ => false,
            },
            Dir::Unset => new.is_null(),
            Dir::SameNames => match (old, new) {
                (_, Value::Null) => true,
                (Value::Object(o), Value::Object(n)) => n.keys().all(|k| o.contains_key(k)),
                (Value::Null, Value::Object(n)) => n.is_empty(),
                _ => false,
            },
            Dir::Rules => rules_tighten_after(&[], old, new),
        }
    }

    /// `[A2]` and the kind: `Err` is the fixed sentence of `bad_value` ("takes …").
    pub fn check(&self, value: &Value) -> Result<(), String> {
        if crate::write::names_a_reference(value) {
            return Err("a value that does not name a file or a variable".into());
        }
        self.kind.check(value)
    }
}

/// The rules of a `permission` value, in the file's order; `None` when it is not one.
fn rules_of(v: &Value) -> Option<Vec<PermissionRule>> {
    if v.is_null() {
        return Some(Vec::new());
    }
    crate::PermissionConfig::deserialize(v).ok().map(|p| p.0.0)
}

/// Whether some text matches both globs (`*`, `?`), as `wildcard_match` reads them.
fn overlap(a: &str, b: &str) -> bool {
    // A pattern ending in " *" also matches the command alone.
    let spellings = |p: &str| -> Vec<Vec<char>> {
        let p = p.replace('\\', "/");
        (p.strip_suffix(" *").into_iter())
            .chain([p.as_str()])
            .map(|s| s.chars().collect())
            .collect()
    };
    let meet = |a: &[char], b: &[char]| {
        // `next[j]`: whether a[i+1..] and b[j..] have a text in common.
        let mut next = vec![false; b.len() + 1];
        for i in (0..=a.len()).rev() {
            let mut row = vec![false; b.len() + 1];
            for j in (0..=b.len()).rev() {
                let (x, y) = (a.get(i), b.get(j));
                row[j] = match (x, y) {
                    (None, None) => true,
                    (Some('*'), _) | (_, Some('*')) => {
                        (x == Some(&'*') && (next[j] || y.is_some() && row[j + 1]))
                            || (y == Some(&'*') && (row[j + 1] || x.is_some() && next[j]))
                    }
                    (Some(x), Some(y)) => (*x == '?' || *y == '?' || x == y) && next[j + 1],
                    _ => false,
                };
            }
            next = row;
        }
        next[0]
    };
    spellings(a)
        .iter()
        .any(|a| spellings(b).iter().any(|b| meet(a, b)))
}

/// T143-001: what a move loosens, in words: for some tool and input, a rule that now comes after
/// a stricter one it used to come before. Judged pair by pair, so a third rule that hides the pair
/// still asks. Empty when no move loosens anything.
pub fn loosened_by_order(old: &Value, new: &Value) -> Vec<String> {
    let (Some(old), Some(new)) = (rules_of(old), rules_of(new)) else {
        return Vec::new();
    };
    let rank = |a: PermissionAction| match a {
        PermissionAction::Deny => 0,
        PermissionAction::Ask => 1,
        PermissionAction::Allow => 2,
    };
    let words = |a: PermissionAction| match a {
        PermissionAction::Deny => "Never allow",
        PermissionAction::Ask => "Ask first",
        PermissionAction::Allow => "Allow without asking",
    };
    // A path may be written from the root or from the project: such a pair may name one file.
    let rooted = |p: &str| p.starts_with(['/', '~']);
    let may_meet = |x: &PermissionRule, y: &PermissionRule| {
        overlap(&x.permission, &y.permission)
            && (overlap(&x.pattern, &y.pattern) || rooted(&x.pattern) != rooted(&y.pattern))
    };
    let mut found = Vec::new();
    for (i, later) in new.iter().enumerate() {
        let Some(was) = old.iter().position(|r| r == later) else {
            continue;
        };
        for earlier in &new[..i] {
            let flipped = old
                .iter()
                .position(|r| r == earlier)
                .is_some_and(|e| e > was);
            if flipped && rank(later.action) > rank(earlier.action) && may_meet(later, earlier) {
                found.push(format!(
                    "This order loosens your rules: “{} {}” ({}) now wins over “{} {}” ({}).",
                    hae_protocol::visible(&later.permission),
                    hae_protocol::visible(&later.pattern),
                    words(later.action),
                    hae_protocol::visible(&earlier.permission),
                    hae_protocol::visible(&earlier.pattern),
                    words(earlier.action),
                ));
                break;
            }
        }
    }
    found
}

/// `[A9]`: the old and the new rules (as the file holds them) differ only by denies added, asks
/// added after no deny of the same tool (or of every tool, or a wildcard), and allows removed.
/// `prior` are the rules read before them (an agent's own come after the general ones and its
/// built-in ones), and Haecceity's own rules come first: a deny of either counts.
pub fn rules_tighten_after(prior: &[PermissionRule], old: &Value, new: &Value) -> bool {
    let moved_looser = !loosened_by_order(old, new).is_empty();
    let (Some(old), Some(new)) = (rules_of(old), rules_of(new)) else {
        return false;
    };
    // The same rules in another order: judged by what the move does.
    if old.len() == new.len() && old.iter().all(|r| new.contains(r)) {
        return !moved_looser;
    }
    let builtin = crate::default_rules();
    let may_cover = |deny: &PermissionRule, rule: &PermissionRule| {
        deny.action == PermissionAction::Deny
            && (deny.permission == rule.permission
                || deny.permission.contains(['*', '?'])
                || rule.permission.contains(['*', '?']))
    };
    let (mut i, mut j) = (0, 0);
    while j < new.len() {
        if i < old.len() && old[i] == new[j] {
            i += 1;
            j += 1;
        } else if i < old.len()
            && old[i].action == PermissionAction::Allow
            && !new[j..].contains(&old[i])
        {
            i += 1;
        } else {
            let rule = &new[j];
            let ok = match rule.action {
                PermissionAction::Deny => true,
                PermissionAction::Ask => {
                    !(builtin.iter().chain(prior).chain(&new[..j])).any(|d| may_cover(d, rule))
                }
                PermissionAction::Allow => false,
            };
            if !ok {
                return false;
            }
            j += 1;
        }
    }
    old[i..].iter().all(|r| r.action == PermissionAction::Allow)
}

impl Kind {
    /// What the page is served.
    pub fn wire(&self) -> SettingKind {
        match *self {
            Kind::Bool => SettingKind::Bool,
            // T141-005: `claude_code` is taken where it is written and never offered.
            Kind::Choice(values) => SettingKind::Choice {
                values: (values.iter())
                    .filter(|v| **v != "claude_code")
                    .map(|v| (*v).to_owned())
                    .collect(),
            },
            Kind::Int {
                min,
                max,
                unit,
                zero,
            } => SettingKind::Int {
                min,
                max,
                unit,
                zero,
            },
            Kind::Float { min, max } => SettingKind::Float { min, max },
            Kind::Text(max) => SettingKind::Text { max },
            Kind::LongText(max) => SettingKind::LongText { max },
            Kind::Model { nullable } => SettingKind::Model { nullable },
            Kind::Models(max) => SettingKind::Models { max },
            Kind::Agent => SettingKind::Agent,
            Kind::List { max, item_max } => SettingKind::List { max, item_max },
            Kind::Map(max) => SettingKind::Map { max },
            Kind::SecretMap(max) => SettingKind::SecretMap { max },
            Kind::Words(max) => SettingKind::Words { max },
            Kind::Path => SettingKind::Path,
            Kind::Rules => SettingKind::Rules,
            Kind::Opaque => SettingKind::Opaque,
        }
    }

    /// The kind check (D7): `Err` is a fixed sentence per kind, never serde's message.
    pub fn check(&self, value: &Value) -> Result<(), String> {
        let line = |s: &str, max: u32| {
            !s.is_empty() && s.chars().count() <= max as usize && !s.chars().any(char::is_control)
        };
        let model = |s: &str| {
            !s.is_empty()
                && s.len() <= 200
                && s.contains('/')
                && !s.chars().any(|c| c.is_control() || c.is_whitespace())
        };
        let name = |s: &str| {
            !s.is_empty()
                && s.len() <= 64
                && s.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
        };
        let ok = match *self {
            Kind::Bool => value.is_boolean(),
            Kind::Choice(values) => value.as_str().is_some_and(|s| values.contains(&s)),
            Kind::Int { min, max, .. } => value.as_i64().is_some_and(|n| (min..=max).contains(&n)),
            Kind::Float { min, max } => value.as_f64().is_some_and(|n| n >= min && n <= max),
            Kind::Text(max) => value.as_str().is_some_and(|s| line(s, max)),
            Kind::LongText(max) => value.as_str().is_some_and(|s| {
                !s.is_empty() && s.chars().count() <= max as usize && !s.contains('\0')
            }),
            Kind::Model { nullable } => {
                (nullable && value.is_null()) || value.as_str().is_some_and(model)
            }
            Kind::Models(max) => value.as_array().is_some_and(|items| {
                items.len() <= max as usize && items.iter().all(|i| i.as_str().is_some_and(model))
            }),
            Kind::Agent => value.as_str().is_some_and(name),
            Kind::List { max, item_max } => value.as_array().is_some_and(|items| {
                items.len() <= max as usize
                    && items
                        .iter()
                        .all(|i| i.as_str().is_some_and(|s| line(s, item_max)))
            }),
            Kind::Map(max) => value.as_object().is_some_and(|m| {
                m.len() <= max as usize
                    && m.iter().all(|(k, v)| {
                        line(k, 128)
                            && match v {
                                Value::String(s) => s.chars().count() <= 4096 && !s.contains('\0'),
                                Value::Number(_) | Value::Bool(_) => true,
                                _ => false,
                            }
                    })
            }),
            // D8: a secret's value travels in `secrets/set` only.
            Kind::SecretMap(_) => false,
            Kind::Words(max) => value.as_array().is_some_and(|items| {
                !items.is_empty()
                    && items.len() <= max as usize
                    && items.iter().all(|i| {
                        i.as_str()
                            .is_some_and(|s| !s.contains('\0') && s.len() <= 4096)
                    })
                    && items[0].as_str().is_some_and(|s| !s.is_empty())
            }),
            Kind::Path => value.as_str().is_some_and(|s| line(s, 4096)),
            Kind::Rules => crate::PermissionConfig::deserialize(value).is_ok(),
            // §12: a nested value this page does not edit.
            Kind::Opaque => false,
        };
        if ok { Ok(()) } else { Err(self.takes()) }
    }

    /// "a whole number from 1 to 600": the end of "`<name>` takes …" (§8.4).
    pub fn takes(&self) -> String {
        match *self {
            Kind::Bool => "on or off".into(),
            Kind::Choice(values) => format!("one of: {}", values.join(", ")),
            Kind::Int { min, max, .. } => format!("a whole number from {min} to {max}"),
            Kind::Float { min, max } => format!("a number from {min} to {max}"),
            Kind::Text(max) => format!("one line of at most {max} characters"),
            Kind::LongText(max) => format!("a text of at most {max} characters"),
            Kind::Model { .. } => "a model id such as nvidia/nemotron-3-ultra-550b-a55b".into(),
            Kind::Models(max) => format!("at most {max} model ids"),
            Kind::Agent => "the name of an agent".into(),
            Kind::List { max, item_max } => {
                format!("at most {max} entries of at most {item_max} characters each")
            }
            Kind::Map(max) => {
                format!("at most {max} names, each with a text, a number or on or off")
            }
            Kind::SecretMap(_) => "its values through the secret field only".into(),
            Kind::Words(max) => {
                format!("a program and at most {} arguments", max.saturating_sub(1))
            }
            Kind::Path => "a path on this computer".into(),
            Kind::Rules => "permission rules".into(),
            Kind::Opaque => "a value this page does not edit".into(),
        }
    }
}

/// A map a person adds entries to (`SettingMap`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MapDef {
    pub key: &'static str,
    pub id: SettingIdKind,
    /// The class of adding an entry.
    pub add: SettingClass,
    /// Fields a new entry needs.
    pub required: &'static [&'static str],
    pub page: bool,
}

/// The maps of `Config` whose entries a person names (D1's `*`).
pub const MAPS: &[MapDef] = &[
    MapDef {
        key: "providers",
        id: SettingIdKind::Name,
        add: SettingClass::Confirmed,
        required: &["base_url"],
        page: true,
    },
    MapDef {
        key: "models",
        id: SettingIdKind::Model,
        add: SettingClass::Direct,
        required: &[],
        page: true,
    },
    MapDef {
        key: "agent",
        id: SettingIdKind::Name,
        add: SettingClass::Confirmed,
        required: &[],
        page: true,
    },
    MapDef {
        key: "command",
        id: SettingIdKind::Name,
        add: SettingClass::Confirmed,
        required: &["template"],
        page: true,
    },
    MapDef {
        key: "mcp",
        id: SettingIdKind::Name,
        add: SettingClass::Confirmed,
        required: &["type"],
        page: true,
    },
    MapDef {
        key: "hooks",
        id: SettingIdKind::Name,
        add: SettingClass::Confirmed,
        required: &["event", "command"],
        page: true,
    },
    MapDef {
        key: "lsp.servers",
        id: SettingIdKind::Name,
        add: SettingClass::Confirmed,
        required: &["command"],
        page: true,
    },
    MapDef {
        key: "forge",
        id: SettingIdKind::Host,
        add: SettingClass::Confirmed,
        required: &[],
        page: true,
    },
    MapDef {
        key: "web.sources",
        id: SettingIdKind::Name,
        add: SettingClass::Direct,
        required: &[],
        page: true,
    },
];

impl MapDef {
    /// The fields of an entry, from the rows under `<key>.*.`.
    pub fn fields(&self) -> Vec<SettingField> {
        let prefix = format!("{}.*.", self.key);
        ROWS.iter()
            .filter_map(|r| {
                let name = r.pattern.strip_prefix(&prefix)?;
                Some(SettingField {
                    name: name.to_owned(),
                    kind: r.kind.wire(),
                    class: r.class,
                    required: self.required.contains(&name),
                })
            })
            .collect()
    }
}

/// The row that names `path`, segment by segment (`[A1]`).
pub fn row_for<S: AsRef<str>>(path: &[S]) -> Option<&'static Row> {
    ROWS.iter().find(|r| r.matches(path))
}

/// The map whose entry `path` names (`["hooks", "fmt"]`).
pub fn map_for<S: AsRef<str>>(path: &[S]) -> Option<&'static MapDef> {
    MAPS.iter().find(|m| {
        let segs: Vec<&str> = m.key.split('.').collect();
        path.len() == segs.len() + 1
            && segs.iter().zip(path).all(|(a, b)| *a == b.as_ref())
            && !path[segs.len()].as_ref().is_empty()
    })
}

/// The text shown for a path (`forge."git.example.com".allow_private`, `[A1]`): an id that
/// holds a dot or a quote is quoted.
pub fn shown_key<S: AsRef<str>>(path: &[S]) -> String {
    path.iter()
        .map(|s| {
            let s = s.as_ref();
            if s.contains(['.', '"', ' ']) {
                format!("{:?}", s)
            } else {
                s.to_owned()
            }
        })
        .collect::<Vec<_>>()
        .join(".")
}

impl From<settings_log::Surface> for SettingsSurface {
    fn from(s: settings_log::Surface) -> Self {
        match s {
            settings_log::Surface::Web => Self::Web,
            settings_log::Surface::Tui => Self::Tui,
            settings_log::Surface::Cli => Self::Cli,
        }
    }
}

impl From<settings_log::Class> for SettingClass {
    fn from(c: settings_log::Class) -> Self {
        match c {
            settings_log::Class::Direct => Self::Direct,
            settings_log::Class::Confirmed => Self::Confirmed,
        }
    }
}

/// ST1's log line as served; `can_undo` is the host's (the entry's `undo` and the file now).
pub fn log_entry(entry: &settings_log::Entry, can_undo: bool) -> SettingsLogEntry {
    SettingsLogEntry {
        id: entry.id,
        at_ms: entry.at_ms,
        surface: entry.surface.into(),
        class: entry.class.into(),
        weakening: entry.weakening,
        changes: (entry.changes.iter())
            .map(|c| SettingsLogChange {
                key: c.key.clone(),
                path: c.path.clone(),
                old: c.old.clone(),
                new: c.new.clone(),
                hidden: c.hidden,
            })
            .collect(),
        undoes: entry.undoes,
        can_undo,
    }
}

// ---- The table --------------------------------------------------------------------------------

use ProjectMay::{Restrict, Trust, Yes};
use SettingUnit as U;

const fn int(min: i64, max: i64, unit: SettingUnit) -> Kind {
    Kind::Int {
        min,
        max,
        unit,
        zero: None,
    }
}
const fn int0(min: i64, max: i64, unit: SettingUnit, zero: SettingZero) -> Kind {
    Kind::Int {
        min,
        max,
        unit,
        zero: Some(zero),
    }
}
const LIST: Kind = Kind::List {
    max: 64,
    item_max: 256,
};
const URL: Kind = Kind::Text(2048);
const MS: SettingUnit = U::Ms;
const NO_LIMIT: SettingZero = SettingZero::NoLimit;
const OFF: SettingZero = SettingZero::Off;
const DIALECTS: &[&str] = &["openai_chat", "anthropic_messages", "claude_code"];
const MODES: &[&str] = &["manual", "accept-edits", "plan", "auto"];

/// Every key of the schema, in the order of SETTINGS-UI.md §1 and §9.
pub const ROWS: &[Row] = &[
    // §1.1, §9.1 Models
    row("version", int(1, 1, U::None)).p(Yes).n("The schema version a file declares is not a setting."),
    row("model", Kind::Model { nullable: false }).p(Yes).page(),
    row("fallback_models", Kind::Models(8)).p(Yes).page(),
    row("ui.favorite_models", Kind::Models(32)).now().page(),
    row("default_agent", Kind::Agent).page(),
    row("models.*.context_window", int(1024, 10_000_000, U::Tokens))
        .p(Yes)
        .page(),
    row("models.*.max_output_tokens", int(1, 1_000_000, U::Tokens))
        .p(Yes)
        .page(),
    row("models.*.temperature", Kind::Float { min: 0.0, max: 2.0 })
        .p(Yes)
        .page(),
    row("models.*.top_p", Kind::Float { min: 0.0, max: 1.0 })
        .p(Yes)
        .page(),
    row("models.*.top_k", int(0, 1000, U::None)).p(Yes).page(),
    row("models.*.enable_thinking", Kind::Bool).p(Yes).page(),
    row("models.*.reasoning_budget", int(0, 1_000_000, U::Tokens))
        .p(Yes)
        .page(),
    row("models.*.parallel_tool_calls", Kind::Bool)
        .p(Yes)
        .page(),
    row("models.*.preserve_reasoning_in_history", Kind::Bool).p(Yes).page(),
    row("models.*.options", Kind::Map(32)).c("These fields are added to every request to this model, in every later chat.").page(),
    row("models.*.prompt_addendum", Kind::LongText(4000))
        .p(Yes)
        .c("This text is added to the instructions of every later chat on this model.")
        .d(Dir::Unset)
        .page(),
    row("models.*.reasoning", Kind::Choice(&["none", "nemotron", "toggle", "effort", "openrouter", "anthropic"])).p(Yes).page(),
    row("models.*.think_tags", Kind::Bool).p(Yes).page(),
    row("models.*.images", Kind::Bool).p(Yes).page(),
    // §1.1, §9.2 Providers and keys
    row("provider.dialect", Kind::Choice(DIALECTS))
        .c("Every message to this provider is sent in another form, to the same address.")
        .g(Guard::EnvKey)
        .weak()
        .start()
        .page(),
    row("provider.base_url", URL)
        .c("Your messages, the files the agent reads and the key saved for it will be sent to this address. A key from a variable is not.")
        .g(Guard::EnvKey)
        .weak()
        .start()
        .page(),
    row("provider.api_key", Kind::Text(512)).n("A key is saved in Haecceity's own key file, never written in the settings file.").page(),
    row("provider.api_key_env", LIST).n("The variables read for a key are changed in your settings file, by hand.").page(),
    row("provider.env_file", Kind::Path).n("A file read for a key is changed in your settings file, by hand.").page(),
    row("provider.headers", Kind::SecretMap(16))
        .n("This version shows a provider's headers and does not change them.")
        .start()
        .page(),
    row("provider.connect_timeout_ms", int(1000, 120_000, MS))
        .start()
        .page(),
    row("provider.first_byte_timeout_ms", int(5000, 1_800_000, MS))
        .start()
        .page(),
    row("provider.stream_idle_timeout_ms", int(5000, 1_800_000, MS))
        .start()
        .page(),
    row("provider.max_retries", int(0, 20, U::None)).page(),
    row(
        "provider.requests_per_minute",
        int0(0, 600, U::Requests, NO_LIMIT),
    )
    .start()
    .page(),
    row("provider.settings", Kind::Map(32))
        .c("These settings change how every request to this provider is made.")
        .d(Dir::Unset)
        .start()
        .page(),
    row("providers.*.dialect", Kind::Choice(DIALECTS))
        .c("Every message to this provider is sent in another form, to the same address.")
        .g(Guard::EnvKey)
        .weak()
        .start()
        .page(),
    row("providers.*.base_url", URL)
        .c("Your messages, the files the agent reads and the key saved for it will be sent to this address. A key from a variable is not.")
        .g(Guard::EnvKey)
        .weak()
        .start()
        .page(),
    row("providers.*.api_key", Kind::Text(512)).n("A key is saved in Haecceity's own key file, never written in the settings file.").page(),
    row("providers.*.api_key_env", LIST).n("The variables read for a key are changed in your settings file, by hand.").page(),
    row("providers.*.headers", Kind::SecretMap(16))
        .n("This version shows a provider's headers and does not change them.")
        .start()
        .page(),
    row("providers.*.connect_timeout_ms", int(1000, 120_000, MS))
        .start()
        .page(),
    row(
        "providers.*.first_byte_timeout_ms",
        int(5000, 1_800_000, MS),
    )
    .start()
    .page(),
    row(
        "providers.*.stream_idle_timeout_ms",
        int(5000, 1_800_000, MS),
    )
    .start()
    .page(),
    row(
        "providers.*.requests_per_minute",
        int0(0, 600, U::Requests, NO_LIMIT),
    )
    .start()
    .page(),
    row("providers.*.settings", Kind::Map(32))
        .c("These settings change how every request to this provider is made.")
        .d(Dir::Unset)
        .start()
        .page(),
    // §1.2, §9.3 Asking and safety
    row("tui.permission_mode", Kind::Choice(MODES))
        .c("Every new chat then starts in this mode: it changes files, or runs tools, without asking you first.")
        .d(Dir::Values(&["manual", "plan"]))
        .page(),
    row("permission", Kind::Rules)
        .p(Restrict)
        .c("This changes what Haecceity asks you before a tool runs, in every later chat.")
        .d(Dir::Rules)
        .page(),
    row("agent.*.permission", Kind::Rules)
        .p(Restrict)
        .c("This changes what Haecceity asks you before a tool runs, for this agent.")
        .d(Dir::Rules)
        .page(),
    row("extensions.project", Kind::Bool)
        .c("Every project's own agents, commands, hooks and plugins are read again; each still waits in Review.")
        .d(Dir::Off)
        .page(),
    row("isolation.children", Kind::Choice(&["on", "off"]))
        .n("The isolation can be turned off only in your settings file, by hand.")
        .d(Dir::On)
        .start()
        .page(),
    row("isolation.outside", LIST)
        .n("Something is started outside the isolation only in your settings file, by hand.")
        .d(Dir::Remove)
        .start()
        .page(),
    row("terminal.enabled", Kind::Bool)
        .c("Anyone who can use this page will be able to run commands as you.")
        .d(Dir::Off)
        .now()
        .page(),
    row("folders.browse", Kind::Bool)
        .c("Anyone who can use this page will be able to see the names of your folders and open any of them as a project.")
        .d(Dir::Off)
        .now()
        .page(),
    row("update.check", Kind::Bool)
        .c("Haecceity stops telling you when a new version is out.")
        .d(Dir::On)
        .now()
        .page(),
    row("verify.command", Kind::Text(1000))
        .p(Trust)
        .c("This command runs after the agent's turns, with no question.")
        .d(Dir::Unset)
        .page(),
    row("verify.report", Kind::Bool).c("Haecceity stops saying what was proved after each turn.").d(Dir::On).page(),
    row("verify.trace", Kind::Bool).c("Haecceity stops keeping a record of each chat's work.").d(Dir::On).page(),
    row("verify.remind", Kind::Bool).page(),
    row("verify.strict", Kind::Bool).c("A run without a person no longer fails when nothing was checked.").d(Dir::On).page(),
    row("verify.protected", LIST)
        .p(Restrict)
        .c("A turn may then change these files.")
        .d(Dir::Add)
        .page(),
    row("verify.deliverables", LIST).p(Restrict).page(),
    row("verify.ignore", LIST).c("Changes to these files no longer count when a turn is checked.").d(Dir::Remove).page(),
    row("verify.timeout_ms", int(10_000, 3_600_000, MS))
        .p(Yes)
        .page(),
    // §1.3, §9.4 Tools: servers
    row("mcp.*.type", Kind::Choice(&["local", "remote"]))
        .p(Trust)
        .c("A server is a program that runs on this computer, or an address that receives what the agent sends it.")
        .page(),
    row("mcp.*.command", Kind::Words(64))
        .p(Trust)
        .c("This program runs on this computer whenever a chat starts.")
        .page(),
    row("mcp.*.cwd", Kind::Path).p(Trust).c("The server's program starts in this folder.").page(),
    row("mcp.*.environment", Kind::SecretMap(32))
        .p(Trust)
        .c("A new variable can change what the server's program runs.")
        .d(Dir::SameNames),
    row("mcp.*.url", URL).p(Trust).c("This address receives what the agent sends the server.").page(),
    row("mcp.*.headers", Kind::SecretMap(16)).p(Trust),
    row("mcp.*.enabled", Kind::Bool).p(Trust).page(),
    row("mcp.*.timeout_ms", int(1000, 3_600_000, MS))
        .p(Trust)
        .n("An older setting for both waits. Wait to start and Wait for a tool are used first.")
        .page(),
    row("mcp.*.startup_timeout_ms", int(1000, 3_600_000, MS))
        .p(Trust)
        .page(),
    row("mcp.*.tool_timeout_ms", int(1000, 3_600_000, MS))
        .p(Trust)
        .page(),
    row("mcp.*.max_output_chars", int(1000, 10_000_000, U::Chars))
        .p(Trust)
        .page(),
    row("mcp.*.required", Kind::Bool).p(Trust).page(),
    row("mcp.*.include", LIST).p(Trust).page(),
    row("mcp.*.exclude", LIST).p(Trust).page(),
    row("mcp.*.prompts", Kind::Bool).p(Restrict).page(),
    row("mcp.*.resources", Kind::Bool).p(Restrict).page(),
    row("mcp.*.oauth.client_id", Kind::Text(256))
        .p(Trust)
        .c("The server's sign-in registers as this app.")
        .page(),
    row("mcp.*.oauth.client_metadata_url", URL)
        .p(Trust)
        .c("The server's sign-in registers with the description at this address.")
        .page(),
    row("mcp.*.oauth.callback_port", int(1024, 65535, U::None))
        .p(Trust)
        .c("The server's sign-in comes back to this port of this computer.")
        .page(),
    row("mcp.*.oauth.scope", Kind::Text(512))
        .p(Trust)
        .c("The server's sign-in asks for these permissions.")
        .page(),
    row("mcp_catalog.enabled", Kind::Bool).now().page(),
    row("mcp_catalog.url", URL)
        .c("Add a server then lists the servers this address offers.")
        .d(Dir::Unset)
        .now()
        .page(),
    // hooks
    row(
        "hooks.*.event",
        Kind::Choice(&["session_start", "pre_tool", "post_tool", "turn_end"]),
    )
    .p(Trust)
    .c("This hook then runs at another moment.")
    .weak()
    .page(),
    row("hooks.*.command", Kind::Text(2000))
        .p(Trust)
        .c("This command runs on this computer, with no question, at the hook's moment.")
        .weak()
        .page(),
    row("hooks.*.tools", LIST).p(Trust).c("This hook then runs around other tools.").weak().page(),
    row("hooks.*.timeout_ms", int(1000, 3_600_000, MS))
        .p(Trust)
        .page(),
    row("hooks.*.enabled", Kind::Bool)
        .p(Trust)
        .c("A hook that runs before a tool can refuse it; turned off, it no longer does.")
        .d(Dir::Off)
        .g(Guard::PreTool)
        .page(),
    // code helpers
    row("lsp.enabled", Kind::Bool).p(Restrict).page(),
    row("lsp.wait_ms", int(1000, 60_000, MS)).p(Yes).page(),
    row("lsp.servers.*.enabled", Kind::Bool).p(Trust).page(),
    row("lsp.servers.*.command", Kind::Words(32))
        .p(Trust)
        .c("This program runs on this computer whenever a chat edits a file it reads.")
        .d(Dir::Unset)
        .page(),
    row("lsp.servers.*.extensions", LIST).p(Trust).page(),
    row("lsp.servers.*.env", Kind::SecretMap(32))
        .p(Trust)
        .n("This version shows a language server's variables and does not change them.")
        .page(),
    row("lsp.servers.*.initialization", Kind::Opaque)
        .p(Trust)
        .n("This value has parts this page does not edit.")
        .page(),
    // skills, plugins, agents, commands
    row("skills.paths", LIST)
        .p(Yes)
        .c("The skills in this folder are offered in every later chat.")
        .d(Dir::Remove)
        .page(),
    row("plugins.paths", LIST)
        .p(Yes)
        .c("The hooks, servers and commands of the plugins in this folder run on this computer in every later chat, with no question.")
        .d(Dir::Remove)
        .page(),
    row("plugins.disabled", LIST)
        .p(Yes)
        .c("This plugin's hooks, commands and instructions are loaded into every later chat.")
        .d(Dir::Add)
        .page(),
    row("agent.*.description", Kind::Text(500))
        .p(Yes)
        .c("This changes what the model is told this agent is for.")
        .page(),
    row(
        "agent.*.mode",
        Kind::Choice(&["primary", "subagent", "all"]),
    )
    .p(Yes)
    .c("This agent can then be used in other places.")
    .page(),
    row("agent.*.model", Kind::Model { nullable: true })
        .p(Yes)
        .c("This agent then sends its work to this model.")
        .page(),
    row("agent.*.prompt", Kind::LongText(20_000))
        .p(Yes)
        .c("These instructions steer every later chat in this agent.")
        .page(),
    row("agent.*.temperature", Kind::Float { min: 0.0, max: 2.0 })
        .p(Yes)
        .page(),
    row("agent.*.top_p", Kind::Float { min: 0.0, max: 1.0 })
        .p(Yes)
        .page(),
    row("agent.*.steps", int(1, 1000, U::None))
        .p(Yes)
        .c("This agent may then take more steps in one turn.")
        .d(Dir::Lower)
        .page(),
    row("agent.*.enable_thinking", Kind::Bool).p(Yes).page(),
    row("agent.*.parallel_tool_calls", Kind::Bool).p(Yes).page(),
    row("agent.*.hidden", Kind::Bool).p(Yes).page(),
    row("agent.*.disable", Kind::Bool).p(Yes).page(),
    row("agent.*.instructions", Kind::Bool).p(Yes).page(),
    row("command.*.template", Kind::LongText(20_000))
        .p(Trust)
        .c("This text is sent to the model whenever the command is run.")
        .d(Dir::Unset)
        .page(),
    row("command.*.description", Kind::Text(500))
        .p(Trust)
        .page(),
    row("command.*.agent", Kind::Agent)
        .p(Trust)
        .c("The command then runs in this agent.")
        .d(Dir::Unset)
        .page(),
    row("command.*.model", Kind::Model { nullable: true })
        .p(Trust)
        .c("The command then sends its work to this model.")
        .d(Dir::Unset)
        .page(),
    // §9.4 Subagents, `[A10]`: raising a cap, "No limit", batch on and explore always ask first.
    row("subagents.explore", Kind::Choice(&["auto", "on", "off"]))
        .c("The model then hands searches to a helper more often, in runs without a person too.")
        .d(Dir::Order(&["off", "auto", "on"]))
        .page(),
    row("subagents.parallel", int(1, 8, U::None))
        .c("More helpers may then run at once.")
        .d(Dir::Lower)
        .page(),
    row("subagents.parallel_by_provider", Kind::Map(16))
        .c("More helpers may then run at once on these providers.")
        .d(Dir::None)
        .page(),
    row("subagents.batch", Kind::Bool)
        .c("The model may then start several helpers in one request.")
        .d(Dir::Off)
        .page(),
    row("subagents.per_turn", int(1, 32, U::None))
        .c("More helpers may then run in one turn.")
        .d(Dir::Lower)
        .page(),
    row(
        "subagents.tokens_per_turn",
        int0(0, 10_000_000, U::Tokens, NO_LIMIT),
    )
    .c("Helpers may then spend more in one turn.")
    .d(Dir::Lower)
    .page(),
    row("subagents.seconds", int0(0, 86_400, U::Seconds, NO_LIMIT))
        .c("One helper may then run longer.")
        .d(Dir::Lower)
        .page(),
    row("subagents.result_bytes", int(1024, 51_200, U::Bytes))
        .c("A helper's answer may then be longer.")
        .d(Dir::Lower)
        .page(),
    // web (`crates/hae-config/src/web.rs`), `[A9]` and `[A15]`
    row("web.enabled", Kind::Bool)
        .p(Restrict)
        .c("The agent can then search the web and read pages again.")
        .d(Dir::Off)
        .start()
        .page(),
    row("web.allow_domains", LIST)
        .c("The agent may then read more sites: an empty list is any public site.")
        .d(Dir::AllowList)
        .start()
        .page(),
    row("web.deny_domains", LIST)
        .p(Restrict)
        .c("The agent may then read a site you had blocked.")
        .d(Dir::Add)
        .start()
        .page(),
    row("web.sources.*.enabled", Kind::Bool)
        .p(Restrict)
        .start()
        .page(),
    row("web.sources.*.key_env", Kind::Text(128)).n("A source's key is a variable of this computer, named in your settings file by hand."),
    row("web.limits.searches_per_turn", int(1, 50, U::None))
        .p(Restrict)
        .start()
        .page(),
    row("web.limits.searches_per_session", int(1, 2000, U::None))
        .p(Restrict)
        .start()
        .page(),
    row("web.limits.fetches_per_turn", int(1, 200, U::Pages))
        .p(Restrict)
        .start()
        .page(),
    row("web.fetch.timeout_s", int(5, 120, U::Seconds))
        .p(Restrict)
        .start()
        .page(),
    row("web.cache.max_mb", int(50, 5000, U::Mib))
        .start()
        .page(),
    row("web.index.record", Kind::Bool)
        .p(Restrict)
        .start()
        .page(),
    row(
        "web.index.max_gb",
        Kind::Float {
            min: 0.1,
            max: 50.0,
        },
    )
    .start()
    .page(),
    row("web.crawl.background", Kind::Bool)
        .c("Haecceity then reads pages in the background, with no chat open.")
        .d(Dir::Off)
        .start()
        .page(),
    row("web.crawl.pages_per_day", int(1, 50_000, U::Pages))
        .start()
        .page(),
    row("web.crawl.pages_per_host_per_day", int(1, 5000, U::Pages))
        .start()
        .page(),
    row("web.server.url", URL)
        .c("Every web search you make is then sent to this address, without your search server's key variable.")
        .d(Dir::Unset)
        .start()
        .page(),
    row("web.server.key_env", Kind::Text(128)).n("A search server's key is a variable of this computer, named in your settings file by hand.").page(),
    row("web.log", Kind::Bool)
        .c("Haecceity stops keeping a list of the web requests it makes.")
        .d(Dir::On)
        .start()
        .page(),
    row("web.lang", Kind::Text(16)).start().page(),
    // §1.4, §9.5 Memory and knowledge
    row("instructions", LIST)
        .p(Yes)
        .c("These files are added to what every later chat starts with.")
        .d(Dir::Remove)
        .page(),
    row("compaction.auto", Kind::Bool).p(Yes).page(),
    row("compaction.prune", Kind::Bool).p(Yes).page(),
    row("compaction.reserved_tokens", int(0, 1_000_000, U::Tokens))
        .p(Yes)
        .page(),
    row("tool_output.max_lines", int(100, 20_000, U::Lines))
        .p(Yes)
        .page(),
    row("tool_output.max_bytes", int(4096, 1_048_576, U::Bytes))
        .p(Yes)
        .page(),
    row("learn.ledger", Kind::Bool).p(Yes).page(),
    row("knowledge.enabled", Kind::Bool).page(),
    row("knowledge.map_tokens", int0(0, 8000, U::Tokens, OFF)).page(),
    row("knowledge.tool_max_chars", int0(0, 100_000, U::Chars, OFF)).page(),
    row("knowledge.languages", LIST).p(Restrict).page(),
    row("knowledge.exclude", LIST).p(Restrict).page(),
    row("knowledge.git", Kind::Bool).p(Restrict).page(),
    row("knowledge.max_files", int(100, 1_000_000, U::Files)).page(),
    row("knowledge.max_file_bytes", int(1024, 104_857_600, U::Bytes)).page(),
    row("knowledge.max_nodes", int(1000, 10_000_000, U::Nodes)).page(),
    row("knowledge.hint", Kind::Bool).page(),
    row("knowledge.retrieve_tokens", int0(0, 8000, U::Tokens, OFF)).page(),
    row("knowledge.model.mode", Kind::Choice(&["turn_end", "off"])).page(),
    row("knowledge.model.model", Kind::Model { nullable: true }).page(),
    row(
        "knowledge.model.max_tokens_per_turn",
        int(500, 50_000, U::Tokens),
    )
    .page(),
    row("knowledge.model.max_tokens_per_session", int(1000, 1_000_000, U::Tokens)).page(),
    row("knowledge.chats.enabled", Kind::Bool).page(),
    row("knowledge.chats.turn_chars", int(300, 4000, U::Chars)).page(),
    row("knowledge.chats.long_chats", int(0, 10_000, U::None)).page(),
    row("knowledge.chats.retrieve", Kind::Bool).page(),
    row(
        "knowledge.chats.retain_days",
        int0(0, 3650, U::Days, NO_LIMIT),
    )
    .page(),
    // §1.5, §9.6 Team and forges
    row("team.repository", URL).n("Your team is started and joined in the Team place.").page(),
    row("team.publish", Kind::Choice(&["ask", "auto", "off"]))
        .c("What you worked on is then published to the team's repository without asking you.")
        .d(Dir::Order(&["off", "ask", "auto"]))
        .page(),
    row("team.level", Kind::Choice(&["work", "notes"]))
        .c("The texts of your notes are then published to the team too.")
        .d(Dir::Order(&["work", "notes"]))
        .page(),
    row("team.redact", LIST).c("These files can then be named in what is published.").d(Dir::Add).page(),
    row("team.redact_labels", LIST).c("These words can then appear in what is published.").d(Dir::Add).page(),
    row("team.sync_minutes", int(1, 1440, U::Minutes)).page(),
    row("team.idle_minutes", int(1, 1440, U::Minutes)).page(),
    row("team.directives_tokens", int(0, 4000, U::Tokens)).page(),
    row("team.directives_unattended", Kind::Bool)
        .c("The team's directions then steer runs without a person too.")
        .d(Dir::Off)
        .page(),
    row("team.stalled_days", int(1, 365, U::Days)).page(),
    row("team.detail_days", int(1, 3650, U::Days)).page(),
    row("team.max_clone_mib", int(16, 10_240, U::Mib)).page(),
    row("team.max_packets_per_day", int(1, 10_000, U::None)).page(),
    row("team.board_write", Kind::Bool).n("This version of Haecceity does not mirror the board to a forge.").page(),
    row(
        "team.chats.share",
        Kind::Choice(&["off", "notes", "excerpts"]),
    )
    .c("More of a chat may then be shared with the team.")
    .d(Dir::Order(&["off", "notes", "excerpts"]))
    .page(),
    row(
        "forge.*.kind",
        Kind::Choice(&["github", "gitlab", "gitea", "azure_devops"]),
    )
    .c("Haecceity will sign in to this host as this kind of forge.")
    .g(Guard::NoSignIn)
    .weak()
    .page(),
    row("forge.*.token_env", Kind::Text(128)).n("A forge's token variable is named in your settings file, by hand.").page(),
    row("forge.*.client_id", Kind::Text(256))
        .c("The sign-in to this host registers as this app.")
        .g(Guard::NoSignIn)
        .page(),
    row("forge.*.tenant", Kind::Text(128)).n("This version of Haecceity does not use a tenant.").page(),
    row("forge.*.allow_private", Kind::Bool)
        .c("Haecceity then connects to this address even though it is not on the public internet.")
        .d(Dir::Off)
        .g(Guard::NoSignIn)
        .weak()
        .page(),
    row("forge.*.ca_file", Kind::Path)
        .c("Haecceity then trusts the certificates this authority signs, for this host.")
        .d(Dir::Unset)
        .g(Guard::NoSignIn)
        .weak()
        .page(),
    // §1.6, §9.7 This computer: the terminal UI's look
    row("tui.theme", Kind::Choice(&["auto", "dark", "light"]))
        .p(Yes)
        .start()
        .page(),
    row("tui.ascii", Kind::Bool).p(Yes).start().page(),
    row("tui.motion", Kind::Choice(&["full", "reduced"]))
        .p(Yes)
        .start()
        .page(),
    row("tui.screen_reader", Kind::Bool).p(Yes).start().page(),
    row("tui.show_thinking", Kind::Bool).p(Yes).start().page(),
    row("tui.keybinds", Kind::Map(128)).start().page(),
    row("tui.mouse", Kind::Bool).p(Yes).start().page(),
];

#[cfg(test)]
mod tests;
