//! An engine-neutral description of a linear static FEA study: what Hotspot solves.
//!
//! A [`Study`] is what a SolidCraft feature would serialise (as JSON) to ask for an analysis:
//! the parts and their materials, how they are held ([`Support`]), what pushes on them
//! ([`Load`]), how finely to mesh them ([`MeshControls`]) and which figures to report
//! ([`Outputs`]). It says nothing about any engine; each engine (CalculiX first, in
//! `hotspot-solve`) turns it into its own input.
//!
//! # Conventions
//!
//! - Units are millimetres, newtons and megapascals (`mm`, `N`, `MPa`); densities are given in
//!   kg/m³ because that is how material data sheets state them.
//! - Coordinates are in the design's world frame, Z up.
//! - Parts that touch are **bonded**: they share a conforming mesh across the touching faces, so
//!   there is no contact, sliding or separation — unless a [`Contact`] names the pair, in which
//!   case they can press on each other, come apart and (with friction) slide.
//! - Faces and edges are chosen by **selectors** ([`FaceSelector`], [`EdgeSelector`]). Today they
//!   are geometric (a face inside a box, a plane face at a coordinate, a cylindrical face of a
//!   radius); a SolidCraft face reference is reserved as a variant so a feature can later name
//!   the face it means directly.

mod select;

pub use select::{EdgeSample, FaceSample, SelectError};

use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::fmt;
use std::path::{Path, PathBuf};

/// The current version of the study format.
pub const FORMAT_VERSION: u32 = 1;

/// A complete static study.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Study {
    /// Format version; [`FORMAT_VERSION`] today.
    pub hotspot_study: u32,
    /// A short name for the study, used in file names and titles.
    pub name: String,
    /// Free text describing the study.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
    /// The unit system. Only `mm_n_mpa` exists today.
    #[serde(default)]
    pub units: UnitSystem,
    /// The solid parts. Parts that touch are bonded together, except the pairs in `contacts`.
    pub parts: Vec<Part>,
    /// Pairs of touching parts that are **not** glued: they can press on each other, separate,
    /// and slide once friction is overcome (a shelf resting on a bracket).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub contacts: Vec<Contact>,
    /// Patches stamped onto part faces so a support or a load can act on just that area
    /// (a screw head, a paw print). They add no material.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub imprints: Vec<Imprint>,
    /// How the parts are held. At least one is needed.
    pub supports: Vec<Support>,
    /// What pushes on the parts.
    pub loads: Vec<Load>,
    /// Mesh controls.
    pub mesh: MeshControls,
    /// Extra figures to report besides the per-part peaks and the reactions.
    #[serde(default)]
    pub outputs: Outputs,
    /// Geometric tolerance for selectors, mm. Default 0.001.
    #[serde(default = "default_tolerance")]
    pub tolerance: f64,
}

fn default_tolerance() -> f64 {
    1e-3
}

/// The unit system of every number in a study.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UnitSystem {
    /// Millimetres, newtons, megapascals, seconds; tonnes for mass inside the engine.
    #[default]
    MmNMpa,
}

/// One solid part: its material and its geometry.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Part {
    /// The part's name: a letter, then letters, digits or `_` (engines use it as a set name).
    pub name: String,
    /// What it is made of.
    pub material: Material,
    /// The shapes whose union is the part. Shapes of one part that overlap are merged.
    pub geometry: Vec<Shape>,
    /// Shapes taken away from the part after the union of its geometry: a notch, a hole, or
    /// room for another part that presses into it (a shelf edge sinking into carpet), so the
    /// two share a face instead of only touching along a line.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub cut: Vec<Shape>,
    /// A finer largest element size for this part, mm (thin parts need it).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mesh_size: Option<f64>,
}

/// Two parts that touch without being glued.
///
/// The study becomes nonlinear: the engine finds, step by step, where the parts press on each
/// other and where they come apart. Where they touch only at an edge or a point, the same
/// applies there.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Contact {
    /// A name for reports: a letter, then letters, digits or `_`.
    pub name: String,
    /// The two parts, by name. The first is the dependent (slave) side: give the part with the
    /// finer mesh, or the softer one, first.
    pub parts: [String; 2],
    /// Coulomb friction coefficient (0.1–0.5 is typical). `0` or absent: frictionless, so the
    /// parts slide freely along the touching faces.
    #[serde(default)]
    pub friction: f64,
    /// Contact stiffness, N/mm³: how hard the surfaces resist pressing into each other. Absent:
    /// the engine picks one from the softer part's modulus and element size.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stiffness: Option<f64>,
}

