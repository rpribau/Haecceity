//! What a person attaches to a message (docs/design/ATTACH-STEER-IMAGES.md §4, D1): one place
//! where every reference (an `@path` in the text, `/attach`, the page's + menu) becomes the text
//! the model gets and the [`Attached`] the chat shows, before the turn's first request.
//!
//! A path is opened by [`open_for_person`] and by nothing else here (R1; `one_door.rs` keeps this
//! file without a call of its own), a page is fetched as `/web fetch` does (R5), an upload was
//! judged by [`judge_upload`] when it arrived (R3), a server's resource is read by that server (MP2,
//! docs/design/V0.3.2-PART-B.md §5.3). All of it is hostile text: a file's cannot close
//! its block, a name is one escaped, quoted line. One refused does not stop the message (D9): the
//! person and the model are both told. A folder is opened here and becomes its card or listing in
//! [`crate::attach_folder`], all of a message's together: they share one time limit.

use std::collections::{BTreeMap, HashSet};
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use hae_protocol::text::{ATTACHED_HEAD, for_model, hide_credentials, inside_block};
use hae_protocol::{AttachKind, AttachRef, Attached, Picture, visible};
use hae_tools::builtin::{NotRead, PersonFile, is_picture, open_for_person, sniff_image};
use hae_tools::{ToolContext, ToolError};
use serde_json::json;

use crate::attach_folder::{self, Opened};
use crate::blobs::{Blobs, picture_line};
use crate::command::file_refs;
use crate::permission::hide_held;

/// What an [`AttachRef::Url`] that names a server's resource starts with: `mcp:<server>:<address>`.
pub const RESOURCE: &str = "mcp:";

/// Attachments in one message (§4.1).
pub const MAX_ATTACHMENTS: usize = 10;
/// A text file from the person's computer is taken whole up to this, else refused.
pub const MAX_UPLOAD_TEXT: usize = MAX_TEXT;
/// A picture from the person's computer, as the page scaled it.
pub const MAX_UPLOAD_PICTURE: usize = 3_000_000;

/// What of a text file is sent: the `read` tool's limits.
const MAX_TEXT: usize = 50 * 1024;
const MAX_LINES: usize = 2000;
const MAX_LINE_CHARS: usize = 2000;
/// The longest shown name (§4.3).
const MAX_NAME: usize = 120;

/// What resolving takes from the engine: the calling chat's own things, never a name a client sent.
pub struct Context<'a> {
    /// The door (R1): the project, the working folder, the turn's token and the gate that asks. Its
    /// `session_id` is the chat, its `permissions.reads_images()` the model's.
    pub tools: ToolContext,
    /// The values hidden in every attached text (`hide_held`).
    pub secrets: &'a [String],
    /// A person drives this engine (`EngineDeps::config_write`): only then are a page and an upload
    /// taken (`[A4]`).
    pub person: bool,
    pub uploads: &'a Uploads,
    pub blobs: Blobs,
    /// The page (§7) and the folder's card (§6); `None` when off.
    pub web: Option<&'a Arc<crate::web::WebStack>>,
    pub knowledge: Option<&'a Arc<crate::knowledge::KnowledgeCore>>,
    /// The servers whose resources can be attached.
    pub mcp: &'a Mutex<Vec<hae_mcp::McpManager>>,
}

/// What [`resolve`] made of a message's references.
#[derive(Debug, Default)]
pub struct Resolved {
    /// Appended to the message's text for the model; empty when nothing was attached. It opens with
    /// [`ATTACHED_HEAD`], where every reader of what the person typed cuts (`[A2]`).
    pub section: String,
    /// In order; stored on the message and sent as `AgentEvent::Attached`.
    pub attachments: Vec<Attached>,
    /// Lines the person is told, as `Error` events: `<name> was not attached: <refused>`.
    pub said: Vec<String>,
    /// The trace's notes (§12.5): a kind, a size, an outcome; never content.
    pub notes: Vec<String>,
    /// Pages asked for, each counted as a fetch of the turn (§7).
    pub pages: u32,
}

/// One reference that was taken.
struct Taken {
    attached: Attached,
    /// Its block of the section.
    block: String,
    /// What the trace says of it, after `attach: `.
    noted: String,
}

