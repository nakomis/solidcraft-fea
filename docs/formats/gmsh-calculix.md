# Gmsh scripts, Gmsh meshes and CalculiX decks: what the runner relies on

`hotspot solve` (crate `hotspot-solve`, engine `calculix`) writes a Gmsh `.geo` script, reads
the Abaqus-format mesh Gmsh writes, writes the CalculiX input deck and reads reactions from the
`.dat` file. Clean-room: written only from the programs' **user manuals** and from files the
programs wrote when run (Gmsh 4.15.0 and CalculiX 2.23 from the FreeCAD 1.1.4 bundle). No Gmsh,
CalculiX or FreeCAD **source code** was read; Gmsh and ccx run as separate processes, never
linked. Facts marked *(observed)* come from running the programs, not from a manual.

## Sources

- Gmsh reference manual, <https://gmsh.info/doc/texinfo/gmsh.html> (4.15):
  - §5.2 *Geometry scripting commands* (5.2.1–5.2.4) — `SetFactory("OpenCASCADE")`, `Box`,
    `Cylinder`, `Point`, `Line`, `Curve Loop`, `Plane Surface`, `newv`/`newp`/`newl`/
    `newll`/`news`, and named `Physical Volume|Surface|Curve`.
  - §5.2.6 *Boolean operations* — `BooleanUnion`, `BooleanDifference`, `BooleanFragments`
    ("making all interfaces conformal"; lower-dimensional tools are embedded or imprinted), and
    tutorial t16 (§2.16) on `Geometry.OCCBooleanPreserveNumbering` (with `Delete`, entities
    that are only modified keep their tags); tutorial t20 (§2.20) for `ShapeFromFile`.
  - §5.1 *General scripting commands* — `ShapeFromFile`, `Printf`, `Error`, `If`/`EndIf`,
    `For`/`EndFor` (5.1.8), `Sprintf`, `Surface{:}`/`Curve{:}`/`Volume{:}` (all
    entities), `#list()`.
  - §1.2.2 *Specifying mesh element sizes* and §8 *Gmsh mesh size fields* —
    `Mesh.MeshSizeMin`/`Max`, `Mesh.MeshSizeFromCurvature`, fields `Constant`
    (`VolumesList`, `VIn`, `VOut`) and `Min` (`FieldsList`), `Background Field`.
  - §1.2.3 *Elementary entities vs. physical groups* — elements are saved only for physical
    groups unless `Mesh.SaveAll`.
  - §7.1 *General options* (`General.NumThreads`), §7.2 *Geometry options*, §7.4 *Mesh options*
    (`Mesh.ElementOrder`, `Mesh.SaveGroupsOfElements`/`SaveGroupsOfNodes` for INP,
    `Mesh.Format` 39 = inp).
  - §4 *Gmsh command-line interface* — `-3`, `-format inp`, `-o`, `-nt`.
- CalculiX ccx 2.7 manual, <https://web.mit.edu/calculix_v2.7/CalculiX/ccx_2.7/doc/ccx/>:
  - *Input deck format* (node160) and the keyword pages: `*HEADING` (node210), `*NODE`
    (node223), `*ELEMENT` (node194), `*NSET` (node228), `*ELSET` (node198), `*MATERIAL`
    (node216), `*ELASTIC` (node193), `*DENSITY` (node186), `*SOLID SECTION` (node239), `*STEP`
    (node245), `*STATIC` (node243), `*BOUNDARY` (node163), `*CLOAD` (node172), `*NODE FILE`
    (node224), `*EL FILE` (node196), `*NODE PRINT` (node226, `TOTALS=ONLY`, key `RF`),
    `*END STEP` (node199).
  - *Ten-node tetrahedral element (C3D10)* (node33) for the node order.
  - Contact: `*SURFACE` (node247, element-face surfaces and the tetrahedron face numbering),
    `*SURFACE INTERACTION` (node249), `*SURFACE BEHAVIOR` (node248), `*FRICTION` (node207),
    `*CONTACT PAIR` (node177), and the theory pages *Node-to-Face Penalty Contact* (node111)
    and *Face-to-Face Penalty Contact* (node112) for the stiffness, friction slope and σ∞
    advice.
  - The `.frd` results are read by `hotspot-frd` (see `frd.md`).

