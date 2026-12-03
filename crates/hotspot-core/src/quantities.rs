//! Scalar quantities derived from a result model's fields, one value per node.
//!
//! Stress tensors are `[xx, yy, zz, xy, yz, zx]` (see [`crate::model`]).

use crate::model::{Quantity, ResultModel};

/// A quantity Hotspot can plot.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Plot {
    /// Von Mises equivalent stress.
    VonMises,
    /// Largest principal stress: what opens layer lines in a printed part.
    MaxPrincipal,
    /// Smallest principal stress (most compressive).
    MinPrincipal,
    /// Length of the displacement vector.
    Displacement,
    /// Vertical (Z) displacement.
    DisplacementZ,
}

impl Plot {
    pub const ALL: [Plot; 5] = [
        Plot::VonMises,
        Plot::MaxPrincipal,
        Plot::MinPrincipal,
        Plot::Displacement,
        Plot::DisplacementZ,
    ];

    /// A stable machine name, used as a PLY property and on the command line.
    pub fn key(self) -> &'static str {
        match self {
            Self::VonMises => "von_mises",
            Self::MaxPrincipal => "max_principal",
            Self::MinPrincipal => "min_principal",
            Self::Displacement => "displacement",
            Self::DisplacementZ => "displacement_z",
        }
    }

    /// The name people read.
    pub fn label(self) -> &'static str {
        match self {
            Self::VonMises => "von Mises stress",
            Self::MaxPrincipal => "max principal stress",
            Self::MinPrincipal => "min principal stress",
            Self::Displacement => "displacement",
            Self::DisplacementZ => "vertical displacement",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|p| p.key() == key)
    }

    /// Whether it is a stress (else a length).
    pub fn is_stress(self) -> bool {
        matches!(
            self,
            Self::VonMises | Self::MaxPrincipal | Self::MinPrincipal
        )
    }

    /// Computes the quantity at every node; `None` where the model has no data for it.
    pub fn at_nodes(self, model: &ResultModel) -> Option<Vec<Option<f64>>> {
        let source = if self.is_stress() {
            Quantity::Stress
        } else {
            Quantity::Displacement
        };
        let field = model.last(&source)?;
        Some(
            (0..model.positions.len())
                .map(|i| {
                    field.at(i).and_then(|v| match self {
                        Self::VonMises => tensor(v).map(von_mises),
                        Self::MaxPrincipal => tensor(v).map(|t| principal(t)[0]),
                        Self::MinPrincipal => tensor(v).map(|t| principal(t)[2]),
                        Self::Displacement => {
                            vector(v).map(|u| (u[0] * u[0] + u[1] * u[1] + u[2] * u[2]).sqrt())
                        }
                        Self::DisplacementZ => vector(v).map(|u| u[2]),
                    })
                })
                .collect(),
        )
    }
}

fn tensor(v: &[f64]) -> Option<[f64; 6]> {
    v.try_into().ok()
}

fn vector(v: &[f64]) -> Option<[f64; 3]> {
    v.try_into().ok()
}

/// Von Mises equivalent stress of `[xx, yy, zz, xy, yz, zx]`.
pub fn von_mises(s: [f64; 6]) -> f64 {
    let [xx, yy, zz, xy, yz, zx] = s;
    (0.5 * ((xx - yy).powi(2) + (yy - zz).powi(2) + (zz - xx).powi(2))
        + 3.0 * (xy * xy + yz * yz + zx * zx))
        .sqrt()
}

/// Principal stresses of `[xx, yy, zz, xy, yz, zx]`, largest first.
///
/// The eigenvalues of a symmetric 3×3 matrix in closed form (the trigonometric solution of the
/// characteristic cubic), which is exact for every symmetric input and needs no iteration.
pub fn principal(s: [f64; 6]) -> [f64; 3] {
    let [xx, yy, zz, xy, yz, zx] = s;
    let off = xy * xy + yz * yz + zx * zx;
    let mean = (xx + yy + zz) / 3.0;
    let p2 = (xx - mean).powi(2) + (yy - mean).powi(2) + (zz - mean).powi(2) + 2.0 * off;
    if p2 <= f64::EPSILON * (xx * xx + yy * yy + zz * zz + off).max(f64::MIN_POSITIVE) {
        // Hydrostatic (or zero): all three equal.
        return [mean; 3];
    }
    let p = (p2 / 6.0).sqrt();
    // B = (A - mean I) / p; r = det(B) / 2, clamped against rounding.
    let (a, b, c) = ((xx - mean) / p, (yy - mean) / p, (zz - mean) / p);
    let (d, e, f) = (xy / p, yz / p, zx / p);
    let det = a * (b * c - e * e) - d * (d * c - e * f) + f * (d * e - b * f);
    let r = (det / 2.0).clamp(-1.0, 1.0);
    let phi = r.acos() / 3.0;
    let one = mean + 2.0 * p * phi.cos();
    let three = mean + 2.0 * p * (phi + 2.0 * std::f64::consts::PI / 3.0).cos();
    let two = 3.0 * mean - one - three;
    [one, two, three]
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Equal to within 1e-6 of the tensors' scale (100 here): far finer than the 5 significant
    /// figures result files carry. The closed form loses a little near repeated roots.
    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-6 * 100.0
    }

    #[test]
    fn uniaxial() {
        let s = [100.0, 0.0, 0.0, 0.0, 0.0, 0.0];
        assert!(close(von_mises(s), 100.0));
        let p = principal(s);
        assert!(
            close(p[0], 100.0) && close(p[1], 0.0) && close(p[2], 0.0),
            "{p:?}"
        );
    }

    #[test]
    fn pure_shear() {
        let s = [0.0, 0.0, 0.0, 50.0, 0.0, 0.0];
        assert!(close(von_mises(s), 50.0 * 3f64.sqrt()));
        let p = principal(s);
        assert!(
            close(p[0], 50.0) && close(p[1], 0.0) && close(p[2], -50.0),
            "{p:?}"
        );
    }

    #[test]
    fn hydrostatic_has_no_von_mises() {
        let s = [-7.0, -7.0, -7.0, 0.0, 0.0, 0.0];
        assert!(close(von_mises(s), 0.0));
        assert_eq!(principal(s), [-7.0; 3]);
    }

    #[test]
    fn rotated_tensor_keeps_its_invariants() {
        // A general tensor: principal values must reproduce trace and von Mises.
        let s = [3.0, -1.0, 2.0, 0.7, -1.2, 0.4];
        let p = principal(s);
        assert!(p[0] >= p[1] && p[1] >= p[2]);
        assert!(close(p.iter().sum::<f64>(), 4.0));
        let vm_from_p =
            (0.5 * ((p[0] - p[1]).powi(2) + (p[1] - p[2]).powi(2) + (p[2] - p[0]).powi(2))).sqrt();
        assert!(close(vm_from_p, von_mises(s)));
    }

    #[test]
    fn keys_round_trip() {
        for p in Plot::ALL {
            assert_eq!(Plot::from_key(p.key()), Some(p));
        }
    }
}
