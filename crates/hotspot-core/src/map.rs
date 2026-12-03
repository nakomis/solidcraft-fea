//! Heat maps: a part's skin with every plotted quantity at its vertices, ready to write as a
//! smooth map (one mesh, values per vertex) or a banded one (one mesh per colour band).

use crate::mesh::{ColouredMesh, Rgb};
use crate::model::ResultModel;
use crate::quantities::Plot;
use crate::surface::outer_surface;
use std::collections::HashMap;
use std::fmt;

/// What to map.
#[derive(Debug, Clone, PartialEq)]
pub struct MapOptions {
    /// Parts to include (indices into the model's parts); empty for all.
    pub parts: Vec<usize>,
    /// Move each vertex by this many times its displacement (0 for the undeformed shape).
    pub deform_scale: f64,
}

impl Default for MapOptions {
    fn default() -> Self {
        Self {
            parts: Vec::new(),
            deform_scale: 0.0,
        }
    }
}

/// A surface with values: the common input of both map styles.
#[derive(Debug, Clone, PartialEq)]
pub struct SurfaceMap {
    pub name: String,
    pub positions_mm: Vec<[f32; 3]>,
    pub triangles: Vec<[u32; 3]>,
    /// Every quantity the model has, one value per vertex.
    pub values: Vec<(Plot, Vec<f32>)>,
    pub stress_unit: String,
    pub length_unit: String,
}

/// Why a map can't be made.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MapError {
    /// The chosen parts have no surface (no elements chosen).
    NoSurface,
    /// The model has no data for the requested quantity.
    NoData(Plot),
    /// The surface is too large for 32-bit indices.
    TooLarge,
}

impl fmt::Display for MapError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoSurface => write!(f, "the chosen parts have no elements"),
            Self::NoData(p) => write!(f, "the results have no {}", p.label()),
            Self::TooLarge => write!(f, "the surface is too large to write"),
        }
    }
}

impl std::error::Error for MapError {}

/// Builds the skin of the chosen parts with all quantities at its vertices.
pub fn surface_map(
    model: &ResultModel,
    name: &str,
    options: &MapOptions,
) -> Result<SurfaceMap, MapError> {
    let surface = outer_surface(model, &options.parts);
    if surface.triangles.is_empty() {
        return Err(MapError::NoSurface);
    }
    let nodes = surface.nodes();
    let vertex_of: HashMap<usize, u32> = nodes
        .iter()
        .enumerate()
        .map(|(v, &n)| u32::try_from(v).map(|v| (n, v)))
        .collect::<Result<_, _>>()
        .map_err(|_| MapError::TooLarge)?;

    let displacement = (options.deform_scale != 0.0)
        .then(|| model.last(&crate::model::Quantity::Displacement))
        .flatten();
    let positions_mm = nodes
        .iter()
        .map(|&n| {
            let p = model.positions.get(n).copied().unwrap_or_default();
            let u = displacement
                .and_then(|d| d.at(n))
                .unwrap_or(&[0.0, 0.0, 0.0]);
            let mut out = [0.0f32; 3];
            for ((o, &c), &d) in out
                .iter_mut()
                .zip(&p)
                .zip(u.iter().chain(std::iter::repeat(&0.0)))
            {
                *o = (c + options.deform_scale * d) as f32;
            }
            out
        })
        .collect();
    let triangles = surface
        .triangles
        .iter()
        .map(|t| t.map(|n| vertex_of.get(&n).copied().unwrap_or(0)))
        .collect();
    let values = Plot::ALL
        .into_iter()
        .filter_map(|plot| {
            let at_nodes = plot.at_nodes(model)?;
            Some((
                plot,
                nodes
                    .iter()
                    .map(|&n| at_nodes.get(n).copied().flatten().unwrap_or(0.0) as f32)
                    .collect(),
            ))
        })
        .collect();
    Ok(SurfaceMap {
        name: name.to_string(),
        positions_mm,
        triangles,
        values,
        stress_unit: model.units.stress.clone(),
        length_unit: model.units.length.clone(),
    })
}

/// The range a map's colours run over.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Range {
    pub low: f32,
    pub high: f32,
}

impl Range {
    /// From the values, leaving out the top (and, for signed quantities, bottom) `clip`
    /// fraction: FEA peaks at fixed supports and bonded edges are idealisations, and one spike
    /// would otherwise wash out the whole map. `clip` 0.01 keeps 99 %.
    pub fn auto(values: &[f32], clip: f32) -> Option<Self> {
        let mut sorted: Vec<f32> = values.iter().copied().filter(|v| v.is_finite()).collect();
        if sorted.is_empty() {
            return None;
        }
        sorted.sort_by(f32::total_cmp);
        let at = |q: f32| {
            sorted
                .get(((sorted.len() - 1) as f32 * q).round() as usize)
                .copied()
        };
        let signed =
            sorted.first().is_some_and(|&v| v < 0.0) && sorted.last().is_some_and(|&v| v > 0.0);
        let clip = clip.clamp(0.0, 0.5);
        let low = if signed { at(clip)? } else { at(0.0)? };
        let high = at(1.0 - clip)?;
        Some(if high > low {
            Self { low, high }
        } else {
            Self {
                low,
                high: low + 1.0,
            }
        })
    }

