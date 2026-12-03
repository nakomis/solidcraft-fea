//! Reads CalculiX `.frd` results (ASCII, short or long form) into Hotspot's [`ResultModel`].
//!
//! Clean-room: written from the CalculiX GraphiX manual's *Result Format* chapter and from sample
//! files, never from CalculiX, CGX or FreeCAD source. See `docs/formats/frd.md`.
//!
//! Parts come from the materials: the header's `1UMAT` lines name them and every element carries
//! its material number, so no `.inp` is needed.

use hotspot_core::model::{
    Element, ElementKind, Field, Part, Quantity, ReadError, ResultModel, ResultReader, Step,
};
use std::collections::{BTreeMap, HashMap};
use std::io::BufRead;

/// The CalculiX `.frd` reader.
#[derive(Debug, Default, Clone, Copy)]
pub struct FrdReader;

impl ResultReader for FrdReader {
    fn name(&self) -> &'static str {
        "calculix-frd"
    }

    fn sniff(&self, head: &[u8]) -> bool {
        head.starts_with(b"    1C")
    }

    fn read(&self, input: &mut dyn BufRead) -> Result<ResultModel, ReadError> {
        Parser::default().run(input)
    }
}

/// Short (0) or long (1) ASCII; binary (2) is refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Form {
    Short,
    Long,
}

impl Form {
    fn from_flag(flag: i64, line: usize) -> Result<Self, ReadError> {
        match flag {
            0 => Ok(Self::Short),
            1 => Ok(Self::Long),
            2 => Err(ReadError::Unsupported(
                "binary .frd results (write them in ASCII: *NODE FILE without OUTPUT=…BINARY)"
                    .into(),
            )),
            other => Err(invalid(line, format!("unknown format flag {other}"))),
        }
    }

    /// Width of an entity number in a data line.
    fn id_width(self) -> usize {
        match self {
            Self::Short => 5,
            Self::Long => 10,
        }
    }
}

/// One `-5` component of the current dataset.
#[derive(Debug, Clone)]
struct Component {
    name: String,
    index1: i64,
    index2: i64,
    /// Whether the file carries a data column for it (exist flag 0 or 2).
    stored: bool,
}

/// The dataset being read: what it is and its values so far.
#[derive(Debug)]
struct Dataset {
    name: String,
    components: Vec<Component>,
    form: Form,
    /// For each stored column, its slot in the canonical quantity (or `None` to drop it).
    slots: Vec<Option<usize>>,
    field: Field,
    current: Option<(usize, usize)>, // (node index, columns filled so far)
}

#[derive(Debug, PartialEq, Eq)]
enum Block {
    None,
    Nodes(Form),
    Elements(Form),
    Results,
}

#[derive(Default)]
struct Parser {
    model: ResultModel,
    node_index: HashMap<u64, usize>,
    materials: BTreeMap<i64, String>,
    part_of_material: HashMap<i64, usize>,
    pending_element: Option<(u64, ElementKind, i64, Vec<usize>)>,
    step_number: u32,
    step_value: f64,
    dataset: Option<Dataset>,
    result_form: Option<Form>,
}

