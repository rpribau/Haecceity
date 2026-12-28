//! Prompt snippets (docs/design/ATTACH-STEER-IMAGES.md §8). AT1's stub: it offers nothing; AT7
//! writes the store and the tool.

use std::sync::{Arc, Mutex};

use hae_tools::Tool;

use crate::commands::CommandCtx;

/// The `snippet` tool of a chat. The engine asks for it only at the top level, outside plan mode,
/// where a person drives and the front end draws its ask whole (`[A8]`).
pub(crate) fn tool(_: &Arc<Mutex<CommandCtx>>) -> Option<Arc<dyn Tool>> {
    None
}