/// What a path gave.
enum Got {
    Taken(Box<Taken>),
    Folder(Opened),
}

fn taken(it: Taken) -> Got {
    Got::Taken(Box::new(it))
}

/// Why one was not.
struct Refused {
    /// To the person and the model.
    why: String,
    /// To the trace: fixed words, so no name, host or outside path.
    noted: &'static str,
}

fn no(noted: &'static str, why: impl Into<String>) -> Refused {
    Refused {
        why: why.into(),
        noted,
    }
}

fn stopped() -> Refused {
    no("stopped", "stopped")
}

/// `typed` is the message as the person typed it, whose `@path` tokens count as references after
/// `refs`; `None` for a command, whose template reads its own (`[A18]`).
pub async fn resolve(ctx: &Context<'_>, typed: Option<&str>, refs: &[AttachRef]) -> Resolved {
    let mut out = Resolved::default();
    let mut seen = HashSet::new();
    let mut pictures = 0;
    // One a reference, in order; the folders' are filled in after the loop.
    let mut results: Vec<(AttachRef, Result<Taken, Refused>)> = Vec::new();
    let mut folders: Vec<(usize, Opened)> = Vec::new();
    let typed = file_refs(typed.unwrap_or_default());
    let typed = (typed.into_iter()).map(|(_, _, path)| (AttachRef::Path { path }, true));
    for (r, typed) in (refs.iter().map(|r| (r.clone(), false))).chain(typed) {
        let full = match &r {
            // `~` is the engine's to read: a page does not know where home is (R15).
            AttachRef::Path { path } if !typed => {
                Some(ctx.tools.cwd.join(hae_config::expand_home(path)))
            }
            AttachRef::Path { path } => Some(ctx.tools.cwd.join(path)),
            _ => None,
        };
        // A word with an `@` that names nothing here is text, and so is a folder's without its `/`.
        let dir = matches!(&r, AttachRef::Path { path } if path.ends_with('/'));
        if typed && !(full.as_ref()).is_some_and(|f| f.exists() && f.is_dir() == dir) {
            continue;
        }
        if !seen.insert(
            match (&full, &r) {
                (Some(full), _) => json!(full.canonicalize().unwrap_or_else(|_| full.clone())),
                (None, r) => json!(r),
            }
            .to_string(),
        ) {
            continue;
        }
        let started = Instant::now();
        let taken = if results.len() >= MAX_ATTACHMENTS {
            Err(no(
                "more than 10",
                format!("one message carries at most {MAX_ATTACHMENTS} things"),
            ))
        } else if ctx.tools.cancel.is_cancelled() {
            Err(stopped())
        } else {
            match (&r, full) {
                (AttachRef::Url { url }, _) if url.starts_with(RESOURCE) => tokio::select! {
                    taken = resource(ctx, url, pictures + 1) => taken.map(self::taken),
                    () = ctx.tools.cancel.cancelled() => Err(stopped()),
                },
                (AttachRef::Url { url }, _) => page(ctx, url, &mut out.pages).await.map(taken),
                (AttachRef::Upload { id }, _) => uploaded(ctx, id, pictures + 1).map(taken),
                (AttachRef::Path { .. }, full) => {
                    let full = full.unwrap_or_default();
                    tokio::select! {
                        taken = path(ctx, &full, pictures + 1) => taken,
                        () = ctx.tools.cancel.cancelled() => Err(stopped()),
                    }
                }
            }
        };
        let taken = match taken {
            Ok(Got::Taken(mut t)) => {
                pictures += usize::from(t.attached.picture.is_some());
                t.noted += &format!(", {} ms", started.elapsed().as_millis());
                Ok(*t)
            }
            Ok(Got::Folder(opened)) => {
                folders.push((results.len(), opened));
                Err(stopped())
            }
            Err(why) => Err(why),
        };
        results.push((r, taken));
    }
    if !folders.is_empty() {
        let (at, opened): (Vec<usize>, Vec<Opened>) = folders.into_iter().unzip();
        let root = &ctx.tools.project_root;
        tokio::select! {
            sent = attach_folder::send(ctx.knowledge, root, ctx.secrets, opened) => {
                for (i, folder) in at.into_iter().zip(sent) {
                    results[i].1 = Ok(Taken {
                        attached: folder.attached,
                        block: folder.text,
                        noted: folder.note,
                    });
                }
            }
            // Each stays as `stopped`.
            () = ctx.tools.cancel.cancelled() => {}
        }
    }
    if !results.is_empty() {
        out.section = format!("\n\n{ATTACHED_HEAD}");
    }
    for (r, taken) in results {
        let (attached, block, noted) = match taken {
            Ok(t) => (t.attached, t.block, t.noted),
            Err(why) => {
                let attached = refused(ctx, &r, &visible(&why.why));
                let said = attached.refused.as_deref().unwrap_or_default();
                out.said
                    .push(format!("{} was not attached: {said}", attached.name));
                // The address whole: the model may still ask to fetch it.
                let name = attached.url.as_ref().unwrap_or(&attached.name);
                let said = inside_block(said.trim_end_matches('.'));
                let block = format!("[not attached: {}: {said}]", json!(name));
                (attached, block, format!("refused ({})", why.noted))
            }
        };
        out.section.push_str(&format!("\n\n{block}"));
        out.notes.push(format!("attach: {noted}"));
        out.attachments.push(attached);
    }
    out
}