/// A linear elastic, isotropic material.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Material {
    /// The material's name, for people (`PETG`, `Pine`).
    pub name: String,
    /// Young's modulus, MPa.
    pub youngs_modulus: f64,
    /// Poisson's ratio, 0 ≤ ν < 0.5.
    pub poisson_ratio: f64,
    /// Density, kg/m³ (used for the part's mass and for gravity loads).
    #[serde(default)]
    pub density: f64,
}

/// A piece of geometry. The primitives cover what a quick study needs; anything else comes in
/// as a STEP file.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum Shape {
    /// The solids in a STEP file. A relative path is relative to the study file.
    Step { path: PathBuf },
    /// An axis-aligned box from its lowest corner and its size.
    Box { corner: [f64; 3], size: [f64; 3] },
    /// A solid cylinder: centre of its base, axis (its length is the cylinder's height), radius.
    Cylinder {
        base: [f64; 3],
        axis: [f64; 3],
        radius: f64,
    },
    /// A tube: a cylinder with a coaxial cylinder of the inner radius taken out.
    Tube {
        base: [f64; 3],
        axis: [f64; 3],
        outer_radius: f64,
        inner_radius: f64,
    },
}

/// One of the three world axes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Axis {
    X,
    Y,
    Z,
}

impl Axis {
    /// 0, 1 or 2.
    pub fn index(self) -> usize {
        match self {
            Self::X => 0,
            Self::Y => 1,
            Self::Z => 2,
        }
    }

    /// The other two axes, in cyclic order (Z → X, Y; Y → Z, X; X → Y, Z).
    pub fn others(self) -> [Axis; 2] {
        match self {
            Self::X => [Self::Y, Self::Z],
            Self::Y => [Self::Z, Self::X],
            Self::Z => [Self::X, Self::Y],
        }
    }
}

/// A patch stamped onto a part face.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum Imprint {
    /// A rectangle in the plane normal to `normal` through `centre`. `size` runs along the other
    /// two axes in cyclic order ([`Axis::others`]): for a Z normal, X then Y; for Y, Z then X;
    /// for X, Y then Z.
    Rectangle {
        name: String,
        centre: [f64; 3],
        normal: Axis,
        size: [f64; 2],
    },
}

impl Imprint {
    /// The imprint's name.
    pub fn name(&self) -> &str {
        match self {
            Self::Rectangle { name, .. } => name,
        }
    }

    /// The imprint's corners, in order round its edge.
    pub fn corners(&self) -> [[f64; 3]; 4] {
        match self {
            Self::Rectangle {
                centre,
                normal,
                size,
                ..
            } => {
                let [a, b] = normal.others();
                let mut out = [*centre; 4];
                let signs = [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)];
                for (corner, (sa, sb)) in out.iter_mut().zip(signs) {
                    if let Some(c) = corner.get_mut(a.index()) {
                        *c += sa * size[0] / 2.0;
                    }
                    if let Some(c) = corner.get_mut(b.index()) {
                        *c += sb * size[1] / 2.0;
                    }
                }
                out
            }
        }
    }
}

/// An axis-aligned region with optional bounds: `null` leaves that side open.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Bounds {
    #[serde(default)]
    pub min: [Option<f64>; 3],
    #[serde(default)]
    pub max: [Option<f64>; 3],
}

impl Bounds {
    /// A closed box.
    pub fn new(min: [f64; 3], max: [f64; 3]) -> Self {
        Self {
            min: min.map(Some),
            max: max.map(Some),
        }
    }

    /// Whether `p` lies inside, widened by `tol` on every side.
    pub fn contains(&self, p: [f64; 3], tol: f64) -> bool {
        (0..3).all(|i| {
            let v = p.get(i).copied().unwrap_or(f64::NAN);
            let lo = self.min.get(i).copied().flatten();
            let hi = self.max.get(i).copied().flatten();
            lo.is_none_or(|lo| v >= lo - tol) && hi.is_none_or(|hi| v <= hi + tol)
        })
    }
}

