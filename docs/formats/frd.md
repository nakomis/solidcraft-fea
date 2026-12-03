# CalculiX `.frd` results: what the reader relies on

Sources (clean-room): the CalculiX GraphiX manual's *Result Format* chapter
(cgx 2.7 HTML manual, pages node167–node176, e.g.
<https://web.mit.edu/calculix_v2.7/CalculiX/cgx_2.7/doc/cgx/node174.html>) and the sample files
written by CalculiX 2.23 in `cat-pole/fea/work/`. No CalculiX, CGX or FreeCAD **source code** was
read. Facts marked *(observed)* come from the sample files, not the manual.

## Layout

Fixed-format ASCII (format 0 short, 1 long; 2 binary is not supported yet). Columns are 1-based;
values abut, so fields are sliced by column, never split on spaces (`-2.75000E+01-6.00000E+01`).

| Record | Long form (format 1) | Short form (format 0) |
|---|---|---|
| `1C` model header, `1U` user header, `1P` parameter header | key in cols 2–5, code col 6, text from col 7 | same |
| `1UMAT` *(observed)* | `    1UMAT    <n><NAME>`: material number in cols 7–14 after `MAT`, name after it | |
| `2C` node block header | count cols 25–36, format col 74 | same |
| node `-1` | number cols 4–13, x y z as E12.5 from col 14 | number cols 4–8, values from col 9 |
| `3C` element block header | count cols 25–36, format col 74 | same |
| element `-1` | number 4–13, type 14–18, group 19–23, material 24–28 | number 4–8, type 9–13, group 14–18, material 19–23 |
| element `-2` | up to 10 node numbers, I10 from col 4 | up to 15, I5 from col 4 |
| `100C` results header | value cols 13–24, node count 25–36, format cols 74–75 | same |
| `-4` dataset | name cols 6–13, component count 14–18, irtype 19–23 | same |
| `-5` component | name 6–13, menu 14–18, type 19–23, index1 24–28, index2 29–33, exist 34–38 | same |
| result `-1` | node 4–13, up to 6 E12.5 from col 14; `-2` continues | node 4–8, values from col 9 |
| `-3` | end of block | |
| `9999` | end of file | |

Component type 1 scalar, 2 vector component, 4 tensor component (index1 = row, index2 = column).
A component with exist ≠ 0 (or an `ALL` total) carries no data column.

## Element types

| Type | Element | Nodes |
|---|---|---|
| 3 | 4-node tetrahedron | 4 |
| 6 | 10-node tetrahedron *(observed: type 6 elements have 10 nodes, and node 5..10 sit at edge midpoints)* | 10 |

10-node tetrahedron order *(observed over 3,000 sample elements, every one consistent)*: corners
1–4, then mid-side 5 = 1–2, 6 = 2–3, 7 = 3–1, 8 = 1–4, 9 = 2–4, 10 = 3–4. This is also
Hotspot's canonical `Tet10` order (zero-based in code).

## Datasets in a static CalculiX run *(observed)*

Each dataset is its own `1P … 100C … -3` block, one per step (`1PSTEP n`): `DISP` (D1–D3, plus
an `ALL` total with no data), `STRESS` (SXX SYY SZZ SXY SYZ SZX, nodal, MPa), `TOSTRAIN`, `ERROR`.
Values are nodal (averaged at nodes). Units are those of the model: mm, N, MPa here.