/// T90-001: a file a command's template names (`@path`, from the working folder; `[A18]`: whole, in
/// place), read through the `read` tool's decision on the opened object; `None` when nothing is there.
pub async fn person_read(ctx: &Context<'_>, path: &str) -> Result<Option<String>, ToolError> {
    let full = ctx.tools.cwd.join(path);
    let read = hae_tools::builtin::read_judged(&ctx.tools, &full);
    let bytes = tokio::select! {
        r = read => r?,
        _ = ctx.tools.cancel.cancelled() => return Err(ToolError::Cancelled),
    };
    Ok(bytes.map(|b| hide_held(&String::from_utf8_lossy(&b), ctx.secrets)))
}

/// A path, through the door (R1). `n`: the picture's number in the message, if it is one.
async fn path(ctx: &Context<'_>, full: &Path, n: usize) -> Result<Got, Refused> {
    let opened = open_for_person(&ctx.tools, full, MAX_TEXT as u64).await;
    let file = match opened {
        Ok(Some(file)) => file,
        Ok(None) => return Err(no("nothing there", "there is nothing at this path")),
        Err(ToolError::Cancelled) => return Err(stopped()),
        Err(ToolError::Rejected { .. }) => {
            return Err(no("not allowed", "reading it was not allowed"));
        }
        // The gate's own table, for a data folder that is not the one of the door's judge.
        Err(ToolError::PermissionDenied { pattern, .. }) => {
            return Err(match never_read(ctx, &pattern) {
                Some(refused) => refused,
                None => no("denied", "your permission rules do not let it be read"),
            });
        }
        Err(e) => return Err(no("not read", e.to_string())),
    };
    let whole = visible(&file.path);
    let outside = Path::new(&file.path).is_absolute();
    let noted = if outside {
        "outside the project".to_owned()
    } else {
        whole.clone()
    };
    let named = (Path::new(&file.path).file_name())
        .map_or_else(|| file.path.clone(), |n| n.to_string_lossy().into_owned());
    let mut attached = Attached {
        bytes: file.size,
        path: Some(whole),
        ..blank(AttachKind::File, &named)
    };
    match file.what {
        PersonFile::Text(bytes) => {
            let more = bytes.len() > MAX_TEXT;
            let text = hide_held(&String::from_utf8_lossy(&bytes), ctx.secrets);
            let cut = cut_text(&text, more, file.size);
            attached.note = cut.note;
            Ok(taken(Taken {
                block: file_block(
                    "path", &file.path, file.size, cut.lines, &cut.text, cut.after,
                ),
                attached,
                noted: format!("file {} bytes ({noted})", file.size),
            }))
        }
        PersonFile::Picture(bytes) => picture(ctx, attached, &bytes, n).map(taken),
        PersonFile::Folder(names) => Ok(Got::Folder(Opened {
            path: file.path,
            real: file.real,
            entries: (names.into_iter())
                .filter_map(|(name, dir)| Some((name.into_string().ok()?, dir)))
                .collect(),
        })),
        PersonFile::Refused(why) => Err(not_taken(why, &file.path, file.size)),
        PersonFile::Never(why) => {
            let real = file.real.to_string_lossy();
            Err((never_read(ctx, &real).or_else(|| never_read(ctx, &why)))
                .unwrap_or_else(|| never("a place only Haecceity reads")))
        }
    }
}