    /// Where `value` sits, 0 at `low` to 1 at `high`, clamped.
    pub fn t(self, value: f32) -> f32 {
        ((value - self.low) / (self.high - self.low)).clamp(0.0, 1.0)
    }
}

/// The colour scale, blue (low) through cyan, green and yellow to red (high), in sRGB.
pub fn palette(t: f32) -> Rgb {
    const STOPS: [(f32, Rgb); 5] = [
        (0.0, [0.16, 0.24, 0.80]),
        (0.25, [0.10, 0.65, 0.92]),
        (0.5, [0.20, 0.78, 0.30]),
        (0.75, [0.98, 0.82, 0.10]),
        (1.0, [0.88, 0.12, 0.06]),
    ];
    let t = t.clamp(0.0, 1.0);
    for pair in STOPS.windows(2) {
        if let [(t0, c0), (t1, c1)] = pair
            && t <= *t1
        {
            let f = (t - t0) / (t1 - t0);
            let mut out = *c0;
            for (o, (&a, &b)) in out.iter_mut().zip(c0.iter().zip(c1)) {
                *o = a + f * (b - a);
            }
            return out;
        }
    }
    STOPS.last().map(|s| s.1).unwrap_or([1.0, 0.0, 0.0])
}

impl SurfaceMap {
    fn values_of(&self, plot: Plot) -> Option<&[f32]> {
        self.values
            .iter()
            .find(|(p, _)| *p == plot)
            .map(|(_, v)| v.as_slice())
    }

    fn unit(&self, plot: Plot) -> &str {
        if plot.is_stress() {
            &self.stress_unit
        } else {
            &self.length_unit
        }
    }

    /// One mesh with every quantity per vertex, coloured by `plot` over `range`.
    pub fn smooth(&self, plot: Plot, range: Range) -> Result<ColouredMesh, MapError> {
        let values = self.values_of(plot).ok_or(MapError::NoData(plot))?;
        Ok(ColouredMesh {
            name: self.name.clone(),
            positions_mm: self.positions_mm.clone(),
            triangles: self.triangles.clone(),
            vertex_colours: Some(values.iter().map(|&v| palette(range.t(v))).collect()),
            vertex_values: self
                .values
                .iter()
                .map(|(p, v)| (p.key().to_string(), v.clone()))
                .collect(),
            base_colour: [0.7, 0.7, 0.7],
        })
    }

    /// One mesh per colour band of `plot` over `range`, each triangle in the band of its mean
    /// value, named after the band's range (`2.10–2.80 MPa`). Empty bands are left out.
    pub fn banded(
        &self,
        plot: Plot,
        range: Range,
        bands: usize,
    ) -> Result<Vec<ColouredMesh>, MapError> {
        let values = self.values_of(plot).ok_or(MapError::NoData(plot))?;
        let bands = bands.clamp(2, 32);
        let step = (range.high - range.low) / bands as f32;
        let decimals = decimals_for(step);
        let unit = self.unit(plot);

        let mut members: Vec<Vec<[u32; 3]>> = vec![Vec::new(); bands];
        for tri in &self.triangles {
            let mean = tri
                .iter()
                .map(|&v| values.get(v as usize).copied().unwrap_or(0.0))
                .sum::<f32>()
                / 3.0;
            let band = ((range.t(mean) * bands as f32) as usize).min(bands - 1);
            if let Some(m) = members.get_mut(band) {
                m.push(*tri);
            }
        }

        let mut meshes = Vec::new();
        for (band, tris) in members.into_iter().enumerate() {
            if tris.is_empty() {
                continue;
            }
            let lo = range.low + step * band as f32;
            let hi = lo + step;
            let name = match band {
                0 => format!("{} ≤ {hi:.decimals$} {unit}", plot.label()),
                b if b == bands - 1 => format!("{} ≥ {lo:.decimals$} {unit}", plot.label()),
                _ => format!("{} {lo:.decimals$}–{hi:.decimals$} {unit}", plot.label()),
            };
            meshes.push(compact(
                name,
                &self.positions_mm,
                &tris,
                palette((band as f32 + 0.5) / bands as f32),
            ));
        }
        Ok(meshes)
    }
}

/// Enough decimals to tell neighbouring band edges apart.
fn decimals_for(step: f32) -> usize {
    if !(step > 0.0) {
        return 2;
    }
    ((-step.log10()).ceil() as i32 + 1).clamp(0, 6) as usize
}

