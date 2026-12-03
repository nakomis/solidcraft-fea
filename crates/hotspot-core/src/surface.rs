//! The outer surface of a set of elements, as triangles over the model's nodes.
//!
//! A face that belongs to exactly one of the chosen elements is on their surface, so choosing
//! one part gives that part's whole skin, including where it is bonded to another part. Each
//! 10-node tetrahedron face (6 nodes) is split into 4 triangles so curved results show.

use crate::model::{ElementKind, ResultModel};
use std::collections::HashMap;

/// Triangles over model node indices, wound counter-clockwise seen from outside.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Surface {
    pub triangles: Vec<[usize; 3]>,
}

impl Surface {
    /// The model nodes the surface uses, in first-use order.
    pub fn nodes(&self) -> Vec<usize> {
        let mut seen = HashMap::new();
        let mut order = Vec::new();
        for &n in self.triangles.iter().flatten() {
            seen.entry(n).or_insert_with(|| {
                order.push(n);
            });
        }
        order
    }
}

/// Corner triples of a tetrahedron's faces, each with the corner it doesn't use.
const TET_FACES: [([usize; 3], usize); 4] = [
    ([0, 1, 2], 3),
    ([0, 1, 3], 2),
    ([1, 2, 3], 0),
    ([0, 2, 3], 1),
];

/// The canonical `Tet10` mid-side node for the edge between two corners.
fn mid_side(a: usize, b: usize) -> Option<usize> {
    match (a.min(b), a.max(b)) {
        (0, 1) => Some(4),
        (1, 2) => Some(5),
        (0, 2) => Some(6),
        (0, 3) => Some(7),
        (1, 3) => Some(8),
        (2, 3) => Some(9),
        _ => None,
    }
}

/// The skin of the elements whose part is in `parts` (all elements when `parts` is empty).
pub fn outer_surface(model: &ResultModel, parts: &[usize]) -> Surface {
    // Face key (sorted corner nodes) → how many chosen elements use it, and the first user.
    let mut faces: HashMap<[usize; 3], (u32, usize, usize)> = HashMap::new();
    for (e, element) in model.elements.iter().enumerate() {
        if !parts.is_empty() && !parts.contains(&element.part) {
            continue;
        }
        for (f, (corners, _)) in TET_FACES.iter().enumerate() {
            let Some(mut key) = corners
                .iter()
                .map(|&c| element.nodes.get(c).copied())
                .collect::<Option<Vec<_>>>()
            else {
                continue;
            };
            key.sort_unstable();
            let Ok(key) = <[usize; 3]>::try_from(key) else {
                continue;
            };
            faces
                .entry(key)
                .and_modify(|v| v.0 += 1)
                .or_insert((1, e, f));
        }
    }

    let mut skin: Vec<(usize, usize)> = faces
        .into_values()
        .filter(|&(n, _, _)| n == 1)
        .map(|(_, e, f)| (e, f))
        .collect();
    skin.sort_unstable(); // deterministic output
    let mut surface = Surface::default();
    for (e, f) in skin {
        if let Some(tris) = face_triangles(model, e, f) {
            surface.triangles.extend(tris);
        }
    }
    surface
}

/// The triangles of face `f` of element `e`, wound so their normal points away from the element.
fn face_triangles(model: &ResultModel, e: usize, f: usize) -> Option<Vec<[usize; 3]>> {
    let element = model.elements.get(e)?;
    let ([mut a, mut b, c], opposite) = *TET_FACES.get(f)?;
    let node = |local: usize| element.nodes.get(local).copied();
    let pos = |local: usize| node(local).and_then(|n| model.positions.get(n)).copied();
    let (pa, pb, pc, pd) = (pos(a)?, pos(b)?, pos(c)?, pos(opposite)?);
    let normal = cross(sub(pb, pa), sub(pc, pa));
    if dot(normal, sub(pd, pa)) > 0.0 {
        std::mem::swap(&mut a, &mut b);
    }
    match element.kind {
        ElementKind::Tet4 => Some(vec![[node(a)?, node(b)?, node(c)?]]),
        ElementKind::Tet10 => {
            let (ab, bc, ca) = (
                node(mid_side(a, b)?)?,
                node(mid_side(b, c)?)?,
                node(mid_side(c, a)?)?,
            );
            let (a, b, c) = (node(a)?, node(b)?, node(c)?);
            Some(vec![[a, ab, ca], [ab, b, bc], [ca, bc, c], [ab, bc, ca]])
        }
    }
}