/// Keeps the picture as a blob of the chat; the message gets its reference and its line.
fn picture(
    ctx: &Context<'_>,
    attached: Attached,
    bytes: &[u8],
    n: usize,
) -> Result<Taken, Refused> {
    let kept = (ctx.blobs.put(&ctx.tools.session_id, bytes))
        .map_err(|e| no("not kept", format!("the picture could not be kept: {e}")))?;
    let sees = ctx.tools.permissions.reads_images();
    let sent = if sees { "sent" } else { "not sent" };
    Ok(Taken {
        block: picture_line(n, &attached.name, &kept),
        noted: format!(
            "picture {} bytes {}x{}, {sent}",
            kept.bytes, kept.width, kept.height
        ),
        attached: Attached {
            kind: AttachKind::Image,
            bytes: kept.bytes,
            note: (!sees).then(|| crate::blobs::NOT_READ.to_owned()),
            picture: Some(kept),
            ..attached
        },
    })
}

/// What the person sent from their computer, judged when it arrived; it waits no longer.
fn uploaded(ctx: &Context<'_>, id: &str, n: usize) -> Result<Taken, Refused> {
    if !ctx.person {
        return Err(no(
            "no person here",
            "a file from a computer is attached only where a person is present",
        ));
    }
    let Some(Upload { attached, bytes }) = ctx.uploads.take(id) else {
        return Err(no(
            "no longer here",
            "it was not kept when hae serve stopped; attach it again",
        ));
    };
    if attached.picture.is_some() {
        return picture(ctx, attached, &bytes, n);
    }
    let text = String::from_utf8_lossy(&bytes);
    let lines = Some(text.lines().count());
    Ok(Taken {
        block: file_block("name", &attached.name, attached.bytes, lines, &text, None),
        noted: format!("file {} bytes (from a computer)", attached.bytes),
        attached,
    })
}

/// A page, fetched as `/web fetch` does (§7, R5), where a person drives the engine (`[A4]`).
async fn page(ctx: &Context<'_>, url: &str, pages: &mut u32) -> Result<Taken, Refused> {
    use hae_web::Format;
    if !ctx.person {
        return Err(no(
            "no person here",
            "a page is attached only where a person is present",
        ));
    }
    let session = &ctx.tools.session_id;
    let Some(stack) = ctx.web.filter(|stack| stack.web.enabled(session)) else {
        return Err(no("the web is off", "the web is off in this chat"));
    };
    let most = stack.web.config().fetches_per_turn;
    if *pages >= most {
        return Err(no(
            "the turn's page limit",
            format!("limit reached: {most} page fetches this turn"),
        ));
    }
    *pages += 1;
    let fetched = crate::commands::web::fetch(
        stack,
        session,
        url.trim(),
        None,
        Format::Markdown,
        &ctx.tools.cancel,
    );
    let page = fetched.await.map_err(|line| {
        let line = line.strip_prefix("refused: ").unwrap_or(&line);
        if ctx.tools.cancel.is_cancelled() {
            stopped()
        } else if line.ends_with(" is a private or local address")
            || line.ends_with(" is a local or reserved name")
        {
            no(
                "a private or local address",
                format!("{line}. Haecceity does not fetch those."),
            )
        } else if line.starts_with("not a text page (image/") {
            no(
                "an address of a picture",
                "that address is a picture. Save it and attach the file.",
            )
        } else {
            no("the web engine refused it", line)
        }
    })?;
    let host = page.final_url.host_str().unwrap_or_default().to_owned();
    let titled = !page.title.trim().is_empty();
    let name = if titled {
        hae_web::result::title_line(&page.title)
    } else {
        host.clone()
    };
    let characters = page.content.chars().count();
    Ok(Taken {
        attached: Attached {
            url: Some(shown_url(&page.final_url)),
            bytes: page.content.len() as u64,
            note: (page.next_offset).map(|n| format!("the first {n} characters")),
            ..blank(AttachKind::Url, &name)
        },
        block: hide_held(&page.render(), ctx.secrets),
        noted: format!("page {}, {characters} characters", visible(&host)),
    })
}

