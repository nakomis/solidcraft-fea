//! `hotspot map`: results → `<run>/hotspot/` with a smooth PLY and banded glTF per part, plus
//! `index.json` describing them for the SolidCraft plugin.

use clap::Args;
use hotspot_core::gltf::write_glb;
use hotspot_core::map::{MapOptions, Range, surface_map};
use hotspot_core::model::{ResultModel, ResultReader};
use hotspot_core::ply::write_ply;
use hotspot_core::quantities::Plot;
use hotspot_frd::FrdReader;
use serde_json::{Value, json};
use std::fs;
use std::io::{BufReader, Read};
use std::path::{Path, PathBuf};
use std::time::Instant;

#[derive(Args, Debug, Clone)]
pub struct MapArgs {
    /// The run folder (holding Mesh.frd or another .frd) or the results file itself.
    pub run: PathBuf,
    /// Where to write the maps (default: `<run folder>/hotspot`).
    #[arg(long)]
    pub out: Option<PathBuf>,
    /// Parts to map, by name (repeatable; default: each part on its own).
    #[arg(long = "part")]
    pub parts: Vec<String>,
    /// The quantity the banded maps and the PLY's own colours show.
    #[arg(long, default_value = "max_principal", value_parser = parse_plot)]
    pub quantity: Plot,
    /// Number of colour bands in the banded maps.
    #[arg(long, default_value_t = 10)]
    pub bands: usize,
    /// Fraction of extreme values left out of the automatic range (0.01 keeps 99 %).
    #[arg(long, default_value_t = 0.01)]
    pub clip: f32,
    /// A fixed range, `LOW:HIGH`, instead of the automatic one (to compare runs).
    #[arg(long, value_parser = parse_range)]
    pub range: Option<Range>,
    /// Exaggerate the deformed shape by this factor (0: undeformed).
    #[arg(long, default_value_t = 0.0)]
    pub deform: f64,
}

fn parse_plot(s: &str) -> Result<Plot, String> {
    Plot::from_key(s).ok_or_else(|| {
        format!(
            "unknown quantity `{s}`; one of: {}",
            Plot::ALL.map(Plot::key).join(", ")
        )
    })
}

fn parse_range(s: &str) -> Result<Range, String> {
    let (lo, hi) = s.split_once(':').ok_or("a range is LOW:HIGH, e.g. 0:7")?;
    let low: f32 = lo
        .trim()
        .parse()
        .map_err(|_| format!("`{lo}` is not a number"))?;
    let high: f32 = hi
        .trim()
        .parse()
        .map_err(|_| format!("`{hi}` is not a number"))?;
    if !(high > low) {
        return Err("HIGH must be above LOW".into());
    }
    Ok(Range { low, high })
}

/// Finds the results file for a run folder or file argument.
pub fn results_file(run: &Path) -> Result<PathBuf, String> {
    if run.is_file() {
        return Ok(run.to_path_buf());
    }
    let preferred = run.join("Mesh.frd");
    if preferred.is_file() {
        return Ok(preferred);
    }
    let mut frds: Vec<PathBuf> = fs::read_dir(run)
        .map_err(|e| format!("can't read {}: {e}", run.display()))?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|x| x.eq_ignore_ascii_case("frd")))
        .collect();
    frds.sort();
    match frds.as_slice() {
        [one] => Ok(one.clone()),
        [] => Err(format!("no .frd results in {}", run.display())),
        many => Err(format!(
            "{} holds {} .frd files; name one",
            run.display(),
            many.len()
        )),
    }
}

/// Reads results with the first reader that recognises them.
pub fn read_results(path: &Path) -> Result<ResultModel, String> {
    let readers: [&dyn ResultReader; 1] = [&FrdReader];
    let mut head = [0u8; 64];
    let n = fs::File::open(path)
        .and_then(|mut f| f.read(&mut head))
        .map_err(|e| format!("can't read {}: {e}", path.display()))?;
    let reader = readers
        .into_iter()
        .find(|r| head.get(..n).is_some_and(|h| r.sniff(h)))
        .ok_or_else(|| {
            format!(
                "{} is not a results format Hotspot reads (CalculiX .frd)",
                path.display()
            )
        })?;
    let file = fs::File::open(path).map_err(|e| format!("can't open {}: {e}", path.display()))?;
    reader
        .read(&mut BufReader::new(file))
        .map_err(|e| format!("{}: {e}", path.display()))
}

