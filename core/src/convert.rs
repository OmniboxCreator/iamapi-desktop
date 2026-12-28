//! D'un format à l'autre : imports (cURL, Postman), et mise en forme du JSON et du XML.

mod curl;
mod format;
mod import;
mod postman;
#[cfg(test)]
mod tests;

pub use curl::{Curl, CurlProxy, curl};
pub(crate) use format::{
    KEPT, Refusal, closing_tag, is_opening_tag, max_size, place, starts_like_json, syntax_error,
    too_large, write,
};
pub use format::{Syntax, check, format};
pub(crate) use import::hide::is_telling;
pub use import::{Import, ImportKind, ImportLine, ImportStatus, Plan, SecretPlace};
