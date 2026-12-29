//! Tools the model can call.
//!
//! [`Tool`] is the contract implemented by built-in tools (this crate), MCP tools
//! (`hae-mcp`) and any future custom tools. Tools never decide permissions themselves: they
//! describe what they are about to do through [`PermissionGate::ask`] and core answers.
//! Tool failures are data for the model ([`ToolError`] becomes the tool result text), not
//! process errors.

pub mod builtin;
mod env;
mod registry;
mod tool;
mod truncate;

pub use env::{hidden_from_children, hide_from_children};
pub use registry::{RegistryError, ToolRegistry};
pub use tool::{PermissionAsk, PermissionGate, Replaced, Tool, ToolContext, ToolError, ToolOutput};
pub use truncate::{Capture, Captured, OutputLimits, TruncateDirection, truncate_output};
