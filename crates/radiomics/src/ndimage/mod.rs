//! N-dimensional image operations with the semantics of `scipy.ndimage` 1.18.
//!
//! Each function reproduces the SciPy function of the same name for the subset of
//! arguments documented on it, and rejects other arguments instead of approximating them.
//! Arrays use NumPy axis order. Work runs on rayon worker threads, and results do not
//! depend on the thread count.

mod cubic;
pub mod distance;
pub mod filters;
pub mod interpolation;
pub mod measurements;
pub mod morphology;
