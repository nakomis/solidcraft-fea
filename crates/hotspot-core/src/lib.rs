//! Hotspot's engine-neutral core: coloured meshes and the files SolidCraft can insert.
//!
//! This crate knows nothing about any FEA engine or about SolidCraft's plugin interface, so it
//! builds and tests natively. See `docs/architecture/engines.md`.

pub mod gltf;
pub mod map;
pub mod mesh;
pub mod model;
pub mod ply;
pub mod quantities;
pub mod samples;
pub mod show;
pub mod surface;

pub use mesh::{ColouredMesh, MeshError, Rgb};