/// The server and the address of a `mcp:<server>:<address>`, and the server's resources while it is
/// connected and gives some.
fn server_of<'r>(
    ctx: &Context<'_>,
    reference: &'r str,
) -> (&'r str, &'r str, Option<Arc<hae_mcp::resources::Server>>) {
    let rest = reference.strip_prefix(RESOURCE).unwrap_or(reference);
    let (server, uri) = rest.split_once(':').unwrap_or((rest, ""));
    let managers = crate::run::lock(ctx.mcp);
    let resources = managers.iter().find_map(|m| m.resources(server));
    (server, uri, resources)
}

/// How a resource is shown: its name in the server's list, else its address; and `mcp:<server>:…`.
fn resource_shown(ctx: &Context<'_>, kind: AttachKind, reference: &str) -> Attached {
    let (server, uri, resources) = server_of(ctx, reference);
    let clean = |text: &str| hide_credentials(&hide_held(text, ctx.secrets));
    let name = resources.and_then(|r| r.name_of(uri));
    let address = shown(&clean(uri));
    Attached {
        url: Some(format!("{RESOURCE}{}:{address}", shown(server))),
        ..blank(kind, &clean(name.as_deref().unwrap_or(uri)))
    }
}

/// A server's resource, read by that server, where a person drives the engine. Its address is never
/// opened or fetched here.
async fn resource(ctx: &Context<'_>, reference: &str, n: usize) -> Result<Taken, Refused> {
    if !ctx.person {
        return Err(no(
            "no person here",
            "a server's resource is attached only where a person is present",
        ));
    }
    let (server, uri, resources) = server_of(ctx, reference);
    let Some(resources) = resources else {
        return Err(no(
            "the server gives none",
            format!("the server \"{server}\" is not connected or gives no resources"),
        ));
    };
    let read = (resources.read(uri, hae_mcp::resources::TIMEOUT).await).map_err(|why| {
        let why = format!("the server \"{server}\" did not give it: {why}");
        no("the server did not give it", why)
    })?;
    let attached = resource_shown(ctx, AttachKind::File, reference);
    let Some(text) = read.text else {
        return match (read.picture, read.refused) {
            (Some((_, bytes)), _) => {
                let mut taken = picture(ctx, attached, &bytes, n)?;
                taken.block += &format!(" (from the MCP server {server})");
                Ok(taken)
            }
            (_, Some(why)) => Err(no(
                "a picture not taken",
                format!("its picture was not kept{why}"),
            )),
            _ => Err(no("not text or a picture", hae_mcp::resources::ONLY)),
        };
    };
    // Only what can be sent is escaped. The cut is made after the keys are hidden.
    let text = hide_held(&text, ctx.secrets);
    let size = text.len() as u64;
    let more = text.len() > MAX_TEXT;
    let end = (0..=MAX_TEXT.min(text.len())).rev();
    let end = end.into_iter().find(|i| text.is_char_boundary(*i));
    let head = for_model(&text[..end.unwrap_or(0)], usize::MAX);
    let cut = cut_text(&head, more, size);
    let key = format!(
        "source={} uri",
        json!(shown(&format!("{RESOURCE}{server}")))
    );
    let uri = hide_credentials(&hide_held(uri, ctx.secrets));
    let after =
        (cut.after).map(|a| a.replace("Read the file for the rest.", "The server has the rest."));
    Ok(Taken {
        block: file_block(&key, &uri, size, cut.lines, &cut.text, after),
        noted: format!("resource {size} bytes (of a server)"),
        attached: Attached {
            bytes: size,
            note: cut.note,
            ..attached
        },
    })
}

fn shown_url(url: &hae_web::Url) -> String {
    hide_credentials(&hae_web::result::url_line(url))
}

