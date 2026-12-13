//! Song metadata, audio blobs and music indexes.

use static_flow_lance::storage;

/// Music storage records and related query helpers.
#[allow(
    missing_docs,
    reason = "The module remains public for multiple crates, but documenting every exported \
              record belongs in the module itself."
)]
pub mod music_store;
