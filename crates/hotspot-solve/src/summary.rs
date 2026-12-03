//! The run summary: the figures people look at first, written as `summary.json`.
//!
//! Engine-neutral: built from the [`ResultModel`] any reader produces, the study, what each
//! support and load acted on, and the reactions the engine reported.

use hotspot_core::model::ResultModel;
use hotspot_core::quantities::Plot;
use hotspot_study::{Extreme, Load, Peak, Quantity, Study};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet, HashMap};

/// What a support or a load ended up acting on.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Selection {
    /// The study's name for it.
    pub name: String,
    /// `support` or `load`.
    pub kind: &'static str,
    /// The mesher's tags of the faces chosen.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub faces: Vec<u64>,
    /// The mesher's tags of the edges chosen.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub edges: Vec<u64>,
    /// Total area of the faces, mm².
    #[serde(skip_serializing_if = "Option::is_none")]
    pub area_mm2: Option<f64>,
    /// Total length of the edges, mm.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub length_mm: Option<f64>,
    /// How many mesh nodes it holds or pushes.
    pub nodes: usize,
    /// The node numbers (not serialised).
    #[serde(skip)]
    pub node_ids: BTreeSet<u64>,
    /// The face elements (loads; not serialised).
    #[serde(skip)]
    pub triangles: Vec<u64>,
}

/// A peak value and where it is.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct PeakValue {
    pub value: f64,
    /// Position of the node, mm.
    pub at: [f64; 3],
    /// The engine's node number.
    pub node: u64,
}

/// The standard figures for one part.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PartSummary {
    /// The part's material.
    pub material: String,
    /// Solid elements in the part.
    pub elements: usize,
    /// Volume of the meshed part, mm³.
    pub volume_mm3: f64,
    /// Mass from that volume and the material's density, g.
    pub mass_g: f64,
    pub von_mises_max: Option<PeakValue>,
    pub max_principal_max: Option<PeakValue>,
    pub min_principal_min: Option<PeakValue>,
    pub displacement_max: Option<PeakValue>,
    pub displacement_z_min: Option<PeakValue>,
}

/// Everything a run reports.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Summary {
    /// Summary format version.
    pub hotspot_summary: u32,
    /// The engine that solved it.
    pub engine: String,
    /// The study's name.
    pub study: String,
    /// Length, force and stress units.
    pub units: BTreeMap<&'static str, String>,
    /// Mesh size.
    pub nodes: usize,
    pub elements: usize,
    /// What each support and load acted on.
    pub selections: Vec<Selection>,
    /// The sum of the loads, N.
    pub applied_load_n: [f64; 3],
    /// The force each support exerts on the model, N.
    pub reactions_n: BTreeMap<String, [f64; 3]>,
    /// Loads plus reactions: should be close to zero.
    pub equilibrium_n: [f64; 3],
    /// Standard figures per part.
    pub parts: BTreeMap<String, PartSummary>,
    /// The study's requested peaks.
    pub peaks: BTreeMap<String, Option<PeakValue>>,
    /// Seconds per stage.
    pub timings_s: BTreeMap<String, f64>,
    /// Files the run wrote, relative to the work folder.
    pub files: BTreeMap<String, String>,
}

/// The [`Plot`] for a study quantity.
pub fn plot(q: Quantity) -> Plot {
    match q {
        Quantity::VonMises => Plot::VonMises,
        Quantity::MaxPrincipal => Plot::MaxPrincipal,
        Quantity::MinPrincipal => Plot::MinPrincipal,
        Quantity::Displacement => Plot::Displacement,
        Quantity::DisplacementZ => Plot::DisplacementZ,
    }
}

