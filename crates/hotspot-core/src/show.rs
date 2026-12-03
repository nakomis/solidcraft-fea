//! What "Show FEA Results" does, as data: given a run's `hotspot/index.json` and the user's
//! choices, the SolidCraft commands to run. Kept out of the plugin so it is tested natively and
//! so a native SolidCraft feature could run the same plan.

use crate::quantities::Plot;
use serde_json::{Value, json};
use std::fmt;

/// How the map looks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Style {
    /// A point cloud with faces: smooth colour, quantity and range changeable afterwards.
    Smooth,
    /// One mesh body per colour band, named by its range.
    Banded,
}

/// The user's choices.
#[derive(Debug, Clone, PartialEq)]
pub struct ShowRequest {
    /// Where the run's map files are, as a SolidCraft command path prefix: an absolute folder
    /// or `grant:<name>/<folder>`, with no trailing slash. Files are `<prefix>/<file>`.
    pub maps: String,
    /// Part names to show (case ignored); empty for every part.
    pub parts: Vec<String>,
    pub quantity: Plot,
    pub style: Style,
    /// A fixed colour range, or `None` for each part's automatic one.
    pub range: Option<(f64, f64)>,
}

/// One SolidCraft command and its arguments.
#[derive(Debug, Clone, PartialEq)]
pub struct Step {
    pub command: &'static str,
    pub args: Value,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ShowError {
    /// `index.json` is missing pieces or isn't Hotspot's.
    BadIndex(String),
    /// A named part isn't in the run.
    NoPart {
        name: String,
        available: Vec<String>,
    },
    /// The run has no map of this quantity for a part.
    NoMap {
        part: String,
        quantity: &'static str,
    },
}

impl fmt::Display for ShowError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::BadIndex(why) => write!(
                f,
                "the run's hotspot/index.json can't be used: {why} (run `hotspot map` on the run again)"
            ),
            Self::NoPart { name, available } => write!(
                f,
                "the run has no part `{name}`; it has {}",
                available.join(", ")
            ),
            Self::NoMap { part, quantity } => write!(f, "the run has no {quantity} map for {part}"),
        }
    }
}

impl std::error::Error for ShowError {}

