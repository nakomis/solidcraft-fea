//! Small known meshes for tests and the spike.

use crate::mesh::{ColouredMesh, Rgb};

/// A closed 30 x 30 box between heights z0 and z1, outward-facing triangles.
pub fn slab(name: &str, z0: f32, z1: f32, colour: Rgb) -> ColouredMesh {
    let (x0, x1, y0, y1) = (100.0, 130.0, 100.0, 130.0);
    let positions_mm = vec![
        [x0, y0, z0],
        [x1, y0, z0],
        [x1, y1, z0],
        [x0, y1, z0],
        [x0, y0, z1],
        [x1, y0, z1],
        [x1, y1, z1],
        [x0, y1, z1],
    ];
    let triangles = vec![
        [0, 2, 1],
        [0, 3, 2], // bottom
        [4, 5, 6],
        [4, 6, 7], // top
        [0, 1, 5],
        [0, 5, 4], // y0
        [1, 2, 6],
        [1, 6, 5], // x1
        [2, 3, 7],
        [2, 7, 6], // y1
        [3, 0, 4],
        [3, 4, 7], // x0
    ];
    ColouredMesh {
        name: name.into(),
        positions_mm,
        triangles,
        vertex_colours: None,
        vertex_values: Vec::new(),
        base_colour: colour,
    }
}
