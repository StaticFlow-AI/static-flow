//! Compatibility exports for applications using multiple StaticFlow stores.
//! Individual crates own their schemas and operations.
pub use static_flow_content_store::{image_vector_maintenance, lancedb_api};
pub use static_flow_gateway_archive::llm_gateway_store;
pub use static_flow_interactive_store::interactive_store;
pub use static_flow_lance::{lancedb::blob::BlobFile, storage};
pub use static_flow_music_store::music_store;
pub use static_flow_table_maintenance::optimize;
pub use static_flow_video_store as video_store;
pub use static_flow_workflow_store::{article_request_store, comments_store, music_wish_store};
