mod embedded;
mod palace_files;

#[cfg(test)]
mod tests;

pub use embedded::{
    cosine_similarity, decode_embedding_le, encode_embedding_le, sanitize_palace_file_stem,
    EmbeddedSqliteMemoryStore, PalaceSecretStore,
};
