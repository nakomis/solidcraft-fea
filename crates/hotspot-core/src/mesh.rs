//! A triangle mesh ready to hand to SolidCraft, in the design's world frame (mm, Z up).

use std::fmt;

/// An sRGB colour, each channel 0 to 1 (as people pick colours; writers convert as their format needs).
pub type Rgb = [f32; 3];

/// One triangle mesh: one mesh body once inserted.
#[derive(Debug, Clone, PartialEq)]
pub struct ColouredMesh {
    /// The body's name, e.g. `"2.1–2.8 MPa"`.
    pub name: String,
    /// Vertex positions in millimetres, design world frame.
    pub positions_mm: Vec<[f32; 3]>,
    /// Triangles as indices into `positions_mm`, counter-clockwise seen from outside.
    pub triangles: Vec<[u32; 3]>,
    /// One colour per vertex, for a smooth map. `None` paints the whole mesh `base_colour`.
    pub vertex_colours: Option<Vec<Rgb>>,
    /// Named per-vertex values (`von_mises`, `displacement`…), for formats that carry them.
    pub vertex_values: Vec<(String, Vec<f32>)>,
    /// The mesh's single colour, used as its material or appearance.
    pub base_colour: Rgb,
}

/// Why a mesh can't be written.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MeshError {
    /// The mesh has no triangles.
    Empty { mesh: String },
    /// A triangle names a vertex the mesh doesn't have.
    IndexOutOfRange {
        mesh: String,
        index: u32,
        vertices: usize,
    },
    /// A per-vertex list doesn't have one entry per vertex.
    LengthMismatch {
        mesh: String,
        what: &'static str,
        expected: usize,
        found: usize,
    },
    /// A position or value is NaN or infinite.
    NotFinite { mesh: String, what: &'static str },
    /// The mesh is too large for the format's 32-bit counts.
    TooLarge { mesh: String },
}

impl fmt::Display for MeshError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty { mesh } => write!(f, "mesh `{mesh}` has no triangles"),
            Self::IndexOutOfRange {
                mesh,
                index,
                vertices,
            } => {
                write!(
                    f,
                    "mesh `{mesh}` names vertex {index}, but it has {vertices} vertices"
                )
            }
            Self::LengthMismatch {
                mesh,
                what,
                expected,
                found,
            } => {
                write!(
                    f,
                    "mesh `{mesh}` has {found} {what} for {expected} vertices"
                )
            }
            Self::NotFinite { mesh, what } => {
                write!(f, "mesh `{mesh}` has a {what} that is not a finite number")
            }
            Self::TooLarge { mesh } => write!(f, "mesh `{mesh}` is too large to write"),
        }
    }
}

impl std::error::Error for MeshError {}

impl ColouredMesh {
    /// Checks that every index, colour and value lines up, so writers can rely on it.
    pub fn validate(&self) -> Result<(), MeshError> {
        let mesh = || self.name.clone();
        if self.triangles.is_empty() {
            return Err(MeshError::Empty { mesh: mesh() });
        }
        let vertices = self.positions_mm.len();
        if u32::try_from(vertices).is_err()
            || u32::try_from(self.triangles.len().saturating_mul(3)).is_err()
        {
            return Err(MeshError::TooLarge { mesh: mesh() });
        }
        if let Some(&index) = self
            .triangles
            .iter()
            .flatten()
            .find(|&&i| usize::try_from(i).map_or(true, |i| i >= vertices))
        {
            return Err(MeshError::IndexOutOfRange {
                mesh: mesh(),
                index,
                vertices,
            });
        }
        if self.positions_mm.iter().flatten().any(|c| !c.is_finite()) {
            return Err(MeshError::NotFinite {
                mesh: mesh(),
                what: "position",
            });
        }
        if let Some(colours) = &self.vertex_colours {
            if colours.len() != vertices {
                return Err(MeshError::LengthMismatch {
                    mesh: mesh(),
                    what: "colours",
                    expected: vertices,
                    found: colours.len(),
                });
            }
            if colours.iter().flatten().any(|c| !c.is_finite()) {
                return Err(MeshError::NotFinite {
                    mesh: mesh(),
                    what: "colour",
                });
            }
        }
        for (_, values) in &self.vertex_values {
            if values.len() != vertices {
                return Err(MeshError::LengthMismatch {
                    mesh: mesh(),
                    what: "values",
                    expected: vertices,
                    found: values.len(),
                });
            }
            if values.iter().any(|v| !v.is_finite()) {
                return Err(MeshError::NotFinite {
                    mesh: mesh(),
                    what: "value",
                });
            }
        }
        Ok(())
    }

    /// The axis-aligned box around the vertices, in mm: `(min, max)`. `None` with no vertices.
    pub fn bounds_mm(&self) -> Option<([f32; 3], [f32; 3])> {
        let mut points = self.positions_mm.iter();
        let first = *points.next()?;
        Some(points.fold((first, first), |(mut lo, mut hi), p| {
            for ((l, h), &c) in lo.iter_mut().zip(hi.iter_mut()).zip(p) {
                *l = l.min(c);
                *h = h.max(c);
            }
            (lo, hi)
        }))
    }
}

/// Packs a linear 0..1 colour into 8-bit channels, clamping out-of-range values.
pub fn to_rgb8(colour: Rgb) -> [u8; 3] {
    colour.map(|c| (c.clamp(0.0, 1.0) * 255.0).round() as u8)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) fn triangle() -> ColouredMesh {
        ColouredMesh {
            name: "tri".into(),
            positions_mm: vec![[0.0, 0.0, 0.0], [10.0, 0.0, 0.0], [0.0, 10.0, 5.0]],
            triangles: vec![[0, 1, 2]],
            vertex_colours: Some(vec![[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]]),
            vertex_values: vec![("stress".into(), vec![0.0, 1.0, 2.0])],
            base_colour: [0.5, 0.5, 0.5],
        }
    }

    #[test]
    fn a_good_triangle_validates() {
        assert_eq!(triangle().validate(), Ok(()));
        assert_eq!(
            triangle().bounds_mm(),
            Some(([0.0, 0.0, 0.0], [10.0, 10.0, 5.0]))
        );
    }

    #[test]
    fn bad_meshes_are_refused_not_panicked() {
        let mut m = triangle();
        m.triangles = vec![[0, 1, 3]];
        assert!(matches!(
            m.validate(),
            Err(MeshError::IndexOutOfRange { index: 3, .. })
        ));

        let mut m = triangle();
        m.vertex_colours = Some(vec![[0.0; 3]]);
        assert!(matches!(
            m.validate(),
            Err(MeshError::LengthMismatch {
                what: "colours",
                ..
            })
        ));

        let mut m = triangle();
        m.positions_mm[1][2] = f32::NAN;
        assert!(matches!(
            m.validate(),
            Err(MeshError::NotFinite {
                what: "position",
                ..
            })
        ));

        let mut m = triangle();
        m.triangles.clear();
        assert!(matches!(m.validate(), Err(MeshError::Empty { .. })));
    }

    #[test]
    fn colours_clamp_to_bytes() {
        assert_eq!(to_rgb8([1.5, -0.2, 0.5]), [255, 0, 128]);
    }
}
