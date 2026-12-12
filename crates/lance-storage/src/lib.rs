//! Embedded LanceDB for StaticFlow host applications.
//!
//! Use [`storage`] for table creation, managed blobs and metadata updates.
//! The re-exports keep query builders, record batches and schemas on the
//! same Lance and Arrow versions. Domain stores live in `static-flow-store`.

mod encoding;
pub mod storage;

pub use arrow;
pub use arrow_array;
pub use arrow_schema;
pub use lance;
pub use lancedb;
