//! Portable's engine: an encrypted store plus one registry of operations.
//!
//! Nothing here knows about MCP, HTTP or the command line. Those surfaces are
//! thin adapters over [`ops::all`], so behaviour and permissions stay identical
//! no matter how an operation is reached.

mod clients;
pub mod dream;
mod error;
mod memory;
pub mod ops;
mod project;
mod store;

pub use clients::{Caller, Client, NewClient, Scope};
pub use error::{Error, Result};
pub use memory::{IndexEntry, Listing, Memory, MemoryIndex, ProjectCount, Revision, SearchHit};
pub use project::normalize as normalize_project;
pub use store::{Key, Store};
