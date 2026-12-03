//! Deciding whether a face or an edge of the meshed model is the one a selector means.
//!
//! Engines mesh first and select afterwards, on the mesh: a face is known by the positions of its
//! nodes and its area, an edge by its nodes and its length. Mesh nodes lie on the CAD surface, so
//! "every node is in the plane" or "every node is at this radius" is a sound geometric test.

use crate::{Bounds, EdgeSelector, FaceSelector, Imprint, Study};
use std::fmt;

/// A face of the meshed model, as a selector sees it.
#[derive(Debug, Clone, Copy)]
pub struct FaceSample<'a> {
    /// Every node on the face (corner and mid-side), mm.
    pub points: &'a [[f64; 3]],
    /// The face's area, mm².
    pub area: f64,
}

/// An edge of the meshed model, as a selector sees it.
#[derive(Debug, Clone, Copy)]
pub struct EdgeSample<'a> {
    /// Every node on the edge, mm.
    pub points: &'a [[f64; 3]],
    /// The edge's length, mm.
    pub length: f64,
}

/// A selector that can't be evaluated.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SelectError {
    /// The selector kind isn't built yet.
    Unsupported(String),
    /// The selector refers to something the study lacks.
    Unknown(String),
}

impl fmt::Display for SelectError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unsupported(e) => write!(f, "not supported yet: {e}"),
            Self::Unknown(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for SelectError {}

/// Default relative tolerance on a plane face's area.
const AREA_TOLERANCE: f64 = 0.01;
/// Relative tolerance on an edge's length.
const LENGTH_TOLERANCE: f64 = 0.01;

impl Study {
    /// Whether `face` is chosen by `selector`.
    pub fn face_matches(
        &self,
        selector: &FaceSelector,
        face: &FaceSample,
    ) -> Result<bool, SelectError> {
        let tol = self.tolerance;
        if face.points.is_empty() {
            return Ok(false);
        }
        Ok(match selector {
            FaceSelector::InBox { bounds } => face.points.iter().all(|p| bounds.contains(*p, tol)),
            FaceSelector::Plane {
                axis,
                at,
                area,
                area_tolerance,
                within,
            } => {
                let i = axis.index();
                face.points
                    .iter()
                    .all(|p| p.get(i).is_some_and(|v| (v - at).abs() <= tol))
                    && area.is_none_or(|a| {
                        (face.area - a).abs() <= a * area_tolerance.unwrap_or(AREA_TOLERANCE)
                    })
                    && inside(within.as_ref(), face.points, tol)
            }
            FaceSelector::Cylinder {
                origin,
                axis,
                radius,
                within,
            } => {
                face.points.iter().all(|p| {
                    distance_to_line(*p, *origin, *axis).is_some_and(|d| (d - radius).abs() <= tol)
                }) && inside(within.as_ref(), face.points, tol)
            }
            FaceSelector::Imprint { name } => {
                let imprint = self
                    .imprints
                    .iter()
                    .find(|i| i.name() == name)
                    .ok_or_else(|| SelectError::Unknown(format!("no imprint `{name}`")))?;
                let Imprint::Rectangle {
                    centre,
                    normal,
                    size,
                    ..
                } = imprint;
                let corners = imprint.corners();
                let mut bounds = Bounds::default();
                for (k, (lo, hi)) in bounds.min.iter_mut().zip(&mut bounds.max).enumerate() {
                    let along = corners.iter().filter_map(|c| c.get(k).copied());
                    *lo = Some(along.clone().fold(f64::INFINITY, f64::min));
                    *hi = Some(along.fold(f64::NEG_INFINITY, f64::max));
                }
                let plane = FaceSelector::Plane {
                    axis: *normal,
                    at: centre.get(normal.index()).copied().unwrap_or(f64::NAN),
                    area: Some(size[0] * size[1]),
                    area_tolerance: None,
                    within: Some(bounds),
                };
                return self.face_matches(&plane, face);
            }
            FaceSelector::Solidcraft { .. } => {
                return Err(SelectError::Unsupported(
                    "selecting a face by SolidCraft reference".into(),
                ));
            }
        })
    }

    /// Whether `edge` is chosen by `selector`.
    pub fn edge_matches(
        &self,
        selector: &EdgeSelector,
        edge: &EdgeSample,
    ) -> Result<bool, SelectError> {
        if edge.points.is_empty() {
            return Ok(false);
        }
        match selector {
            EdgeSelector::InBox { bounds, length } => Ok(edge
                .points
                .iter()
                .all(|p| bounds.contains(*p, self.tolerance))
                && length.is_none_or(|l| (edge.length - l).abs() <= l * LENGTH_TOLERANCE)),
            EdgeSelector::Solidcraft { .. } => Err(SelectError::Unsupported(
                "selecting an edge by SolidCraft reference".into(),
            )),
        }
    }
}

fn inside(within: Option<&Bounds>, points: &[[f64; 3]], tol: f64) -> bool {
    within.is_none_or(|b| points.iter().all(|p| b.contains(*p, tol)))
}

/// `v` scaled to length 1, or `None` if it has no length.
pub(crate) fn unit(v: [f64; 3]) -> Option<[f64; 3]> {
    let len = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    (len > 1e-12 && len.is_finite()).then(|| v.map(|c| c / len))
}

/// Distance from `p` to the line through `origin` along `axis`.
pub(crate) fn distance_to_line(p: [f64; 3], origin: [f64; 3], axis: [f64; 3]) -> Option<f64> {
    let a = unit(axis)?;
    let d = [p[0] - origin[0], p[1] - origin[1], p[2] - origin[2]];
    let t = d[0] * a[0] + d[1] * a[1] + d[2] * a[2];
    let r = [d[0] - t * a[0], d[1] - t * a[1], d[2] - t * a[2]];
    Some((r[0] * r[0] + r[1] * r[1] + r[2] * r[2]).sqrt())
}
