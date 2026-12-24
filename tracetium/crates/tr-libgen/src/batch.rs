//! Batch import of the reference wizard's CSV format (IPC Compliant Footprint Wizard › batch): row 1 = family
//! (`Chip2PinSM`, `MELF`, `SOIC`, `QFN`, `SOT23`, `QFP` read), row 2 = column names (`FootprintName`, `Lmin`, `Lmax`, …, `DensityLevel`),
//! then one package per row; dimensions in mm, empty `max` = nominal `min`. Every row becomes a [`Package`] with its
//! density and footprint name (empty name = the IPC-7351B name).
use crate::{ChipKind, Density, Package, Range};
use std::collections::BTreeMap;

/// One package of a batch file.
#[derive(Debug, Clone, PartialEq)]
pub struct BatchRow {
    /// Footprint name from the file (`None` = IPC-7351B name).
    pub name: Option<String>,
    pub package: Package,
    pub density: Density,
}

type Row = BTreeMap<String, String>;

fn cell<'a>(r: &'a Row, k: &str) -> Option<&'a str> {
    r.get(k)
        .map(String::as_str)
        .filter(|v| !v.trim().is_empty())
}

fn val(r: &Row, k: &str) -> Result<Option<f64>, String> {
    cell(r, k)
        .map(|v| {
            v.trim()
                .replace(',', ".")
                .parse::<f64>()
                .ok()
                .filter(|x| x.is_finite() && *x >= 0.0)
                .ok_or_else(|| format!("{k}: not a dimension ({v:?})"))
        })
        .transpose()
}

fn num(r: &Row, k: &str) -> Result<f64, String> {
    val(r, k)?.ok_or_else(|| format!("{k} missing"))
}

/// `<k>min` / `<k>max` (either may be missing → nominal).
fn rng(r: &Row, k: &str) -> Result<Range, String> {
    match (val(r, &format!("{k}min"))?, val(r, &format!("{k}max"))?) {
        (Some(a), Some(b)) if a > b => Err(format!("{k}: min is larger than max")),
        (Some(a), Some(b)) => Ok(Range::new(a, b)),
        (Some(v), None) | (None, Some(v)) => Ok(Range::nom(v)),
        _ => Err(format!("{k}min / {k}max missing")),
    }
}

fn density(r: &Row) -> Result<Density, String> {
    match cell(r, "DensityLevel") {
        None => Ok(Density::Nominal),
        Some(v) => Density::from_letter(v).ok_or_else(|| format!("DensityLevel {v:?} (M / N / L)")),
    }
}

/// Standoff A1 (minimum), 0 when the column is empty.
fn a1(r: &Row) -> Result<f64, String> {
    Ok(val(r, "A1min")?.or(val(r, "A1max")?).unwrap_or(0.0))
}

/// Package height: the wizard takes the maximum `Amax` (`Amin` only when no maximum is given).
fn max_height(r: &Row) -> Result<Range, String> {
    val(r, "Amax")?
        .or(val(r, "Amin")?)
        .map(Range::nom)
        .ok_or_else(|| "Amin / Amax missing".to_string())
}

/// Split one CSV line; a field in double quotes may hold commas (`"1,2,3"`), `""` is a literal quote.
fn split_csv(l: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut q = false;
    let mut it = l.chars().peekable();
    while let Some(c) = it.next() {
        match c {
            '"' if q && it.peek() == Some(&'"') => {
                cur.push('"');
                it.next();
            }
            '"' => q = !q,
            ',' if !q => out.push(std::mem::take(&mut cur).trim().to_string()),
            c => cur.push(c),
        }
    }
    out.push(cur.trim().to_string());
    out
}

fn chip_kind(v: &str) -> Result<ChipKind, String> {
    Ok(match v.trim().to_ascii_uppercase().as_str() {
        "R" => ChipKind::Resistor,
        "C" => ChipKind::Capacitor,
        "I" | "L" => ChipKind::Inductor,
        "D" => ChipKind::Diode,
        "LED" | "E" => ChipKind::Led,
        "F" => ChipKind::Fuse,
        other => return Err(format!("PackageType {other:?} (R / C / I / D / LED / F)")),
    })
}