impl Parser {
    fn run(mut self, input: &mut dyn BufRead) -> Result<ResultModel, ReadError> {
        let mut block = Block::None;
        let mut buf = String::new();
        let mut line_no = 0usize;
        let mut saw_end = false;
        loop {
            buf.clear();
            let read = input
                .read_line(&mut buf)
                .map_err(|e| ReadError::Io(e.to_string()))?;
            if read == 0 {
                break;
            }
            line_no += 1;
            let line = buf.trim_end_matches(['\n', '\r']);
            let key = col(line, 1, 5).trim();
            let code = col(line, 6, 1);

            match (key, code) {
                ("9999", _) => {
                    saw_end = true;
                    break;
                }
                ("1", "C") => {}
                ("1", "U") => self.user_header(line),
                ("1", "P") => self.parameter(line),
                ("2", "C") => {
                    block = Block::Nodes(Form::from_flag(int(col(line, 74, 2), line_no)?, line_no)?)
                }
                ("3", "C") => {
                    block =
                        Block::Elements(Form::from_flag(int(col(line, 74, 2), line_no)?, line_no)?)
                }
                ("100", "C") => {
                    self.result_header(line, line_no)?;
                    block = Block::Results;
                }
                _ => {
                    let record = col(line, 2, 2);
                    match (record, &block) {
                        ("-3", Block::Elements(_)) => {
                            self.finish_element(line_no)?;
                            block = Block::None;
                        }
                        ("-3", Block::Results) => {
                            self.finish_dataset(line_no)?;
                            block = Block::None;
                        }
                        ("-3", _) => block = Block::None,
                        ("-1", Block::Nodes(form)) => self.node(line, *form, line_no)?,
                        ("-1", Block::Elements(form)) => self.element(line, *form, line_no)?,
                        ("-2", Block::Elements(form)) => {
                            self.element_nodes(line, *form, line_no)?
                        }
                        ("-4", Block::Results) => self.dataset_header(line, line_no)?,
                        ("-5", Block::Results) => self.component(line, line_no)?,
                        ("-1" | "-2", Block::Results) => {
                            self.result_line(line, record == "-1", line_no)?
                        }
                        ("-6", Block::Results) => {}
                        ("", _) if line.trim().is_empty() => {}
                        _ => {
                            return Err(invalid(
                                line_no,
                                format!(
                                    "unexpected record `{}`",
                                    line.chars().take(12).collect::<String>().trim()
                                ),
                            ));
                        }
                    }
                }
            }
        }
        if !saw_end {
            return Err(ReadError::Invalid {
                line: Some(line_no),
                reason: "the file ends before its 9999 end record (truncated?)".into(),
            });
        }
        if self.model.positions.is_empty() {
            return Err(ReadError::Invalid {
                line: None,
                reason: "no nodes".into(),
            });
        }
        Ok(self.model)
    }

    /// `    1UMAT    2PETG`: material number then name.
    fn user_header(&mut self, line: &str) {
        if col(line, 7, 3) == "MAT"
            && let Ok(n) = col(line, 10, 5).trim().parse::<i64>()
        {
            self.materials
                .insert(n, col(line, 15, 66).trim().to_string());
        }
    }

    /// `    1PSTEP   n …`: remembers the step number for the next results block.
    fn parameter(&mut self, line: &str) {
        let text = col(line, 7, 66);
        let mut words = text.split_whitespace();
        if words.next() == Some("STEP")
            && let Some(n) = words.next().and_then(|w| w.parse().ok())
        {
            self.step_number = n;
        }
    }

    fn node(&mut self, line: &str, form: Form, line_no: usize) -> Result<(), ReadError> {
        let w = form.id_width();
        let id = id(col(line, 4, w), line_no)?;
        let mut xyz = [0.0; 3];
        for (i, v) in xyz.iter_mut().enumerate() {
            *v = float(col(line, 4 + w + 12 * i, 12), line_no)?;
        }
        if self
            .node_index
            .insert(id, self.model.positions.len())
            .is_some()
        {
            return Err(invalid(line_no, format!("node {id} is defined twice")));
        }
        self.model.positions.push(xyz);
        self.model.node_ids.push(id);
        Ok(())
    }

    fn element(&mut self, line: &str, form: Form, line_no: usize) -> Result<(), ReadError> {
        self.finish_element(line_no)?;
        let w = form.id_width();
        let number = id(col(line, 4, w), line_no)?;
        let kind = match int(col(line, 4 + w, 5), line_no)? {
            3 => ElementKind::Tet4,
            6 => ElementKind::Tet10,
            other => {
                return Err(ReadError::Unsupported(format!(
                    "element type {other} (element {number}); Hotspot reads 4- and 10-node tetrahedra"
                )));
            }
        };
        let material = int(col(line, 4 + w + 10, 5), line_no)?;
        self.pending_element = Some((
            number,
            kind,
            material,
            Vec::with_capacity(kind.node_count()),
        ));
        Ok(())
    }

