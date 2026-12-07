//! qamus-core: lookup, cache and normalization for the qamus dictionary.

pub mod bidi;
pub mod html;
pub mod model;
pub mod normalize;
pub mod source;

pub use model::*;
pub use source::{Source, SourceError, SourceKind, WiktionarySource};