fn row(family: &str, r: &Row) -> Result<Package, String> {
    Ok(match family {
        "CHIP2PINSM" => Package::Chip {
            kind: chip_kind(cell(r, "PackageType").unwrap_or("R"))?,
            l: rng(r, "L")?,
            w: rng(r, "W")?,
            t: rng(r, "T")?,
            h: rng(r, "A")?,
        },
        "MELF" => Package::Melf {
            kind: if cell(r, "PackageType")
                .unwrap_or("R")
                .trim()
                .eq_ignore_ascii_case("R")
            {
                ChipKind::Resistor
            } else {
                ChipKind::Diode
            },
            l: rng(r, "L")?,
            d: rng(r, "W")?,
            t: rng(r, "T")?,
        },
        "SOIC" => {
            let pins = num(r, "PinCount")? as usize;
            if pins == 0 || !pins.is_multiple_of(2) {
                return Err(format!(
                    "PinCount {pins}: a dual-row package needs an even pin count"
                ));
            }
            Package::DualRow {
                pins,
                pitch: num(r, "Pitch")?,
                span: rng(r, "H")?,
                foot: rng(r, "L")?,
                lead: rng(r, "B")?,
                body_len: rng(r, "D")?,
                body_wid: rng(r, "E")?,
                h: rng(r, "A")?,
                standoff: a1(r)?,
                positions: None,
                prefix: "SOIC".into(),
            }
        }
        "QFN" => {
            let (nd, ne) = (num(r, "PinCountD")?, num(r, "PinCountE")?);
            if nd != ne {
                return Err("PinCountD ≠ PinCountE: only square QFN packages here".into());
            }
            let ep = match (
                val(r, "D2min")?.or(val(r, "D2max")?),
                val(r, "E2min")?.or(val(r, "E2max")?),
            ) {
                (Some(_), Some(_)) => Some((rng(r, "D2")?.mid(), rng(r, "E2")?.mid())),
                _ => None,
            };
            Package::Quad {
                pins: (nd + ne) as usize * 2,
                pitch: num(r, "PitchD")?,
                span: rng(r, "D")?,
                foot: rng(r, "L")?,
                lead: rng(r, "B")?,
                body: rng(r, "D")?,
                h: rng(r, "A")?,
                standoff: a1(r)?,
                no_lead: true,
                ep,
            }
        }
        "SOT23" => {
            let pins = num(r, "PinCount")? as usize;
            // pins on the 2 × 3 frame: 1-2-3 down the left side, then up the right side (4 bottom, 6 top)
            let positions = match pins {
                3 => Some(vec![1, 3, 5]),
                5 => Some(vec![1, 2, 3, 4, 6]),
                6 => None,
                n => return Err(format!("PinCount {n}: SOT-23 has 3, 5 or 6 pins")),
            };
            Package::DualRow {
                pins,
                pitch: num(r, "Pitch")?,
                span: rng(r, "E")?,
                foot: rng(r, "L")?,
                lead: rng(r, "B")?,
                body_len: rng(r, "D")?,
                body_wid: rng(r, "E1")?,
                h: max_height(r)?,
                standoff: a1(r)?,
                positions,
                prefix: "SOT".into(),
            }
        }
        "QFP" => {
            let (nd, ne) = (num(r, "PinCountD")?, num(r, "PinCountE")?);
            if nd != ne {
                return Err("PinCountD ≠ PinCountE: only square QFP packages here".into());
            }
            Package::Quad {
                pins: (nd + ne) as usize * 2,
                pitch: num(r, "Pitch")?,
                span: rng(r, "D")?,
                foot: rng(r, "L")?,
                lead: rng(r, "B")?,
                body: rng(r, "D1")?,
                h: max_height(r)?,
                standoff: a1(r)?,
                no_lead: false,
                ep: None,
            }
        }
        other => {
            return Err(format!(
                "family {other:?} is not supported yet (Chip2PinSM, MELF, SOIC, QFN, SOT23, QFP)"
            ))
        }
    })
}

