//! Writes the Gmsh `.geo` script that builds the geometry and meshes it.
//!
//! Written from the Gmsh reference manual only (see `docs/formats/gmsh-calculix.md`): the
//! OpenCASCADE factory, `ShapeFromFile`, `Box`/`Cylinder`, `BooleanUnion`/`BooleanDifference`/
//! `BooleanFragments` (with `Geometry.OCCBooleanPreserveNumbering`, so a part's volume keeps its
//! tag through the fragments), `Physical` groups, the `Constant` and `Min` size fields and the
//! `Mesh.*` options.
//!
//! The script makes one physical volume per part (`PART<n>`), one physical surface per model
//! face (`S<tag>`) and, when an edge is selected, one physical curve per model edge (`C<tag>`).
//! Faces and edges are chosen afterwards, on the mesh, so every one is kept.

use crate::SolveError;
use hotspot_study::{Imprint, Shape, Study, Target};
use std::fmt::Write as _;

/// The physical group name of part `index` (zero-based).
pub fn part_group(index: usize) -> String {
    format!("PART{}", index + 1)
}

/// Writes `list`'s shapes, naming the k-th `<prefix><k>()`; returns those names.
fn write_shapes(
    w: &mut String,
    prefix: &str,
    list: &[Shape],
    part_name: &str,
) -> Result<Vec<String>, SolveError> {
    let mut shapes = Vec::new();
    for (k, shape) in list.iter().enumerate() {
        let s = format!("{prefix}{k}");
        match shape {
            Shape::Step { path } => {
                let text = path.to_string_lossy();
                if text.contains('"') {
                    return Err(SolveError::Study(format!(
                        "part `{}`: a STEP path can't contain a double quote",
                        part_name
                    )));
                }
                line(w, format!("{s}() = ShapeFromFile(\"{text}\");"));
                line(w, format!("If (#{s}() == 0)"));
                line(
                    w,
                    format!(
                        "  Error(\"Hotspot: {} holds no solids\");",
                        text.replace('%', "%%")
                    ),
                );
                line(w, "EndIf");
            }
            Shape::Box { corner, size } => {
                line(w, "t = newv;");
                line(w, format!("Box(t) = {{{}, {}}};", nums(corner), nums(size)));
                line(w, format!("{s}() = {{t}};"));
            }
            Shape::Cylinder { base, axis, radius } => {
                line(w, "t = newv;");
                line(
                    w,
                    format!(
                        "Cylinder(t) = {{{}, {}, {}}};",
                        nums(base),
                        nums(axis),
                        num(*radius)
                    ),
                );
                line(w, format!("{s}() = {{t}};"));
            }
            Shape::Tube {
                base,
                axis,
                outer_radius,
                inner_radius,
            } => {
                line(w, "t = newv;");
                line(
                    w,
                    format!(
                        "Cylinder(t) = {{{}, {}, {}}};",
                        nums(base),
                        nums(axis),
                        num(*outer_radius)
                    ),
                );
                line(w, "u = newv;");
                line(
                    w,
                    format!(
                        "Cylinder(u) = {{{}, {}, {}}};",
                        nums(base),
                        nums(axis),
                        num(*inner_radius)
                    ),
                );
                line(
                    w,
                    format!(
                        "{s}() = BooleanDifference{{ Volume{{t}}; Delete; }}{{ Volume{{u}}; Delete; }};"
                    ),
                );
            }
        }
        shapes.push(s);
    }
    Ok(shapes)
}

/// Whether any support selects edges (so the mesh must keep its edges).
pub fn needs_edges(study: &Study) -> bool {
    study
        .supports
        .iter()
        .any(|s| matches!(s.target, Target::Edges(_)))
}

