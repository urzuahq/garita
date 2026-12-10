//! Pure gate logic: no I/O, no clock, no environment.

pub mod adapter;
pub mod argv;
pub mod clean_tree;
pub mod config;
pub mod describe;
pub mod forge;
pub mod glob;
pub mod judge;
#[cfg(test)]
mod mutation;
pub mod native;
pub mod object_id;
pub mod policy;
pub mod query;
pub mod receipt;
pub mod regenerate;
pub mod report;
pub mod risk;
pub mod system1;
pub mod verdict;
pub mod weakening;

pub use object_id::{ObjectId, ObjectIdError};
pub use report::SCHEMA_VERSION;
