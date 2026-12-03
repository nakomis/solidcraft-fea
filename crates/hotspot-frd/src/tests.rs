use super::*;
use hotspot_core::model::Location;

/// `value` as Fortran E12.5: ` 1.23450E+02`, `-5.00000E-01`.
fn e12(value: f64) -> String {
    if value == 0.0 {
        return format!("{:>12}", "0.00000E+00");
    }
    let exp = value.abs().log10().floor() as i32 + 1;
    let mantissa = value / 10f64.powi(exp - 1) / 10.0 * 10.0;
    let mut m = mantissa;
    let mut e = exp - 1;
    if m.abs() >= 10.0 {
        m /= 10.0;
        e += 1;
    }
    let s = format!("{m:.5}E{}{:02}", if e < 0 { '-' } else { '+' }, e.abs());
    format!("{s:>12}")
}

/// A long-form file: one Tet10 (PETG, material 2) and one Tet4 (PINE, material 1) sharing a face.
fn sample(long: bool) -> String {
    let w = if long { 10 } else { 5 };
    let flag = if long { 1 } else { 0 };
    let corners = [
        [0.0, 0.0, 0.0],
        [10.0, 0.0, 0.0],
        [0.0, 10.0, 0.0],
        [0.0, 0.0, 10.0],
    ];
    let mid = |a: usize, b: usize| -> [f64; 3] {
        std::array::from_fn(|i| (corners[a][i] + corners[b][i]) / 2.0)
    };
    let mut nodes: Vec<[f64; 3]> = corners.to_vec();
    for (a, b) in [(0, 1), (1, 2), (2, 0), (0, 3), (1, 3), (2, 3)] {
        nodes.push(mid(a, b));
    }
    nodes.push([10.0, 10.0, 10.0]); // node 11, for the Tet4 on face 2-3-4

    let mut s = String::new();
    s += "    1C\n";
    s += "    1UMAT    1PINE\n";
    s += "    1UMAT    2PETG\n";
    s += &format!("    2C{:>18}{:>12}{:>37}{flag}\n", "", nodes.len(), "");
    for (i, p) in nodes.iter().enumerate() {
        s += &format!(" -1{:>w$}{}{}{}\n", i + 1, e12(p[0]), e12(p[1]), e12(p[2]));
    }
    s += " -3\n";
    s += &format!("    3C{:>18}{:>12}{:>37}{flag}\n", "", 2, "");
    s += &format!(" -1{:>w$}{:>5}{:>5}{:>5}\n", 1, 6, 0, 2);
    s += " -2";
    for n in 1..=10 {
        s += &format!("{n:>w$}");
    }
    s += "\n";
    s += &format!(" -1{:>w$}{:>5}{:>5}{:>5}\n", 2, 3, 0, 1);
    s += &format!(" -2{:>w$}{:>w$}{:>w$}{:>w$}\n", 2, 3, 4, 11);
    s += " -3\n";

    // Step 1: displacements, uz = -0.01 * z.
    s += "    1PSTEP                         1           1           1\n";
    s += &format!(
        "  100CL  101{}{:>12}{:>20} 0    1{:>10}{flag:>2}\n",
        e12(1.0),
        nodes.len(),
        "",
        ""
    );
    s += " -4  DISP        4    1\n";
    s += " -5  D1          1    2    1    0\n";
    s += " -5  D2          1    2    2    0\n";
    s += " -5  D3          1    2    3    0\n";
    s += " -5  ALL         1    2    0    0    1ALL\n";
    for (i, p) in nodes.iter().enumerate() {
        s += &format!(
            " -1{:>w$}{}{}{}\n",
            i + 1,
            e12(0.0),
            e12(0.001 * (i as f64)),
            e12(-0.01 * p[2])
        );
    }
    s += " -3\n";

    // Step 2: stresses, sxx = node number, szx = -1 (to check the column order).
    s += "    1PSTEP                         2           1           1\n";
    s += &format!(
        "  100CL  101{}{:>12}{:>20} 0    1{:>10}{flag:>2}\n",
        e12(1.0),
        nodes.len(),
        "",
        ""
    );
    s += " -4  STRESS      6    1\n";
    for (name, a, b) in [
        ("SXX", 1, 1),
        ("SYY", 2, 2),
        ("SZZ", 3, 3),
        ("SXY", 1, 2),
        ("SYZ", 2, 3),
        ("SZX", 3, 1),
    ] {
        s += &format!(" -5  {name:<8}{:>5}{:>5}{a:>5}{b:>5}\n", 1, 4);
    }
    for i in 0..nodes.len() {
        s += &format!(
            " -1{:>w$}{}{}{}{}{}{}\n",
            i + 1,
            e12(i as f64 + 1.0),
            e12(2.0),
            e12(3.0),
            e12(0.5),
            e12(0.25),
            e12(-1.0)
        );
    }
    s += " -3\n";
    s += "9999\n";
    s
}