/// The `.geo` script for `study`. STEP paths must already be absolute (or relative to the
/// folder Gmsh runs in).
pub fn write_geo(study: &Study, threads: usize) -> Result<String, SolveError> {
    let mut g = String::new();
    let w = &mut g;
    line(
        w,
        format!(
            "// Hotspot study `{}`: geometry and mesh for Gmsh.",
            study.name
        ),
    );
    line(w, "SetFactory(\"OpenCASCADE\");");
    line(w, "Geometry.OCCBooleanPreserveNumbering = 1;");
    line(w, format!("General.NumThreads = {};", threads.max(1)));

    for (i, part) in study.parts.iter().enumerate() {
        let p = format!("p{i}");
        line(w, "");
        line(w, format!("// Part {}: {}", i + 1, part.name));
        let shapes = write_shapes(w, &format!("{p}s"), &part.geometry, &part.name)?;
        match shapes.split_first() {
            Some((first, [])) => line(w, format!("{p}() = {{{first}()}};")),
            Some((first, rest)) => {
                let rest: Vec<String> = rest.iter().map(|s| format!("{s}()")).collect();
                line(
                    w,
                    format!(
                        "{p}() = BooleanUnion{{ Volume{{{first}()}}; Delete; }}{{ Volume{{{}}}; Delete; }};",
                        rest.join(", ")
                    ),
                );
            }
            None => {
                return Err(SolveError::Study(format!(
                    "part `{}` has no geometry",
                    part.name
                )));
            }
        }
        if !part.cut.is_empty() {
            let cuts = write_shapes(w, &format!("{p}c"), &part.cut, &part.name)?;
            let cuts: Vec<String> = cuts.iter().map(|c| format!("{c}()")).collect();
            line(
                w,
                format!(
                    "{p}() = BooleanDifference{{ Volume{{{p}()}}; Delete; }}{{ Volume{{{}}}; Delete; }};",
                    cuts.join(", ")
                ),
            );
            line(w, format!("If (#{p}() == 0)"));
            line(
                w,
                format!(
                    "  Error(\"Hotspot: part `{}` is cut away entirely\");",
                    part.name
                ),
            );
            line(w, "EndIf");
        }
    }

    if !study.imprints.is_empty() {
        line(w, "");
        line(w, "// Imprints: patches stamped onto part faces.");
        line(w, "im() = {};");
    }
    for imprint in &study.imprints {
        let Imprint::Rectangle { name, .. } = imprint;
        line(w, format!("// {name}"));
        line(w, "a = newp;");
        for (k, c) in imprint.corners().iter().enumerate() {
            line(w, format!("Point(a + {k}) = {{{}}};", nums(c)));
        }
        line(w, "b = newl;");
        for k in 0..4 {
            line(
                w,
                format!("Line(b + {k}) = {{a + {k}, a + {}}};", (k + 1) % 4),
            );
        }
        line(w, "c = newll;");
        line(w, "Curve Loop(c) = {b, b + 1, b + 2, b + 3};");
        line(w, "d = news;");
        line(w, "Plane Surface(d) = {c};");
        line(w, "im() += {d};");
    }

    let parts: Vec<String> = (0..study.parts.len()).map(|i| format!("p{i}()")).collect();
    line(w, "");
    line(
        w,
        "// Bonded parts share faces: fragment everything together.",
    );
    line(w, "n = 0;");
    for p in &parts {
        line(w, format!("n += #{p};"));
    }
    let tools_volumes = parts.get(1..).unwrap_or_default().join(", ");
    let mut tool = String::new();
    if !tools_volumes.is_empty() {
        let _ = write!(tool, " Volume{{{tools_volumes}}};");
    }
    if !study.imprints.is_empty() {
        tool.push_str(" Surface{im()};");
    }
    if !tool.is_empty() {
        line(
            w,
            format!(
                "BooleanFragments{{ Volume{{{}}}; Delete; }}{{{tool} Delete; }}",
                parts.first().map(String::as_str).unwrap_or("p0()")
            ),
        );
    }
    line(w, "all() = Volume{:};");
    line(w, "If (#all() != n)");
    line(
        w,
        "  Error(\"Hotspot: the parts overlap (%g volumes after fragmenting, %g expected); bonded parts may touch but not overlap\", #all(), n);",
    );
    line(w, "EndIf");

    line(w, "");
    line(
        w,
        "// Physical groups: a volume per part, every face and edge for selection.",
    );
    for (i, p) in parts.iter().enumerate() {
        line(
            w,
            format!("Physical Volume(\"{}\") = {{{p}}};", part_group(i)),
        );
    }
    line(w, "fs() = Surface{:};");
    line(w, "For i In {0:#fs()-1}");
    line(w, "  Physical Surface(Sprintf(\"S%g\", fs(i))) = {fs(i)};");
    line(w, "EndFor");
    if needs_edges(study) {
        line(w, "es() = Curve{:};");
        line(w, "For i In {0:#es()-1}");
        line(w, "  Physical Curve(Sprintf(\"C%g\", es(i))) = {es(i)};");
        line(w, "EndFor");
    }

    let m = &study.mesh;
    line(w, "");
    line(w, "// Mesh controls.");
    line(w, format!("Mesh.MeshSizeMax = {};", num(m.max_size)));
    line(w, format!("Mesh.MeshSizeMin = {};", num(m.min_size)));
    line(w, format!("Mesh.ElementOrder = {};", m.order));
    if let Some(n) = m.curvature_elements {
        line(w, format!("Mesh.MeshSizeFromCurvature = {n};"));
    }
    let mut fields = Vec::new();
    for (i, part) in study.parts.iter().enumerate() {
        if let Some(size) = part.mesh_size {
            let f = fields.len() + 1;
            line(w, format!("Field[{f}] = Constant;"));
            line(w, format!("Field[{f}].VolumesList = {{p{i}()}};"));
            line(w, format!("Field[{f}].VIn = {};", num(size)));
            line(w, format!("Field[{f}].VOut = {};", num(m.max_size)));
            fields.push(f);
        }
    }
    if !fields.is_empty() {
        let f = fields.len() + 1;
        let list: Vec<String> = fields.iter().map(ToString::to_string).collect();
        line(w, format!("Field[{f}] = Min;"));
        line(
            w,
            format!("Field[{f}].FieldsList = {{{}}};", list.join(", ")),
        );
        line(w, format!("Background Field = {f};"));
    }
    Ok(g)
}

