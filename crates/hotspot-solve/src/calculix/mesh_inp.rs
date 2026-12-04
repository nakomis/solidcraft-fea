//! Reads the Abaqus-format (`.inp`) mesh Gmsh writes.
//!
//! Written from the Gmsh reference manual's description of the INP export
//! (`Mesh.SaveGroupsOfElements`, `Mesh.SaveGroupsOfNodes`) and the CalculiX manual's input-deck
//! format (`*NODE`, `*ELEMENT`, `*ELSET`), checked against files Gmsh 4.15 wrote. What Gmsh
//! writes *(observed)*: a `*NODE` block; one `*ELEMENT, type=…, ELSET=<Entity><tag>` block per
//! meshed model entity that belongs to a physical group; then one `*ELSET,ELSET=<physical name>`
//! per physical group listing its element numbers, ten to a line with a trailing comma.

use crate::SolveError;
use std::collections::{BTreeMap, HashMap, HashSet};

/// The element kinds Hotspot reads from a mesh, with their Abaqus/CalculiX names.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ElemKind {
    /// `C3D10`: corners 1–4, then mid-sides of 1–2, 2–3, 3–1, 1–4, 2–4, 3–4.
    Tet10,
    /// `C3D4`.
    Tet4,
    /// A 6-node triangle (`CPS6`, `STRI65`, `S6`): corners 1–3, then mid-sides of 1–2, 2–3, 3–1.
    Tri6,
    /// A 3-node triangle (`CPS3`, `S3`).
    Tri3,
    /// A 3-node line (`T3D3`, `B32`).
    Line3,
    /// A 2-node line (`T3D2`, `B31`).
    Line2,
}

impl ElemKind {
    fn from_type(name: &str) -> Option<Self> {
        Some(match name.to_ascii_uppercase().as_str() {
            "C3D10" => Self::Tet10,
            "C3D4" => Self::Tet4,
            "CPS6" | "CPE6" | "STRI65" | "S6" => Self::Tri6,
            "CPS3" | "CPE3" | "S3" => Self::Tri3,
            "T3D3" | "B32" => Self::Line3,
            "T3D2" | "B31" => Self::Line2,
            _ => return None,
        })
    }

    /// How many nodes the element has.
    pub fn node_count(self) -> usize {
        match self {
            Self::Tet10 => 10,
            Self::Tet4 => 4,
            Self::Tri6 => 6,
            Self::Tri3 | Self::Line3 => 3,
            Self::Line2 => 2,
        }
    }

    /// Whether it's a solid element.
    pub fn is_solid(self) -> bool {
        matches!(self, Self::Tet10 | Self::Tet4)
    }

    /// How many of its nodes are corners (the rest are mid-side nodes).
    pub fn corners(self) -> usize {
        match self {
            Self::Tet10 | Self::Tet4 => 4,
            Self::Tri6 | Self::Tri3 => 3,
            Self::Line3 | Self::Line2 => 2,
        }
    }
}

/// One element as read.
#[derive(Debug, Clone, PartialEq)]
pub struct Elem {
    pub id: u64,
    pub kind: ElemKind,
    /// Node numbers, in the file's order.
    pub nodes: Vec<u64>,
}

/// A mesh read from an `.inp` file.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Mesh {
    /// Node numbers and positions, in file order.
    pub nodes: Vec<(u64, [f64; 3])>,
    /// Every element, in file order.
    pub elements: Vec<Elem>,
    /// Element sets by upper-case name: the `*ELSET` lists and the `ELSET=` of each
    /// `*ELEMENT` block.
    pub sets: BTreeMap<String, Vec<u64>>,
    node_index: HashMap<u64, usize>,
    element_index: HashMap<u64, usize>,
}

impl Mesh {
    /// The position of node `id`.
    pub fn position(&self, id: u64) -> Option<[f64; 3]> {
        self.node_index
            .get(&id)
            .and_then(|&i| self.nodes.get(i))
            .map(|(_, p)| *p)
    }

    /// Element `id`.
    pub fn element(&self, id: u64) -> Option<&Elem> {
        self.element_index
            .get(&id)
            .and_then(|&i| self.elements.get(i))
    }

