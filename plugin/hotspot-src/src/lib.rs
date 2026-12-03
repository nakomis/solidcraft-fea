//! Hotspot, the SolidCraft plugin. A thin layer: everything that isn't SolidCraft's interface
//! lives in `hotspot-core` and the reader crates.
//!
//! The `spike` entry (SFEA-1) answers the open questions from `docs/brief.md`: can a run write a
//! mesh file and insert it into the open design, and can it read files from a folder the user
//! picked in the dialog.

/// The generated WIT bindings: the only code in this repository allowed `unsafe`, because the
/// component ABI glue wit-bindgen writes needs it. Nothing hand-written goes in here.
#[allow(unsafe_code)]
mod bindings {
    wit_bindgen::generate!({ path: "wit", world: "command-with-folders" });
    use super::Plugin;
    export!(Plugin);
}

use bindings::craft::plugin::types::{FieldFailure, PluginError};
use bindings::craft::plugin::{commands, files, folders, log};
use bindings::exports::craft::plugin::entry::Guest;
use hotspot_core::gltf::write_glb;
use hotspot_core::samples::slab;
use serde_json::{Value, json};

struct Plugin;

/// The approved folder Hotspot writes its maps to (`runtime.permissions.files`).
const MAPS: &str = "maps";

impl Guest for Plugin {
    fn execute(entry: String, params: String) -> Result<String, PluginError> {
        let params: Value = serde_json::from_str(&params).map_err(|e| invalid("params", e))?;
        match entry.as_str() {
            "spike" => spike(&params),
            _ => Err(invalid("entry", format!("no entry `{entry}`"))),
        }
    }
}

fn spike(params: &Value) -> Result<String, PluginError> {
    let mut report = serde_json::Map::new();

    // Question 3: read two files from the run folder the user picked.
    if params
        .get("run")
        .and_then(Value::as_str)
        .is_some_and(|s| !s.is_empty())
    {
        let mut found = serde_json::Map::new();
        for name in ["Mesh.frd", "Mesh.inp"] {
            found.insert(name.into(), json!(folders::size("run", name)?));
        }
        // And read the first bytes of the .frd, to prove reading works, not just stat.
        let head = folders::read("run", "Mesh.frd", 0, 64)?;
        found.insert("frd_head".into(), json!(String::from_utf8_lossy(&head)));
        report.insert("run".into(), Value::Object(found));
    }

    // Question 2: write a .glb and insert it in the same run.
    if params
        .get("insert")
        .and_then(Value::as_bool)
        .unwrap_or(true)
    {
        let bands = [
            ([0.0, 0.2, 1.0], "0–1 MPa"),
            ([0.0, 0.8, 0.2], "1–2 MPa"),
            ([1.0, 0.1, 0.0], "2–3 MPa"),
        ]
        .into_iter()
        .zip([0.0f32, 10.0, 20.0])
        .map(|((colour, name), z)| slab(name, z + 50.0, z + 60.0, colour))
        .collect::<Vec<_>>();
        let glb = write_glb(&bands).map_err(|e| invalid("mesh", e))?;
        files::write_file(MAPS, "hotspot-spike.glb", &glb)?;
        log::log(
            log::Level::Info,
            &format!("wrote {} bytes to {MAPS}/hotspot-spike.glb", glb.len()),
        );

        let args = json!({"path": format!("grant:{MAPS}/hotspot-spike.glb"), "up": "z"});
        match commands::run("file.insert_mesh", &args.to_string()) {
            Ok(reply) => {
                report.insert(
                    "insert".into(),
                    serde_json::from_str(&reply).unwrap_or(Value::String(reply)),
                );
            }
            // Keep the run (and the report) rather than discarding it: the error is the finding.
            Err(e) => {
                report.insert("insert_error".into(), json!(format!("{e:?}")));
            }
        }
    }
    Ok(Value::Object(report).to_string())
}

fn invalid(field: &str, reason: impl ToString) -> PluginError {
    PluginError::InvalidInput(FieldFailure {
        field: field.into(),
        reason: reason.to_string(),
    })
}