/// Parse a batch file. Rows that cannot be used come back as `Err("<row n> <name>: <reason>")` next to the good ones.
pub fn parse_batch_csv(text: &str) -> Result<Vec<Result<BatchRow, String>>, String> {
    // a spreadsheet saves "CSV UTF-8" with a mark in front of the first field
    let mut lines = text
        .trim_start_matches('\u{feff}')
        .lines()
        .map(str::trim_end)
        .filter(|l| !l.trim().is_empty());
    let family = lines
        .next()
        .and_then(|l| l.split(',').next())
        .map(|f| f.trim().to_ascii_uppercase())
        .filter(|f| !f.is_empty())
        .ok_or("empty file – row 1 must name the package family")?;
    let head: Vec<String> = lines
        .next()
        .ok_or("no column row (row 2)")?
        .split(',')
        .map(|s| s.trim().replace(' ', ""))
        .collect();
    if !head.iter().any(|h| h == "FootprintName") {
        return Err("row 2 has no FootprintName column – not a wizard batch file".into());
    }
    Ok(lines
        .enumerate()
        .map(|(i, l)| {
            let r: Row = head.iter().cloned().zip(split_csv(l)).collect();
            let name = cell(&r, "FootprintName").map(str::to_string);
            let tag = format!("row {} {}", i + 3, name.as_deref().unwrap_or(""));
            row(&family, &r)
                .and_then(|package| {
                    Ok(BatchRow {
                        name: name.clone(),
                        package,
                        density: density(&r)?,
                    })
                })
                .map_err(|e| format!("{}: {e}", tag.trim_end()))
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_utf8_mark_of_a_spreadsheet_is_skipped() {
        let csv = "Chip2PinSM,,\nFootprintName,Lmin\nX1,1.5\n";
        let plain = parse_batch_csv(csv).unwrap();
        for marked in [format!("\u{feff}{csv}"), format!("\u{feff}\n{csv}")] {
            assert_eq!(parse_batch_csv(&marked).unwrap().len(), plain.len());
        }
    }

    #[test]
    fn chip_and_soic_rows() {
        let chip = "Chip2PinSM,,,\nFootprintName,FootprintDescription,Lmin,Lmax,Wmin,Wmax,Tmin,Tmax,Amin,Amax,PackageType,PolarityPin,DensityLevel\nX1,,1.5,1.7,0.7,0.9,0.2,0.5,,0.55,R,,L\n,,0.95,1.05,0.45,0.55,0.15,0.35,,0.4,C,,N\nBAD,,1,0.5,0.7,0.9,0.2,0.5,,0.55,R,,N\n";
        let v = parse_batch_csv(chip).unwrap();
        assert_eq!(v.len(), 3);
        let a = v[0].as_ref().unwrap();
        assert_eq!(a.name.as_deref(), Some("X1"));
        assert_eq!(a.density, Density::Least);
        assert!(matches!(
            a.package,
            Package::Chip {
                kind: ChipKind::Resistor,
                ..
            }
        ));
        assert_eq!(v[1].as_ref().unwrap().name, None);
        assert!(v[2]
            .as_ref()
            .unwrap_err()
            .contains("row 5 BAD: L: min is larger than max"));
        let soic = "SOIC\nFootprintName,Hmin,Hmax,Bmin,Bmax,Lmin,Lmax,Emin,Emax,Dmin,Dmax,Amin,Amax,A1min,A1max,PinCount,Pitch,DensityLevel\nS,5.8,6.2,0.31,0.51,0.4,1.27,3.8,4.0,4.8,5.0,,1.75,0.1,,8,1.27,N\nT,5.8,6.2,0.31,0.51,0.4,1.27,3.8,4.0,4.8,5.0,,1.75,0.1,,7,1.27,N\n";
        let v = parse_batch_csv(soic).unwrap();
        assert!(
            matches!(v[0].as_ref().unwrap().package, Package::DualRow { pins: 8, standoff, .. } if standoff == 0.1)
        );
        assert!(v[1].as_ref().unwrap_err().contains("even pin count"));
        assert!(
            parse_batch_csv("BGA\nFootprintName,Dmin\nB,1\n").unwrap()[0]
                .as_ref()
                .unwrap_err()
                .contains("not supported yet")
        );
        assert!(parse_batch_csv("hello").is_err());
    }

    #[test]
    fn sot23_and_qfp_rows() {
        // the reference's own column rows; PinOrder is a quoted field with commas
        let sot = "SOT23,,,\nFootprintName,FootprintDescription,Emin,Emax,Bmin,Bmax,Lmin,Lmax,E1min,E1max,Dmin,Dmax,Amin,Amax,A1min,A1max,A2min,A2max,cmin,cmax,PinCount,PinOrder,Pitch,Pitch1,DensityLevel\nA,,2.1,2.64,0.3,0.5,0.3,0.55,1.2,1.4,2.8,3.04,0.89,1.12,0.01,,,,,,3,\"1,2,3\",0.95,1.9,N\nB,,2.6,3.0,0.3,0.5,0.3,0.6,1.5,1.7,2.8,3.0,0.9,1.45,0.0,,,,,,5,\"1,2,3,4,5\",0.95,1.9,M\nC,,2.6,3.0,0.3,0.5,0.3,0.6,1.5,1.7,2.8,3.0,0.9,1.45,0.0,,,,,,4,,0.95,1.9,M\n";
        let v = parse_batch_csv(sot).unwrap();
        let Package::DualRow {
            pins,
            positions,
            h,
            standoff,
            body_wid,
            ..
        } = &v[0].as_ref().unwrap().package
        else {
            panic!()
        };
        assert_eq!(
            (*pins, positions.clone(), h.max, *standoff),
            (3, Some(vec![1, 3, 5]), 1.12, 0.01)
        );
        assert_eq!((body_wid.min, body_wid.max), (1.2, 1.4));
        let b = v[1].as_ref().unwrap();
        assert_eq!(b.density, Density::Most);
        assert!(
            matches!(&b.package, Package::DualRow { positions: Some(p), .. } if p == &vec![1, 2, 3, 4, 6])
        );
        assert!(v[2].as_ref().unwrap_err().contains("3, 5 or 6 pins"));
        let qfp = "QFP\nFootprintName,Dmin,Dmax,D1min,D1max,Bmin,Bmax,Lmin,Lmax,Pitch,Amin,Amax,A1min,PinCountD,PinCountE,DensityLevel\nQ,8.8,9.2,6.9,7.1,0.17,0.27,0.45,0.75,0.5,,1.2,0.05,12,12,N\nR,8.8,9.2,6.9,7.1,0.17,0.27,0.45,0.75,0.5,,1.2,0.05,12,10,N\n";
        let v = parse_batch_csv(qfp).unwrap();
        assert!(
            matches!(&v[0].as_ref().unwrap().package, Package::Quad { pins: 48, no_lead: false, ep: None, body, .. } if body.max == 7.1)
        );
        assert!(v[1].as_ref().unwrap_err().contains("only square QFP"));
    }
}