/// Chooses faces of the meshed model (after bonded parts and imprints have split them).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum FaceSelector {
    /// Every face lying entirely inside the box.
    InBox { bounds: Bounds },
    /// Every plane face lying in the plane `axis = at`, optionally of about `area` mm²
    /// (within `area_tolerance`, a fraction; default 1 %) and inside `within`.
    Plane {
        axis: Axis,
        at: f64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        area: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        area_tolerance: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        within: Option<Bounds>,
    },
    /// Every face lying on the cylinder of `radius` about the line through `origin` along
    /// `axis`, optionally inside `within`.
    Cylinder {
        origin: [f64; 3],
        axis: [f64; 3],
        radius: f64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        within: Option<Bounds>,
    },
    /// The face an imprint made (by its name).
    Imprint { name: String },
    /// A face named by a SolidCraft design reference. Reserved: not supported yet.
    Solidcraft { reference: String },
}

/// Chooses edges of the meshed model.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum EdgeSelector {
    /// Every edge lying entirely inside the box, optionally of about `length` mm (within 1 %).
    InBox {
        bounds: Bounds,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        length: Option<f64>,
    },
    /// An edge named by a SolidCraft design reference. Reserved: not supported yet.
    Solidcraft { reference: String },
}

/// What a support or a load acts on.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Target {
    /// The faces any of these selectors choose.
    Faces(Vec<FaceSelector>),
    /// The edges any of these selectors choose.
    Edges(Vec<EdgeSelector>),
}

/// A support: holds the chosen faces or edges.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Support {
    /// Name, reported with its reaction: a letter, then letters, digits or `_`.
    pub name: String,
    /// What it holds.
    pub target: Target,
    /// How it holds it.
    pub kind: SupportKind,
}

/// How a support holds its target.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum SupportKind {
    /// No movement at all.
    Fixed,
    /// A prescribed displacement per axis, mm; `null` leaves that axis free.
    Displacement { displacement: [Option<f64>; 3] },
}

impl SupportKind {
    /// The prescribed displacement per axis (`None`: free).
    pub fn per_axis(self) -> [Option<f64>; 3] {
        match self {
            Self::Fixed => [Some(0.0); 3],
            Self::Displacement { displacement } => displacement,
        }
    }
}

/// A load.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum Load {
    /// A total force, N, spread evenly (per unit area) over the chosen faces.
    Force {
        name: String,
        faces: Vec<FaceSelector>,
        force: [f64; 3],
    },
}

impl Load {
    /// The load's name.
    pub fn name(&self) -> &str {
        match self {
            Self::Force { name, .. } => name,
        }
    }
}

/// Mesh controls.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MeshControls {
    /// Largest element size, mm.
    pub max_size: f64,
    /// Smallest element size, mm.
    pub min_size: f64,
    /// Element order: 2 (quadratic, the default and the right choice for stress) or 1.
    #[serde(default = "default_order")]
    pub order: u8,
    /// Elements per full circle on curved faces (refines round small features); `None` leaves
    /// sizes to `max_size`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub curvature_elements: Option<u32>,
}

fn default_order() -> u8 {
    2
}

/// Figures to report.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Outputs {
    /// Named peaks over a part, optionally in a region.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub peaks: Vec<Peak>,
}

/// A quantity a peak or a map reports.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Quantity {
    VonMises,
    MaxPrincipal,
    MinPrincipal,
    Displacement,
    DisplacementZ,
}

/// Largest or smallest.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Extreme {
    Max,
    Min,
}

/// A region a peak looks in or keeps out of.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum Region {
    /// An axis-aligned box (open sides allowed).
    Box { bounds: Bounds },
    /// An infinitely long solid cylinder.
    Cylinder {
        origin: [f64; 3],
        axis: [f64; 3],
        radius: f64,
    },
}

impl Region {
    /// Whether `p` lies inside the region.
    pub fn contains(&self, p: [f64; 3]) -> bool {
        match self {
            Self::Box { bounds } => bounds.contains(p, 0.0),
            Self::Cylinder {
                origin,
                axis,
                radius,
            } => select::distance_to_line(p, *origin, *axis).is_some_and(|d| d <= *radius),
        }
    }
}

