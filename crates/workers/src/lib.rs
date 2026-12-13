//! Publishing job orchestration and notifications. The backend supplies the
//! store handles.

/// Process requests for external article publication.
pub mod article_request_worker;
/// Process queued comments and publish a verified reply.
pub mod comment_worker;
/// Format notifications and public result links.
pub mod email;
/// Resolve music requests and notify the requester.
pub mod music_wish_worker;