/// `Haecceity never sends this file to a model: <the place>` when `path`, or a refusal that names
/// it, is of the credential table (R2).
fn never_read(ctx: &Context<'_>, path: &str) -> Option<Refused> {
    place_label(path, ctx.blobs.data_dir()).map(never)
}

/// What the credential table calls the place that `path`, or a refusal that names it, is. `data`: a
/// data folder that may not be the person's own.
pub(crate) fn place_label(path: &str, data: Option<&Path>) -> Option<&'static str> {
    let mut places = crate::permission::credentials();
    places.extend(data.map_or_else(Vec::new, crate::permission::credentials_in));
    let path = path.to_lowercase();
    let is = |pattern: &str| hae_config::wildcard_match(&path, &pattern.to_lowercase());
    let place = places.iter().find(|place| {
        path.contains(&place.label.to_lowercase())
            || (place.patterns.iter())
                .any(|p| is(p) || crate::permission::resolved_spelling(p).is_some_and(|p| is(&p)))
    })?;
    Some(place.label)
}

fn never(place: &str) -> Refused {
    no(
        "a place never sent",
        format!("Haecceity never sends this file to a model: {place}"),
    )
}

/// The words for a file that is neither a text nor a picture a model takes.
fn not_taken(why: NotRead, name: &str, size: u64) -> Refused {
    let again = "Save it smaller and attach it again.";
    match why {
        NotRead::Binary | NotRead::NoImages if name.to_lowercase().ends_with(".pdf") => no(
            "a PDF",
            "PDF files cannot be attached yet. Paste the part that matters.",
        ),
        NotRead::Binary | NotRead::NoImages => no(
            "not a text or a picture",
            "only text files and PNG, JPEG, GIF or WebP pictures can be.",
        ),
        NotRead::TooLarge => no(
            "too large",
            format!(
                "it is {}, and a model takes at most 3.75 MB. {again}",
                megabytes(size)
            ),
        ),
        NotRead::TooWide(w, h) => no(
            "too large",
            format!("it is {w}x{h}, and a model takes at most 8000 pixels a side. {again}"),
        ),
        NotRead::BadHeader => no("damaged", "the picture is damaged: it has no size."),
    }
}

/// A size as a person's own file window says it.
fn megabytes(bytes: u64) -> String {
    if bytes < 1_000_000 {
        format!("{} KB", bytes.div_ceil(1000))
    } else {
        format!("{:.1} MB", bytes as f64 / 1e6)
    }
}

/// What of a text file is sent.
struct Cut {
    text: String,
    /// The file's lines, when it was read to its end.
    lines: Option<usize>,
    /// The line after the block that says what is missing.
    after: Option<String>,
    note: Option<String>,
}

/// At most [`MAX_LINES`] lines of [`MAX_LINE_CHARS`]. `more`: `text` is the start of a longer file
/// of `size` bytes, so its last line is a piece of one, and how many lines there are is not known.
fn cut_text(text: &str, more: bool, size: u64) -> Cut {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut lines: Vec<&str> = text.lines().collect();
    if more && lines.len() > 1 {
        lines.pop();
    }
    let total = lines.len();
    let shown = total.min(MAX_LINES);
    let mut long = false;
    let kept: Vec<String> = (lines[..shown].iter())
        .map(|line| match line.char_indices().nth(MAX_LINE_CHARS) {
            Some((at, _)) => {
                long = true;
                format!(
                    "{}... (line truncated to {MAX_LINE_CHARS} chars)",
                    &line[..at]
                )
            }
            None => (*line).to_owned(),
        })
        .collect();
    let (after, note) = if more {
        (
            Some(format!(
                "(Showing lines 1-{shown} of a file of {size} bytes. Read the file for the rest.)"
            )),
            Some(format!("first {shown} lines of {}", megabytes(size))),
        )
    } else if shown < total {
        (
            Some(format!(
                "(Showing lines 1-{shown} of {total}. Read the file for the rest.)"
            )),
            Some(format!("first {shown} of {total} lines")),
        )
    } else {
        (None, long.then(|| "long lines are cut".to_owned()))
    };
    Cut {
        text: kept.join("\n"),
        lines: (!more).then_some(total),
        after,
        note,
    }
}