/// The largest or smallest value of a quantity over a part's nodes.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Peak {
    /// The figure's name in the summary.
    pub name: String,
    /// The part to search.
    pub part: String,
    pub quantity: Quantity,
    pub extreme: Extreme,
    /// Only nodes inside every one of these regions count.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub inside: Vec<Region>,
    /// Nodes inside any of these regions don't count.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub outside: Vec<Region>,
}

impl Peak {
    /// Whether a node at `p` is searched.
    pub fn admits(&self, p: [f64; 3]) -> bool {
        self.inside.iter().all(|r| r.contains(p)) && !self.outside.iter().any(|r| r.contains(p))
    }
}

/// Why a study can't be used.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StudyError {
    /// The JSON doesn't describe a study.
    Parse(String),
    /// A study that breaks a rule (what and where).
    Invalid(String),
    /// A valid study asking for something not built yet.
    Unsupported(String),
}

impl fmt::Display for StudyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Parse(e) => write!(f, "not a Hotspot study: {e}"),
            Self::Invalid(e) => write!(f, "invalid study: {e}"),
            Self::Unsupported(e) => write!(f, "not supported yet: {e}"),
        }
    }
}

impl std::error::Error for StudyError {}

impl Study {
    /// Parses a study from JSON and checks it.
    pub fn from_json(text: &str) -> Result<Self, StudyError> {
        let study: Study =
            serde_json::from_str(text).map_err(|e| StudyError::Parse(e.to_string()))?;
        study.validate()?;
        Ok(study)
    }

    /// Writes the study as pretty JSON.
    pub fn to_json(&self) -> Result<String, StudyError> {
        serde_json::to_string_pretty(self).map_err(|e| StudyError::Parse(e.to_string()))
    }

    /// Makes relative STEP paths relative to `base` (the study file's folder).
    pub fn resolve_paths(&mut self, base: &Path) {
        for part in &mut self.parts {
            for shape in part.geometry.iter_mut().chain(part.cut.iter_mut()) {
                if let Shape::Step { path } = shape
                    && path.is_relative()
                {
                    *path = base.join(&*path);
                }
            }
        }
    }

    /// The part called `name`, ignoring case.
    pub fn part(&self, name: &str) -> Option<&Part> {
        self.parts
            .iter()
            .find(|p| p.name.eq_ignore_ascii_case(name))
    }