    /// The elements of set `name` (any case); empty if there is no such set.
    pub fn set_elements(&self, name: &str) -> Vec<&Elem> {
        self.sets
            .get(&name.to_ascii_uppercase())
            .map(|ids| ids.iter().filter_map(|id| self.element(*id)).collect())
            .unwrap_or_default()
    }

    /// Adds a node, returning `false` (and changing nothing) if `id` is already taken.
    pub fn add_node(&mut self, id: u64, position: [f64; 3]) -> bool {
        if self.node_index.contains_key(&id) {
            return false;
        }
        self.node_index.insert(id, self.nodes.len());
        self.nodes.push((id, position));
        true
    }

    /// The numbers of the nodes some solid element uses.
    pub fn solid_nodes(&self) -> HashSet<u64> {
        self.elements
            .iter()
            .filter(|e| e.kind.is_solid())
            .flat_map(|e| e.nodes.iter().copied())
            .collect()
    }

    /// Checks that every mid-side node of the solids and triangles sits near the middle of its
    /// edge, which is what CalculiX expects of the node order. Curved edges move mid-side nodes
    /// a little, so the test allows a quarter of the edge's length.
    pub fn check_node_order(&self) -> Result<(), SolveError> {
        const TET_EDGES: [(usize, usize); 6] = [(0, 1), (1, 2), (2, 0), (0, 3), (1, 3), (2, 3)];
        const TRI_EDGES: [(usize, usize); 3] = [(0, 1), (1, 2), (2, 0)];
        for e in &self.elements {
            let edges: &[(usize, usize)] = match e.kind {
                ElemKind::Tet10 => &TET_EDGES,
                ElemKind::Tri6 => &TRI_EDGES,
                _ => continue,
            };
            let corners = e.kind.corners();
            for (k, (a, b)) in edges.iter().enumerate() {
                let at = |i: usize| e.nodes.get(i).and_then(|n| self.position(*n));
                let (Some(pa), Some(pb), Some(pm)) = (at(*a), at(*b), at(corners + k)) else {
                    return Err(SolveError::Format(format!(
                        "element {} uses a node the mesh doesn't have",
                        e.id
                    )));
                };
                let mid = [
                    (pa[0] + pb[0]) / 2.0,
                    (pa[1] + pb[1]) / 2.0,
                    (pa[2] + pb[2]) / 2.0,
                ];
                if dist(mid, pm) > 0.25 * dist(pa, pb) {
                    return Err(SolveError::Format(format!(
                        "element {}: mid-side node {} isn't between its corners; the mesher wrote an unexpected node order",
                        e.id,
                        corners + k + 1
                    )));
                }
            }
        }
        Ok(())
    }
}

/// Distance between two points.
pub fn dist(a: [f64; 3], b: [f64; 3]) -> f64 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
}

#[derive(Debug)]
enum Block {
    None,
    Nodes,
    Elements { kind: ElemKind, set: Option<String> },
    Set(String),
}

