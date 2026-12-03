# Spike findings (SFEA-1)

SolidCraft 0.53.0, plugin WIT `craft:plugin@0.2.0` (copied from the `v0.53.0` tag), 3 December 2026.

## Answers to the brief's questions

| # | Question | Answer |
|---|---|---|
| 1 | Where is the SDK? | `tangency-labs/solidcraft`: WIT at `crates/craft-plugin/wit/plugin.wit`, guide at `docs/book/src/dev/plugins.md`, reference `docs/plugins.md`, examples in `docs/book/plugin-examples`. Rust + `wit-bindgen` 0.63, `wasm32-unknown-unknown`, `wasm-tools component new`. `solidcraft-cli plugin check` / `plugin test` check and test a package. |
| 2 | Coloured meshes? | No command builds a mesh from data. A plugin inserts files: `file.insert_mesh` (glTF: **each material becomes its body's appearance**, linear `baseColorFactor` shown as sRGB, body names kept, positions exact with `up: "z"`) or `pointcloud.insert` (PLY with faces: triangles plus per-vertex colours and any per-vertex property, coloured by `color_by` with a `color_range`). Checked by eye (headless `solidcraft-cli snapshot` renders blank on this Mac): glTF `COLOR_0` is **ignored** (the triangle shows its material grey), but a PLY point cloud with faces draws as a **smooth shaded surface** coloured by SolidCraft's ramp over the chosen property. |
| 2b | **Write and insert in one run?** | **No.** Plugin file writes are staged until the run succeeds, so `file.insert_mesh` on `grant:maps/…` written in the same run fails with "No such file or directory", and a failed command fails the whole run even when the plugin catches it. (`plugin test` case `tests/spike-insert.json`.) |
| 3 | Read a second file / a folder? | Yes: a `"format": "directory"` field with `"x-solidcraft-grant": "read"` lets the run read any file under the folder the user picked (`folders.read/size/resolve`, world `command-with-folders`, capability `folders@0.1`). Input-only commands (`file.insert_mesh`, `pointcloud.insert`) may also read from **read-only** install grants. |
| 4 | Limits | Fuel up to 1e11, memory up to 4 GiB with the user's approval (default ceiling 128 MiB), command deadline 30 s by default, 1 MiB per read, 1 GiB read per run. |
| 5 | Legend in a panel? | Panels use theme colour roles only (`series-1…8`), never RGB, so a legend can't match the map's colours exactly. Band ranges go in body names instead (shown in the browser). |

Also: generated bindings need `unsafe`; the plugin crate confines it to one `bindings` module
(`unsafe_code = "deny"`, allowed there only). The libraries keep `forbid`.

## Two outputs

- **Smooth (default):** a PLY point cloud with faces, one per part, carrying every quantity as a
  vertex property (von Mises, max principal, displacement…). `pointcloud.edit` switches
  `color_by` and `color_range` live, with no re-processing. Not a body: it can't be selected
  as geometry or exported as one.
- **Banded:** glTF, one mesh body per band, its range in the body name, coloured by material.
  Real bodies: selectable, measurable, exportable.

## Consequence for the design

Because a run can't insert what it just wrote, the processing moves out of the sandbox:

- The native `hotspot` CLI (also the analysis runner, SFEA-10) reads `.frd` + `.inp`, builds the
  surface and colours, and writes map files into the run folder (`<run>/hotspot/…`).
- The plugin is the button: pick a run and a quantity, insert the prepared file with
  `file.insert_mesh` / `pointcloud.insert` from the read-only `runs` grant.
- The shared crates are unchanged; only where they run moves. Inside SolidCraft (if adopted)
  the same library code would run natively, without the sandbox at all.

Worth raising upstream: letting input-only commands read the run's own staged files would let a
sandboxed plugin build and insert in one step.
