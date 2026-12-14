#![forbid(unsafe_code)]

//! Pure domain models, value objects, segregated ports (traits),
//! semantic Light/Dark design tokens, and Undo/Redo ledger for NiGiTo.

pub mod error;
pub mod model;
pub mod ports;
pub mod security;
pub mod theme;
pub mod undo;

pub use error::{CoreError, CoreResult};
pub use model::*;
pub use ports::*;
pub use security::{ConfigRiskLevel, RedactedSecret, SecurityFinding};
pub use theme::{RgbHex, ThemeMode, ThemeTokens};
pub use undo::{UndoActionKind, UndoEntry, UndoLedger, UndoOutcome};
