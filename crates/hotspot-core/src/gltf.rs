//! A binary glTF 2.0 (`.glb`) writer for coloured triangle meshes.
//!
//! Written from the Khronos glTF 2.0 specification. Each [`ColouredMesh`] becomes one glTF mesh
//! with its own material (so SolidCraft's Insert Mesh gives it its own appearance) and, when it has
//! them, per-vertex colours as `COLOR_0`. Positions go out in metres, as glTF requires; SolidCraft
//! turns them back into millimetres. Axes are written as they are (Z up): insert with `up: "z"`.

use crate::mesh::{ColouredMesh, MeshError};
use serde_json::{Value, json};

const GLB_MAGIC: u32 = 0x4654_6C67; // "glTF"
const CHUNK_JSON: u32 = 0x4E4F_534A; // "JSON"
const CHUNK_BIN: u32 = 0x004E_4942; // "BIN\0"
const FLOAT: u32 = 5126;
const UNSIGNED_INT: u32 = 5125;
const ARRAY_BUFFER: u32 = 34962;
const ELEMENT_ARRAY_BUFFER: u32 = 34963;

/// Writes the meshes as one `.glb`, one node per mesh, all at the scene's root.
pub fn write_glb(meshes: &[ColouredMesh]) -> Result<Vec<u8>, MeshError> {
    let mut bin: Vec<u8> = Vec::new();
    let mut views: Vec<Value> = Vec::new();
    let mut accessors: Vec<Value> = Vec::new();
    let mut gl_meshes: Vec<Value> = Vec::new();
    let mut materials: Vec<Value> = Vec::new();
    let mut nodes: Vec<Value> = Vec::new();

    for (i, mesh) in meshes.iter().enumerate() {
        mesh.validate()?;
        let (lo, hi) = mesh.bounds_mm().ok_or_else(|| MeshError::Empty {
            mesh: mesh.name.clone(),
        })?;

        let positions: Vec<f32> = mesh
            .positions_mm
            .iter()
            .flatten()
            .map(|mm| mm / 1000.0)
            .collect();
        let position = push_accessor(
            &mut bin,
            &mut views,
            &mut accessors,
            AccessorData::Floats(&positions),
            "VEC3",
            Some((lo, hi)),
            ARRAY_BUFFER,
        );
        let mut attributes = serde_json::Map::new();
        attributes.insert("POSITION".into(), json!(position));

        if let Some(colours) = &mesh.vertex_colours {
            let flat: Vec<f32> = colours
                .iter()
                .flatten()
                .map(|c| c.clamp(0.0, 1.0))
                .collect();
            let colour = push_accessor(
                &mut bin,
                &mut views,
                &mut accessors,
                AccessorData::Floats(&flat),
                "VEC3",
                None,
                ARRAY_BUFFER,
            );
            attributes.insert("COLOR_0".into(), json!(colour));
        }

        let indices: Vec<u32> = mesh.triangles.iter().flatten().copied().collect();
        let index = push_accessor(
            &mut bin,
            &mut views,
            &mut accessors,
            AccessorData::Indices(&indices),
            "SCALAR",
            None,
            ELEMENT_ARRAY_BUFFER,
        );

        let [r, g, b] = mesh.base_colour.map(srgb_to_linear);
        materials.push(json!({
            "name": mesh.name,
            "pbrMetallicRoughness": { "baseColorFactor": [r, g, b, 1.0], "metallicFactor": 0.0, "roughnessFactor": 0.8 },
            "doubleSided": true
        }));
        gl_meshes.push(json!({
            "name": mesh.name,
            "primitives": [{ "attributes": attributes, "indices": index, "material": i, "mode": 4 }]
        }));
        nodes.push(json!({ "name": mesh.name, "mesh": i }));
    }

    let node_ids: Vec<usize> = (0..nodes.len()).collect();
    let document = json!({
        "asset": { "version": "2.0", "generator": "Hotspot (solidcraft-fea)" },
        "scene": 0,
        "scenes": [{ "nodes": node_ids }],
        "nodes": nodes,
        "meshes": gl_meshes,
        "materials": materials,
        "accessors": accessors,
        "bufferViews": views,
        "buffers": [{ "byteLength": bin.len() }]
    });
    assemble(document.to_string().into_bytes(), bin)
}

