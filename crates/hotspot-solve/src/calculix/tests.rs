//! The CalculiX engine run against a fake [`ToolRunner`] that writes the files Gmsh and ccx
//! wrote for `tests/fixtures/tiny.study.json` (real outputs of those programs).

use super::*;
use crate::{ToolOutcome, summary::Selection};
use hotspot_study::{FaceSelector, Load, Target};
use std::cell::RefCell;
use std::path::PathBuf;

pub(crate) fn example() -> Study {
    Study::from_json(include_str!(
        "../../../../examples/cat-pole/v8r90_carpet0.5_front.study.json"
    ))
    .unwrap()
}

const TINY: &str = include_str!("../../tests/fixtures/tiny.study.json");
const MESH: &str = include_str!("../../tests/fixtures/mesh.inp");
const FRD: &str = include_str!("../../tests/fixtures/analysis.frd");
const DAT: &str = include_str!("../../tests/fixtures/analysis.dat");

fn tiny() -> Study {
    Study::from_json(TINY).unwrap()
}

/// Stands in for Gmsh and ccx: writes their fixture outputs and records each call.
#[derive(Default)]
struct Fake {
    calls: RefCell<Vec<ToolCall>>,
    /// Make this program fail.
    fail: Option<&'static str>,
    /// Lines ccx "prints".
    ccx_lines: Vec<&'static str>,
}

impl ToolRunner for Fake {
    fn run(
        &self,
        call: &ToolCall,
        on_line: &mut dyn FnMut(&str),
    ) -> Result<ToolOutcome, SolveError> {
        self.calls.borrow_mut().push(call.clone());
        let log = call.cwd.join(format!("{}.log", call.name));
        let err = call.cwd.join(format!("{}.err.log", call.name));
        fs::write(&err, "Error   : something broke\n").unwrap();
        fs::write(&log, "").unwrap();
        let success = self.fail != Some(call.name.as_str());
        if success {
            match call.name.as_str() {
                "gmsh" => {
                    on_line("Info    : Done meshing 3D (Wall 0.1s, CPU 0.1s)");
                    on_line("Info    : Reading 'model.geo'...");
                    fs::write(call.cwd.join(MESH_FILE), MESH).unwrap();
                }
                "ccx" => {
                    for l in &self.ccx_lines {
                        on_line(l);
                    }
                    fs::write(call.cwd.join("analysis.frd"), FRD).unwrap();
                    fs::write(call.cwd.join("analysis.dat"), DAT).unwrap();
                }
                _ => {}
            }
        }
        Ok(ToolOutcome {
            success,
            code: Some(if success { 0 } else { 1 }),
            stdout_log: log,
            stderr_log: err,
        })
    }
}

fn engine(fake: Fake) -> CalculixEngine<Fake> {
    CalculixEngine {
        tools: Tools {
            gmsh: PathBuf::from("/bin/gmsh"),
            ccx: PathBuf::from("/bin/ccx"),
        },
        runner: fake,
        threads: 2,
    }
}