/// Inputs to [`summarise`] that come from the engine's run.
#[derive(Debug, Clone, Default)]
pub struct EngineFacts {
    pub engine: String,
    pub selections: Vec<Selection>,
    /// Reactions by support name.
    pub reactions: BTreeMap<String, [f64; 3]>,
    /// Elements and volume per part, in study order.
    pub part_elements: Vec<usize>,
    pub part_volumes: Vec<f64>,
    pub nodes: usize,
    pub elements: usize,
}

/// Builds the summary.
pub fn summarise(study: &Study, model: &ResultModel, facts: EngineFacts) -> Summary {
    let applied = study.loads.iter().fold([0.0; 3], |acc, l| {
        let Load::Force { force, .. } = l;
        [acc[0] + force[0], acc[1] + force[1], acc[2] + force[2]]
    });
    let mut equilibrium = applied;
    for r in facts.reactions.values() {
        for (e, v) in equilibrium.iter_mut().zip(r) {
            *e += v;
        }
    }
    let values: HashMap<Plot, Vec<Option<f64>>> = Plot::ALL
        .iter()
        .filter_map(|p| p.at_nodes(model).map(|v| (*p, v)))
        .collect();
    let mut parts = BTreeMap::new();
    for (i, part) in study.parts.iter().enumerate() {
        let nodes = part_nodes(model, &part.name);
        let peak = |p: Plot, e: Extreme| extreme(model, &values, &nodes, p, e, &|_| true);
        let volume = facts.part_volumes.get(i).copied().unwrap_or(0.0);
        parts.insert(
            part.name.clone(),
            PartSummary {
                material: part.material.name.clone(),
                elements: facts.part_elements.get(i).copied().unwrap_or(0),
                volume_mm3: volume,
                mass_g: volume * part.material.density * 1e-6,
                von_mises_max: peak(Plot::VonMises, Extreme::Max),
                max_principal_max: peak(Plot::MaxPrincipal, Extreme::Max),
                min_principal_min: peak(Plot::MinPrincipal, Extreme::Min),
                displacement_max: peak(Plot::Displacement, Extreme::Max),
                displacement_z_min: peak(Plot::DisplacementZ, Extreme::Min),
            },
        );
    }
    let peaks = study
        .outputs
        .peaks
        .iter()
        .map(|p: &Peak| {
            let nodes = part_nodes(model, &p.part);
            let v = extreme(model, &values, &nodes, plot(p.quantity), p.extreme, &|at| {
                p.admits(at)
            });
            (p.name.clone(), v)
        })
        .collect();
    Summary {
        hotspot_summary: 1,
        engine: facts.engine,
        study: study.name.clone(),
        units: BTreeMap::from([
            ("length", model.units.length.clone()),
            ("force", model.units.force.clone()),
            ("stress", model.units.stress.clone()),
        ]),
        nodes: facts.nodes,
        elements: facts.elements,
        selections: facts.selections,
        applied_load_n: applied,
        reactions_n: facts.reactions,
        equilibrium_n: equilibrium,
        parts,
        peaks,
        timings_s: BTreeMap::new(),
        files: BTreeMap::new(),
    }
}

/// Indices of the nodes of the part called `name` (matched to the results' parts, any case).
fn part_nodes(model: &ResultModel, name: &str) -> BTreeSet<usize> {
    let Some(part) = model.part(name) else {
        return BTreeSet::new();
    };
    model
        .elements
        .iter()
        .filter(|e| e.part == part)
        .flat_map(|e| e.nodes.iter().copied())
        .collect()
}

fn extreme(
    model: &ResultModel,
    values: &HashMap<Plot, Vec<Option<f64>>>,
    nodes: &BTreeSet<usize>,
    plot: Plot,
    which: Extreme,
    admit: &dyn Fn([f64; 3]) -> bool,
) -> Option<PeakValue> {
    let v = values.get(&plot)?;
    let mut best: Option<PeakValue> = None;
    for &n in nodes {
        let (Some(Some(value)), Some(at)) = (v.get(n), model.positions.get(n)) else {
            continue;
        };
        if !admit(*at) {
            continue;
        }
        let better = best.is_none_or(|b| match which {
            Extreme::Max => *value > b.value,
            Extreme::Min => *value < b.value,
        });
        if better {
            best = Some(PeakValue {
                value: *value,
                at: *at,
                node: model.node_ids.get(n).copied().unwrap_or(0),
            });
        }
    }
    best
}