    /// Checks the study's rules; the first broken one is the error.
    pub fn validate(&self) -> Result<(), StudyError> {
        if self.hotspot_study != FORMAT_VERSION {
            return Err(StudyError::Unsupported(format!(
                "study format version {} (this Hotspot reads version {FORMAT_VERSION})",
                self.hotspot_study
            )));
        }
        if self.name.trim().is_empty() {
            return Err(invalid("the study needs a name"));
        }
        if self.parts.is_empty() {
            return Err(invalid("the study has no parts"));
        }
        if !(self.tolerance > 0.0) {
            return Err(invalid("tolerance must be above 0"));
        }
        let mut names = HashSet::new();
        for part in &self.parts {
            check_identifier("part", &part.name)?;
            if !names.insert(part.name.to_ascii_uppercase()) {
                return Err(invalid(format!("two parts are called `{}`", part.name)));
            }
            part.validate()?;
        }
        let mut imprints = HashSet::new();
        for imprint in &self.imprints {
            let Imprint::Rectangle {
                name, centre, size, ..
            } = imprint;
            if name.trim().is_empty() || !imprints.insert(name.as_str()) {
                return Err(invalid(format!(
                    "imprint names must be present and different (`{name}`)"
                )));
            }
            finite(&format!("imprint `{name}` centre"), centre)?;
            positive(&format!("imprint `{name}` size"), size)?;
        }
        if self.supports.is_empty() {
            return Err(invalid(
                "the study has no supports, so the parts would float away",
            ));
        }
        let mut sets = HashSet::new();
        for support in &self.supports {
            check_identifier("support", &support.name)?;
            if !sets.insert(support.name.to_ascii_uppercase()) {
                return Err(invalid(format!(
                    "two supports or loads are called `{}`",
                    support.name
                )));
            }
            match &support.target {
                Target::Faces(f) => self.check_faces(&support.name, f)?,
                Target::Edges(e) => check_edges(&support.name, e)?,
            }
            let axes = support.kind.per_axis();
            if axes.iter().all(Option::is_none) {
                return Err(invalid(format!(
                    "support `{}` leaves every axis free",
                    support.name
                )));
            }
            if axes.iter().flatten().any(|v| !v.is_finite()) {
                return Err(invalid(format!(
                    "support `{}` has a displacement that isn't a number",
                    support.name
                )));
            }
        }
        for load in &self.loads {
            let Load::Force { name, faces, force } = load;
            check_identifier("load", name)?;
            if !sets.insert(name.to_ascii_uppercase()) {
                return Err(invalid(format!(
                    "two supports or loads are called `{name}`"
                )));
            }
            finite(&format!("load `{name}` force"), force)?;
            if force.iter().all(|v| *v == 0.0) {
                return Err(invalid(format!("load `{name}` has no force")));
            }
            self.check_faces(name, faces)?;
        }
        let mut contacts = HashSet::new();
        let mut pairs = HashSet::new();
        for contact in &self.contacts {
            check_identifier("contact", &contact.name)?;
            if !contacts.insert(contact.name.to_ascii_uppercase()) {
                return Err(invalid(format!(
                    "two contacts are called `{}`",
                    contact.name
                )));
            }
            let [a, b] = &contact.parts;
            for p in [a, b] {
                if self.part(p).is_none() {
                    return Err(invalid(format!(
                        "contact `{}` names part `{p}`, which the study doesn't have",
                        contact.name
                    )));
                }
            }
            if a.eq_ignore_ascii_case(b) {
                return Err(invalid(format!(
                    "contact `{}` names part `{a}` twice",
                    contact.name
                )));
            }
            let key = if a.to_ascii_uppercase() < b.to_ascii_uppercase() {
                (a.to_ascii_uppercase(), b.to_ascii_uppercase())
            } else {
                (b.to_ascii_uppercase(), a.to_ascii_uppercase())
            };
            if !pairs.insert(key) {
                return Err(invalid(format!(
                    "parts `{a}` and `{b}` are in two contacts"
                )));
            }
            if !(contact.friction >= 0.0) || !contact.friction.is_finite() {
                return Err(invalid(format!(
                    "contact `{}`: friction can't be negative",
                    contact.name
                )));
            }
            if let Some(k) = contact.stiffness {
                positive(&format!("contact `{}` stiffness", contact.name), &[k])?;
            }
        }
        self.mesh.validate()?;
        for part in &self.parts {
            if let Some(size) = part.mesh_size
                && size > self.mesh.max_size
            {
                return Err(invalid(format!(
                    "part `{}` mesh size {size} mm is above the study's largest size",
                    part.name
                )));
            }
        }
        for peak in &self.outputs.peaks {
            if self.part(&peak.part).is_none() {
                return Err(invalid(format!(
                    "peak `{}` names part `{}`, which the study doesn't have",
                    peak.name, peak.part
                )));
            }
        }
        Ok(())
    }

    fn check_faces(&self, owner: &str, faces: &[FaceSelector]) -> Result<(), StudyError> {
        if faces.is_empty() {
            return Err(invalid(format!("`{owner}` selects no faces")));
        }
        for face in faces {
            match face {
                FaceSelector::Imprint { name } => {
                    if !self.imprints.iter().any(|i| i.name() == name) {
                        return Err(invalid(format!(
                            "`{owner}` uses imprint `{name}`, which the study doesn't have"
                        )));
                    }
                }
                FaceSelector::Solidcraft { .. } => {
                    return Err(StudyError::Unsupported(format!(
                        "`{owner}` selects a face by SolidCraft reference"
                    )));
                }
                FaceSelector::Cylinder { axis, radius, .. } => {
                    positive(&format!("`{owner}` cylinder radius"), &[*radius])?;
                    if select::unit(*axis).is_none() {
                        return Err(invalid(format!("`{owner}` cylinder axis has no length")));
                    }
                }
                FaceSelector::Plane {
                    area,
                    area_tolerance,
                    ..
                } => {
                    if let Some(a) = area {
                        positive(&format!("`{owner}` area"), &[*a])?;
                    }
                    if let Some(t) = area_tolerance {
                        positive(&format!("`{owner}` area tolerance"), &[*t])?;
                    }
                }
                FaceSelector::InBox { .. } => {}
            }
        }
        Ok(())
    }
}

