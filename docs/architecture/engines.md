# Engines, readers and the neutral result model

Hotspot shows the results of a finite-element analysis on a SolidCraft design. It never runs a
solver: a SolidCraft plugin is a sandboxed WebAssembly component with no network access and no
way to start a process. Solving happens outside SolidCraft; Hotspot only reads what a solver
wrote. That split is where the engine abstraction lives.

```
solver output ──► reader ──────► ResultModel ──────► surface · quantities · bands · glTF ──► SolidCraft
(.frd + .inp)    (one per        (engine-neutral)    (hotspot-core, knows nothing
                  engine/format)                      about any engine)
```

## Crates

| Crate | Job | Depends on |
|---|---|---|
| `hotspot-core` | The neutral `ResultModel`, the `ResultReader` trait, derived quantities (von Mises, principal stresses, displacement magnitude), outer-surface extraction, colour banding and the glTF writer. Plain Rust: no WebAssembly or SolidCraft types, so `cargo test` runs it natively. | nothing engine-specific |
| `hotspot-frd` | Reads CalculiX's `.frd` (results) and `.inp` (element sets per material) into a `ResultModel`. | `hotspot-core` |
| `hotspot-plugin` | The SolidCraft plugin: WIT bindings, reading the approved folder, picking a reader, writing the glTF, `file.insert_mesh`, `appearance.assign`. Thin. | `hotspot-core`, the readers |

A new engine is a new reader crate implementing `ResultReader`, registered in the plugin. Nothing
downstream changes.

## What the neutral model must pin down

Engines disagree on conventions that silently corrupt a plot if a reader passes them through.
Each reader converts into one canonical form; the model carries the rest explicitly.

| Convention | Canonical form in `ResultModel` |
|---|---|
| Units | Explicit on the model (length, force, stress). CalculiX runs here are mm, N, MPa. |
| Coordinate frame | Global, in the SolidCraft design's world frame, Z up. A reader that knows of a transform applies it. |
| Element types and node order | Canonical types (`Tet4`, `Tet10`, `Hex8`, `Hex20`, …) with one documented corner and mid-side node order. Readers reorder (CalculiX C3D10 and, say, Ansys SOLID187 order mid-side nodes differently). |
| Tensor components | Symmetric tensors as `[xx, yy, zz, xy, yz, zx]`, true (not engineering) shear for strains. |
| Where values live | Each field says `Nodal` (averaged at nodes), `ElementNodal` (per element corner, unaveraged) or `IntegrationPoint`. CalculiX `.frd` gives `Nodal`. |
| Steps and increments | A list of steps, each with a time or load factor and its fields. The default view is the last step. |
| Parts | Element sets with names (from the `.inp` `*ELSET`s for CalculiX). |

## Engines whose formats can't be read freely

Proprietary result formats (Abaqus `.odb`, Ansys `.rst`, Nastran `.op2` in some forms) can only be
read reliably through the vendor's own libraries, under its licence. Those libraries can't run in
the plugin sandbox, and nobody could legally bundle them. For those engines the second seam is a
**neutral file**: a small converter, run by the user under their own licence, writes it, and a
reader for that neutral format feeds `ResultModel`. VTK's `.vtu` is the likely choice (widely
exported; permissively licensed writers such as meshio exist). It is planned, not built: it lands
when a second engine needs it.

## Clean-room rule

The plugin is written to be offered to SolidCraft, whose contributors may not read GPL, LGPL or
AGPL source. So the `.frd` and `.inp` readers are written only from the published file-format
descriptions and from sample files, never from CalculiX's or FreeCAD's reader code. Running
CalculiX or FreeCAD to produce reference results is fine.

## The solving side (SFEA-10)

The input side mirrors the result side: an engine-neutral **study** and one runner per engine.

```
study.json ──► Engine (one per engine) ──► engine files + results ──► reader ──► ResultModel
(hotspot-study) (hotspot-solve)                                                 └► summary.json
```

| Crate | Job |
|---|---|
| `hotspot-study` | The `Study` (serde JSON): parts (material + STEP or primitive geometry), imprints, supports, loads, mesh controls, requested peaks. Faces and edges are chosen by geometric **selectors** evaluated on the mesh; a SolidCraft-reference selector is reserved. This is what a SolidCraft feature would serialise. |
| `hotspot-solve` | The `Engine` trait, the `ToolRunner` seam (real processes, or a fake in tests), tool discovery, the engine-neutral `Summary`, and the first engine, `calculix`: Gmsh `.geo` → Gmsh → `.inp` mesh → Hotspot-written CalculiX deck → `ccx` → `.frd`/`.dat`. |
| `hotspot-cli` | `hotspot solve <study.json> --out <dir>` runs the engine, then `hotspot map` into `<dir>/hotspot`. |

The engine programs are found through `HOTSPOT_GMSH` / `HOTSPOT_CCX`, then the `PATH`, then
FreeCAD's bundle, and always run as separate processes. What the generated files rely on is in
`docs/formats/gmsh-calculix.md`. `cat-pole/fea/scripts/collar_fea.py` (FreeCAD FEM) is the
reference it reproduces: `examples/cat-pole/v8r90_carpet0.5_front.study.json`.

### A Solve button, later

The sandbox can't start a solver, but a plugin can write files into a folder the user approved. So
a later **Solve** command could write a *study request* into a watched folder; a small companion
outside SolidCraft (a watch-folder runner) picks it up, runs the engine and writes the results
beside it, and Hotspot's **Show FEA Results** loads them. The companion is the one piece that would
run outside the sandbox, and it is where per-engine runners (FreeCAD + CalculiX today) would plug in.
