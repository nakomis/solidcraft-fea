//! `hotspot solve`: study → mesh → CalculiX → `summary.json`, then the heat maps (`hotspot map`)
//! into `<out>/hotspot`.

use crate::map_cmd::{self, MapArgs};
use clap::Args;
use hotspot_core::quantities::Plot;
use hotspot_solve::calculix::CalculixEngine;
use hotspot_solve::summary::PeakValue;
use hotspot_solve::{Engine, Progress, Stage, Summary};
use hotspot_study::Study;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Instant;

#[derive(Args, Debug, Clone)]
pub struct SolveArgs {
    /// The study (JSON).
    pub study: PathBuf,
    /// The work folder for the mesh, the solver's files and the results.
    #[arg(long)]
    pub out: PathBuf,
    /// Show every line the mesher and the solver print.
    #[arg(long, short)]
    pub verbose: bool,
    /// Skip building the heat maps.
    #[arg(long)]
    pub no_map: bool,
    /// Threads for the mesher and the solver (default: every core).
    #[arg(long)]
    pub threads: Option<usize>,
}

pub fn run(args: &SolveArgs) -> Result<String, String> {
    let started = Instant::now();
    let study = load_study(&args.study)?;
    let mut engine = CalculixEngine::discover().map_err(|e| e.to_string())?;
    if let Some(t) = args.threads {
        engine.threads = t.max(1);
    }
    println!(
        "hotspot: solving `{}` with gmsh {} and ccx {}",
        study.name,
        engine.tools.gmsh.display(),
        engine.tools.ccx.display()
    );
    let verbose = args.verbose;
    let mut show = |p: Progress| {
        if p.stage != Stage::ToolOutput || verbose {
            println!(
                "[{:7.1} s] {:8} {}",
                started.elapsed().as_secs_f64(),
                p.stage.label(),
                p.message
            );
        }
    };
    let output = engine
        .solve(&study, &args.out, &mut show)
        .map_err(|e| e.to_string())?;
    let mut lines = vec![report(&output.summary)];
    lines.push(format!("summary: {}", output.summary_file.display()));
    if !args.no_map {
        let map = map_cmd::run(&MapArgs {
            run: output.results.clone(),
            out: Some(args.out.join("hotspot")),
            parts: Vec::new(),
            quantity: Plot::MaxPrincipal,
            bands: 10,
            clip: 0.01,
            range: None,
            deform: 0.0,
        })?;
        lines.push(map);
    }
    lines.push(format!("done in {:.1} s", started.elapsed().as_secs_f64()));
    Ok(lines.join("\n"))
}

/// Reads a study file, resolving relative STEP paths against its folder.
pub fn load_study(path: &Path) -> Result<Study, String> {
    let text =
        fs::read_to_string(path).map_err(|e| format!("can't read {}: {e}", path.display()))?;
    let mut study = Study::from_json(&text).map_err(|e| format!("{}: {e}", path.display()))?;
    let base = path.parent().map(Path::to_path_buf).unwrap_or_default();
    let base = if base.as_os_str().is_empty() {
        PathBuf::from(".")
    } else {
        base
    };
    let base = fs::canonicalize(&base).unwrap_or(base);
    study.resolve_paths(&base);
    Ok(study)
}

fn peak(p: Option<PeakValue>, digits: usize, unit: &str) -> String {
    match p {
        Some(p) => format!(
            "{:.digits$}{}{unit} at ({:.0}, {:.0}, {:.0})",
            p.value,
            if unit.is_empty() { "" } else { " " },
            p.at[0],
            p.at[1],
            p.at[2]
        ),
        None => "—".into(),
    }
}

/// A readable digest of the summary.
pub fn report(s: &Summary) -> String {
    let mut out = vec![format!(
        "{} nodes, {} elements; load {:?} N",
        s.nodes, s.elements, s.applied_load_n
    )];
    for (name, p) in &s.parts {
        out.push(format!(
            "  {name} ({}, {:.1} g): von Mises max {}; max principal {}; dz min {}",
            p.material,
            p.mass_g,
            peak(p.von_mises_max, 2, "MPa"),
            peak(p.max_principal_max, 2, "MPa"),
            peak(p.displacement_z_min, 3, "mm"),
        ));
    }
    for (name, r) in &s.reactions_n {
        out.push(format!(
            "  reaction {name}: [{:.1}, {:.1}, {:.1}] N",
            r[0], r[1], r[2]
        ));
    }
    out.push(format!(
        "  equilibrium: [{:.2e}, {:.2e}, {:.2e}] N",
        s.equilibrium_n[0], s.equilibrium_n[1], s.equilibrium_n[2]
    ));
    for (name, p) in &s.peaks {
        out.push(format!("  {name}: {}", peak(*p, 3, "")));
    }
    let t: Vec<String> = s
        .timings_s
        .iter()
        .map(|(k, v)| format!("{k} {v:.1} s"))
        .collect();
    out.push(format!("  timings: {}", t.join(", ")));
    out.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn studies_load_with_paths_beside_them() {
        let dir = tempfile::tempdir().unwrap();
        let text = include_str!("../../../examples/cat-pole/v8r90_carpet0.5_front.study.json");
        let path = dir.path().join("s.json");
        fs::write(&path, text).unwrap();
        let study = load_study(&path).unwrap();
        let hotspot_study::Shape::Step { path: step } = &study.parts[1].geometry[0] else {
            panic!("STEP expected")
        };
        assert!(step.is_absolute());
        fs::write(&path, "{}").unwrap();
        assert!(
            load_study(&path)
                .unwrap_err()
                .contains("not a Hotspot study")
        );
        assert!(load_study(&dir.path().join("none.json")).is_err());
    }

    #[test]
    fn the_report_reads_well() {
        let s = Summary {
            hotspot_summary: 1,
            engine: "calculix".into(),
            study: "s".into(),
            units: Default::default(),
            nodes: 10,
            elements: 2,
            selections: Vec::new(),
            applied_load_n: [0.0, 0.0, -1.0],
            reactions_n: [("tube".to_string(), [0.0, 0.0, 1.0])].into(),
            equilibrium_n: [0.0; 3],
            parts: Default::default(),
            peaks: [("p".to_string(), None)].into(),
            timings_s: [("total".to_string(), 1.5)].into(),
            files: Default::default(),
        };
        let r = report(&s);
        assert!(r.contains("reaction tube: [0.0, 0.0, 1.0] N"));
        assert!(r.contains("p: —"));
        assert!(r.contains("total 1.5 s"));
    }
}
