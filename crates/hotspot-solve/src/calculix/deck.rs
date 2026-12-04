//! Chooses the faces and edges each support and load acts on, then writes the CalculiX input
//! deck.
//!
//! Written from the CalculiX ccx manual's input-deck chapter only (see
//! `docs/formats/gmsh-calculix.md`): `*NODE`, `*ELEMENT`, `*NSET`, `*MATERIAL`, `*ELASTIC`,
//! `*DENSITY`, `*SOLID SECTION`, `*STEP`, `*STATIC`, `*BOUNDARY`, `*CLOAD`, `*NODE FILE`,
//! `*EL FILE`, `*NODE PRINT` and `*END STEP`; for contact, `*SURFACE`, `*SURFACE INTERACTION`,
//! `*SURFACE BEHAVIOR`, `*FRICTION` and `*CONTACT PAIR`.

use super::contact::ContactPair;
use super::geo::part_group;
use super::mesh_inp::{Elem, ElemKind, Mesh, dist};
use crate::SolveError;
use hotspot_study::{EdgeSample, FaceSample, Load, Study, Target};
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::fmt::Write as _;

pub use crate::summary::Selection;

/// A model face or edge as the mesh has it: its tag, its elements and their nodes.
#[derive(Debug)]
struct Entity<'a> {
    tag: u64,
    elements: Vec<&'a Elem>,
    points: Vec<[f64; 3]>,
    nodes: BTreeSet<u64>,
    /// Area (faces) or length (edges).
    measure: f64,
}

/// Collects the model faces (`S<tag>` sets) or edges (`C<tag>` sets) whose nodes all belong to
/// solid elements (a stray imprint left floating off a face is ignored).
fn entities<'a>(mesh: &'a Mesh, prefix: char, solid: &HashSet<u64>) -> Vec<Entity<'a>> {
    let mut out = Vec::new();
    for (name, ids) in &mesh.sets {
        let Some(tag) = name
            .strip_prefix(prefix)
            .and_then(|t| t.parse::<u64>().ok())
        else {
            continue;
        };
        let elements: Vec<&Elem> = ids.iter().filter_map(|id| mesh.element(*id)).collect();
        let nodes: BTreeSet<u64> = elements
            .iter()
            .flat_map(|e| e.nodes.iter().copied())
            .collect();
        if nodes.is_empty() || !nodes.iter().all(|n| solid.contains(n)) {
            continue;
        }
        let points = nodes.iter().filter_map(|n| mesh.position(*n)).collect();
        let measure = elements
            .iter()
            .map(|e| match e.kind {
                ElemKind::Tri6 | ElemKind::Tri3 => triangle_area(mesh, e),
                ElemKind::Line3 | ElemKind::Line2 => span(mesh, e),
                _ => 0.0,
            })
            .sum();
        out.push(Entity {
            tag,
            elements,
            points,
            nodes,
            measure,
        });
    }
    out
}

