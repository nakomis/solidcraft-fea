//! The CalculiX engine: Gmsh meshes the study, Hotspot writes the CalculiX deck, `ccx` solves.
//!
//! Both programs run as separate processes through a [`ToolRunner`]; neither is linked. The
//! work folder ends up holding:
//!
//! | File | Written by | What |
//! |---|---|---|
//! | `model.geo` | Hotspot | geometry, physical groups and mesh controls for Gmsh |
//! | `mesh.inp` | Gmsh | the mesh, Abaqus format |
//! | `analysis.inp` | Hotspot | the CalculiX deck |
//! | `analysis.frd`, `analysis.dat` | ccx | results and printed reactions |
//! | `gmsh.log`, `ccx.log` (+ `.err.log`) | the runner | each program's full output |
//! | `summary.json` | Hotspot | the [`Summary`] |

pub mod contact;
pub mod dat;
pub mod deck;
pub mod geo;
pub mod mesh_inp;

use crate::runner::log_tail;
use crate::summary::{EngineFacts, Summary, summarise};
use crate::{
    Engine, ProcessRunner, Progress, RunOutput, SolveError, Stage, ToolCall, ToolRunner, Tools,
    io_error,
};
use hotspot_core::model::ResultReader;
use hotspot_frd::FrdReader;
use hotspot_study::Study;
use std::collections::BTreeMap;
use std::fs;
use std::io::BufReader;
use std::path::Path;
use std::time::Instant;

/// The Gmsh script's file name.
pub const GEO_FILE: &str = "model.geo";
/// The mesh Gmsh writes.
pub const MESH_FILE: &str = "mesh.inp";
/// The CalculiX job name (`analysis.inp` in, `analysis.frd`/`.dat` out).
pub const JOB: &str = "analysis";

/// Gmsh + CalculiX.
#[derive(Debug, Clone)]
pub struct CalculixEngine<R: ToolRunner = ProcessRunner> {
    /// Where `gmsh` and `ccx` are.
    pub tools: Tools,
    /// How they are launched.
    pub runner: R,
    /// Threads each program may use.
    pub threads: usize,
}

impl CalculixEngine<ProcessRunner> {
    /// The engine with the programs found by [`Tools::discover`], run as real processes, using
    /// every available core.
    pub fn discover() -> Result<Self, SolveError> {
        Ok(Self {
            tools: Tools::discover()?,
            runner: ProcessRunner,
            threads: std::thread::available_parallelism().map_or(1, usize::from),
        })
    }
}

