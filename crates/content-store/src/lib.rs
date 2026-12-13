//! Article and image queries, embeddings and vector maintenance.

use static_flow_lance::storage;
use static_flow_table_maintenance::optimize;

/// Content database queries and article/image API data structures.
#[allow(
    missing_docs,
    reason = "This storage module has a large public API surface that needs a dedicated \
              documentation pass."
)]
pub mod lancedb_api;

/// Maintenance routines for rebuilding image embedding vectors.
#[allow(
    missing_docs,
    reason = "The module remains public for backend and CLI reuse, while detailed item docs are \
              deferred."
)]
pub mod image_vector_maintenance;
