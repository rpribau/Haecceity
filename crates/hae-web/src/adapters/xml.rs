//! XML sources (arXiv's Atom API): a small element tree read with `quick-xml` (depth capped at 512, S26), items
//! found by an element path (`/feed/entry`), fields by a path relative to the item (`/title`, `/link@href`,
//! `/author/name`). Namespace prefixes are ignored (local names).

use hae_net::Response;
use quick_xml::Reader;
use quick_xml::events::Event;
use serde_json::Value;

use super::SourceError;
use super::json::{broke, looks_html};
use super::template::Item;
use crate::registry::{Registry, Source};

const MAX_DEPTH: usize = 512;
const MAX_NODES: usize = 200_000;

#[derive(Debug, Default)]
pub(crate) struct Node {
    name: String,
    attrs: Vec<(String, String)>,
    text: String,
    children: Vec<Node>,
}

impl Node {
    fn child(&self, name: &str) -> Option<&Node> {
        self.children.iter().find(|c| c.name == name)
    }
}

impl Item for Node {
    fn get(&self, path: &str) -> Option<Value> {
        let (elems, attr) = match path.rsplit_once('@') {
            Some((e, a)) => (e, Some(a)),
            None => (path, None),
        };
        let mut n = self;
        for seg in elems.split('/').filter(|s| !s.is_empty()) {
            n = n.child(seg)?;
        }
        let s = match attr {
            Some(a) => n.attrs.iter().find(|(k, _)| k == a)?.1.clone(),
            None => n.text.split_whitespace().collect::<Vec<_>>().join(" "),
        };
        Some(Value::String(s))
    }
}

/// The document element.
pub(crate) fn parse(reg: &Registry, s: &Source, resp: &Response) -> Result<Node, SourceError> {
    if looks_html(resp) {
        return Err(broke(reg, s, "answered HTML where XML was expected"));
    }
    let text = String::from_utf8_lossy(&resp.body);
    tree(&text).map_err(|e| SourceError::Failed(format!("{}: unreadable XML ({e})", s.title)))
}

pub(crate) fn tree(text: &str) -> Result<Node, String> {
    let mut reader = Reader::from_str(text);
    let mut stack: Vec<Node> = vec![Node::default()];
    let mut count = 0usize;
    loop {
        match reader.read_event().map_err(|e| e.to_string())? {
            Event::Start(e) => {
                if stack.len() > MAX_DEPTH {
                    return Err(format!("nested deeper than {MAX_DEPTH} levels"));
                }
                count += 1;
                if count > MAX_NODES {
                    return Err("too many elements".into());
                }
                stack.push(element(&e));
            }
            Event::Empty(e) => {
                let n = element(&e);
                stack.last_mut().expect("root").children.push(n);
            }
            Event::End(_) => {
                if stack.len() > 1 {
                    let n = stack.pop().expect("checked");
                    stack.last_mut().expect("root").children.push(n);
                }
            }
            Event::Text(t) => stack
                .last_mut()
                .expect("root")
                .text
                .push_str(&t.xml10_content()),
            Event::CData(t) => stack
                .last_mut()
                .expect("root")
                .text
                .push_str(&t.xml10_content()),
            Event::GeneralRef(r) => {
                let c = match r.resolve_char_ref().ok().flatten() {
                    Some(c) => Some(c),
                    None => match &*r.into_inner() {
                        "amp" => Some('&'),
                        "lt" => Some('<'),
                        "gt" => Some('>'),
                        "quot" => Some('"'),
                        "apos" => Some('\''),
                        _ => None,
                    },
                };
                if let Some(c) = c {
                    stack.last_mut().expect("root").text.push(c);
                }
            }
            Event::Eof => break,
            _ => {}
        }
    }
    let doc = stack.into_iter().next().unwrap_or_default();
    doc.children
        .into_iter()
        .next()
        .ok_or_else(|| "no document element".into())
}

fn element(e: &quick_xml::events::BytesStart<'_>) -> Node {
    Node {
        name: local(e.local_name().as_ref()),
        attrs: e
            .attributes()
            .filter_map(Result::ok)
            .map(|a| {
                (
                    local(a.key.local_name().as_ref()),
                    a.normalized_value(quick_xml::XmlVersion::Implicit1_0)
                        .map(|v| v.into_owned())
                        .unwrap_or_default(),
                )
            })
            .collect(),
        ..Node::default()
    }
}

fn local(b: &str) -> String {
    b.to_string()
}

/// Whether the document element is the first element of `path`.
pub(crate) fn fits(root: &Node, path: &str) -> bool {
    path.split('/')
        .find(|s| !s.is_empty())
        .is_none_or(|first| first == root.name)
}

/// The items at `path` (`/feed/entry`: the root must be `feed`; its `entry` children).
pub(crate) fn items<'a>(root: &'a Node, path: &str) -> Vec<&'a dyn Item> {
    let mut segs = path.split('/').filter(|s| !s.is_empty());
    match segs.next() {
        Some(first) if first != root.name => return Vec::new(),
        None => return vec![root as &dyn Item],
        _ => {}
    }
    let segs: Vec<&str> = segs.collect();
    let Some((last, parents)) = segs.split_last() else {
        return vec![root as &dyn Item];
    };
    let mut n = root;
    for p in parents {
        match n.child(p) {
            Some(c) => n = c,
            None => return Vec::new(),
        }
    }
    n.children
        .iter()
        .filter(|c| c.name == *last)
        .map(|c| c as &dyn Item)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn atom_paths_and_depth_cap() {
        let doc = tree(r#"<?xml version="1.0"?><feed xmlns="http://www.w3.org/2005/Atom"><entry><title>A &amp; B&#33;</title><link href="https://x.example/1" rel="alternate"/><author><name>N</name></author></entry><entry><title><![CDATA[C <d>]]></title></entry></feed>"#).unwrap();
        let it = items(&doc, "/feed/entry");
        assert_eq!(it.len(), 2);
        assert_eq!(it[0].get("/title").unwrap(), "A & B!");
        assert_eq!(it[0].get("/link@href").unwrap(), "https://x.example/1");
        assert_eq!(it[0].get("/author/name").unwrap(), "N");
        assert_eq!(it[1].get("/title").unwrap(), "C <d>");
        assert!(items(&doc, "/rss/channel/item").is_empty());
        let deep = "<a>".repeat(600) + &"</a>".repeat(600);
        assert!(tree(&deep).unwrap_err().contains("deeper"));
    }
}