#[test]
fn a_tiny_study_runs_end_to_end() {
    let dir = tempfile::tempdir().unwrap();
    let e = engine(Fake::default());
    let mut seen = Vec::new();
    let out = e.solve(&tiny(), dir.path(), &mut |p| seen.push(p)).unwrap();

    let calls = e.runner.calls.borrow();
    assert_eq!(calls.len(), 2);
    assert_eq!(calls[0].program, PathBuf::from("/bin/gmsh"));
    assert_eq!(
        calls[0].args,
        [
            "model.geo",
            "-3",
            "-format",
            "inp",
            "-o",
            "mesh.inp",
            "-nt",
            "2"
        ]
    );
    assert_eq!(calls[1].args, ["-i", "analysis"]);
    assert_eq!(
        calls[1].env,
        [("OMP_NUM_THREADS".to_string(), "2".to_string())]
    );

    let s = &out.summary;
    assert_eq!(s.engine, "calculix");
    assert_eq!((s.nodes, s.elements), (1178, 562));
    assert_eq!(s.reactions_n["wall"][2], 19.64016);
    assert_eq!(s.reactions_n["prop"][2], 80.35984);
    assert!(s.equilibrium_n.iter().all(|v| v.abs() < 1e-3));
    let beam = &s.parts["beam"];
    assert_eq!(beam.elements, 435);
    assert!((beam.volume_mm3 - 4000.0).abs() < 1e-6);
    assert!((beam.mass_g - 2.0).abs() < 1e-9);
    let vm = beam.von_mises_max.unwrap();
    assert!(vm.value > 1.0);
    assert!(s.peaks["beam_vm_near_wall"].unwrap().at[0] <= 5.0);
    let press = s.selections.iter().find(|x| x.name == "press").unwrap();
    assert_eq!(press.kind, "load");
    assert!((press.area_mm2.unwrap() - 36.0).abs() < 1e-9);
    let prop = s.selections.iter().find(|x| x.name == "prop").unwrap();
    assert!((prop.length_mm.unwrap() - 10.0).abs() < 1e-9);

    assert!(out.summary_file.is_file());
    assert!(out.results.ends_with("analysis.frd"));
    let deck = fs::read_to_string(dir.path().join("analysis.inp")).unwrap();
    assert!(deck.contains("*ELEMENT, TYPE=C3D10, ELSET=EBEAM"));
    assert!(deck.contains("*MATERIAL, NAME=PAD\n*ELASTIC\n2000, 0.38\n*DENSITY\n1.270000000e-9"));
    assert!(
        deck.contains(
            "NWALL, 1, 1, 0.000000000\nNWALL, 2, 2, 0.000000000\nNWALL, 3, 3, 0.000000000"
        )
    );
    assert!(deck.contains("** support prop\n*BOUNDARY\nNPROP, 3, 3, 0.000000000\n"));
    assert!(deck.contains("*NODE PRINT, NSET=NPROP, TOTALS=ONLY\nRF\n*END STEP"));
    assert!(deck.contains("*NODE FILE\nU\n*EL FILE\nS\n"));
    // CalculiX refuses numbers wider than its fields.
    for l in deck.lines().filter(|l| !l.starts_with('*')) {
        assert!(l.split(',').all(|t| t.trim().len() < 20), "{l}");
    }

    let stages: Vec<Stage> = seen.iter().map(|p| p.stage).collect();
    for stage in [
        Stage::Geometry,
        Stage::Mesh,
        Stage::Deck,
        Stage::Solve,
        Stage::Results,
    ] {
        assert!(stages.contains(&stage), "{stage:?}");
    }
    assert!(
        seen.iter()
            .any(|p| p.stage == Stage::Mesh && p.message.starts_with("Done meshing 3D"))
    );
    assert!(
        seen.iter()
            .any(|p| p.stage == Stage::ToolOutput && p.message.starts_with("Reading"))
    );
}

#[test]
fn a_failed_mesher_or_solver_is_reported_with_its_log() {
    let dir = tempfile::tempdir().unwrap();
    let e = engine(Fake {
        fail: Some("gmsh"),
        ..Fake::default()
    });
    match e.solve(&tiny(), dir.path(), &mut |_| {}) {
        Err(SolveError::ToolFailed { tool, message, .. }) => {
            assert_eq!(tool, "gmsh");
            assert!(message.contains("something broke"));
        }
        other => panic!("{other:?}"),
    }
    let e = engine(Fake {
        ccx_lines: vec![" *ERROR in e_c3d: nonpositive jacobian"],
        ..Fake::default()
    });
    let err = e.solve(&tiny(), dir.path(), &mut |_| {}).unwrap_err();
    assert!(err.to_string().contains("nonpositive jacobian"), "{err}");
}

#[test]
fn a_selector_that_finds_nothing_is_an_error() {
    let dir = tempfile::tempdir().unwrap();
    let mut study = tiny();
    study.supports[0].target = Target::Faces(vec![FaceSelector::Plane {
        axis: hotspot_study::Axis::X,
        at: -5.0,
        area: None,
        area_tolerance: None,
        within: None,
    }]);
    let err = engine(Fake::default())
        .solve(&study, dir.path(), &mut |_| {})
        .unwrap_err();
    assert!(
        err.to_string().contains("support `wall` selects nothing"),
        "{err}"
    );
}

#[test]
fn an_invalid_study_never_reaches_the_tools() {
    let dir = tempfile::tempdir().unwrap();
    let mut study = tiny();
    study.supports.clear();
    let e = engine(Fake::default());
    assert!(e.solve(&study, dir.path(), &mut |_| {}).is_err());
    assert!(e.runner.calls.borrow().is_empty());
}