/// Reads a mesh from `.inp` text.
pub fn read_mesh(text: &str) -> Result<Mesh, SolveError> {
    let mut mesh = Mesh::default();
    let mut block = Block::None;
    // Tokens of an element whose node list continues on the next line.
    let mut pending: Vec<String> = Vec::new();
    for (n, raw) in text.lines().enumerate() {
        let line_no = n + 1;
        let line = raw.trim();
        if line.is_empty() || line.starts_with("**") {
            continue;
        }
        if let Some(keyword) = line.strip_prefix('*') {
            if !pending.is_empty() {
                return Err(bad(line_no, "an element's node list ends early"));
            }
            block = start_block(keyword, line_no)?;
            continue;
        }
        let tokens = line
            .split(',')
            .map(str::trim)
            .filter(|t| !t.is_empty())
            .map(String::from);
        match &block {
            Block::None => {}
            Block::Nodes => {
                let t: Vec<String> = tokens.collect();
                let id = t.first().ok_or_else(|| bad(line_no, "empty node line"))?;
                let id = int(id, line_no)?;
                let mut p = [0.0; 3];
                for (k, slot) in p.iter_mut().enumerate() {
                    *slot = match t.get(k + 1) {
                        Some(v) => float(v, line_no)?,
                        None if k == 2 => 0.0,
                        None => return Err(bad(line_no, "a node needs coordinates")),
                    };
                }
                if mesh.node_index.insert(id, mesh.nodes.len()).is_some() {
                    return Err(bad(line_no, format!("node {id} is defined twice")));
                }
                mesh.nodes.push((id, p));
            }
            Block::Elements { kind, set } => {
                pending.extend(tokens);
                if pending.len() < kind.node_count() + 1 {
                    continue;
                }
                if pending.len() > kind.node_count() + 1 {
                    return Err(bad(line_no, "too many nodes for the element type"));
                }
                let ids = pending
                    .iter()
                    .map(|t| int(t, line_no))
                    .collect::<Result<Vec<u64>, _>>()?;
                pending.clear();
                let Some((&id, nodes)) = ids.split_first() else {
                    continue;
                };
                if mesh.element_index.insert(id, mesh.elements.len()).is_some() {
                    return Err(bad(line_no, format!("element {id} is defined twice")));
                }
                mesh.elements.push(Elem {
                    id,
                    kind: *kind,
                    nodes: nodes.to_vec(),
                });
                if let Some(set) = set {
                    mesh.sets.entry(set.clone()).or_default().push(id);
                }
            }
            Block::Set(name) => {
                let ids = tokens
                    .map(|t| int(&t, line_no))
                    .collect::<Result<Vec<u64>, _>>()?;
                mesh.sets.entry(name.clone()).or_default().extend(ids);
            }
        }
    }
    if !pending.is_empty() {
        return Err(SolveError::Format(
            "mesh file: the last element's node list ends early".into(),
        ));
    }
    for e in &mesh.elements {
        if let Some(missing) = e.nodes.iter().find(|n| !mesh.node_index.contains_key(n)) {
            return Err(SolveError::Format(format!(
                "mesh file: element {} uses node {missing}, which isn't defined",
                e.id
            )));
        }
    }
    Ok(mesh)
}

fn start_block(keyword: &str, line_no: usize) -> Result<Block, SolveError> {
    let mut parts = keyword.split(',').map(str::trim);
    let name = parts.next().unwrap_or_default().to_ascii_uppercase();
    let params: HashMap<String, String> = parts
        .filter_map(|p| {
            let (k, v) = p.split_once('=').unwrap_or((p, ""));
            (!k.is_empty()).then(|| (k.trim().to_ascii_uppercase(), v.trim().to_string()))
        })
        .collect();
    Ok(match name.as_str() {
        "NODE" => Block::Nodes,
        "ELEMENT" => {
            let ty = params
                .get("TYPE")
                .ok_or_else(|| bad(line_no, "*ELEMENT without TYPE"))?;
            let kind = ElemKind::from_type(ty).ok_or_else(|| {
                SolveError::Unsupported(format!("mesh element type {ty} (line {line_no})"))
            })?;
            Block::Elements {
                kind,
                set: params.get("ELSET").map(|s| s.to_ascii_uppercase()),
            }
        }
        "ELSET" => {
            if params.contains_key("GENERATE") {
                return Err(SolveError::Unsupported(format!(
                    "*ELSET with GENERATE in a mesh file (line {line_no})"
                )));
            }
            let set = params
                .get("ELSET")
                .ok_or_else(|| bad(line_no, "*ELSET without a name"))?;
            Block::Set(set.to_ascii_uppercase())
        }
        _ => Block::None,
    })
}

fn int(t: &str, line_no: usize) -> Result<u64, SolveError> {
    t.parse()
        .map_err(|_| bad(line_no, format!("`{t}` is not a whole number")))
}

fn float(t: &str, line_no: usize) -> Result<f64, SolveError> {
    t.parse::<f64>()
        .ok()
        .filter(|v| v.is_finite())
        .ok_or_else(|| bad(line_no, format!("`{t}` is not a number")))
}

