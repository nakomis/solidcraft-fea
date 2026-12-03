//! Spike (SFEA-1): writes test meshes to insert into SolidCraft by hand.
//!
//! `cargo run -p hotspot-core --example spike_meshes -- <out-dir>` writes:
//! - `triangle.glb`: one triangle with a red, green and blue corner (does COLOR_0 show?);
//! - `bands.glb`: a 30 mm cube cut into three 10 mm slabs, blue, green and red, one mesh each
//!   (does each material become its body's appearance?);
//! - `ramp.ply`: a 40 x 40 mm plate of 20 x 20 squares whose vertices carry a value rising
//!   along X and a matching blue-to-red colour (Insert Point Cloud's `color_by`).
//!
//! Everything sits at x, y in 100..140, z in 0..30, so a wrong axis or unit shows at once.

#![allow(clippy::print_stderr)]

use hotspot_core::gltf::write_glb;
use hotspot_core::ply::write_ply;
use hotspot_core::samples::slab;
use hotspot_core::{ColouredMesh, Rgb};
use std::path::PathBuf;

const BLUE: Rgb = [0.0, 0.2, 1.0];
const GREEN: Rgb = [0.0, 0.8, 0.2];
const RED: Rgb = [1.0, 0.1, 0.0];

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let out = PathBuf::from(std::env::args().nth(1).unwrap_or_else(|| ".".into()));
    std::fs::create_dir_all(&out)?;

    let triangle = ColouredMesh {
        name: "RGB triangle".into(),
        positions_mm: vec![
            [100.0, 100.0, 0.0],
            [140.0, 100.0, 0.0],
            [120.0, 140.0, 0.0],
        ],
        triangles: vec![[0, 1, 2]],
        vertex_colours: Some(vec![RED, GREEN, BLUE]),
        vertex_values: Vec::new(),
        base_colour: [0.8, 0.8, 0.8],
    };
    std::fs::write(out.join("triangle.glb"), write_glb(&[triangle])?)?;

    let bands: Vec<ColouredMesh> = [(BLUE, "0–1 MPa"), (GREEN, "1–2 MPa"), (RED, "2–3 MPa")]
        .into_iter()
        .enumerate()
        .map(|(i, (colour, name))| slab(name, 10.0 * i as f32, 10.0 * (i + 1) as f32, colour))
        .collect();
    std::fs::write(out.join("bands.glb"), write_glb(&bands)?)?;

    std::fs::write(out.join("ramp.ply"), write_ply(&ramp())?)?;
    eprintln!(
        "wrote triangle.glb, bands.glb and ramp.ply to {}",
        out.display()
    );
    Ok(())
}

/// A flat plate with a value rising along X, for a smooth-colour test.
fn ramp() -> ColouredMesh {
    let n = 20u32;
    let mut positions_mm = Vec::new();
    let mut values = Vec::new();
    let mut colours = Vec::new();
    for j in 0..=n {
        for i in 0..=n {
            let t = i as f32 / n as f32;
            positions_mm.push([100.0 + 40.0 * t, 100.0 + 40.0 * j as f32 / n as f32, 35.0]);
            values.push(3.0 * t);
            colours.push([t, 0.2 * (1.0 - (2.0 * t - 1.0).abs()), 1.0 - t]);
        }
    }
    let row = n + 1;
    let mut triangles = Vec::new();
    for j in 0..n {
        for i in 0..n {
            let a = j * row + i;
            triangles.push([a, a + 1, a + row + 1]);
            triangles.push([a, a + row + 1, a + row]);
        }
    }
    ColouredMesh {
        name: "ramp".into(),
        positions_mm,
        triangles,
        vertex_colours: Some(colours),
        vertex_values: vec![("stress".into(), values)],
        base_colour: [0.5; 3],
    }
}