#[test]
fn loads_spread_to_mid_side_nodes_and_sum_to_the_force() {
    let mesh = mesh_inp::read_mesh(MESH).unwrap();
    let study = tiny();
    let selections = deck::select(&study, &mesh).unwrap();
    let press: &Selection = selections.iter().find(|s| s.kind == "load").unwrap();
    let Load::Force { force, .. } = &study.loads[0];
    let forces = deck::nodal_forces(&mesh, &press.triangles, *force).unwrap();
    let total: f64 = forces.values().map(|f| f[2]).sum();
    assert!((total + 100.0).abs() < 1e-9);
    // Corners carry nothing: every loaded node is a mid-side node of some triangle.
    let corners: std::collections::HashSet<u64> = press
        .triangles
        .iter()
        .filter_map(|t| mesh.element(*t))
        .flat_map(|t| t.nodes[..3].to_vec())
        .collect();
    assert!(forces.keys().all(|n| !corners.contains(n)));
    assert!(deck::nodal_forces(&mesh, &[], [0.0, 0.0, 1.0]).is_err());
}

#[test]
fn linear_triangles_spread_to_their_corners() {
    let text = "*NODE\n1, 0, 0, 0\n2, 2, 0, 0\n3, 0, 2, 0\n4, 2, 2, 0\n\
                *ELEMENT, type=CPS3, ELSET=S1\n1, 1, 2, 3\n2, 2, 4, 3\n\
                *ELEMENT, type=T3D2, ELSET=C1\n3, 1, 2\n";
    let mesh = mesh_inp::read_mesh(text).unwrap();
    let f = deck::nodal_forces(&mesh, &[1, 2], [3.0, 0.0, 0.0]).unwrap();
    assert!((f[&1][0] - 0.5).abs() < 1e-12);
    assert!((f[&2][0] - 1.0).abs() < 1e-12);
    assert!(deck::nodal_forces(&mesh, &[3], [3.0, 0.0, 0.0]).is_err());
}

#[test]
fn faces_off_the_solids_are_ignored() {
    // Only a lone triangle: no solid uses its nodes, so nothing can be selected.
    let text = "*NODE\n1, 0, 0, 0\n2, 1, 0, 0\n3, 0, 1, 0\n\
                *ELEMENT, type=CPS3, ELSET=Surface1\n1, 1, 2, 3\n*ELSET,ELSET=S1\n1,\n";
    let mesh = mesh_inp::read_mesh(text).unwrap();
    let mut study = tiny();
    study.supports.truncate(1);
    study.loads.clear();
    study.supports[0].target = Target::Faces(vec![FaceSelector::Plane {
        axis: hotspot_study::Axis::Z,
        at: 0.0,
        area: None,
        area_tolerance: None,
        within: None,
    }]);
    assert!(deck::select(&study, &mesh).is_err());
    assert!(deck::write_deck(&study, &mesh, &[], &[]).is_err());
}

fn tiny_with_contact(friction: f64) -> Study {
    let mut study = tiny();
    study.contacts = vec![hotspot_study::Contact {
        name: "rest".into(),
        parts: ["pad".into(), "beam".into()],
        friction,
        stiffness: None,
    }];
    study.validate().unwrap();
    study
}

fn part_nodes(mesh: &mesh_inp::Mesh, part: usize) -> std::collections::HashSet<u64> {
    mesh.set_elements(&geo::part_group(part))
        .into_iter()
        .filter(|e| e.kind.is_solid())
        .flat_map(|e| e.nodes.iter().copied())
        .collect()
}

