//! Drawing as the original drew: the slice of fixed-function Direct3D 7 it used
//! (`notes/rendering.md`), recorded as a command list ([`command`]) that a backend executes.
//! The software rasterizer ([`raster`], executed by [`software`]) is the reference backend,
//! into caller-provided colour and depth buffers; [`gpu`] lowers the same list for GPU
//! backends.
//!
//! Deep core: `#![no_std]`, no allocation, deterministic: the same draws give the same pixels,
//! so frames can be compared with golden images in tests.
//!
//! # Modules
//!
//! - `command`: the command list a frame records and a backend executes.
//! - `gpu`: the command list's state lowered for programmable GPUs (OpenGL and Metal).
//! - `math`: matrices and projections as the original builds them.
//! - `raster`: triangle rasterization with the fixed-function state the original used.
//! - `software`: the software backend, the reference every other backend is compared with.

#![no_std]

pub mod command;
pub mod gpu;
pub mod math;
pub mod raster;
pub mod software;

// Counts and offsets are `u32`; a slice index made from one must keep it whole.
const _: () = assert!(usize::BITS >= u32::BITS);

/// A `u32` count or offset as a slice index, lossless by the compile-time assertion above
/// (AGENTS.md's `decomp::index`, without its runtime check, which per-pixel paths cannot
/// afford; `render` takes no dependency for it).
#[inline]
pub(crate) const fn index(offset: u32) -> usize {
    offset as usize
}