/// `<file path="…" bytes="…" lines="…">`, the text unable to close it, and what is missing.
fn file_block(
    key: &str,
    name: &str,
    bytes: u64,
    lines: Option<usize>,
    text: &str,
    after: Option<String>,
) -> String {
    let name = json!(shown(name));
    let lines = lines.map_or_else(String::new, |n| format!(" lines=\"{n}\""));
    let text = inside_block(text.trim_end_matches('\n'));
    let after = after.map_or_else(String::new, |a| format!("\n{a}"));
    format!("<file {key}={name} bytes=\"{bytes}\"{lines}>\n{text}\n</file>{after}")
}

/// A hostile name as it is shown, in the block and in the event: one line, nothing hidden, no tag.
pub(crate) fn shown(name: &str) -> String {
    let name = inside_block(&visible(name));
    if name.chars().count() <= MAX_NAME {
        return name;
    }
    let cut: String = name.chars().take(MAX_NAME - 1).collect();
    format!("{cut}…")
}

fn blank(kind: AttachKind, name: &str) -> Attached {
    Attached {
        kind,
        name: shown(name),
        path: None,
        url: None,
        bytes: 0,
        picture: None,
        refused: None,
        note: None,
    }
}

/// A reference nothing of which reached the model.
fn refused(ctx: &Context<'_>, r: &AttachRef, why: &str) -> Attached {
    let mut attached = match r {
        AttachRef::Path { path } => blank(AttachKind::File, path),
        AttachRef::Upload { id } => blank(AttachKind::File, id),
        AttachRef::Url { url } if url.starts_with(RESOURCE) => {
            resource_shown(ctx, AttachKind::File, url)
        }
        AttachRef::Url { url } => {
            let secret = ctx
                .web
                .is_some_and(|s| s.web.refuse_secret_url(url).is_some());
            let address = match hae_web::Url::parse(url.trim()) {
                _ if secret => "an address with a secret in it".to_owned(),
                Ok(url) => shown_url(&url),
                Err(_) => hide_credentials(url),
            };
            Attached {
                url: (!secret).then(|| inside_block(&visible(&address))),
                ..blank(AttachKind::Url, &address)
            }
        }
    };
    attached.refused = Some(why.to_owned());
    attached
}

/// A file or picture from the person's computer, judged and waiting for its message.
#[derive(Clone)]
pub struct Upload {
    pub attached: Attached,
    /// A text with the secrets hidden, or a picture.
    pub bytes: Vec<u8>,
}

/// The one judge of an upload (R3, `[A6]`): the host calls it and has no sniffer of its own. The
/// name decides only that a file named like a secret is refused; what it is, its bytes say. A text
/// is kept with the held secrets and everything shaped like a key hidden. A picture's `sha256` is
/// empty until its message is sent: it is no blob before (`[A3]`). `Err`: refused, with the reason.
pub fn judge_upload(
    name: &str,
    bytes: Vec<u8>,
    secrets: &[String],
) -> Result<Upload, Box<Attached>> {
    let mut attached = Attached {
        bytes: bytes.len() as u64,
        ..blank(AttachKind::File, name)
    };
    let size = megabytes(attached.bytes);
    let refused = |attached: &Attached, why: Refused| {
        Err(Box::new(Attached {
            refused: Some(why.why),
            ..attached.clone()
        }))
    };
    if named_like_a_secret(name) {
        let why = format!(
            "by its name it holds secrets. If the agent needs it, write @{} in your message: it \
             asks you before it reads it.",
            attached.name
        );
        return refused(&attached, no("secret", why));
    }
    // A PDF's first bytes can pass for text.
    let read = if bytes.starts_with(b"%PDF-") {
        return refused(&attached, not_taken(NotRead::Binary, ".pdf", 0));
    } else {
        is_picture(&bytes)
    };
    match read {
        Err(why) => refused(&attached, not_taken(why, name, attached.bytes)),
        Ok(true) if bytes.len() > MAX_UPLOAD_PICTURE => {
            let why = format!(
                "it is {size}, and a picture from your computer can be at most 3 MB. Save it \
                 smaller and attach it again."
            );
            refused(&attached, no("too large", why))
        }
        Ok(true) => {
            let (media_type, side) = sniff_image(&bytes).unwrap_or_default();
            let (width, height) = side.unwrap_or_default();
            attached.kind = AttachKind::Image;
            attached.picture = Some(Picture {
                media_type: media_type.to_owned(),
                width,
                height,
                bytes: attached.bytes,
                sha256: String::new(),
                data: None,
                unsent: false,
            });
            Ok(Upload { attached, bytes })
        }
        Ok(false) if bytes.len() > MAX_UPLOAD_TEXT => {
            let why = format!(
                "it is {size}, and 50 KB of text is the most a file from your computer can be. If \
                 it is in the project, attach it with + › Files: the agent reads it in parts."
            );
            refused(&attached, no("too large", why))
        }
        Ok(false) => {
            let text = hide_held(&String::from_utf8_lossy(&bytes), secrets);
            let bytes = hide_credentials(&text).into_bytes();
            Ok(Upload { attached, bytes })
        }
    }
}