/// The commands that show the request's maps.
pub fn plan(index: &Value, request: &ShowRequest) -> Result<Vec<Step>, ShowError> {
    if index.get("hotspot").and_then(Value::as_u64) != Some(1) {
        return Err(ShowError::BadIndex(
            "it is not a Hotspot index (version 1)".into(),
        ));
    }
    let run = index
        .get("run")
        .and_then(Value::as_str)
        .unwrap_or("results");
    let parts = index
        .get("parts")
        .and_then(Value::as_array)
        .ok_or_else(|| ShowError::BadIndex("no parts".into()))?;
    let name_of = |p: &Value| {
        p.get("name")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string()
    };

    let chosen: Vec<&Value> = if request.parts.is_empty() {
        parts.iter().collect()
    } else {
        request
            .parts
            .iter()
            .map(|wanted| {
                parts
                    .iter()
                    .find(|p| name_of(p).eq_ignore_ascii_case(wanted))
                    .ok_or_else(|| ShowError::NoPart {
                        name: wanted.clone(),
                        available: parts.iter().map(name_of).collect(),
                    })
            })
            .collect::<Result<_, _>>()?
    };

    let key = request.quantity.key();
    let mut steps = Vec::new();
    for part in chosen {
        let part_name = name_of(part);
        let title = format!("Hotspot: {run} {part_name} ({})", request.quantity.label());
        match request.style {
            Style::Smooth => {
                let file =
                    part.get("smooth")
                        .and_then(Value::as_str)
                        .ok_or_else(|| ShowError::NoMap {
                            part: part_name.clone(),
                            quantity: request.quantity.label(),
                        })?;
                let range = request.range.or_else(|| {
                    let r = part.get("auto_ranges")?.get(key)?.as_array()?;
                    Some((r.first()?.as_f64()?, r.get(1)?.as_f64()?))
                });
                let mut args = json!({
                    "path": format!("{}/{file}", request.maps),
                    "units": "mm",
                    "up": "z",
                    "name": title,
                    "color_by": key,
                    "point_size": 1,
                });
                if let (Some((low, high)), Some(obj)) = (range, args.as_object_mut()) {
                    obj.insert("color_range".into(), json!([low, high]));
                }
                steps.push(Step {
                    command: "pointcloud.insert",
                    args,
                });
            }
            Style::Banded => {
                let file = part
                    .get("banded")
                    .and_then(|b| b.get(key))
                    .and_then(Value::as_str)
                    .ok_or_else(|| ShowError::NoMap {
                        part: part_name.clone(),
                        quantity: request.quantity.label(),
                    })?;
                steps.push(Step { command: "file.insert_mesh", args: json!({"path": format!("{}/{file}", request.maps), "up": "z", "name": title}) });
            }
        }
    }
    Ok(steps)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn index() -> Value {
        json!({
            "hotspot": 1,
            "run": "v8r90_front",
            "parts": [
                {"name": "PETG", "smooth": "petg.ply", "banded": {"von_mises": "petg-von_mises-bands.glb"}, "auto_ranges": {"von_mises": [0.0, 1.2]}},
                {"name": "PINE", "smooth": "pine.ply", "banded": {}, "auto_ranges": {}}
            ]
        })
    }

    fn request(style: Style) -> ShowRequest {
        ShowRequest {
            maps: "grant:runs/v8r90_front/hotspot".into(),
            parts: vec!["petg".into()],
            quantity: Plot::VonMises,
            style,
            range: None,
        }
    }

    #[test]
    fn smooth_uses_the_auto_range() {
        let steps = plan(&index(), &request(Style::Smooth)).unwrap();
        assert_eq!(steps.len(), 1);
        assert_eq!(steps[0].command, "pointcloud.insert");
        assert_eq!(
            steps[0].args["path"],
            "grant:runs/v8r90_front/hotspot/petg.ply"
        );
        assert_eq!(steps[0].args["color_by"], "von_mises");
        assert_eq!(steps[0].args["color_range"], json!([0.0, 1.2]));
        assert_eq!(
            steps[0].args["name"],
            "Hotspot: v8r90_front PETG (von Mises stress)"
        );
    }

    #[test]
    fn a_fixed_range_wins() {
        let mut r = request(Style::Smooth);
        r.range = Some((0.0, 7.0));
        assert_eq!(
            plan(&index(), &r).unwrap()[0].args["color_range"],
            json!([0.0, 7.0])
        );
    }

    #[test]
    fn banded_inserts_the_quantitys_mesh() {
        let steps = plan(&index(), &request(Style::Banded)).unwrap();
        assert_eq!(steps[0].command, "file.insert_mesh");
        assert_eq!(
            steps[0].args["path"],
            "grant:runs/v8r90_front/hotspot/petg-von_mises-bands.glb"
        );
        assert_eq!(steps[0].args["up"], "z");
    }

    #[test]
    fn all_parts_when_none_named() {
        let mut r = request(Style::Smooth);
        r.parts.clear();
        assert_eq!(plan(&index(), &r).unwrap().len(), 2);
    }

    #[test]
    fn mistakes_are_explained() {
        let mut r = request(Style::Smooth);
        r.parts = vec!["oak".into()];
        let e = plan(&index(), &r).unwrap_err();
        assert!(e.to_string().contains("PETG, PINE"), "{e}");
        let mut r = request(Style::Banded);
        r.parts = vec!["pine".into()];
        assert!(matches!(plan(&index(), &r), Err(ShowError::NoMap { .. })));
        assert!(matches!(
            plan(&json!({"parts": []}), &request(Style::Smooth)),
            Err(ShowError::BadIndex(_))
        ));
    }
}
