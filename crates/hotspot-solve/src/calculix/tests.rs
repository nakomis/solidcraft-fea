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
    assert!(deck::write_deck(&study, &mesh, &[]).is_err());
}
