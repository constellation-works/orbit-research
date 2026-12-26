//! Research use cases shared by CLI, MCP and Web.

pub mod acceptance;
pub mod api;
mod operation;
pub mod operations;
mod request;
pub mod work;

pub use operation::{Operation, ToolDefinition};

#[cfg(test)]
mod tests;