#[cfg(test)]
mod tests {
    use super::*;
    use hotspot_core::model::{Element, ElementKind, Field, Part, Quantity as Q, Step};

    /// Two tetrahedra, one per part, sharing nothing; stress xx = node number, uz = -node.
    fn model() -> ResultModel {
        let mut m = ResultModel::default();
        for i in 0..8u32 {
            let f = f64::from(i);
            m.positions.push([f * 10.0, 0.0, 0.0]);
            m.node_ids.push(u64::from(i) + 1);
        }
        m.parts = vec![
            Part {
                name: "BOARD".into(),
            },
            Part {
                name: "COLLAR".into(),
            },
        ];
        for (k, part) in [(0usize, 0usize), (4, 1)] {
            m.elements.push(Element {
                id: k as u64,
                kind: ElementKind::Tet4,
                nodes: (k..k + 4).collect(),
                part,
            });
        }
        let mut s = Field::nodal(Q::Stress, 8);
        let mut u = Field::nodal(Q::Displacement, 8);
        for i in 0..8 {
            s.values[i * 6] = i as f64;
            s.defined[i] = true;
            u.values[i * 3 + 2] = -(i as f64);
            u.defined[i] = true;
        }
        m.steps.push(Step {
            number: 1,
            value: 1.0,
            fields: vec![s, u],
        });
        m
    }

    fn study() -> Study {
        let mut s = crate::calculix::tests::example();
        s.parts.truncate(2);
        s
    }

    #[test]
    fn per_part_peaks_and_requested_peaks() {
        let facts = EngineFacts {
            engine: "test".into(),
            reactions: BTreeMap::from([("tube".to_string(), [0.0, 0.0, 200.0])]),
            part_elements: vec![1, 1],
            part_volumes: vec![1000.0, 298956.0],
            ..EngineFacts::default()
        };
        let s = summarise(&study(), &model(), facts);
        assert_eq!(s.applied_load_n, [0.0, 0.0, -206.0]);
        assert!((s.equilibrium_n[2] + 6.0).abs() < 1e-9);
        let collar = &s.parts["collar"];
        assert_eq!(collar.material, "PETG");
        assert!((collar.mass_g - 379.67).abs() < 0.01);
        let vm = collar.von_mises_max.unwrap();
        assert_eq!((vm.value, vm.node, vm.at), (7.0, 8, [70.0, 0.0, 0.0]));
        assert_eq!(collar.displacement_z_min.unwrap().value, -7.0);
        assert_eq!(s.parts["board"].max_principal_max.unwrap().value, 3.0);
        assert!(s.parts["board"].min_principal_min.unwrap().value.abs() < 1e-6);
        // Away from the bore: radius > 57 mm keeps x = 60 and 70.
        let away = s.peaks["collar_p1_max_away_from_bore"].unwrap();
        assert_eq!(away.value, 7.0);
        let json = serde_json::to_string(&s).unwrap();
        assert!(json.contains("\"reactions_n\":{\"tube\":[0.0,0.0,200.0]}"));
    }

    #[test]
    fn missing_parts_or_fields_give_no_peak() {
        let mut m = model();
        m.steps.clear();
        let s = summarise(&study(), &m, EngineFacts::default());
        assert!(s.parts["board"].von_mises_max.is_none());
        let mut m = model();
        m.parts[1].name = "OTHER".into();
        let s = summarise(&study(), &m, EngineFacts::default());
        assert!(s.parts["collar"].von_mises_max.is_none());
        assert!(s.peaks["collar_p1_max_away_from_bore"].is_none());
    }
}
