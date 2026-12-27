//! Everything Open Tool Shed can do, without any UI.
//!
//! - [`tool`]: what a tool is and which options it has
//! - [`tools`]: the tools themselves, one file per category
//! - [`ctx`]: what a tool gets to work with
//! - [`output`]: result files that never overwrite anything
//! - [`engine`]: the bundled programs (FFmpeg, qpdf, yt-dlp, ...)
//! - [`needs`]: what heavy tools need from a PC, and what this one can't run
//! - [`models`]: AI models that are downloaded on first use
//! - [`ocr`]: the text recognition built into Windows
//! - [`worker`] and [`jobs`]: each job runs in its own process

// `args!` always builds a Vec, also where an array would do.
#![allow(clippy::useless_vec)]

pub mod ctx;
pub mod engine;
pub mod error;
pub mod fonts;
pub mod jobs;
pub mod media;
pub mod models;
pub mod needs;
pub mod ocr;
pub mod output;
pub mod process;
pub mod search;
pub mod tool;
pub mod tools;
pub mod worker;

pub use error::{Error, Result};