/// A mesh holding only the vertices its triangles use.
fn compact(
    name: String,
    positions: &[[f32; 3]],
    triangles: &[[u32; 3]],
    colour: Rgb,
) -> ColouredMesh {
    let mut remap: HashMap<u32, u32> = HashMap::new();
    let mut positions_mm = Vec::new();
    let triangles = triangles
        .iter()
        .map(|t| {
            t.map(|v| {
                *remap.entry(v).or_insert_with(|| {
                    positions_mm.push(positions.get(v as usize).copied().unwrap_or_default());
                    (positions_mm.len() - 1) as u32
                })
            })
        })
        .collect();
    ColouredMesh {
        name,
        positions_mm,
        triangles,
        vertex_colours: None,
        vertex_values: Vec::new(),
        base_colour: colour,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Field, Quantity, Step};
    use crate::surface::tests::cube_of_tet10s;

    /// The cube with sxx = 10 z (so von Mises = 10 z) and uz = -0.1 z.
    fn loaded_cube() -> ResultModel {
        let mut m = cube_of_tet10s(10.0);
        let n = m.positions.len();
        let mut s = Field::nodal(Quantity::Stress, n);
        let mut d = Field::nodal(Quantity::Displacement, n);
        for (i, p) in m.positions.iter().enumerate() {
            s.values[i * 6] = p[2];
            d.values[i * 3 + 2] = -0.1 * p[2];
            s.defined[i] = true;
            d.defined[i] = true;
        }
        m.steps.push(Step {
            number: 1,
            value: 1.0,
            fields: vec![d, s],
        });
        m
    }

    #[test]
    fn map_carries_every_quantity() {
        let map = surface_map(&loaded_cube(), "cube", &MapOptions::default()).unwrap();
        assert_eq!(map.triangles.len(), 48);
        assert_eq!(map.positions_mm.len(), 26);
        let keys: Vec<&str> = map.values.iter().map(|(p, _)| p.key()).collect();
        assert_eq!(
            keys,
            [
                "von_mises",
                "max_principal",
                "min_principal",
                "displacement",
                "displacement_z"
            ]
        );
        let smooth = map
            .smooth(
                Plot::VonMises,
                Range {
                    low: 0.0,
                    high: 10.0,
                },
            )
            .unwrap();
        assert_eq!(smooth.validate(), Ok(()));
        assert_eq!(smooth.vertex_values.len(), 5);
    }

    #[test]
    fn deformation_moves_the_top_down() {
        let map = surface_map(
            &loaded_cube(),
            "cube",
            &MapOptions {
                parts: vec![],
                deform_scale: 2.0,
            },
        )
        .unwrap();
        let top = map
            .positions_mm
            .iter()
            .map(|p| p[2])
            .fold(f32::MIN, f32::max);
        assert!((top - (10.0 - 2.0 * 1.0)).abs() < 1e-5, "{top}");
    }

    #[test]
    fn bands_split_by_height() {
        let map = surface_map(&loaded_cube(), "cube", &MapOptions::default()).unwrap();
        let bands = map
            .banded(
                Plot::VonMises,
                Range {
                    low: 0.0,
                    high: 10.0,
                },
                4,
            )
            .unwrap();
        assert!(bands.len() >= 3);
        assert!(bands.iter().all(|b| b.validate().is_ok()));
        assert_eq!(bands.iter().map(|b| b.triangles.len()).sum::<usize>(), 48);
        assert!(
            bands[0].name.starts_with("von Mises stress ≤ 2.5"),
            "{}",
            bands[0].name
        );
        assert!(bands.last().unwrap().name.contains("≥ 7.5 MPa"));
        // Bottom band is bluer than the top band.
        assert!(bands[0].base_colour[2] > bands.last().unwrap().base_colour[2]);
    }

    #[test]
    fn auto_range_clips_spikes() {
        let mut values: Vec<f32> = (0..100).map(|i| i as f32 / 10.0).collect();
        values.push(1000.0);
        let r = Range::auto(&values, 0.01).unwrap();
        assert_eq!(r.low, 0.0);
        assert!(r.high < 11.0, "{r:?}");
        let signed = Range::auto(&[-500.0, -1.0, 0.0, 1.0, 2.0, 400.0], 0.2).unwrap();
        assert_eq!((signed.low, signed.high), (-1.0, 2.0));
        assert!(Range::auto(&[], 0.01).is_none());
        assert_eq!(Range::auto(&[3.0, 3.0], 0.0).unwrap().high, 4.0);
    }

    #[test]
    fn palette_runs_blue_to_red() {
        assert!(palette(0.0)[2] > 0.7 && palette(1.0)[0] > 0.8);
        assert_eq!(palette(-1.0), palette(0.0));
        assert_eq!(palette(2.0), palette(1.0));
    }

    #[test]
    fn missing_quantity_is_an_error() {
        let mut m = cube_of_tet10s(1.0);
        m.steps.clear();
        let map = surface_map(&m, "cube", &MapOptions::default()).unwrap();
        assert_eq!(
            map.smooth(
                Plot::VonMises,
                Range {
                    low: 0.0,
                    high: 1.0
                }
            ),
            Err(MapError::NoData(Plot::VonMises))
        );
        assert_eq!(
            surface_map(
                &m,
                "x",
                &MapOptions {
                    parts: vec![7],
                    deform_scale: 0.0
                }
            ),
            Err(MapError::NoSurface)
        );
    }
}
