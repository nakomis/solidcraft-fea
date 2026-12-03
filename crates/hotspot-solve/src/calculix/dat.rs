//! Reads the support reactions from CalculiX's `.dat` file.
//!
//! The ccx manual's `*NODE PRINT` page: with `TOTALS=ONLY` and key `RF`, the `.dat` file gets
//! the sum of the external forces over the node set. What the block looks like *(observed in
//! files ccx 2.23 wrote)*:
//!
//! ```text
//!  total force (fx,fy,fz) for set SCREWFIX and time  0.1000000E+01
//!
//!         9.486343E+01  9.905315E+01  6.852157E+01
//! ```
//!
//! A later block for the same set (a later increment) replaces an earlier one.

use crate::SolveError;
use std::collections::BTreeMap;

const HEADER: &str = "total force (fx,fy,fz) for set";

/// The total force on each node set, by the set's (upper-case) name.
pub fn read_totals(text: &str) -> Result<BTreeMap<String, [f64; 3]>, SolveError> {
    let mut out = BTreeMap::new();
    let mut lines = text.lines().enumerate();
    while let Some((n, line)) = lines.next() {
        let Some(rest) = line.trim().strip_prefix(HEADER) else {
            continue;
        };
        let set = rest
            .split_whitespace()
            .next()
            .ok_or_else(|| bad(n + 1, "a total force without a set name"))?
            .to_ascii_uppercase();
        let (m, values) = lines
            .by_ref()
            .find(|(_, l)| !l.trim().is_empty())
            .ok_or_else(|| bad(n + 1, "a total force without values"))?;
        let v: Vec<f64> = values
            .split_whitespace()
            .map(|t| t.parse::<f64>())
            .collect::<Result<_, _>>()
            .map_err(|_| bad(m + 1, "total force values aren't numbers"))?;
        let [x, y, z] = v.as_slice() else {
            return Err(bad(m + 1, "a total force needs three values"));
        };
        out.insert(set, [*x, *y, *z]);
    }
    Ok(out)
}

fn bad(line: usize, reason: &str) -> SolveError {
    SolveError::Format(format!(".dat line {line}: {reason}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "
                        S T E P       1


                                INCREMENT     1


 total force (fx,fy,fz) for set NSCREWS and time  0.1000000E+01

        9.486343E+01  9.905315E+01  6.852157E+01

 total force (fx,fy,fz) for set NTUBE and time  0.1000000E+01

       -9.486343E+01 -4.244958E+01  1.374784E+02

 forces (fx,fy,fz) for set NTUBE and time  0.1000000E+01

       117  1.831946E+00 -7.714580E+00 -1.208942E+00
";

    #[test]
    fn reads_each_sets_total() {
        let t = read_totals(SAMPLE).unwrap();
        assert_eq!(t.len(), 2);
        assert_eq!(t["NSCREWS"], [94.86343, 99.05315, 68.52157]);
        assert_eq!(t["NTUBE"][2], 137.4784);
    }

    #[test]
    fn the_last_increment_wins() {
        let twice = format!(
            "{SAMPLE}\n total force (fx,fy,fz) for set NSCREWS and time 0.2E+01\n\n 1 2 3\n"
        );
        assert_eq!(read_totals(&twice).unwrap()["NSCREWS"], [1.0, 2.0, 3.0]);
    }

    #[test]
    fn broken_blocks_are_errors() {
        for text in [
            " total force (fx,fy,fz) for set A and time 1\n\n 1 2\n",
            " total force (fx,fy,fz) for set A and time 1\n\n 1 x 3\n",
            " total force (fx,fy,fz) for set A and time 1\n",
            " total force (fx,fy,fz) for set ",
        ] {
            assert!(read_totals(text).is_err(), "{text}");
        }
        assert!(read_totals("nothing here").unwrap().is_empty());
    }
}