fn read(text: &str) -> Result<ResultModel, ReadError> {
    FrdReader.read(&mut text.as_bytes())
}

#[test]
fn e12_matches_fortran() {
    assert_eq!(e12(-27.5), "-2.75000E+01");
    assert_eq!(e12(600.0), " 6.00000E+02");
    assert_eq!(e12(0.001), " 1.00000E-03");
}

#[test]
fn reads_mesh_parts_and_fields() {
    for long in [true, false] {
        let m = read(&sample(long)).unwrap();
        assert_eq!(m.positions.len(), 11);
        assert_eq!(m.positions[3], [0.0, 0.0, 10.0]);
        assert_eq!(m.elements.len(), 2);
        assert_eq!(m.elements[0].kind, ElementKind::Tet10);
        assert_eq!(m.elements[0].nodes, (0..10).collect::<Vec<_>>());
        assert_eq!(m.elements[1].kind, ElementKind::Tet4);
        assert_eq!(m.elements[1].nodes, vec![1, 2, 3, 10]);
        assert_eq!(m.parts[m.elements[0].part].name, "PETG");
        assert_eq!(m.parts[m.elements[1].part].name, "PINE");
        assert_eq!(m.part("petg"), Some(m.elements[0].part));

        let disp = m.last(&Quantity::Displacement).unwrap();
        assert_eq!(disp.location, Location::Nodal);
        assert_eq!(disp.at(3), Some(&[0.0, 0.003, -0.1][..]));
        let stress = m.last(&Quantity::Stress).unwrap();
        assert_eq!(stress.at(4), Some(&[5.0, 2.0, 3.0, 0.5, 0.25, -1.0][..]));
        assert_eq!(m.steps.len(), 2);
    }
}

#[test]
fn values_that_run_together_are_split_by_column() {
    let m = read(&sample(true)).unwrap();
    // Node 1's stress line is " -1         1 1.00000E+00 2.00000E+00 ... -1.00000E+00", and
    // negative values abut: the reader must not split on spaces.
    assert_eq!(m.last(&Quantity::Stress).unwrap().at(0).unwrap()[5], -1.0);
}

#[test]
fn sniffs_its_own_format() {
    assert!(FrdReader.sniff(sample(true).as_bytes()));
    assert!(!FrdReader.sniff(b"solid ascii stl"));
}

#[test]
fn broken_files_are_errors_not_panics() {
    let good = sample(true);
    // Truncated anywhere: never a panic, always an error.
    for cut in (0..good.len()).step_by(37) {
        assert!(read(&good[..cut]).is_err(), "cut at {cut} was accepted");
    }
    // Garbage in a number.
    let bad = good.replacen("-2.75000E+01", "-2.7x000E+01", 1).replacen(
        " 1.00000E+01",
        " 1.0x000E+01",
        1,
    );
    assert!(matches!(read(&bad), Err(ReadError::Invalid { .. })));
    // An element naming a node that doesn't exist.
    let bad = good.replacen("        11\n", "        99\n", 1);
    assert!(read(&bad).is_err());
    // Binary results are refused politely.
    let bin = good.replacen(
        "                                     1\n",
        "                                     2\n",
        1,
    );
    assert!(matches!(read(&bin), Err(ReadError::Unsupported(_))));
    // Not an frd at all.
    assert!(read("hello\n").is_err());
    assert!(read("").is_err());
}

#[test]
fn unknown_element_types_are_unsupported() {
    let text = sample(true).replacen("    6    0    2", "    1    0    2", 1);
    assert!(matches!(read(&text), Err(ReadError::Unsupported(m)) if m.contains("element type 1")));
}

/// The real cat-pole run, when it is on this machine: `cargo test -p hotspot-frd -- --ignored`.
#[test]
#[ignore]
fn reads_the_cat_pole_sample() {
    let path = std::path::Path::new(env!("HOME"))
        .join("repos/nakomis/cat-pole/fea/work/v8r90_carpet0.5_front/Mesh.frd");
    let Ok(file) = std::fs::File::open(&path) else {
        return;
    };
    let start = std::time::Instant::now();
    let m = FrdReader.read(&mut std::io::BufReader::new(file)).unwrap();
    println!("read in {:?}", start.elapsed());
    assert_eq!(m.positions.len(), 158_219);
    assert_eq!(m.elements.len(), 97_067);
    let names: Vec<&str> = m.parts.iter().map(|p| p.name.as_str()).collect();
    assert!(
        names.contains(&"PETG") && names.contains(&"PINE") && names.contains(&"CARPET"),
        "{names:?}"
    );
    let stress = m.last(&Quantity::Stress).unwrap();
    assert!(stress.defined.iter().all(|&d| d));
    assert_eq!(stress.at(0).unwrap()[0], -4.46549e-2);
}