fn check_edges(owner: &str, edges: &[EdgeSelector]) -> Result<(), StudyError> {
    if edges.is_empty() {
        return Err(invalid(format!("`{owner}` selects no edges")));
    }
    for edge in edges {
        if let EdgeSelector::Solidcraft { .. } = edge {
            return Err(StudyError::Unsupported(format!(
                "`{owner}` selects an edge by SolidCraft reference"
            )));
        }
    }
    Ok(())
}

impl Part {
    fn validate(&self) -> Result<(), StudyError> {
        let m = &self.material;
        let who = format!("part `{}`", self.name);
        if !(m.youngs_modulus > 0.0) || !m.youngs_modulus.is_finite() {
            return Err(invalid(format!("{who}: Young's modulus must be above 0")));
        }
        if !(m.poisson_ratio >= 0.0 && m.poisson_ratio < 0.5) {
            return Err(invalid(format!(
                "{who}: Poisson's ratio must be at least 0 and below 0.5"
            )));
        }
        if !(m.density >= 0.0) || !m.density.is_finite() {
            return Err(invalid(format!("{who}: density can't be negative")));
        }
        if self.geometry.is_empty() {
            return Err(invalid(format!("{who} has no geometry")));
        }
        if let Some(size) = self.mesh_size {
            positive(&format!("{who} mesh size"), &[size])?;
        }
        for shape in self.geometry.iter().chain(&self.cut) {
            match shape {
                Shape::Step { path } => {
                    if path.as_os_str().is_empty() {
                        return Err(invalid(format!("{who}: a STEP shape has no path")));
                    }
                }
                Shape::Box { corner, size } => {
                    finite(&format!("{who} box corner"), corner)?;
                    positive(&format!("{who} box size"), size)?;
                }
                Shape::Cylinder { base, axis, radius } => {
                    finite(&format!("{who} cylinder base"), base)?;
                    axis_ok(&who, axis)?;
                    positive(&format!("{who} cylinder radius"), &[*radius])?;
                }
                Shape::Tube {
                    base,
                    axis,
                    outer_radius,
                    inner_radius,
                } => {
                    finite(&format!("{who} tube base"), base)?;
                    axis_ok(&who, axis)?;
                    positive(
                        &format!("{who} tube radii"),
                        &[*outer_radius, *inner_radius],
                    )?;
                    if !(inner_radius < outer_radius) {
                        return Err(invalid(format!(
                            "{who}: a tube's inner radius must be below its outer radius"
                        )));
                    }
                }
            }
        }
        Ok(())
    }
}

impl MeshControls {
    fn validate(&self) -> Result<(), StudyError> {
        positive("mesh sizes", &[self.max_size, self.min_size])?;
        if self.min_size > self.max_size {
            return Err(invalid("the smallest mesh size is above the largest"));
        }
        if !matches!(self.order, 1 | 2) {
            return Err(StudyError::Unsupported(format!(
                "element order {} (1 or 2)",
                self.order
            )));
        }
        if self.curvature_elements == Some(0) {
            return Err(invalid("curvature_elements must be above 0"));
        }
        Ok(())
    }
}

fn axis_ok(who: &str, axis: &[f64; 3]) -> Result<(), StudyError> {
    finite(&format!("{who} axis"), axis)?;
    if select::unit(*axis).is_none() {
        return Err(invalid(format!("{who}: an axis has no length")));
    }
    Ok(())
}

fn finite(what: &str, values: &[f64]) -> Result<(), StudyError> {
    if values.iter().all(|v| v.is_finite()) {
        Ok(())
    } else {
        Err(invalid(format!("{what} isn't a number")))
    }
}

fn positive(what: &str, values: &[f64]) -> Result<(), StudyError> {
    if values.iter().all(|v| *v > 0.0 && v.is_finite()) {
        Ok(())
    } else {
        Err(invalid(format!("{what} must be above 0")))
    }
}

fn check_identifier(what: &str, name: &str) -> Result<(), StudyError> {
    let mut chars = name.chars();
    let ok = chars.next().is_some_and(|c| c.is_ascii_alphabetic())
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
        && name.len() <= 40;
    if ok {
        Ok(())
    } else {
        Err(invalid(format!(
            "{what} name `{name}` must start with a letter and hold only letters, digits and `_` (at most 40)"
        )))
    }
}

fn invalid(reason: impl Into<String>) -> StudyError {
    StudyError::Invalid(reason.into())
}

#[cfg(test)]
mod tests;
