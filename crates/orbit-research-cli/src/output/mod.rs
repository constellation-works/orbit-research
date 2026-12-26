//! Output policy and rendering exports.

mod detail;
mod render;
mod sink;
mod table;
#[cfg(test)]
mod tests;

pub(crate) use render::{Invalid, render, render_error};
pub(crate) use sink::{OutputMode, OutputSink, error_format};