## The `.geo` script (`model.geo`)

1. `SetFactory("OpenCASCADE")`, `Geometry.OCCBooleanPreserveNumbering = 1`.
2. Per part: each shape (`ShapeFromFile` for STEP, `Box`, `Cylinder`, a tube as
   `BooleanDifference` of two cylinders) into a list; more than one shape → `BooleanUnion`.
3. Imprints: a `Plane Surface` from four points per rectangle.
4. `BooleanFragments` of the first part's volumes with every other part's volumes and the
   imprint surfaces, all with `Delete`. Bonded parts then share faces and nodes; imprints split
   the faces they lie on.
5. A check: the number of volumes after fragmenting must equal the number before, else
   `Error(...)` (Gmsh then exits with status 1 *(observed)*). Overlapping parts would be split
   into extra volumes with new tags and fall out of the part groups.
6. Physical groups: `PART<n>` per part (the volume tags survive fragmenting *(observed, as the
   manual's t16 describes)*), `S<tag>` for every surface, and `C<tag>` for every curve when an
   edge is selected. Selection happens afterwards, in Rust, on the mesh.
7. Mesh options: sizes, order, curvature, and a `Constant` field per part with its own size
   (`VOut` = the study's largest size) combined with `Min` as the background field.

Gmsh runs as `gmsh model.geo -3 -format inp -o mesh.inp -nt <threads>` in the work folder.

## The mesh Gmsh writes (`mesh.inp`) *(observed)*

```
*Heading
 mesh.inp
*NODE
1, 32, 2, 14
…
******* E L E M E N T S *************
*ELEMENT, type=T3D3, ELSET=Line12          (one block per model curve in a physical group)
*ELEMENT, type=CPS6, ELSET=Surface7        (one block per model surface)
*ELEMENT, type=C3D10, ELSET=Volume1        (one block per model volume)
*ELSET,ELSET=C12                           (one list per physical group)
1, 2, 3, 4, 5, 6, 7, 8, 9, 10,
…
```

- Second-order tetrahedra are written as `C3D10` with the node order the ccx manual gives for
  C3D10 (corners, then mid-sides 1–2, 2–3, 3–1, 1–4, 2–4, 3–4) and positive volume. Checked
  over every element of the sample meshes; the reader also checks each mid-side node sits near
  its edge's middle, so a change of order is caught rather than solved wrongly.
- 6-node triangles are `CPS6`: corners first, then mid-sides 1–2, 2–3, 3–1.
- 3-node lines are `T3D3`; their node order isn't relied on (an edge's length is taken as the
  widest node pair of each element).
- Only entities in physical groups are written (manual §1.2.3).

## Selection (on the mesh)

A face is the set of triangles of one `S<tag>`; its sample is every node position plus the
total flat area of the corner triangles. An edge is one `C<tag>`. Faces or edges with a node no
solid element uses (an imprint that missed every face is left floating) are ignored. Matching
is `hotspot-study`'s `Study::face_matches` / `edge_matches`.

## The CalculiX deck (`analysis.inp`)

| Block | What Hotspot writes |
|---|---|
| `*NODE, NSET=NALL` | every node a solid element uses |
| `*ELEMENT, TYPE=C3D10, ELSET=E<PART>` | each part's tetrahedra (`C3D4` for order 1) |
| `*NSET, NSET=N<SUPPORT>` | the nodes of each support's faces/edges |
| `*MATERIAL, NAME=<PART>` + `*ELASTIC` (E, ν) + `*DENSITY` | one material per part, named after the part, so the `.frd` header's `1UMAT` names give the result parts *(observed)* |
| `*SOLID SECTION, ELSET=E<PART>, MATERIAL=<PART>` | |
| `*SURFACE, TYPE=ELEMENT` | per contact: the touching element faces of each side, `element, S<face>` (see below) |
| `*SURFACE INTERACTION` + `*SURFACE BEHAVIOR, PRESSURE-OVERCLOSURE=LINEAR` (+ `*FRICTION`) | per contact: stiffness K and σ∞ = 10⁻⁴ MPa; friction μ with stick slope K/100 |
| `*CONTACT PAIR, TYPE=NODE TO SURFACE` | per contact: slave surface, master surface |
| `*STEP` / `*STATIC` | one linear static step; with contacts `*STEP, INC=200` and `*STATIC` with `0.1, 1.0, 1e-5, 0.25` (initial, period, minimum, maximum increment: automatic incrementation) |
| `*BOUNDARY` | `N<SUPPORT>, dof, dof, value` per prescribed axis |
| `*CLOAD` | each load as nodal forces: total force × triangle area / total area, split as for a uniform traction on a 6-node triangle (corners 0, each mid-side ⅓; for 3-node triangles each corner ⅓) |
| `*NODE FILE` `U`, `*EL FILE` `S` | displacements and nodal-averaged stresses to the `.frd` (ASCII) |
| `*NODE PRINT, NSET=N<SUPPORT>, TOTALS=ONLY` `RF` | total force per support to the `.dat` |

Densities in kg/m³ are written in tonne/mm³ (× 10⁻¹²), consistent with mm, N, s.

Numbers: ccx refused a 21-character number in a `*CLOAD` line (`-8.696797367893032E-2`) and
read 15-character ones *(observed)*, so every number is kept below 20 characters (nine-decimal
fixed point for coordinates, `1.234567890e-2` style otherwise).

ccx runs as `ccx -i analysis` with `OMP_NUM_THREADS` set. A run counts as failed on a non-zero
exit, a `*ERROR` line in its output, or a missing `analysis.frd`.

## Contact

Gmsh meshes all parts together, so touching parts share nodes. For each study contact the runner
gives the second part its own copy of every node the two parts share (same position), which
unglues them, and lists the element faces both parts have (matched by their corner nodes) as
the slave (first part) and master (second part) surfaces. Faces are numbered as the manual's
`*SURFACE` page gives for tetrahedra: 1 = corners 1-2-3, 2 = 1-4-2, 3 = 2-4-3, 4 = 3-4-1;
checked *(observed)* by a pressure `*DLOAD` on faces chosen with that numbering, which reacted
as the same pressure on those faces should.

Contact stiffness K defaults to 10 × E / h for the softer part of the pair, h being its element
size: as stiff as a tenth of an element of that material. The manual's advice ("typically 5 to
50 times the E-modulus of the adjacent materials") made a shelf resting on a collar
(PETG, 20 000 N/mm³) chatter between touching and not, never getting past 2 % of the load in 40
minutes, while 200 N/mm³ solved without a single cutback and balanced the load *(observed)*.
Contact pressures in these studies are small (hundredths of a MPa), so the overlap stays far
below a micrometre either way. The friction stick slope is K/100 (node111; the
`*FRICTION` page says ten times smaller instead; K/100 converged in fewer iterations
*(observed)*).

**Why node-to-surface, not face-to-face.** The manual recommends face-to-face contact for
quadratic elements. With ccx 2.23 and Gmsh's C3D10 meshes it did not conserve force
*(observed)*: on a pad resting on a beam (`tests/fixtures/tiny.study.json` with a contact),
the supports reacted 4–5 times the 100 N load and the beam deflected five times as much, with
friction, without friction and with `PRESSURE-OVERCLOSURE=TIED` alike, at three stiffnesses.
On the very same surfaces `*TIE` and node-to-surface contact both balanced the load exactly,
and node-to-surface with friction 0.3 nearly matched the bonded model (19.7/80.3 N against
19.6/80.4 N). ccx 2.23 also refuses `*CONTACT PAIR` without `TYPE` *(observed)*, so the type is
always written. The runner warns when loads and reactions disagree by more than 1 %.

## Reactions (`analysis.dat`) *(observed)*

```
 total force (fx,fy,fz) for set NSCREWS and time  0.1000000E+01

        9.486343E+01  9.905315E+01  6.852157E+01
```

A later block for the same set (a later increment) replaces an earlier one. These are the
external forces at the support's nodes, which equal the reactions while no load acts on those
nodes (manual, `*NODE PRINT`).
