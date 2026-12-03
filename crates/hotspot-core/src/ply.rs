//! A binary little-endian PLY writer: vertices with optional colour and named values, and
//! triangles.
//!
//! Written from the PLY format description (Greg Turk, 1994). Coordinates are millimetres. The
//! value properties let a reader that colours by property (SolidCraft's Insert Point Cloud
//! `color_by`) draw its own ramp over any of the plotted quantities.

use crate::mesh::{ColouredMesh, MeshError, to_rgb8};
use std::fmt::Write as _;

/// Writes one mesh as a binary PLY, with one float property per named value set.
pub fn write_ply(mesh: &ColouredMesh) -> Result<Vec<u8>, MeshError> {
    mesh.validate()?;
    let names: Vec<String> = mesh
        .vertex_values
        .iter()
        .map(|(name, _)| property_name(name))
        .collect();

    let mut header = String::from(
        "ply\nformat binary_little_endian 1.0\ncomment Hotspot (solidcraft-fea); units mm\n",
    );
    // Writing to a String cannot fail.
    let _ = writeln!(header, "element vertex {}", mesh.positions_mm.len());
    header.push_str("property float x\nproperty float y\nproperty float z\n");
    if mesh.vertex_colours.is_some() {
        header.push_str("property uchar red\nproperty uchar green\nproperty uchar blue\n");
    }
    for name in &names {
        let _ = writeln!(header, "property float {name}");
    }
    let _ = writeln!(header, "element face {}", mesh.triangles.len());
    header.push_str("property list uchar int vertex_indices\nend_header\n");

    let mut out = header.into_bytes();
    for (i, p) in mesh.positions_mm.iter().enumerate() {
        p.iter()
            .for_each(|c| out.extend_from_slice(&c.to_le_bytes()));
        if let Some(colour) = mesh.vertex_colours.as_ref().and_then(|c| c.get(i)) {
            out.extend_from_slice(&to_rgb8(*colour));
        }
        for (_, values) in &mesh.vertex_values {
            let value = values.get(i).copied().unwrap_or(0.0);
            out.extend_from_slice(&value.to_le_bytes());
        }
    }
    for tri in &mesh.triangles {
        out.push(3);
        for &i in tri {
            // validate() checked every index fits in a u32 vertex count, so it fits an i32 too
            // only when the mesh is under 2^31 vertices; refuse rather than wrap.
            let i = i32::try_from(i).map_err(|_| MeshError::TooLarge {
                mesh: mesh.name.clone(),
            })?;
            out.extend_from_slice(&i.to_le_bytes());
        }
    }
    Ok(out)
}

/// A PLY property name: ASCII letters, digits and `_` only, never empty.
fn property_name(name: &str) -> String {
    let safe: String = name
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect();
    if safe.is_empty() {
        "value".into()
    } else {
        safe
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mesh::tests::triangle;

    #[test]
    fn header_then_binary_body() {
        let ply = write_ply(&{
            let mut m = triangle();
            m.vertex_values[0].0 = "stress MPa".into();
            m
        })
        .unwrap();
        let end = b"end_header\n";
        let at = ply.windows(end.len()).position(|w| w == end).unwrap() + end.len();
        let header = std::str::from_utf8(&ply[..at]).unwrap();
        assert!(header.contains("element vertex 3\n"));
        assert!(header.contains("property uchar red\n"));
        assert!(header.contains("property float stress_MPa\n"));
        assert!(header.contains("element face 1\n"));
        // 3 vertices x (12 + 3 + 4) bytes, then 1 face x (1 + 12) bytes.
        assert_eq!(ply.len() - at, 3 * 19 + 13);
        // First vertex is red.
        assert_eq!(&ply[at + 12..at + 15], &[255, 0, 0]);
    }

    #[test]
    fn plain_mesh_has_no_optional_properties() {
        let mut m = triangle();
        m.vertex_colours = None;
        m.vertex_values.clear();
        let ply = write_ply(&m).unwrap();
        let text = String::from_utf8_lossy(&ply);
        assert!(!text.contains("red"));
        assert!(!text.contains("property float value"));
    }
}