    fn element_nodes(&mut self, line: &str, form: Form, line_no: usize) -> Result<(), ReadError> {
        let w = form.id_width();
        let Some((number, kind, _, nodes)) = self.pending_element.as_mut() else {
            return Err(invalid(
                line_no,
                "element nodes with no element record before them",
            ));
        };
        let mut start = 4;
        while nodes.len() < kind.node_count() {
            let text = col(line, start, w);
            if text.trim().is_empty() {
                break;
            }
            let node = id(text, line_no)?;
            let index = *self.node_index.get(&node).ok_or_else(|| {
                invalid(
                    line_no,
                    format!("element {number} names node {node}, which is not defined"),
                )
            })?;
            nodes.push(index);
            start += w;
        }
        Ok(())
    }

    fn finish_element(&mut self, line_no: usize) -> Result<(), ReadError> {
        let Some((id, kind, material, nodes)) = self.pending_element.take() else {
            return Ok(());
        };
        if nodes.len() != kind.node_count() {
            return Err(invalid(
                line_no,
                format!(
                    "element {id} has {} nodes, a {kind:?} needs {}",
                    nodes.len(),
                    kind.node_count()
                ),
            ));
        }
        let part = self.part_for(material);
        self.model.elements.push(Element {
            id,
            kind,
            nodes,
            part,
        });
        Ok(())
    }

    fn part_for(&mut self, material: i64) -> usize {
        if let Some(&p) = self.part_of_material.get(&material) {
            return p;
        }
        let name = self
            .materials
            .get(&material)
            .cloned()
            .unwrap_or_else(|| format!("material {material}"));
        self.model.parts.push(Part { name });
        let p = self.model.parts.len() - 1;
        self.part_of_material.insert(material, p);
        p
    }

    fn result_header(&mut self, line: &str, line_no: usize) -> Result<(), ReadError> {
        self.step_value = col(line, 13, 12).trim().parse().unwrap_or(0.0);
        self.result_form = Some(Form::from_flag(int(col(line, 74, 2), line_no)?, line_no)?);
        Ok(())
    }

    fn dataset_header(&mut self, line: &str, line_no: usize) -> Result<(), ReadError> {
        let name = col(line, 6, 8).trim().to_string();
        let irtype = int(col(line, 19, 5), line_no).unwrap_or(1);
        if irtype != 1 {
            return Err(ReadError::Unsupported(format!(
                "dataset {name}: material-dependent nodal results (type {irtype})"
            )));
        }
        let form = self
            .result_form
            .ok_or_else(|| invalid(line_no, "dataset with no 100C header before it"))?;
        let nodes = self.model.positions.len();
        self.dataset = Some(Dataset {
            name,
            components: Vec::new(),
            form,
            slots: Vec::new(),
            field: Field::nodal(Quantity::Displacement, nodes),
            current: None,
        });
        Ok(())
    }

    fn component(&mut self, line: &str, line_no: usize) -> Result<(), ReadError> {
        let ds = self
            .dataset
            .as_mut()
            .ok_or_else(|| invalid(line_no, "component with no dataset"))?;
        let name = col(line, 6, 8).trim().to_string();
        let index1 = int(col(line, 24, 5), line_no).unwrap_or(0);
        let index2 = int(col(line, 29, 5), line_no).unwrap_or(0);
        let exist = int(col(line, 34, 5), line_no).unwrap_or(0);
        ds.components.push(Component {
            name,
            index1,
            index2,
            stored: exist != 1,
        });
        // Decide the dataset's quantity once all components are known: re-done on each.
        let (quantity, slots) = classify(&ds.name, &ds.components);
        ds.field = Field::nodal(quantity, self.model.positions.len());
        ds.slots = slots;
        Ok(())
    }