impl<R: ToolRunner> Engine for CalculixEngine<R> {
    fn name(&self) -> &'static str {
        "calculix"
    }

    fn solve(
        &self,
        study: &Study,
        workdir: &Path,
        progress: &mut dyn FnMut(Progress),
    ) -> Result<RunOutput, SolveError> {
        let started = Instant::now();
        let mut timings = BTreeMap::new();
        study.validate()?;
        fs::create_dir_all(workdir).map_err(|e| io_error("create", workdir, &e))?;

        // Geometry and mesh.
        let geo = geo::write_geo(study, self.threads)?;
        write(&workdir.join(GEO_FILE), &geo)?;
        progress(Progress::new(
            Stage::Geometry,
            format!("wrote {GEO_FILE} ({} parts)", study.parts.len()),
        ));
        let t = Instant::now();
        progress(Progress::new(
            Stage::Mesh,
            format!("meshing with {}", self.tools.gmsh.display()),
        ));
        let call = ToolCall {
            name: "gmsh".into(),
            program: self.tools.gmsh.clone(),
            args: [GEO_FILE, "-3", "-format", "inp", "-o", MESH_FILE, "-nt"]
                .iter()
                .map(ToString::to_string)
                .chain([self.threads.max(1).to_string()])
                .collect(),
            cwd: workdir.to_path_buf(),
            env: Vec::new(),
        };
        let outcome = self.runner.run(&call, &mut |line| {
            let stage = match line.strip_prefix("Info    : ") {
                Some(l) if l.starts_with("Done meshing") || l.starts_with("Meshing order") => {
                    Stage::Mesh
                }
                _ => Stage::ToolOutput,
            };
            progress(Progress::new(stage, line.trim_start_matches("Info    : ")));
        })?;
        if !outcome.success {
            return Err(SolveError::ToolFailed {
                tool: "gmsh".into(),
                message: log_tail(&outcome.stderr_log, 5),
                log: outcome.stdout_log,
            });
        }
        let mesh_path = workdir.join(MESH_FILE);
        let text = fs::read_to_string(&mesh_path).map_err(|e| io_error("read", &mesh_path, &e))?;
        let mut mesh = mesh_inp::read_mesh(&text)?;
        drop(text);
        mesh.check_node_order()?;
        let part_elements: Vec<usize> = (0..study.parts.len())
            .map(|i| {
                mesh.set_elements(&geo::part_group(i))
                    .iter()
                    .filter(|e| e.kind.is_solid())
                    .count()
            })
            .collect();
        let solid_elements: usize = part_elements.iter().sum();
        timings.insert("mesh".to_string(), t.elapsed().as_secs_f64());
        progress(Progress::new(
            Stage::Mesh,
            format!(
                "{} nodes, {solid_elements} elements ({})",
                mesh.solid_nodes().len(),
                study
                    .parts
                    .iter()
                    .zip(&part_elements)
                    .map(|(p, n)| format!("{} {n}", p.name))
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
        ));

        // Selections and the deck.
        let t = Instant::now();
        let mut selections = deck::select(study, &mesh)?;
        // Contacts come after the selections (see `contact`): unglue the pairs.
        let contacts = contact::split(study, &mut mesh)?;
        for pair in &contacts {
            progress(Progress::new(
                Stage::Deck,
                format!(
                    "contact `{}`: {} touching faces, {:.1} mm², {} nodes split, stiffness {:.0} N/mm³",
                    pair.contact.name,
                    pair.slave.len(),
                    pair.area_mm2,
                    pair.split_nodes,
                    pair.stiffness
                ),
            ));
        }
        let solid_nodes = mesh.solid_nodes().len();
        for s in &selections {
            let what = match (s.area_mm2, s.length_mm) {
                (Some(a), _) => format!("{} faces, {a:.1} mm²", s.faces.len()),
                (None, Some(l)) => format!("{} edges, {l:.1} mm", s.edges.len()),
                (None, None) => String::new(),
            };
            progress(Progress::new(
                Stage::Deck,
                format!("{} `{}`: {what}, {} nodes", s.kind, s.name, s.nodes),
            ));
        }
        let deck_text = deck::write_deck(study, &mesh, &selections, &contacts)?;
        selections.extend(contacts.iter().map(|pair| deck::Selection {
            name: pair.contact.name.clone(),
            kind: "contact",
            faces: Vec::new(),
            edges: Vec::new(),
            area_mm2: Some(pair.area_mm2),
            length_mm: None,
            nodes: pair.split_nodes,
            node_ids: Default::default(),
            triangles: Vec::new(),
        }));
        let deck_path = workdir.join(format!("{JOB}.inp"));
        write(&deck_path, &deck_text)?;
        drop(deck_text);
        let part_volumes = deck::part_volumes(study, &mesh);
        drop(mesh);
        timings.insert("deck".to_string(), t.elapsed().as_secs_f64());
        progress(Progress::new(Stage::Deck, format!("wrote {JOB}.inp")));

        // Solve.
        let t = Instant::now();
        progress(Progress::new(
            Stage::Solve,
            format!("solving with {}", self.tools.ccx.display()),
        ));
        let call = ToolCall {
            name: "ccx".into(),
            program: self.tools.ccx.clone(),
            args: vec!["-i".into(), JOB.into()],
            cwd: workdir.to_path_buf(),
            env: vec![("OMP_NUM_THREADS".into(), self.threads.max(1).to_string())],
        };
        let mut errors = Vec::new();
        let outcome = self.runner.run(&call, &mut |line| {
            if line.contains("*ERROR") {
                errors.push(line.trim().to_string());
            }
            progress(Progress::new(Stage::ToolOutput, line));
        })?;
        let frd_path = workdir.join(format!("{JOB}.frd"));
        if !outcome.success || !errors.is_empty() || !frd_path.is_file() {
            let message = if errors.is_empty() {
                log_tail(&outcome.stdout_log, 5)
            } else {
                errors.join(" | ")
            };
            return Err(SolveError::ToolFailed {
                tool: "ccx".into(),
                message,
                log: outcome.stdout_log,
            });
        }
        timings.insert("solve".to_string(), t.elapsed().as_secs_f64());
        progress(Progress::new(Stage::Solve, "solved"));

        // Results.
        let t = Instant::now();
        let file = fs::File::open(&frd_path).map_err(|e| io_error("open", &frd_path, &e))?;
        let model = FrdReader
            .read(&mut BufReader::new(file))
            .map_err(|e| SolveError::Format(format!("{}: {e}", frd_path.display())))?;
        let dat_path = workdir.join(format!("{JOB}.dat"));
        let dat = fs::read_to_string(&dat_path).map_err(|e| io_error("read", &dat_path, &e))?;
        let totals = dat::read_totals(&dat)?;
        let mut reactions = BTreeMap::new();
        for support in &study.supports {
            let set = deck::nset_name(&support.name);
            let r = totals.get(&set).ok_or_else(|| {
                SolveError::Format(format!(
                    "{}: no reaction for support `{}` (set {set})",
                    dat_path.display(),
                    support.name
                ))
            })?;
            reactions.insert(support.name.clone(), *r);
        }
        let mut summary: Summary = summarise(
            study,
            &model,
            EngineFacts {
                engine: self.name().into(),
                selections,
                reactions,
                part_elements,
                part_volumes,
                nodes: solid_nodes,
                elements: solid_elements,
            },
        );
        // Loads and reactions must balance; if they don't, the numbers can't be trusted.
        let norm = |v: [f64; 3]| (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
        let (applied, residual) = (norm(summary.applied_load_n), norm(summary.equilibrium_n));
        if residual > 0.01 * applied.max(1.0) {
            progress(Progress::new(
                Stage::Results,
                format!(
                    "WARNING: loads and reactions are out of balance by {residual:.3} N \
                     ({:.1} % of the load): don't trust these results",
                    100.0 * residual / applied.max(1.0)
                ),
            ));
        }
        timings.insert("results".to_string(), t.elapsed().as_secs_f64());
        timings.insert("total".to_string(), started.elapsed().as_secs_f64());
        summary.timings_s = timings;
        summary.files = [
            ("geometry", GEO_FILE.to_string()),
            ("mesh", MESH_FILE.to_string()),
            ("deck", format!("{JOB}.inp")),
            ("results", format!("{JOB}.frd")),
            ("printed", format!("{JOB}.dat")),
            ("gmsh_log", "gmsh.log".to_string()),
            ("ccx_log", "ccx.log".to_string()),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_string(), v))
        .collect();
        let summary_file = workdir.join("summary.json");
        let json = serde_json::to_string_pretty(&summary)
            .map_err(|e| SolveError::Format(format!("can't write the summary: {e}")))?;
        write(&summary_file, &json)?;
        progress(Progress::new(Stage::Results, "wrote summary.json"));
        Ok(RunOutput {
            results: frd_path,
            summary,
            summary_file,
        })
    }
}

fn write(path: &Path, text: &str) -> Result<(), SolveError> {
    fs::write(path, text).map_err(|e| io_error("write", path, &e))
}

#[cfg(test)]
pub(crate) mod tests;
