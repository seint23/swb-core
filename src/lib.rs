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

#[cfg(feature = "python")]
mod py;

// The search clones game states on many threads at once. With the Windows process heap those
// threads mostly waited on each other in the allocator (independent searches ran 1.5-6x slower
// side by side), so the Python extension uses mimalloc, which keeps per-thread heaps.
#[cfg(feature = "python")]
#[global_allocator]
static GLOBAL: mimalloc::MiMalloc = mimalloc::MiMalloc;
