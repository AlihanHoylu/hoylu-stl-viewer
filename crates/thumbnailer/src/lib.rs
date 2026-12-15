//! Windows Explorer thumbnail handler for `.stl` files.
//!
//! An in-process COM server implementing `IThumbnailProvider` and
//! `IInitializeWithStream`. Stream-based initialisation lets Windows run the
//! handler in an isolated surrogate process instead of inside Explorer, and
//! the rendering is done by the CPU rasterizer in the `raster` crate, so the
//! DLL needs neither a GPU nor a runtime.
//!
//! Registration is per user (HKCU), so installing needs no administrator rights.

/// Class ID of the handler. Never change it: registry entries refer to it.
pub const CLSID: u128 = 0x034b98a3_9e22_45c9_a2ad_57407a3e18fc;

#[cfg(windows)]
mod com;
