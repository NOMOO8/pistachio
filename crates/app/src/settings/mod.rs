//! The Settings page, one file or folder per section.
//!
//! Its sections: General, pi & models, Web search, SSH connections, File sharing, Speech to text,
//! Conversation names, Document parsing, Sandboxing & Security and Tools. What it changes of the
//! app's own settings is [`crate::app::settings`].

mod appearance;
mod documents;
mod file_sharing;
mod local_search;
mod models;
mod search;
mod security;
mod tools;
pub mod view;
mod web_advanced;
mod web_search;

pub use documents::ask_to_download as ask_to_download_parser;
pub use local_search::{open_setup as open_searxng_setup, use_local as use_local_searxng};
