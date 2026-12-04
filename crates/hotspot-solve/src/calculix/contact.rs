//! Contact between parts: unglues two parts where they touch and finds the faces that press.
//!
//! Gmsh meshes every part together, so parts that touch share nodes across their touching faces
//! (they are bonded). For each [`Contact`] of the study, [`split`] gives the second part its own
//! copies of the nodes the two parts share; the parts then sit face to face on matching meshes
//! but are no longer joined. The element faces that touch become the two surfaces of a CalculiX
//! node-to-surface contact pair (see `deck.rs` and `docs/formats/gmsh-calculix.md`).
//!
//! A node the pair shares with a third part stays with the first part of the pair, so a third
//! part bonded to the second one at exactly that node comes away from it there. Supports and
//! loads are chosen before the split, so one that lands on the touching faces of the second part
//! acts on the first part's side of them.

use super::geo::part_group;
use super::mesh_inp::{Elem, Mesh};
use crate::SolveError;
use hotspot_study::{Contact, Study};
use std::collections::{BTreeMap, HashMap, HashSet};

/// The corners of each face of a tetrahedron, by CalculiX face number (the ccx manual's
/// `*SURFACE` page: face 1 is 1-2-3, face 2 is 1-4-2, face 3 is 2-4-3, face 4 is 3-4-1), as
/// zero-based positions in the element's node list.
pub const TET_FACES: [(u8, [usize; 3]); 4] = [
    (1, [0, 1, 2]),
    (2, [0, 3, 1]),
    (3, [1, 3, 2]),
    (4, [2, 3, 0]),
];

/// An element face: (element, CalculiX face number).
pub type ElementFace = (u64, u8);

/// The slave and master faces that touch over one triangle.
type FacePair = (ElementFace, ElementFace);

/// One contact pair as split on the mesh.
#[derive(Debug, Clone, PartialEq)]
pub struct ContactPair {
    /// The study's contact.
    pub contact: Contact,
    /// The dependent (slave) side: element faces of the first part, as (element, face number).
    pub slave: Vec<ElementFace>,
    /// The independent (master) side: the matching faces of the second part.
    pub master: Vec<ElementFace>,
    /// The area the parts touch over, mm² (flat corner triangles).
    pub area_mm2: f64,
    /// How many nodes the second part was given its own copy of.
    pub split_nodes: usize,
    /// The contact stiffness to use, N/mm³.
    pub stiffness: f64,
}

/// Splits every contact of `study` on `mesh` (see the module notes). Each pair must touch over
/// at least one whole element face.
pub fn split(study: &Study, mesh: &mut Mesh) -> Result<Vec<ContactPair>, SolveError> {
    let mut out = Vec::new();
    for contact in &study.contacts {
        out.push(split_one(study, mesh, contact)?);
    }
    Ok(out)
}

fn part_index(study: &Study, name: &str) -> Result<usize, SolveError> {
    study
        .parts
        .iter()
        .position(|p| p.name.eq_ignore_ascii_case(name))
        .ok_or_else(|| SolveError::Study(format!("no part `{name}`")))
}

fn solids(mesh: &Mesh, part: usize) -> Vec<u64> {
    mesh.set_elements(&part_group(part))
        .into_iter()
        .filter(|e| e.kind.is_solid())
        .map(|e| e.id)
        .collect()
}

/// The faces of `elements`, keyed by their sorted corner nodes.
fn faces(mesh: &Mesh, elements: &[u64]) -> HashMap<[u64; 3], ElementFace> {
    let mut out = HashMap::new();
    for e in elements.iter().filter_map(|id| mesh.element(*id)) {
        for (number, corners) in TET_FACES {
            if let Some(key) = face_key(e, corners) {
                out.insert(key, (e.id, number));
            }
        }
    }
    out
}

fn face_key(e: &Elem, corners: [usize; 3]) -> Option<[u64; 3]> {
    let mut key = [0; 3];
    for (k, c) in key.iter_mut().zip(corners) {
        *k = *e.nodes.get(c)?;
    }
    key.sort_unstable();
    Some(key)
}