#[test]
fn contact_unglues_the_parts_on_matching_faces() {
    let study = tiny_with_contact(0.3);
    let mut mesh = mesh_inp::read_mesh(MESH).unwrap();
    let before = mesh.nodes.len();
    let shared = part_nodes(&mesh, 0)
        .intersection(&part_nodes(&mesh, 1))
        .count();
    assert!(shared > 0, "the fixture's parts are bonded");

    let pairs = contact::split(&study, &mut mesh).unwrap();
    let [pair] = pairs.as_slice() else {
        panic!("one pair")
    };
    // The pad sits on the beam over 10 × 10 mm.
    assert!((pair.area_mm2 - 100.0).abs() < 1e-6, "{}", pair.area_mm2);
    assert_eq!(pair.slave.len(), pair.master.len());
    assert_eq!(pair.split_nodes, shared);
    assert_eq!(mesh.nodes.len(), before + shared);
    // No node is used by both parts any more, and every element still has its nodes.
    assert_eq!(
        part_nodes(&mesh, 0)
            .intersection(&part_nodes(&mesh, 1))
            .count(),
        0
    );
    for e in mesh.elements.iter().filter(|e| e.kind.is_solid()) {
        assert!(e.nodes.iter().all(|n| mesh.position(*n).is_some()));
    }
    mesh.check_node_order().unwrap();
    // Each slave face (on the pad) sits exactly on its master face (on the beam), at z = 10.
    let corners = |(element, face): (u64, u8)| -> Vec<[i64; 3]> {
        let e = mesh.element(element).unwrap();
        let (_, idx) = contact::TET_FACES[usize::from(face) - 1];
        let mut c: Vec<[i64; 3]> = idx
            .iter()
            .map(|i| {
                mesh.position(e.nodes[*i])
                    .unwrap()
                    .map(|v| (v * 1e6).round() as i64)
            })
            .collect();
        c.sort_unstable();
        c
    };
    for (s, m) in pair.slave.iter().zip(&pair.master) {
        let (cs, cm) = (corners(*s), corners(*m));
        assert_eq!(cs, cm);
        assert!(cs.iter().all(|p| p[2] == 10_000_000));
    }
    // The pad's elements own the slave faces, the beam's the master faces.
    let pad: std::collections::HashSet<u64> = mesh.sets["PART2"].iter().copied().collect();
    assert!(pair.slave.iter().all(|(e, _)| pad.contains(e)));
    assert!(pair.master.iter().all(|(e, _)| !pad.contains(e)));
    // Default stiffness: 10 × E / element size of the softer part.
    let expected = study
        .parts
        .iter()
        .map(|p| 10.0 * p.material.youngs_modulus / p.mesh_size.unwrap_or(study.mesh.max_size))
        .fold(f64::INFINITY, f64::min);
    assert_eq!(pair.stiffness, expected);
    assert_eq!(
        contact::default_stiffness(&study, [0, 1]),
        expected,
        "the same rule, by part index"
    );
}

#[test]
fn contact_deck_has_the_pair_and_a_nonlinear_step() {
    let study = tiny_with_contact(0.3);
    let mut mesh = mesh_inp::read_mesh(MESH).unwrap();
    let selections = deck::select(&study, &mesh).unwrap();
    let pairs = contact::split(&study, &mut mesh).unwrap();
    let d = deck::write_deck(&study, &mesh, &selections, &pairs).unwrap();
    for wanted in [
        "*SURFACE, NAME=SREST_SLAVE, TYPE=ELEMENT",
        "*SURFACE, NAME=SREST_MASTER, TYPE=ELEMENT",
        "*SURFACE INTERACTION, NAME=IREST",
        "*SURFACE BEHAVIOR, PRESSURE-OVERCLOSURE=LINEAR",
        "*FRICTION",
        "*CONTACT PAIR, INTERACTION=IREST, TYPE=NODE TO SURFACE\nSREST_SLAVE, SREST_MASTER",
        "*STEP, INC=200\n*STATIC\n0.1, 1.0, 1e-5, 0.25",
    ] {
        assert!(d.contains(wanted), "deck lacks `{wanted}`");
    }
    // The pair comes before the step, and every face line names a real element and face.
    assert!(d.find("*CONTACT PAIR").unwrap() < d.find("*STEP").unwrap());
    let faces = d
        .lines()
        .filter(|l| {
            l.ends_with(", S1") || l.ends_with(", S2") || l.ends_with(", S3") || l.ends_with(", S4")
        })
        .count();
    assert_eq!(faces, pairs[0].slave.len() + pairs[0].master.len());

    // Frictionless: no *FRICTION; no contacts: the plain linear step.
    let frictionless = tiny_with_contact(0.0);
    let mut mesh = mesh_inp::read_mesh(MESH).unwrap();
    let pairs = contact::split(&frictionless, &mut mesh).unwrap();
    let d = deck::write_deck(&frictionless, &mesh, &selections, &pairs).unwrap();
    assert!(!d.contains("*FRICTION"));
    let plain = deck::write_deck(
        &tiny(),
        &mesh_inp::read_mesh(MESH).unwrap(),
        &selections,
        &[],
    )
    .unwrap();
    assert!(plain.contains("*STEP\n*STATIC\n") && !plain.contains("CONTACT"));
}

#[test]
fn contact_between_parts_that_dont_touch_is_refused() {
    let study = tiny_with_contact(0.3);
    // Empty the pad's element set: the beam then shares no nodes with it.
    let mut mesh = mesh_inp::read_mesh(MESH).unwrap();
    mesh.sets.insert("PART2".into(), Vec::new());
    let e = contact::split(&study, &mut mesh).unwrap_err().to_string();
    assert!(e.contains("don't touch"), "{e}");
}
