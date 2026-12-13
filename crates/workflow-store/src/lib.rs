//! Durable comments, article requests and music wishes.

use static_flow_lance::storage;

/// Article request worker storage models and status helpers.
#[allow(
    missing_docs,
    reason = "The module is intentionally public for cross-crate reuse, but its item-level docs \
              are deferred to a focused follow-up."
)]
pub mod article_request_store;

/// Comment moderation storage models and persistence helpers.
#[allow(
    missing_docs,
    reason = "Store modules expose large DTO surfaces; the module contract is documented here \
              while inner items are documented separately."
)]
pub mod comments_store;

/// Music wish workflow storage records and helper functions.
#[allow(
    missing_docs,
    reason = "The module exports many workflow DTOs; only the top-level contract is enforced in \
              this pass."
)]
pub mod music_wish_store;
