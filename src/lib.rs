//! MacroForge: automation for Windows.
//!
//! The logic lives in this library so that it can be unit-tested; `main.rs`
//! only parses the command line.
pub mod backend;
pub mod cli;
pub mod conflicts;
pub mod expand;
pub mod fake;
pub mod keys;
pub mod matcher;
pub mod model;
pub mod powertoys;
pub mod recorder;
pub mod remap;
pub mod runlog;
pub mod runner;
pub mod script;
pub mod selftest;
pub mod startup;
pub mod store;
pub mod template;
pub mod triggers;
pub mod usage;
pub mod ui;
pub mod demo;
pub mod engine;
pub mod service;
pub mod win;
