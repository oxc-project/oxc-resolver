//! Which of the files that were looked for in place of a path was there.
//!
//! For `./foo` the resolver looks for `./foo.ts`, `./foo.js` and so on, and for each of them in
//! the "browser" field of the `package.json` first. Every file that imports `./foo` asks for the
//! same. What is found is remembered by its number among the candidates, which takes two bytes
//! in a cache entry that had room for them.

use std::sync::atomic::{AtomicU16, Ordering};

/// A resolver among those that share a cache. Their options differ, and so do their candidates.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ResolverId(pub std::num::NonZeroU8);

/// The candidate one resolver found: its [`ResolverId`] and the number of the candidate. Zero
/// when nothing is remembered.
///
/// A resolver that finds another one's choice looks for the files and puts its own there.
#[derive(Default)]
pub struct CachedChoice(AtomicU16);

impl CachedChoice {
    pub const fn new() -> Self {
        Self(AtomicU16::new(0))
    }

    /// The number that was [set](Self::set) for this resolver.
    pub fn get(&self, resolver: ResolverId) -> Option<u8> {
        let [id, choice] = self.0.load(Ordering::Relaxed).to_be_bytes();
        (id == resolver.0.get()).then_some(choice)
    }

    pub fn set(&self, resolver: ResolverId, choice: u8) {
        self.0.store(u16::from_be_bytes([resolver.0.get(), choice]), Ordering::Relaxed);
    }
}
