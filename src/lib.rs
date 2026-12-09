#![recursion_limit = "512"]
//! swb-core: high-performance Shadowverse: Worlds Beyond match engine (derived from SWB-RL, MIT).
pub mod strenum;
pub mod refs;
pub mod mt;
pub mod kw;
pub mod types;
pub mod bundle;
pub mod val;
pub mod state;
pub mod eval;
pub mod targeting;
pub mod engine;
pub mod fingerprint;
pub mod env;
pub mod obs;
pub mod batch;
pub mod search;
pub mod talloc;

#[cfg(feature = "talloc")]
#[global_allocator]
static GLOBAL: talloc::ThreadCache = talloc::ThreadCache;

#[cfg(feature = "python")]
mod py;

// Python extension: mimalloc (per-thread heaps). Search thread pools are shared per thread
// count (search/teacher.rs make_pool), so threads are not churned and memory stays flat.
#[cfg(all(feature = "python", not(feature = "talloc")))]
#[global_allocator]
static GLOBAL: mimalloc::MiMalloc = mimalloc::MiMalloc;