/// R3: a `.env` file, a key, a certificate's store, a program's sign-in file, or a file of the
/// credential table, by its name alone. shortcut: names, not content; the content passes
/// `hide_credentials` whatever the name.
fn named_like_a_secret(name: &str) -> bool {
    let name = name.rsplit(['/', '\\']).next().unwrap_or(name);
    let name = name.trim().to_lowercase();
    let (stem, extension) = name.rsplit_once('.').unwrap_or((&name, ""));
    let table = crate::permission::credentials_in(Path::new("/"));
    let own = (table.iter())
        .flat_map(|place| &place.patterns)
        .filter_map(|p| Path::new(p).file_name()?.to_str())
        .any(|file| file.contains('.') && file.to_lowercase() == name);
    own || hae_config::guarded_read(&name)
        || [
            "pem", "key", "p8", "p12", "pfx", "ppk", "jks", "keystore", "kdbx", "asc", "gpg",
        ]
        .contains(&extension)
        || [
            "id_rsa",
            "id_dsa",
            "id_ecdsa",
            "id_ed25519",
            "id_ecdsa_sk",
            "id_ed25519_sk",
        ]
        .contains(&name.as_str())
        || [
            "credentials",
            "credential",
            "secret",
            "secrets",
            "token",
            "tokens",
            "auth",
            "keys",
        ]
        .contains(&stem.trim_start_matches('.'))
            && ["", "json", "yml", "yaml", "toml", "ini", "txt", "xml"].contains(&extension)
        || [
            ".credentials",
            ".netrc",
            "_netrc",
            ".npmrc",
            ".pypirc",
            ".pgpass",
            ".htpasswd",
            ".git-credentials",
            ".envrc",
            ".dockercfg",
        ]
        .contains(&name.as_str())
}

/// The uploads of one chat not sent yet (`[A3]`): in the host's memory, shared with the chat's
/// engine, gone when the host stops. The host bounds them (R13).
#[derive(Clone, Default)]
pub struct Uploads(Arc<Mutex<BTreeMap<String, Upload>>>);

impl Uploads {
    pub fn put(&self, id: String, upload: Upload) {
        self.lock().insert(id, upload);
    }

    /// [`Uploads::put`] when at most `max` bytes wait with it; `false`: it was not kept.
    pub fn put_within(&self, id: String, upload: Upload, max: usize) -> bool {
        let mut waiting = self.lock();
        let bytes: usize = waiting.values().map(|u| u.bytes.len()).sum();
        let fits = bytes + upload.bytes.len() <= max;
        if fits {
            waiting.insert(id, upload);
        }
        fits
    }

    /// What the upload `id` was judged to be; it goes on waiting.
    pub fn look(&self, id: &str) -> Option<Attached> {
        self.lock().get(id).map(|u| u.attached.clone())
    }

    /// The upload `id`, which then waits no longer (sent, or dropped by the person).
    pub fn take(&self, id: &str) -> Option<Upload> {
        self.lock().remove(id)
    }

    /// The bytes waiting.
    pub fn waiting(&self) -> usize {
        self.lock().values().map(|u| u.bytes.len()).sum()
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, BTreeMap<String, Upload>> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// R11: a count, never the content.
impl std::fmt::Debug for Uploads {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Uploads({})", self.lock().len())
    }
}
