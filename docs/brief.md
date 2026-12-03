# solidcraft-fea — "Hotspot": FEA result heat maps inside SolidCraft

A handover brief from the Claude session that designed the cat-pole collar (`~/repos/nakomis/cat-pole`).
Nothing has been built yet. This folder is not a git repo yet either: if it should become one, use the `/create-repo` skill.

## The idea

SolidCraft has no simulation. For the cat-pole collar, FEA runs outside it, headless:
FreeCAD FEM builds the model, Gmsh meshes it and CalculiX solves it.
So far the results have been boiled down to a handful of numbers (peak stress, sag, screw reactions) in a JSON file.

The goal is to **see** the results on the part in SolidCraft: a colour map of stress (or displacement) on the collar,
in place against the design, so it's obvious where the part is working hard and where plastic can be trimmed.

Proposed plugin name: **Hotspot**. Its first entry would be an importer with a plain label, e.g. "Import CalculiX results (.frd)".
Other candidates considered: FEA Results, Redline, Stress Test, Blush.

## What SolidCraft offers (found via the solidcraft MCP, `find_commands`; developer docs not yet read)

Plugins are **sandboxed WebAssembly components**:

| Command | What it does |
|---|---|
| `plugin.inspect {path}` | Reads a plugin package folder; returns its manifest and an approval hash. Runs no plugin code. |
| `plugin.install {path \| url, dry_run, approval, archive, approve}` | Installs from a `.zip` or a GitHub repo/release. Approval is pinned to a hash from a reviewed dry run. `approve` grants `command_groups`, `folders` (`{name, path, read, write}`), `input_folder`, `fuel`, `memory_mib`. |
| `plugin.run {path, approval, entry, params, preview, ui_event, expected_design}` | Runs an entry. One undo step; any error discards all of its edits. Panels send `ui_event`s (`press`, `select`, `edit`, `change`, …). |
| `plugin.preview` | Called by plugin code. It is true during a dialog's live preview, which runs on a scratch design that is thrown away. |
| `plugin.list`, `plugin.tools {name}` | List installed plugins. Entry kinds are **command, exporter, importer**. Installed entries are also exposed as tools for agents. |
| `storage.list` | Lists the plugins that keep their own data inside the design file. |

Other commands that are useful here:

- `file.insert_mesh {path}` imports `.3mf`, `.stl`, `.obj`, `.ply`, `.glb` or `.gltf` as mesh bodies in a new component. **A glTF file's materials become the bodies' appearances**, and metres in glTF become millimetres.
- `appearance.assign {bodies | faces, color: "#rrggbb", opacity}` colours bodies or individual B-rep faces.

The solidcraft MCP's own guide is at `skill_reference {"skill": "solidcraft-modeling"}` (files `SKILL.md` and `reference.md`). It covers modelling, not plugins.

## Questions to answer first (a spike)

1. **Where is the plugin SDK, and in what language?** Probably the WebAssembly component model, most likely Rust with `wit-bindgen`. Find the WIT interface and an example plugin.
2. **Can a plugin create mesh bodies with per-vertex or per-triangle colour?** If so, it can draw a smooth colour map. If it can only give each body an appearance, the map has to be banded: one mesh body per colour band, 8–12 bands. Banded maps are normal in FEA tools, so that's acceptable.
3. **Can an importer read a second file**, or a whole folder? The `.frd` alone may not be enough (see "Separating the parts" below).
4. **Limits:** the sample `.frd` is 57 MB of ASCII. Check `fuel` and `memory_mib`, and how fast parsing is.
5. **Can a panel show a legend** (colour band → value range)? If not, put the ranges in the band bodies' names.

Build the smallest plugin that answers 1, 2 and 4: one that imports a single coloured triangle, then one that imports a coloured cube from a file.

## Proposed design

### Input

CalculiX writes, in each run's working folder:

- **`Mesh.frd`** (ASCII): node coordinates, elements (second-order tetrahedra, C3D10), and result blocks per step. The blocks are `DISP` (ux, uy, uz) and `STRESS` (sxx, syy, szz, sxy, syz, szx), with values **at the nodes**.
- **`Mesh.inp`**: the solver input. It holds the element sets per material (`*ELSET`) and the fixed node sets. Use it to tell the parts apart.
- `Mesh.dat`: reaction forces (`*NODE PRINT … RF`), already summarised into `result.json` by the cat-pole script.

Units are mm, N and MPa, with Z up. **Coordinates are already in the SolidCraft design's world frame**: the collar STEP is exported in place and the shelf is built in the same coordinates. So an imported map lands exactly on the design body, with no transform needed.

