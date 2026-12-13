//! Content ingestion utilities independent of the storage runtime.

/// Utility helpers reused by multiple `sf-cli` commands.
#[allow(
    missing_docs,
    reason = "The module is public for reuse in tests and command code, while detailed item docs \
              will be added module-by-module."
)]
pub mod utils;

#[cfg(test)]
mod utils_tests;