pub fn run(args: &MapArgs) -> Result<String, String> {
    let started = Instant::now();
    let source = results_file(&args.run)?;
    let run_dir = if args.run.is_dir() {
        args.run.clone()
    } else {
        source.parent().map(Path::to_path_buf).unwrap_or_default()
    };
    let run_name = run_dir
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "results".into());
    let out = args.out.clone().unwrap_or_else(|| run_dir.join("hotspot"));
    fs::create_dir_all(&out).map_err(|e| format!("can't create {}: {e}", out.display()))?;

    let model = read_results(&source)?;
    let read_ms = started.elapsed().as_millis();

    // Which parts: those named, else each one on its own.
    let parts: Vec<usize> = if args.parts.is_empty() {
        (0..model.parts.len()).collect()
    } else {
        args.parts
            .iter()
            .map(|name| {
                model
                    .part(name)
                    .ok_or_else(|| format!("no part `{name}`; parts are: {}", part_names(&model)))
            })
            .collect::<Result<_, _>>()?
    };

    let mut index_parts = Vec::new();
    let mut lines = vec![format!(
        "{} ({} nodes, {} elements, read in {read_ms} ms)",
        source.display(),
        model.positions.len(),
        model.elements.len()
    )];
    for part in parts {
        let part_name = model
            .parts
            .get(part)
            .map(|p| p.name.clone())
            .unwrap_or_default();
        let file_stem = slug(&part_name);
        let title = format!("Hotspot: {run_name} {part_name}");
        let map = surface_map(
            &model,
            &title,
            &MapOptions {
                parts: vec![part],
                deform_scale: args.deform,
            },
        )
        .map_err(|e| format!("{part_name}: {e}"))?;

        let mut ranges = serde_json::Map::new();
        for (plot, values) in &map.values {
            if let Some(r) = Range::auto(values, args.clip) {
                ranges.insert(plot.key().into(), json!([r.low, r.high]));
            }
        }
        let range = match args.range {
            Some(r) => r,
            None => map
                .values
                .iter()
                .find(|(p, _)| *p == args.quantity)
                .and_then(|(_, v)| Range::auto(v, args.clip))
                .ok_or_else(|| {
                    format!("{part_name}: the results have no {}", args.quantity.label())
                })?,
        };

        let ply_name = format!("{file_stem}.ply");
        let smooth = map
            .smooth(args.quantity, range)
            .map_err(|e| e.to_string())?;
        write(
            &out.join(&ply_name),
            &write_ply(&smooth).map_err(|e| e.to_string())?,
        )?;

        // Banded maps for every quantity, so the plugin can offer any of them without
        // re-processing. The chosen quantity uses `range`; the others their automatic range.
        let mut banded = serde_json::Map::new();
        let mut band_count = 0;
        for (plot, values) in &map.values {
            let plot_range = if *plot == args.quantity {
                Some(range)
            } else {
                Range::auto(values, args.clip)
            };
            let Some(plot_range) = plot_range else {
                continue;
            };
            let bands = map
                .banded(*plot, plot_range, args.bands)
                .map_err(|e| e.to_string())?;
            if *plot == args.quantity {
                band_count = bands.len();
            }
            let glb_name = format!("{file_stem}-{}-bands.glb", plot.key());
            write(
                &out.join(&glb_name),
                &write_glb(&bands).map_err(|e| e.to_string())?,
            )?;
            banded.insert(plot.key().into(), json!(glb_name));
        }
        let glb_name = format!("{file_stem}-*-bands.glb");
        let bands = vec![(); band_count];

        lines.push(format!(
            "  {part_name}: {} triangles; {} {:.3}–{:.3} {} → {ply_name}, {glb_name} ({} bands)",
            map.triangles.len(),
            args.quantity.label(),
            range.low,
            range.high,
            if args.quantity.is_stress() {
                &model.units.stress
            } else {
                &model.units.length
            },
            bands.len()
        ));
        index_parts.push(json!({
            "name": part_name,
            "title": title,
            "smooth": ply_name,
            "banded": Value::Object(banded),
            "auto_ranges": Value::Object(ranges),
            "triangles": map.triangles.len(),
        }));
    }

    let index = json!({
        "hotspot": 1,
        "run": run_name,
        "source": source.file_name().map(|n| n.to_string_lossy().into_owned()),
        "units": {"length": model.units.length, "stress": model.units.stress},
        "quantities": Plot::ALL.map(|p| json!({"key": p.key(), "label": p.label(), "stress": p.is_stress()})),
        "deform_scale": args.deform,
        "parts": index_parts,
    });
    let pretty = serde_json::to_string_pretty(&index).map_err(|e| e.to_string())?;
    write(&out.join("index.json"), pretty.as_bytes())?;
    lines.push(format!(
        "wrote {} in {} ms",
        out.display(),
        started.elapsed().as_millis()
    ));
    Ok(lines.join("\n"))
}

fn write(path: &Path, bytes: &[u8]) -> Result<(), String> {
    fs::write(path, bytes).map_err(|e| format!("can't write {}: {e}", path.display()))
}

fn part_names(model: &ResultModel) -> String {
    model
        .parts
        .iter()
        .map(|p| p.name.as_str())
        .collect::<Vec<_>>()
        .join(", ")
}

/// A file-name-safe lower-case form of a part name.
fn slug(name: &str) -> String {
    let s: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect();
    if s.trim_matches('-').is_empty() {
        "part".into()
    } else {
        s
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ranges_and_quantities_parse() {
        assert_eq!(
            parse_range("0:7").unwrap(),
            Range {
                low: 0.0,
                high: 7.0
            }
        );
        assert!(parse_range("7:0").is_err());
        assert!(parse_range("x").is_err());
        assert_eq!(parse_plot("von_mises").unwrap(), Plot::VonMises);
        assert!(parse_plot("nope").is_err());
        assert_eq!(slug("PETG"), "petg");
        assert_eq!(slug("??"), "part");
    }

    #[test]
    fn a_folder_without_results_is_an_error() {
        let dir = tempfile::tempdir().unwrap();
        assert!(results_file(dir.path()).unwrap_err().contains("no .frd"));
        fs::write(dir.path().join("a.frd"), "x").unwrap();
        assert_eq!(results_file(dir.path()).unwrap(), dir.path().join("a.frd"));
        assert!(
            read_results(&dir.path().join("a.frd"))
                .unwrap_err()
                .contains("not a results format")
        );
    }
}