### Separating the parts

The FEA model has three solids bonded together: the pine shelf and backboard, the PETG collar, and (optionally) a carpet layer.
The `.frd` file doesn't say which element belongs to which. The `.inp` does, through its material `*ELSET`s.
There are two options:
- (a) The plugin reads both the `.frd` and the `.inp`.
- (b) The cat-pole FEA script writes a small sidecar file listing the element IDs (or surface triangles) per part.

Prefer (a) if the plugin can read two files. Otherwise do (b): it's a few lines in `collar_fea.py`.

### Processing

1. Parse the nodes, the elements and the last step's `DISP` and `STRESS` blocks.
2. Work out the quantities to plot at each node:
   - von Mises stress;
   - **maximum principal stress**: this is the one that matters for layer-line splitting in printed PETG;
   - displacement magnitude;
   - optionally, just the z component.
3. Find the outer surface. Each tetrahedron has 4 faces; a face that belongs to only one element in a solid is on the surface. Each face of a C3D10 has 6 nodes; split it into 4 linear triangles so the curvature shows.
4. Colour the triangles: by value at each vertex if smooth colour is possible, otherwise by the average value, sorted into bands.
5. Optional **deformed shape**: move each node by `scale × displacement`. Displacements are about 1 mm, so a scale of 20–50× makes the tipping visible. In cat-pole, stiffness (the collar tipping on soft carpet) turned out to matter more than stress, so this view is genuinely useful.
6. Create the mesh body or bodies in a component named after the run, such as `Hotspot: v8r90_carpet0.5_front (max principal)`.

### Panel options

- **Quantity:** von Mises, max principal, displacement.
- **Part:** collar, shelf, carpet, or all.
- **Colour range:** automatic or fixed. Fixed matters when comparing variants. For cat-pole, a fixed 0–7 MPa range shows the design limit at the red end.
- **Number of bands.**
- **Deformation scale.**
- Clip away the stress spikes at the fixed bore (see the caveats).

### Fallback if plugins can't create coloured meshes

Do the same processing in Python outside SolidCraft, write a `.glb` with one material per band, and load it with `file.insert_mesh`. Insert Mesh turns glTF materials into appearances, so this works today, just with less polish.

## Sample data

In `~/repos/nakomis/cat-pole/fea/work/` (gitignored, so only these copies exist; regenerate with the scripts if they're lost):

| Folder | What |
|---|---|
| `v8r90_carpet0.5_front/` | **Recommended collar**, soft carpet layer, cat at the front edge. Most interesting. 57 MB `.frd`. |
| `v8r90_carpet2_front/` | Same, firmer carpet. |
| `v8_carpet0.5_front/`, `v8r60_…` | Shorter rings (40 and 60 mm), which tip more. Useful for side-by-side comparisons. |
| `v6_*`, `v7_*`, `v8_mid/front` | Collar fixed to a rigid tube (no carpet). |
| `nocollar_mid/`, `nocollar_front/` | Shelf held by its two screws only. |

The STEP and STL files for each variant are in `cat-pole/print/variants/`; the SolidCraft design is `cat-pole/design/cat-pole.sc`.
The FEA script is `cat-pole/fea/scripts/collar_fea.py`; `run_cases.sh` runs it for a variant and `summarise.py` builds the results table.
FreeCAD 1.1.4 is at `/Applications/FreeCAD.app`, and `freecadcmd` is in `Contents/Resources/bin`.

## Caveats from the cat-pole work

- **Fixed supports cause stress spikes.** The collar bore was fixed (in the rigid-tube runs) and the shelf bonded to the platform. Both cause artificial peaks right at those surfaces. The cat-pole script reports "away from the bore" figures for that reason. A good default colour range clips the top percentile, or leaves out nodes within about 2 mm of fixed surfaces.
- **The meshes are fine.** About 56,000 nodes in all, and the collar's outer surface is likely to come to tens of thousands of triangles after splitting. Check that SolidCraft stays responsive, and offer coarser output if it doesn't.
- **Results are a snapshot.** They don't follow the design's parameters. Name the component after the run so stale maps are obvious.
- FreeCAD speed tip, if the FEA side gets touched: mesh groups must be named `<MaterialObjectName>_…`. Otherwise FreeCAD falls back to slow element matching (12+ minutes instead of about 4 per run).

## Working conventions (Martin)

- British English.
- Work on feature branches and open a PR when a piece of work is done.
- No "Co-Authored-By" or "Generated with Claude Code" lines.
- For long-running processes, write the full, unfiltered output to a log file and tell Martin its path so he can `less +F` it.
- Use Haiku for simple search subagents.