/// The flat area of a triangle's corners.
pub fn triangle_area(mesh: &Mesh, e: &Elem) -> f64 {
    let p: Vec<[f64; 3]> = e
        .nodes
        .iter()
        .take(3)
        .filter_map(|n| mesh.position(*n))
        .collect();
    let [a, b, c] = p.as_slice() else {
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

/// The longest distance between two nodes of a line element: its length, whatever the node order.
fn span(mesh: &Mesh, e: &Elem) -> f64 {
    let p: Vec<[f64; 3]> = e.nodes.iter().filter_map(|n| mesh.position(*n)).collect();
    let mut best = 0.0_f64;
    for (i, a) in p.iter().enumerate() {
        for b in p.iter().skip(i + 1) {
            best = best.max(dist(*a, *b));
        }
    }
    best
}

/// Resolves every support and load of `study` on `mesh`. Each must choose something.
pub fn select(study: &Study, mesh: &Mesh) -> Result<Vec<Selection>, SolveError> {
    let solid = mesh.solid_nodes();
    let faces = entities(mesh, 'S', &solid);
    let edges = entities(mesh, 'C', &solid);
    let mut out = Vec::new();
    for support in &study.supports {
        let sel = match &support.target {
            Target::Faces(selectors) => pick_faces(study, &faces, selectors, &support.name)?,
            Target::Edges(selectors) => {
                let mut chosen = Vec::new();
                for e in &edges {
                    let sample = EdgeSample {
                        points: &e.points,
                        length: e.measure,
                    };
                    let mut hit = false;
                    for s in selectors {
                        hit |= study.edge_matches(s, &sample)?;
                    }
                    if hit {
                        chosen.push(e);
                    }
                }
                Selection {
                    name: support.name.clone(),
                    kind: "support",
                    faces: Vec::new(),
                    edges: chosen.iter().map(|e| e.tag).collect(),
                    area_mm2: None,
                    length_mm: Some(chosen.iter().map(|e| e.measure).sum()),
                    nodes: 0,
                    node_ids: chosen
                        .iter()
                        .flat_map(|e| e.nodes.iter().copied())
                        .collect(),
                    triangles: Vec::new(),
                }
            }
        };
        out.push(finish(sel, "support")?);
    }
    for load in &study.loads {
        let Load::Force { name, faces: f, .. } = load;
        let mut sel = pick_faces(study, &faces, f, name)?;
        sel.kind = "load";
        out.push(finish(sel, "load")?);
    }
    Ok(out)
}

fn pick_faces(
    study: &Study,
    faces: &[Entity],
    selectors: &[hotspot_study::FaceSelector],
    name: &str,
) -> Result<Selection, SolveError> {
    let mut chosen = Vec::new();
    for f in faces {
        let sample = FaceSample {
            points: &f.points,
            area: f.measure,
        };
        let mut hit = false;
        for s in selectors {
            hit |= study.face_matches(s, &sample)?;
        }
        if hit {
            chosen.push(f);
        }
    }
    Ok(Selection {
        name: name.to_string(),
        kind: "support",
        faces: chosen.iter().map(|f| f.tag).collect(),
        edges: Vec::new(),
        area_mm2: Some(chosen.iter().map(|f| f.measure).sum()),
        length_mm: None,
        nodes: 0,
        node_ids: chosen
            .iter()
            .flat_map(|f| f.nodes.iter().copied())
            .collect(),
        triangles: chosen
            .iter()
            .flat_map(|f| f.elements.iter().map(|e| e.id))
            .collect(),
    })
}

fn finish(mut sel: Selection, what: &str) -> Result<Selection, SolveError> {
    sel.nodes = sel.node_ids.len();
    if sel.node_ids.is_empty() {
        return Err(SolveError::Study(format!(
            "{what} `{}` selects nothing on the meshed model; check its selectors against the geometry",
            sel.name
        )));
    }
    Ok(sel)
}

/// Spreads `force` over the triangles evenly per unit area, as the nodal forces equivalent to a
/// uniform traction: on a 6-node triangle the corners get nothing and each mid-side node a third
/// of the triangle's share; on a 3-node triangle each corner gets a third.
pub fn nodal_forces(
    mesh: &Mesh,
    triangles: &[u64],
    force: [f64; 3],
) -> Result<BTreeMap<u64, [f64; 3]>, SolveError> {
    let tris: Vec<&Elem> = triangles.iter().filter_map(|t| mesh.element(*t)).collect();
    let areas: Vec<f64> = tris.iter().map(|t| triangle_area(mesh, t)).collect();
    let total: f64 = areas.iter().sum();
    if !(total > 0.0) {
        return Err(SolveError::Study(
            "a load's faces have no area on the mesh".into(),
        ));
    }
    let mut out: BTreeMap<u64, [f64; 3]> = BTreeMap::new();
    for (t, area) in tris.iter().zip(&areas) {
        let share = area / total / 3.0;
        let carriers: &[u64] = match t.kind {
            ElemKind::Tri6 => t.nodes.get(3..6).unwrap_or_default(),
            ElemKind::Tri3 => t.nodes.get(0..3).unwrap_or_default(),
            other => {
                return Err(SolveError::Unsupported(format!(
                    "a load on {other:?} elements"
                )));
            }
        };
        for n in carriers {
            let f = out.entry(*n).or_insert([0.0; 3]);
            for (fk, k) in f.iter_mut().zip(force) {
                *fk += k * share;
            }
        }
    }
    Ok(out)
}

/// The CalculiX name of a part's element set.
pub fn elset_name(part: &str) -> String {
    format!("E{}", part.to_ascii_uppercase())
}

/// The CalculiX name of a support's node set.
pub fn nset_name(support: &str) -> String {
    format!("N{}", support.to_ascii_uppercase())
}

/// The CalculiX names of a contact's slave surface, master surface and interaction.
pub fn contact_names(contact: &str) -> [String; 3] {
    let c = contact.to_ascii_uppercase();
    [
        format!("S{c}_SLAVE"),
        format!("S{c}_MASTER"),
        format!("I{c}"),
    ]
}

/// How a contact study's step is incremented: start at a tenth of the load, let ccx shorten
/// increments down to 1e-5 of it when contact changes sharply, and never take more than a
/// quarter at once (the ccx manual's `*STATIC` second line: initial, period, minimum, maximum).
const CONTACT_INCREMENTS: &str = "0.1, 1.0, 1e-5, 0.25";

/// The most increments a contact step may take (`*STEP, INC=`).
const CONTACT_MAX_INCREMENTS: u32 = 200;

/// Writes the CalculiX deck: the mesh's solids, materials, contact pairs, supports, loads and
/// output requests.
pub fn write_deck(
    study: &Study,
    mesh: &Mesh,
    selections: &[Selection],
    contacts: &[ContactPair],
) -> Result<String, SolveError> {
    let mut d = String::new();
    let w = &mut d;
    line(
        w,
        format!("** Hotspot study `{}`: CalculiX input.", study.name),
    );
    line(w, "*HEADING");
    line(w, format!("Hotspot study {}", study.name));

    let solid = mesh.solid_nodes();
    line(w, "*NODE, NSET=NALL");
    for (id, p) in &mesh.nodes {
        if solid.contains(id) {
            line(
                w,
                format!("{id}, {}, {}, {}", fixed(p[0]), fixed(p[1]), fixed(p[2])),
            );
        }
    }

    for (i, part) in study.parts.iter().enumerate() {
        let elements: Vec<&Elem> = mesh
            .set_elements(&part_group(i))
            .into_iter()
            .filter(|e| e.kind.is_solid())
            .collect();
        if elements.is_empty() {
            return Err(SolveError::Study(format!(
                "part `{}` has no elements after meshing",
                part.name
            )));
        }
        for kind in [ElemKind::Tet10, ElemKind::Tet4] {
            let of_kind: Vec<&&Elem> = elements.iter().filter(|e| e.kind == kind).collect();
            if of_kind.is_empty() {
                continue;
            }
            let ty = if kind == ElemKind::Tet10 {
                "C3D10"
            } else {
                "C3D4"
            };
            line(
                w,
                format!("*ELEMENT, TYPE={ty}, ELSET={}", elset_name(&part.name)),
            );
            for e in of_kind {
                let nodes: Vec<String> = e.nodes.iter().map(ToString::to_string).collect();
                line(w, format!("{}, {}", e.id, nodes.join(", ")));
            }
        }
    }

    for sel in selections.iter().filter(|s| s.kind == "support") {
        line(w, format!("*NSET, NSET={}", nset_name(&sel.name)));
        let ids: Vec<String> = sel.node_ids.iter().map(ToString::to_string).collect();
        for chunk in ids.chunks(10) {
            line(w, format!("{},", chunk.join(", ")));
        }
    }

    for part in &study.parts {
        let m = &part.material;
        let name = part.name.to_ascii_uppercase();
        line(w, format!("** {} is {}", part.name, m.name));
        line(w, format!("*MATERIAL, NAME={name}"));
        line(w, "*ELASTIC");
        line(w, format!("{}, {}", m.youngs_modulus, m.poisson_ratio));
        if m.density > 0.0 {
            // kg/m³ → tonne/mm³, the mass unit consistent with mm, N and s.
            line(w, "*DENSITY");
            line(w, field(m.density * 1e-12));
        }
        line(
            w,
            format!(
                "*SOLID SECTION, ELSET={}, MATERIAL={name}",
                elset_name(&part.name)
            ),
        );
    }

    for pair in contacts {
        write_contact(w, pair);
    }

    if contacts.is_empty() {
        line(w, "*STEP");
        line(w, "*STATIC");
    } else {
        // Contact makes the step nonlinear: solve it in increments.
        line(w, format!("*STEP, INC={CONTACT_MAX_INCREMENTS}"));
        line(w, "*STATIC");
        line(w, CONTACT_INCREMENTS);
    }
    for support in &study.supports {
        let axes = support.kind.per_axis();
        line(w, format!("** support {}", support.name));
        line(w, "*BOUNDARY");
        for (k, value) in axes.iter().enumerate() {
            if let Some(v) = value {
                let dof = k + 1;
                line(
                    w,
                    format!("{}, {dof}, {dof}, {}", nset_name(&support.name), fixed(*v)),
                );
            }
        }
    }
    for load in &study.loads {
        let Load::Force { name, force, .. } = load;
        let sel = selections
            .iter()
            .find(|s| s.kind == "load" && &s.name == name)
            .ok_or_else(|| SolveError::Study(format!("load `{name}` wasn't selected")))?;
        line(w, format!("** load {name}: {force:?} N"));
        line(w, "*CLOAD");
        for (node, f) in nodal_forces(mesh, &sel.triangles, *force)? {
            for (k, v) in f.iter().enumerate() {
                if *v != 0.0 {
                    line(w, format!("{node}, {}, {}", k + 1, field(*v)));
                }
            }
        }
    }
    line(w, "*NODE FILE");
    line(w, "U");
    line(w, "*EL FILE");
    line(w, "S");
    for support in &study.supports {
        line(
            w,
            format!(
                "*NODE PRINT, NSET={}, TOTALS=ONLY",
                nset_name(&support.name)
            ),
        );
        line(w, "RF");
    }
    line(w, "*END STEP");
    Ok(d)
}

/// The tension a contact may still carry before it lets go, MPa: the ccx manual's σ∞ for
/// node-to-surface contact, "small, typically 0.25 % of the maximum stress expected". Contact
/// pressures in Hotspot's studies are small (tens of newtons over thousands of mm²: around
/// 0.01 MPa), so this is kept well below them.
const CONTACT_SIGMA_INF: &str = "1e-4";

/// One contact pair: the ccx manual's node-to-surface penalty contact (`*CONTACT PAIR, TYPE=NODE
/// TO SURFACE`), the slave side given as element faces as the manual advises for quadratic
/// elements. The pressure rises linearly with overlap at the pair's stiffness; friction, if any,
/// sticks with a slope a hundredth of that stiffness (the node-to-face contact page's advice).
///
/// The manual recommends face-to-face (`SURFACE TO SURFACE`) contact for 10-node tetrahedra,
/// but with ccx 2.23 on Gmsh's 10-node meshes it did not conserve force *(observed)*: on a pad
/// resting on a beam the supports reacted 4–5 times the load, frictionless, with friction and
/// tied alike, while node-to-surface contact and `*TIE` on the very same surfaces balanced the
/// load exactly. See `docs/formats/gmsh-calculix.md`.
fn write_contact(w: &mut String, pair: &ContactPair) {
    let c = &pair.contact;
    let [slave, master, interaction] = contact_names(&c.name);
    line(
        w,
        format!(
            "** contact {}: {} on {}, {:.1} mm², friction {}",
            c.name, c.parts[0], c.parts[1], pair.area_mm2, c.friction
        ),
    );
    for (name, faces) in [(&slave, &pair.slave), (&master, &pair.master)] {
        line(w, format!("*SURFACE, NAME={name}, TYPE=ELEMENT"));
        for (element, face) in faces {
            line(w, format!("{element}, S{face}"));
        }
    }
    line(w, format!("*SURFACE INTERACTION, NAME={interaction}"));
    line(w, "*SURFACE BEHAVIOR, PRESSURE-OVERCLOSURE=LINEAR");
    line(w, format!("{}, {CONTACT_SIGMA_INF}", field(pair.stiffness)));
    if c.friction > 0.0 {
        line(w, "*FRICTION");
        line(
            w,
            format!("{}, {}", field(c.friction), field(pair.stiffness / 100.0)),
        );
    }
    line(
        w,
        format!("*CONTACT PAIR, INTERACTION={interaction}, TYPE=NODE TO SURFACE"),
    );
    line(w, format!("{slave}, {master}"));
}

fn line(w: &mut String, text: impl AsRef<str>) {
    let _ = writeln!(w, "{}", text.as_ref());
}

/// A coordinate in fixed notation, nine decimals, unless that would not fit a field.
fn fixed(v: f64) -> String {
    let s = format!("{v:.9}");
    if s.len() < FIELD { s } else { field(v) }
}

/// The widest number CalculiX reads in a data field *(observed: a 21-character number in a
/// `*CLOAD` line is refused, a 15-character one read)*.
const FIELD: usize = 20;

/// A number in exponent notation with ten significant digits: at most 17 characters.
pub(crate) fn field(v: f64) -> String {
    format!("{v:.9e}")
}

/// The volume of each part's solids, mm³ (corner tetrahedra; curved sides slightly ignored).
pub fn part_volumes(study: &Study, mesh: &Mesh) -> Vec<f64> {
    (0..study.parts.len())
        .map(|i| {
            mesh.set_elements(&part_group(i))
                .iter()
                .filter(|e| e.kind.is_solid())
                .map(|e| tet_volume(mesh, e))
                .sum()
        })
        .collect()
}

fn tet_volume(mesh: &Mesh, e: &Elem) -> f64 {
    let p: Vec<[f64; 3]> = e
        .nodes
        .iter()
        .take(4)
        .filter_map(|n| mesh.position(*n))
        .collect();
    let [a, b, c, d] = p.as_slice() else {
        return 0.0;
    };
    let u = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
    let v = [c[0] - a[0], c[1] - a[1], c[2] - a[2]];
    let w = [d[0] - a[0], d[1] - a[1], d[2] - a[2]];
    let det = u[0] * (v[1] * w[2] - v[2] * w[1]) - u[1] * (v[0] * w[2] - v[2] * w[0])
        + u[2] * (v[0] * w[1] - v[1] * w[0]);
    det.abs() / 6.0
}
