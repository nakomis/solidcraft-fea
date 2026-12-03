//! Hotspot, the SolidCraft plugin: the **Show FEA Results** button.
//!
//! A thin layer over [`hotspot_core::show`]: it reads the run's `hotspot/index.json` (written by
//! the native `hotspot map` command), asks the core for the plan and runs its commands. A
//! sandboxed run can't insert a file it wrote itself (see `docs/spike.md`), which is why the maps
//! are made outside and this only inserts them.

/// The generated WIT bindings: the only code in this repository allowed `unsafe`, because the
/// component ABI glue wit-bindgen writes needs it. Nothing hand-written goes in here.
#[allow(unsafe_code)]
mod bindings {
    wit_bindgen::generate!({ path: "wit", world: "command-with-folders" });
    use super::Plugin;
    export!(Plugin);
}

use bindings::craft::plugin::types::{FieldFailure, PluginError};
use bindings::craft::plugin::{commands, control, files, folders};
use bindings::exports::craft::plugin::entry::Guest;
use hotspot_core::quantities::Plot;
use hotspot_core::show::{ShowRequest, Style, plan};
use serde_json::{Value, json};

struct Plugin;

/// The install-time folder grant the maps are inserted from.
const RUNS: &str = "runs";
/// The dialog's folder field (`x-solidcraft-grant: read`).
const RUN_FIELD: &str = "run";
const INDEX: &str = "hotspot/index.json";
const MIB: u32 = 1 << 20;

impl Guest for Plugin {
    fn execute(entry: String, params: String) -> Result<String, PluginError> {
        let params: Value = serde_json::from_str(&params).map_err(|e| invalid("params", e))?;
        match entry.as_str() {
            "show" => show(&params),
            _ => Err(invalid("entry", format!("no entry `{entry}`"))),
        }
    }
}

fn show(params: &Value) -> Result<String, PluginError> {
    let text = |key: &str| {
        params
            .get(key)
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_string()
    };
    // A run name (inside the `runs` approval) wins over the browsed folder.
    let run_name = text("run_name");
    let run = if run_name.is_empty() {
        text(RUN_FIELD)
    } else {
        if run_name
            .split(['/', '\\'])
            .any(|seg| seg == ".." || seg.is_empty())
            || run_name.starts_with('/')
        {
            return Err(invalid(
                "run_name",
                "a run name is a folder inside the runs folder, such as v8r90_front",
            ));
        }
        format!("grant:{RUNS}/{run_name}")
    };
    if run.is_empty() {
        return Err(invalid(
            RUN_FIELD,
            "choose the run's results folder, or give its run name",
        ));
    }
    let quantity_key = text("quantity");
    let quantity = if quantity_key.is_empty() {
        Plot::MaxPrincipal
    } else {
        Plot::from_key(&quantity_key)
            .ok_or_else(|| invalid("quantity", format!("unknown quantity `{quantity_key}`")))?
    };
    let style = match text("style").as_str() {
        "" | "smooth" => Style::Smooth,
        "banded" => Style::Banded,
        other => return Err(invalid("style", format!("unknown style `{other}`"))),
    };
    let range = if params
        .get("fixed_range")
        .and_then(Value::as_bool)
        .unwrap_or(false)
    {
        let low = params.get("low").and_then(Value::as_f64).unwrap_or(0.0);
        let high = params.get("high").and_then(Value::as_f64).unwrap_or(1.0);
        if !(high > low) {
            return Err(invalid(
                "high",
                "the range must run upwards: Range to above Range from",
            ));
        }
        Some((low, high))
    } else {
        None
    };
    let parts = text("parts")
        .split(',')
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .map(String::from)
        .collect();

    control::progress(0.1, "Reading the run's map index");
    let (index, maps) = read_index(&run)?;
    let request = ShowRequest {
        maps,
        parts,
        quantity,
        style,
        range,
    };
    let steps = plan(&index, &request).map_err(|e| PluginError::Unsupported(e.to_string()))?;

    let total = steps.len().max(1) as f32;
    let mut shown = Vec::new();
    for (i, step) in steps.iter().enumerate() {
        control::progress(0.2 + 0.8 * i as f32 / total, "Inserting the map");
        commands::run(step.command, &step.args.to_string())?;
        shown.push(step.args.get("name").cloned().unwrap_or(Value::Null));
    }
    Ok(json!({"shown": shown}).to_string())
}

/// Reads `hotspot/index.json` for the run and returns it with the path prefix commands use.
///
/// From the dialog, `run` is the absolute folder the user picked: read through the field's own
/// read grant, inserted by absolute path (which must lie in the `runs` approval). From scripts
/// a run name it is `grant:runs/<folder>`, read and inserted through the install grant.
fn read_index(run: &str) -> Result<(Value, String), PluginError> {
    let run = run.trim_end_matches('/');
    let bytes = if let Some(rest) = run.strip_prefix("grant:runs") {
        let folder = rest.trim_start_matches('/');
        let path = if folder.is_empty() {
            INDEX.to_string()
        } else {
            format!("{folder}/{INDEX}")
        };
        files::read_file(RUNS, &path)?
    } else {
        let mut bytes = Vec::new();
        loop {
            let chunk = folders::read(RUN_FIELD, INDEX, bytes.len() as u64, MIB)?;
            if chunk.is_empty() {
                break;
            }
            bytes.extend_from_slice(&chunk);
        }
        bytes
    };
    if bytes.is_empty() {
        return Err(invalid(
            RUN_FIELD,
            format!("{run} has no {INDEX}: run `hotspot map` on it first"),
        ));
    }
    let index = serde_json::from_slice(&bytes)
        .map_err(|e| invalid(RUN_FIELD, format!("{INDEX} is not valid JSON: {e}")))?;
    Ok((index, format!("{run}/hotspot")))
}

fn invalid(field: &str, reason: impl ToString) -> PluginError {
    PluginError::InvalidInput(FieldFailure {
        field: field.into(),
        reason: reason.to_string(),
    })
}
