//! Writes the plugin's test run: `cargo run -p hotspot-core --example plugin_fixture -- <dir>`
//! makes `<dir>/hotspot/{index.json, slab.ply, slab-von_mises-bands.glb}`.

#![allow(clippy::print_stderr)]

use hotspot_core::gltf::write_glb;
use hotspot_core::ply::write_ply;
use hotspot_core::samples::slab;
use serde_json::json;
use std::path::PathBuf;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let dir = PathBuf::from(
        std::env::args()
            .nth(1)
            .ok_or("usage: plugin_fixture <run dir>")?,
    )
    .join("hotspot");
    std::fs::create_dir_all(&dir)?;

    let mut smooth = slab("slab", 0.0, 10.0, [0.5; 3]);
    let z: Vec<f32> = smooth.positions_mm.iter().map(|p| p[2]).collect();
    smooth.vertex_values = vec![("von_mises".into(), z)];
    std::fs::write(dir.join("slab.ply"), write_ply(&smooth)?)?;

    let bands: Vec<_> = [
        ([0.16, 0.24, 0.80], "von Mises stress ≤ 1 MPa"),
        ([0.2, 0.78, 0.3], "von Mises stress 1–2 MPa"),
        ([0.88, 0.12, 0.06], "von Mises stress ≥ 2 MPa"),
    ]
    .into_iter()
    .zip([0.0f32, 10.0, 20.0])
    .map(|((c, name), z)| slab(name, z, z + 10.0, c))
    .collect();
    std::fs::write(dir.join("slab-von_mises-bands.glb"), write_glb(&bands)?)?;

    let index = json!({
        "hotspot": 1, "run": "sample", "source": "Mesh.frd",
        "units": {"length": "mm", "stress": "MPa"},
        "parts": [{"name": "SLAB", "title": "Hotspot: sample SLAB", "smooth": "slab.ply",
                   "banded": {"von_mises": "slab-von_mises-bands.glb"},
                   "auto_ranges": {"von_mises": [0.0, 10.0]}, "triangles": 12}]
    });
    std::fs::write(
        dir.join("index.json"),
        serde_json::to_string_pretty(&index)?,
    )?;
    eprintln!("wrote {}", dir.display());
    Ok(())
}
