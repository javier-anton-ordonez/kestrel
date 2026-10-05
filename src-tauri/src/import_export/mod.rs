//! CSV/JSON import and export — KES-10.
//!
//! One shared file-format enum and two submodules:
//!
//! - [`export`] writes files under `<kestrel config dir>/exports/` — either the
//!   rows the webview already holds (the grid's visible page, a query result)
//!   or a whole table read back through bounded pages;
//! - [`import`] parses text the webview read from a user-chosen file and inserts
//!   it through the existing row-write path, applying an explicit column
//!   mapping.
//!
//! Rationale for every decision in this module (single CSV writer, the `csv`
//! crate, file naming, NULL representation): `docs/adr-007-import-export.md`.

use serde::{Deserialize, Serialize};

pub mod export;
pub mod import;

/// The file format, spelled the way the IPC payload spells it.
///
/// Used by both directions, so the UI has one vocabulary: `"csv"` or `"json"`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FileFormat {
    Csv,
    Json,
}

impl FileFormat {
    pub fn extension(self) -> &'static str {
        match self {
            Self::Csv => "csv",
            Self::Json => "json",
        }
    }
}