enum AccessorData<'a> {
    Floats(&'a [f32]),
    Indices(&'a [u32]),
}

/// Appends the data as its own 4-byte-aligned buffer view and returns its accessor's index.
fn push_accessor(
    bin: &mut Vec<u8>,
    views: &mut Vec<Value>,
    accessors: &mut Vec<Value>,
    data: AccessorData<'_>,
    kind: &str,
    bounds_mm: Option<([f32; 3], [f32; 3])>,
    target: u32,
) -> usize {
    pad_to_four(bin, 0);
    let offset = bin.len();
    let (component_type, values) = match data {
        AccessorData::Floats(v) => {
            v.iter()
                .for_each(|x| bin.extend_from_slice(&x.to_le_bytes()));
            (FLOAT, v.len())
        }
        AccessorData::Indices(v) => {
            v.iter()
                .for_each(|x| bin.extend_from_slice(&x.to_le_bytes()));
            (UNSIGNED_INT, v.len())
        }
    };
    let per_element = if kind == "VEC3" { 3 } else { 1 };
    views.push(json!({ "buffer": 0, "byteOffset": offset, "byteLength": bin.len() - offset, "target": target }));
    let mut accessor = serde_json::Map::new();
    accessor.insert("bufferView".into(), json!(views.len() - 1));
    accessor.insert("componentType".into(), json!(component_type));
    accessor.insert("count".into(), json!(values / per_element));
    accessor.insert("type".into(), json!(kind));
    if let Some((lo, hi)) = bounds_mm {
        accessor.insert("min".into(), json!(lo.map(|mm| mm / 1000.0)));
        accessor.insert("max".into(), json!(hi.map(|mm| mm / 1000.0)));
    }
    accessors.push(Value::Object(accessor));
    accessors.len() - 1
}

/// glTF colours are linear; Hotspot's are sRGB.
fn srgb_to_linear(c: f32) -> f32 {
    let c = c.clamp(0.0, 1.0);
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

fn pad_to_four(bytes: &mut Vec<u8>, with: u8) {
    while !bytes.len().is_multiple_of(4) {
        bytes.push(with);
    }
}

fn assemble(mut json_chunk: Vec<u8>, mut bin_chunk: Vec<u8>) -> Result<Vec<u8>, MeshError> {
    pad_to_four(&mut json_chunk, b' ');
    pad_to_four(&mut bin_chunk, 0);
    let too_large = || MeshError::TooLarge { mesh: "glb".into() };
    let json_len = u32::try_from(json_chunk.len()).map_err(|_| too_large())?;
    let bin_len = u32::try_from(bin_chunk.len()).map_err(|_| too_large())?;
    let total = 12u32
        .checked_add(8)
        .and_then(|t| t.checked_add(json_len))
        .and_then(|t| t.checked_add(8))
        .and_then(|t| t.checked_add(bin_len))
        .ok_or_else(too_large)?;

    let mut out = Vec::with_capacity(total as usize);
    for word in [GLB_MAGIC, 2, total, json_len, CHUNK_JSON] {
        out.extend_from_slice(&word.to_le_bytes());
    }
    out.extend_from_slice(&json_chunk);
    for word in [bin_len, CHUNK_BIN] {
        out.extend_from_slice(&word.to_le_bytes());
    }
    out.extend_from_slice(&bin_chunk);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mesh::tests::triangle;

    fn u32_at(bytes: &[u8], at: usize) -> u32 {
        u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap())
    }

    #[test]
    fn header_and_chunks_are_well_formed() {
        let glb = write_glb(&[triangle()]).unwrap();
        assert_eq!(u32_at(&glb, 0), GLB_MAGIC);
        assert_eq!(u32_at(&glb, 4), 2);
        assert_eq!(u32_at(&glb, 8) as usize, glb.len());
        let json_len = u32_at(&glb, 12) as usize;
        assert_eq!(u32_at(&glb, 16), CHUNK_JSON);
        assert_eq!(json_len % 4, 0);
        let doc: Value = serde_json::from_slice(&glb[20..20 + json_len]).unwrap();
        let bin_len = u32_at(&glb, 20 + json_len) as usize;
        assert_eq!(u32_at(&glb, 24 + json_len), CHUNK_BIN);
        assert_eq!(28 + json_len + bin_len, glb.len());
        assert_eq!(
            doc["buffers"][0]["byteLength"].as_u64().unwrap() as usize,
            bin_len
        );

        // Positions in metres, with bounds; colours present; three indices.
        let prim = &doc["meshes"][0]["primitives"][0];
        let pos = &doc["accessors"][prim["attributes"]["POSITION"].as_u64().unwrap() as usize];
        assert_eq!(pos["count"], 3);
        assert_eq!(pos["max"], json!([0.01f32, 0.01f32, 0.005f32]));
        assert!(prim["attributes"]["COLOR_0"].is_u64());
        assert_eq!(
            doc["accessors"][prim["indices"].as_u64().unwrap() as usize]["count"],
            3
        );
    }

    #[test]
    fn one_material_per_mesh() {
        let mut b = triangle();
        b.name = "band 2".into();
        b.vertex_colours = None;
        let glb = write_glb(&[triangle(), b]).unwrap();
        let json_len = u32_at(&glb, 12) as usize;
        let doc: Value = serde_json::from_slice(&glb[20..20 + json_len]).unwrap();
        assert_eq!(doc["materials"].as_array().unwrap().len(), 2);
        assert_eq!(doc["nodes"][1]["name"], "band 2");
        assert!(
            doc["meshes"][1]["primitives"][0]["attributes"]
                .get("COLOR_0")
                .is_none()
        );
    }

    #[test]
    fn an_invalid_mesh_is_an_error() {
        let mut m = triangle();
        m.triangles = vec![[0, 1, 9]];
        assert!(write_glb(&[m]).is_err());
    }
}
