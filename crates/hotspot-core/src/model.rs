//! The engine-neutral result model every reader produces and everything downstream consumes.
//!
//! Conventions are fixed here so engines that disagree can't leak into the plot (see
//! `docs/architecture/engines.md`): positions in the model's length unit in the design's world
//! frame; canonical element node order; symmetric tensors as `[xx, yy, zz, xy, yz, zx]`.

use std::collections::HashMap;
use std::fmt;

/// The model's units, as the engine states or the study set them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Units {
    pub length: String,
    pub force: String,
    pub stress: String,
}

impl Default for Units {
    fn default() -> Self {
        Self {
            length: "mm".into(),
            force: "N".into(),
            stress: "MPa".into(),
        }
    }
}

/// Canonical element kinds.
///
/// Node order (zero-based):
/// - `Tet4`: corners 0..4.
/// - `Tet10`: corners 0..4, then the mid-side nodes of edges 0–1, 1–2, 2–0, 0–3, 1–3, 2–3.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ElementKind {
    Tet4,
    Tet10,
}

impl ElementKind {
    pub fn node_count(self) -> usize {
        match self {
            Self::Tet4 => 4,
            Self::Tet10 => 10,
        }
    }
}

/// One element: its kind, its nodes (indices into [`ResultModel::positions`]) and its part.
#[derive(Debug, Clone, PartialEq)]
pub struct Element {
    /// The engine's own element number, for messages.
    pub id: u64,
    pub kind: ElementKind,
    pub nodes: Vec<usize>,
    /// Index into [`ResultModel::parts`].
    pub part: usize,
}

/// A named set of elements, usually one material (`PETG`, `PINE`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Part {
    pub name: String,
}

/// Where a field's values live.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Location {
    /// One value per node, averaged across the elements that share it.
    Nodal,
    /// One value per element corner, not averaged.
    ElementNodal,
    /// At integration points.
    IntegrationPoint,
}

/// What a field holds, in canonical component order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Quantity {
    /// `[ux, uy, uz]`, length unit.
    Displacement,
    /// `[xx, yy, zz, xy, yz, zx]`, stress unit.
    Stress,
    /// `[xx, yy, zz, xy, yz, zx]`, tensor (not engineering) shear.
    Strain,
    /// Anything else, with the engine's own name and component names.
    Other {
        name: String,
        components: Vec<String>,
    },
}

impl Quantity {
    pub fn component_count(&self) -> usize {
        match self {
            Self::Displacement => 3,
            Self::Stress | Self::Strain => 6,
            Self::Other { components, .. } => components.len(),
        }
    }
}

/// One result field at one step. Nodal fields hold `component_count` values per node, in node
/// order; `defined[i]` says whether node `i` has values.
#[derive(Debug, Clone, PartialEq)]
pub struct Field {
    pub quantity: Quantity,
    pub location: Location,
    pub values: Vec<f64>,
    pub defined: Vec<bool>,
}

impl Field {
    /// A nodal field with every node undefined.
    pub fn nodal(quantity: Quantity, nodes: usize) -> Self {
        let n = quantity.component_count();
        Self {
            quantity,
            location: Location::Nodal,
            values: vec![0.0; nodes.saturating_mul(n)],
            defined: vec![false; nodes],
        }
    }

    /// The values of node `index`, or `None` if it has none.
    pub fn at(&self, index: usize) -> Option<&[f64]> {
        let n = self.quantity.component_count();
        if !*self.defined.get(index)? {
            return None;
        }
        self.values
            .get(index.checked_mul(n)?..index.checked_mul(n)?.checked_add(n)?)
    }
}

/// One step or increment of the analysis and the fields written for it.
#[derive(Debug, Clone, PartialEq)]
pub struct Step {
    /// The step's number as the engine counts.
    pub number: u32,
    /// Time, load factor or frequency, as the engine reports it.
    pub value: f64,
    pub fields: Vec<Field>,
}

impl Step {
    pub fn field(&self, quantity: &Quantity) -> Option<&Field> {
        self.fields.iter().find(|f| &f.quantity == quantity)
    }
}

/// A complete set of results: the mesh, its parts and the fields at each step.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ResultModel {
    pub units: Units,
    /// Node positions, in the length unit, design world frame.
    pub positions: Vec<[f64; 3]>,
    /// The engine's node numbers, parallel to `positions`.
    pub node_ids: Vec<u64>,
    pub elements: Vec<Element>,
    pub parts: Vec<Part>,
    pub steps: Vec<Step>,
}

impl ResultModel {
    /// The last step that holds `quantity`, which is what a static plot shows.
    pub fn last(&self, quantity: &Quantity) -> Option<&Field> {
        self.steps.iter().rev().find_map(|s| s.field(quantity))
    }

    /// Maps engine node numbers to indices.
    pub fn node_index(&self) -> HashMap<u64, usize> {
        self.node_ids
            .iter()
            .enumerate()
            .map(|(i, &id)| (id, i))
            .collect()
    }

    /// Index of the part called `name`, ignoring case.
    pub fn part(&self, name: &str) -> Option<usize> {
        self.parts
            .iter()
            .position(|p| p.name.eq_ignore_ascii_case(name))
    }
}

/// Why results couldn't be read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReadError {
    /// The file is broken: what was wrong and on which line (1-based), when known.
    Invalid { line: Option<usize>, reason: String },
    /// A valid file this reader doesn't handle (binary results, an element type, …).
    Unsupported(String),
    /// The underlying read failed.
    Io(String),
}

impl fmt::Display for ReadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Invalid {
                line: Some(l),
                reason,
            } => write!(f, "line {l}: {reason}"),
            Self::Invalid { line: None, reason } => write!(f, "{reason}"),
            Self::Unsupported(what) => write!(f, "not supported yet: {what}"),
            Self::Io(e) => write!(f, "could not read the results: {e}"),
        }
    }
}

impl std::error::Error for ReadError {}

/// An engine's result reader. One per format; registered with the CLI and the plugin.
pub trait ResultReader {
    /// A short stable name, e.g. `"calculix-frd"`.
    fn name(&self) -> &'static str;
    /// Whether the first bytes of a file look like this format.
    fn sniff(&self, head: &[u8]) -> bool;
    /// Reads a whole result file.
    fn read(&self, input: &mut dyn std::io::BufRead) -> Result<ResultModel, ReadError>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nodal_field_access_is_bounded() {
        let mut f = Field::nodal(Quantity::Displacement, 2);
        assert_eq!(f.at(0), None);
        f.values[3..6].copy_from_slice(&[1.0, 2.0, 3.0]);
        f.defined[1] = true;
        assert_eq!(f.at(1), Some(&[1.0, 2.0, 3.0][..]));
        assert_eq!(f.at(7), None);
    }

    #[test]
    fn last_step_wins() {
        let mut model = ResultModel::default();
        for n in 1..=2 {
            let mut f = Field::nodal(Quantity::Stress, 1);
            f.values[0] = f64::from(n);
            model.steps.push(Step {
                number: n,
                value: f64::from(n),
                fields: vec![f],
            });
        }
        assert_eq!(
            model.last(&Quantity::Stress).map(|f| f.values[0]),
            Some(2.0)
        );
        assert!(model.last(&Quantity::Displacement).is_none());
    }
}