fn line(w: &mut String, text: impl AsRef<str>) {
    w.push_str(text.as_ref());
    w.push('\n');
}

/// A number as Gmsh reads it (Rust's shortest round-trip form; never an exponent).
fn num(v: f64) -> String {
    format!("{v}")
}

fn nums(v: &[f64]) -> String {
    v.iter().map(|x| num(*x)).collect::<Vec<_>>().join(", ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::calculix::tests::example;

    #[test]
    fn the_cat_pole_script_builds_every_part_and_group() {
        let geo = write_geo(&example(), 4).unwrap();
        assert!(geo.starts_with("// Hotspot study `v8r90_carpet0.5_front`"));
        assert!(geo.contains("SetFactory(\"OpenCASCADE\");"));
        assert!(geo.contains("General.NumThreads = 4;"));
        // Board: two boxes unioned.
        assert!(geo.contains("Box(t) = {-180, -65, 600, 120, 215, 10};"));
        assert!(geo.contains(
            "p0() = BooleanUnion{ Volume{p0s0()}; Delete; }{ Volume{p0s1()}; Delete; };"
        ));
        // Collar from STEP, carpet a tube.
        assert!(geo.contains("p1s0() = ShapeFromFile(\""));
        assert!(geo.contains("Cylinder(t) = {0, 0, 510, 0, 0, 90, 55};"));
        assert!(geo.contains("Cylinder(u) = {0, 0, 510, 0, 0, 90, 50};"));
        assert!(geo.contains("p2() = {p2s0()};"));
        // Imprints and fragments.
        assert!(geo.contains("Point(a + 0) = {-170, -65, 610};"));
        assert!(geo.contains("Point(a + 0) = {-156, 165, 684};"));
        assert!(geo.contains(
            "BooleanFragments{ Volume{p0()}; Delete; }{ Volume{p1(), p2()}; Surface{im()}; Delete; }"
        ));
        assert!(geo.contains("Physical Volume(\"PART3\") = {p2()};"));
        assert!(geo.contains("Physical Surface(Sprintf(\"S%g\", fs(i))) = {fs(i)};"));
        assert!(geo.contains("Physical Curve(Sprintf(\"C%g\", es(i))) = {es(i)};"));
        // Mesh controls, with the finer carpet.
        assert!(geo.contains("Mesh.MeshSizeMax = 6;"));
        assert!(geo.contains("Mesh.ElementOrder = 2;"));
        assert!(geo.contains("Field[1].VolumesList = {p2()};"));
        assert!(geo.contains("Field[1].VIn = 2.5;"));
        assert!(geo.contains("Background Field = 2;"));
        assert!(!geo.contains("MeshSizeFromCurvature"));
    }

    #[test]
    fn cuts_are_taken_from_the_parts_union() {
        let mut study = example();
        study.parts[2].cut = vec![
            Shape::Box {
                corner: [-175.5, -65.0, 600.0],
                size: [120.0, 215.0, 10.0],
            },
            Shape::Cylinder {
                base: [0.0, 0.0, 590.0],
                axis: [0.0, 0.0, 5.0],
                radius: 60.0,
            },
        ];
        let geo = write_geo(&study, 1).unwrap();
        assert!(geo.contains("p2c0() = {t};"));
        assert!(geo.contains("p2c1() = {t};"));
        assert!(geo.contains(
            "p2() = BooleanDifference{ Volume{p2()}; Delete; }{ Volume{p2c0(), p2c1()}; Delete; };"
        ));
        assert!(geo.contains("is cut away entirely"));
        // The difference comes after the part's own shapes and before the fragments.
        let (cut, frag) = (
            geo.find("BooleanDifference{ Volume{p2()}").unwrap(),
            geo.find("BooleanFragments").unwrap(),
        );
        assert!(geo.find("p2() = {p2s0()};").unwrap() < cut && cut < frag);
        // Parts without cuts don't get one.
        assert!(!geo.contains("Volume{p0()}; Delete; }{ Volume{p0c"));
    }

    #[test]
    fn a_lone_part_needs_no_fragments_or_edges() {
        let mut study = example();
        study.parts.truncate(1);
        study.imprints.clear();
        study.supports.truncate(1);
        study.supports[0].target = Target::Faces(vec![hotspot_study::FaceSelector::Plane {
            axis: hotspot_study::Axis::Z,
            at: 570.0,
            area: None,
            area_tolerance: None,
            within: None,
        }]);
        study.mesh.curvature_elements = Some(12);
        let geo = write_geo(&study, 0).unwrap();
        assert!(!geo.contains("BooleanFragments"));
        assert!(!geo.contains("Physical Curve"));
        assert!(!geo.contains("Field["));
        assert!(geo.contains("General.NumThreads = 1;"));
        assert!(geo.contains("Mesh.MeshSizeFromCurvature = 12;"));
    }

    #[test]
    fn quotes_in_step_paths_are_refused() {
        let mut study = example();
        study.parts[1].geometry[0] = Shape::Step {
            path: "/a\"b.step".into(),
        };
        assert!(write_geo(&study, 1).is_err());
    }
}
