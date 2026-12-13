//! Historical gateway data and local migration readers.

use static_flow_lance::storage;
use static_flow_table_maintenance::optimize;

/// Shared persistence types for the LLM and Kiro gateway features.
#[allow(
    missing_docs,
    reason = "The gateway store module has a broad DTO surface that is better documented in place."
)]
pub mod llm_gateway_store;