    fn result_line(&mut self, line: &str, first: bool, line_no: usize) -> Result<(), ReadError> {
        let ds = self
            .dataset
            .as_mut()
            .ok_or_else(|| invalid(line_no, "result values with no dataset"))?;
        let w = ds.form.id_width();
        if first {
            let node = id(col(line, 4, w), line_no)?;
            let index = *self.node_index.get(&node).ok_or_else(|| {
                invalid(
                    line_no,
                    format!("results for node {node}, which is not defined"),
                )
            })?;
            ds.current = Some((index, 0));
        }
        let Some((index, filled)) = ds.current.as_mut() else {
            return Err(invalid(
                line_no,
                "a continuation line with no node line before it",
            ));
        };
        let per_node = ds.field.quantity.component_count();
        for k in 0..6 {
            let text = col(line, 4 + w + 12 * k, 12);
            if text.trim().is_empty() {
                break;
            }
            let value = float(text, line_no)?;
            if let Some(Some(slot)) = ds.slots.get(*filled) {
                let at = index
                    .checked_mul(per_node)
                    .and_then(|b| b.checked_add(*slot));
                if let Some(v) = at.and_then(|a| ds.field.values.get_mut(a)) {
                    *v = value;
                }
            }
            *filled += 1;
        }
        if let Some(d) = ds.field.defined.get_mut(*index) {
            *d = true;
        }
        Ok(())
    }

    fn finish_dataset(&mut self, _line_no: usize) -> Result<(), ReadError> {
        let Some(ds) = self.dataset.take() else {
            return Ok(());
        };
        let number = self.step_number;
        let value = self.step_value;
        match self.model.steps.iter_mut().find(|s| s.number == number) {
            Some(step) => step.fields.push(ds.field),
            None => self.model.steps.push(Step {
                number,
                value,
                fields: vec![ds.field],
            }),
        }
        Ok(())
    }
}

/// Works out what a dataset is and where each stored column goes in the canonical order.
fn classify(name: &str, components: &[Component]) -> (Quantity, Vec<Option<usize>>) {
    let stored: Vec<&Component> = components.iter().filter(|c| c.stored).collect();
    let canonical_tensor = |c: &Component| match (c.index1.min(c.index2), c.index1.max(c.index2)) {
        (1, 1) => Some(0),
        (2, 2) => Some(1),
        (3, 3) => Some(2),
        (1, 2) => Some(3),
        (2, 3) => Some(4),
        (1, 3) => Some(5),
        _ => None,
    };
    match name {
        "DISP" if stored.len() == 3 => {
            let slots = stored
                .iter()
                .map(|c| usize::try_from(c.index1 - 1).ok().filter(|&i| i < 3))
                .collect();
            (Quantity::Displacement, slots)
        }
        "STRESS" if stored.len() == 6 => (
            Quantity::Stress,
            stored.iter().map(|c| canonical_tensor(c)).collect(),
        ),
        _ => {
            // Strain conventions (tensor vs engineering shear) aren't stated in the format, so
            // anything but DISP and STRESS is kept under its own name rather than claimed.
            let names: Vec<String> = stored.iter().map(|c| c.name.clone()).collect();
            let slots = (0..names.len()).map(Some).collect();
            (
                Quantity::Other {
                    name: name.to_string(),
                    components: names,
                },
                slots,
            )
        }
    }
}

/// Columns `start..start+len` (1-based), clipped to the line; empty if the line is shorter.
fn col(line: &str, start: usize, len: usize) -> &str {
    let from = start.saturating_sub(1);
    let to = from.saturating_add(len).min(line.len());
    line.get(from..to).unwrap_or("")
}

fn int(text: &str, line: usize) -> Result<i64, ReadError> {
    text.trim()
        .parse()
        .map_err(|_| invalid(line, format!("`{}` is not a whole number", text.trim())))
}

fn id(text: &str, line: usize) -> Result<u64, ReadError> {
    text.trim().parse().map_err(|_| {
        invalid(
            line,
            format!("`{}` is not a node or element number", text.trim()),
        )
    })
}

fn float(text: &str, line: usize) -> Result<f64, ReadError> {
    let v: f64 = text
        .trim()
        .parse()
        .map_err(|_| invalid(line, format!("`{}` is not a number", text.trim())))?;
    if v.is_finite() {
        Ok(v)
    } else {
        Err(invalid(
            line,
            format!("`{}` is not a finite number", text.trim()),
        ))
    }
}

fn invalid(line: usize, reason: impl Into<String>) -> ReadError {
    ReadError::Invalid {
        line: Some(line),
        reason: reason.into(),
    }
}

#[cfg(test)]
mod tests;