fn bad(line_no: usize, reason: impl std::fmt::Display) -> SolveError {
    SolveError::Format(format!("mesh file line {line_no}: {reason}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One 10-node tetrahedron with a face and an edge, laid out as Gmsh writes it.
    pub(crate) const ONE_TET: &str = "*Heading
 one.inp
*NODE
1, 0, 0, 0
2, 1, 0, 0
3, 0, 1, 0
4, 0, 0, 1
5, 0.5, 0, 0
6, 0.5, 0.5, 0
7, 0, 0.5, 0
8, 0, 0, 0.5
9, 0.5, 0, 0.5
10, 0, 0.5, 0.5
******* E L E M E N T S *************
*ELEMENT, type=T3D3, ELSET=Line1
1, 1, 2, 5
*ELEMENT, type=CPS6, ELSET=Surface1
2, 1, 2, 3, 5, 6, 7
*ELEMENT, type=C3D10, ELSET=Volume1
3, 1, 2, 3, 4, 5, 6, 7, 8,
 9, 10
*ELSET,ELSET=C1
1,
*ELSET,ELSET=S1
2,
*ELSET,ELSET=PART1
3,
";

    #[test]
    fn reads_nodes_elements_and_sets() {
        let mesh = read_mesh(ONE_TET).unwrap();
        assert_eq!(mesh.nodes.len(), 10);
        assert_eq!(mesh.position(6), Some([0.5, 0.5, 0.0]));
        assert_eq!(mesh.elements.len(), 3);
        let tet = mesh.element(3).unwrap();
        assert_eq!(tet.kind, ElemKind::Tet10);
        assert_eq!(tet.nodes.len(), 10);
        assert_eq!(mesh.set_elements("part1").len(), 1);
        assert_eq!(mesh.set_elements("VOLUME1").len(), 1);
        assert_eq!(mesh.set_elements("S1")[0].kind, ElemKind::Tri6);
        assert_eq!(mesh.set_elements("C1")[0].kind, ElemKind::Line3);
        assert!(mesh.set_elements("nope").is_empty());
        assert_eq!(mesh.solid_nodes().len(), 10);
        mesh.check_node_order().unwrap();
    }

    #[test]
    fn a_wrong_node_order_is_caught() {
        // Swap the 1–4 and 2–4 mid-side nodes.
        let swapped = ONE_TET.replace(
            "3, 1, 2, 3, 4, 5, 6, 7, 8,\n 9, 10",
            "3, 1, 2, 3, 4, 5, 6, 7, 9,\n 8, 10",
        );
        let mesh = read_mesh(&swapped).unwrap();
        let err = mesh.check_node_order().unwrap_err().to_string();
        assert!(err.contains("unexpected node order"), "{err}");
    }

    #[test]
    fn broken_files_are_errors_not_panics() {
        for (text, expected) in [
            ("*NODE\n1, x, 0, 0\n", "not a number"),
            ("*NODE\n1, 0\n", "coordinates"),
            ("*NODE\n1, 0, 0, 0\n1, 0, 0, 0\n", "twice"),
            ("*ELEMENT, ELSET=A\n1, 2\n", "without TYPE"),
            ("*ELEMENT, type=C3D20\n", "not supported yet"),
            ("*ELEMENT, type=T3D2\n1, 1, 2\n", "isn't defined"),
            ("*ELEMENT, type=T3D2\n1, 1, 2, 3\n", "too many"),
            ("*ELEMENT, type=C3D4\n1, 1, 2\n", "ends early"),
            ("*ELEMENT, type=C3D4\n1, 1, 2\n*NODE\n", "ends early"),
            ("*ELSET, ELSET=A, GENERATE\n1, 5, 1\n", "not supported yet"),
            ("*ELSET\n1\n", "without a name"),
            ("*ELSET, ELSET=A\n1, b\n", "whole number"),
        ] {
            let err = read_mesh(text).unwrap_err().to_string();
            assert!(
                err.contains(expected),
                "`{err}` should mention `{expected}`"
            );
        }
    }

    #[test]
    fn two_dimensional_nodes_default_to_z_zero() {
        let mesh = read_mesh("*NODE\n7, 1.5, 2\n*FOO\nignored, line\n").unwrap();
        assert_eq!(mesh.position(7), Some([1.5, 2.0, 0.0]));
    }
}
