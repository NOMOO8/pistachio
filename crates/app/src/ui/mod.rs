//! Shared UI pieces that need the app's own state (the others are in the `widgets` crate).
//!
//! They are download buttons and progress (they ask whether the internet can be reached), the cards
//! of other devices, this computer's hardware facts, and syntax colors for code ([`syntax`] fixes
//! the grammars, [`code_highlight`] colors lines with the chosen Code colors). They use only
//! `app/`: features use them, never the other way round.

pub mod code_highlight;
pub mod devices;
pub mod download;
pub mod hardware;
pub mod syntax;
