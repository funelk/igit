//! Process-local fingerprints for item identity and cache keys. Not persistent
//! identifiers, collision-free IDs or Git object hashes.
use std::hash::{DefaultHasher, Hash, Hasher};
pub(crate) fn hash<T: Hash>(x: T) -> u64 {
    let mut hasher = DefaultHasher::new();
    x.hash(&mut hasher);
    hasher.finish()
}