fn split_one(study: &Study, mesh: &mut Mesh, contact: &Contact) -> Result<ContactPair, SolveError> {
    let [a_name, b_name] = &contact.parts;
    let (a, b) = (part_index(study, a_name)?, part_index(study, b_name)?);
    let (a_elems, b_elems) = (solids(mesh, a), solids(mesh, b));
    let used = |ids: &[u64]| -> HashSet<u64> {
        ids.iter()
            .filter_map(|id| mesh.element(*id))
            .flat_map(|e| e.nodes.iter().copied())
            .collect()
    };
    let (a_nodes, b_nodes) = (used(&a_elems), used(&b_elems));
    let shared: HashSet<u64> = a_nodes.intersection(&b_nodes).copied().collect();
    if shared.is_empty() {
        return Err(SolveError::Study(format!(
            "contact `{}`: parts `{a_name}` and `{b_name}` don't touch on the meshed model",
            contact.name
        )));
    }

    // Faces both parts have: the touching faces, one element face on each side.
    let a_faces = faces(mesh, &a_elems);
    let b_faces = faces(mesh, &b_elems);
    let mut touching: BTreeMap<[u64; 3], FacePair> = BTreeMap::new();
    for (key, a_face) in &a_faces {
        if let Some(b_face) = b_faces.get(key) {
            touching.insert(*key, (*a_face, *b_face));
        }
    }
    if touching.is_empty() {
        return Err(SolveError::Unsupported(format!(
            "contact `{}`: parts `{a_name}` and `{b_name}` touch only along edges or at points",
            contact.name
        )));
    }
    let area_mm2 = touching.keys().map(|k| corner_area(mesh, k)).sum::<f64>();

    // Give the second part its own copy of every shared node.
    let mut next = mesh.nodes.iter().map(|(id, _)| *id).max().unwrap_or(0) + 1;
    let mut copies: HashMap<u64, u64> = HashMap::new();
    let mut ordered: Vec<u64> = shared.into_iter().collect();
    ordered.sort_unstable();
    for old in ordered {
        let position = mesh
            .position(old)
            .ok_or_else(|| SolveError::Format(format!("mesh node {old} has no position")))?;
        while !mesh.add_node(next, position) {
            next += 1;
        }
        copies.insert(old, next);
        next += 1;
    }
    let b_set: HashSet<u64> = b_elems.into_iter().collect();
    for e in mesh.elements.iter_mut().filter(|e| b_set.contains(&e.id)) {
        for n in &mut e.nodes {
            if let Some(copy) = copies.get(n) {
                *n = *copy;
            }
        }
    }

    Ok(ContactPair {
        contact: contact.clone(),
        slave: touching.values().map(|(s, _)| *s).collect(),
        master: touching.values().map(|(_, m)| *m).collect(),
        area_mm2,
        split_nodes: copies.len(),
        stiffness: contact
            .stiffness
            .unwrap_or_else(|| default_stiffness(study, [a, b])),
    })
}

/// The default contact stiffness, N/mm³: 10 × E / h for the softer part of the pair, h being
/// its element size (its own `mesh_size`, else the study's largest). That is as stiff as a
/// tenth of an element of the softer material, so contact adds little give of its own, yet
/// stays far below the manual's 5–50 × E, which with ccx 2.23 made a shelf resting on a
/// collar chatter between touching and not, increment after increment, and never finish
/// *(observed: 20 000 N/mm³ stalled; 200 converged without a cutback)*.
pub fn default_stiffness(study: &Study, pair: [usize; 2]) -> f64 {
    pair.iter()
        .filter_map(|i| study.parts.get(*i))
        .map(|p| {
            let h = p
                .mesh_size
                .unwrap_or(study.mesh.max_size)
                .max(f64::MIN_POSITIVE);
            10.0 * p.material.youngs_modulus / h
        })
        .fold(f64::INFINITY, f64::min)
}

fn corner_area(mesh: &Mesh, key: &[u64; 3]) -> f64 {
    let [Some(a), Some(b), Some(c)] = key.map(|n| mesh.position(n)) else {
        return 0.0;
    };
    let u = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
    let v = [c[0] - a[0], c[1] - a[1], c[2] - a[2]];
    let n = [
        u[1] * v[2] - u[2] * v[1],
        u[2] * v[0] - u[0] * v[2],
        u[0] * v[1] - u[1] * v[0],
    ];
    0.5 * (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt()
}