fn sub(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::model::{Element, Part};

    /// A unit cube of 5 Tet10s (one central, four corner tets), mid-side nodes added per edge.
    pub(crate) fn cube_of_tet10s(side: f64) -> ResultModel {
        let mut m = ResultModel::default();
        let corners = [
            [0.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [1.0, 1.0, 0.0],
            [0.0, 1.0, 0.0],
            [0.0, 0.0, 1.0],
            [1.0, 0.0, 1.0],
            [1.0, 1.0, 1.0],
            [0.0, 1.0, 1.0],
        ];
        for c in corners {
            m.positions.push(c.map(|v: f64| v * side));
        }
        let tets = [
            [0, 1, 3, 4],
            [1, 2, 3, 6],
            [1, 4, 5, 6],
            [3, 4, 6, 7],
            [1, 3, 4, 6],
        ];
        let mut mids: HashMap<(usize, usize), usize> = HashMap::new();
        m.parts.push(Part {
            name: "cube".into(),
        });
        for (id, t) in tets.iter().enumerate() {
            let mut nodes = t.to_vec();
            for (a, b) in [(0, 1), (1, 2), (2, 0), (0, 3), (1, 3), (2, 3)] {
                let key = (t[a].min(t[b]), t[a].max(t[b]));
                let n = *mids.entry(key).or_insert_with(|| {
                    let (p, q) = (m.positions[key.0], m.positions[key.1]);
                    m.positions.push([
                        (p[0] + q[0]) / 2.0,
                        (p[1] + q[1]) / 2.0,
                        (p[2] + q[2]) / 2.0,
                    ]);
                    m.positions.len() - 1
                });
                nodes.push(n);
            }
            m.elements.push(Element {
                id: id as u64 + 1,
                kind: ElementKind::Tet10,
                nodes,
                part: 0,
            });
        }
        m.node_ids = (1..=m.positions.len() as u64).collect();
        m
    }

    fn signed_volume(m: &ResultModel, s: &Surface) -> f64 {
        s.triangles
            .iter()
            .map(|t| {
                dot(
                    m.positions[t[0]],
                    cross(m.positions[t[1]], m.positions[t[2]]),
                ) / 6.0
            })
            .sum()
    }

    #[test]
    fn cube_skin_is_closed_and_outward() {
        let m = cube_of_tet10s(2.0);
        let s = outer_surface(&m, &[]);
        // 6 cube sides x 2 tet faces x 4 triangles; the central tet's faces are all inside.
        assert_eq!(s.triangles.len(), 48);
        // Outward winding encloses the cube's volume positively.
        assert!(
            (signed_volume(&m, &s) - 8.0).abs() < 1e-9,
            "{}",
            signed_volume(&m, &s)
        );
        // Closed: every edge is shared by exactly two triangles, in opposite directions.
        let mut edges: HashMap<(usize, usize), i32> = HashMap::new();
        for t in &s.triangles {
            for (a, b) in [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])] {
                *edges.entry((a, b)).or_default() += 1;
                assert!(
                    !edges.contains_key(&(a, b)) || edges[&(a, b)] == 1,
                    "edge used twice in one direction"
                );
            }
        }
        assert!(edges.keys().all(|&(a, b)| edges.contains_key(&(b, a))));
        // 8 corners + 12 cube-edge mids + 6 face-diagonal mids on the skin.
        assert_eq!(s.nodes().len(), 26);
    }

    #[test]
    fn choosing_one_part_gives_its_own_skin() {
        let mut m = cube_of_tet10s(1.0);
        m.parts.push(Part {
            name: "core".into(),
        });
        m.elements[4].part = 1; // the central tet becomes its own part
        let core = outer_surface(&m, &[1]);
        assert_eq!(core.triangles.len(), 16); // its 4 faces, now on a skin
        let shell = outer_surface(&m, &[0]);
        assert_eq!(shell.triangles.len(), 48 + 16);
    }
}
