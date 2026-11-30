mod conversations;
mod extras;
mod messages;
pub mod sqlite;
mod store_impl;
pub mod tree;

pub use sqlite::SqliteStore;
pub use tree::TreeEngine;

use kernel::{AppError, AppResult};

pub(crate) trait DbResultExt<T> {
    fn db(self) -> AppResult<T>;
}

impl<T> DbResultExt<T> for Result<T, rusqlite::Error> {
    fn db(self) -> AppResult<T> {
        self.map_err(|e| AppError::Storage(e.to_string()))
    }
}

#[cfg(test)]
mod tests;
