mod acceptance;
#[cfg(unix)]
#[path = "../../tests/exec_support/mod.rs"]
mod exec_support;
mod mcp;
mod panel;
mod parse;
mod plugin;
mod protocol_output;
