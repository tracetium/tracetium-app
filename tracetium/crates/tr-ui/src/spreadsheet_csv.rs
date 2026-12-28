//! CSV files that a person opens in a spreadsheet: the board reports and the Bill of Materials of the Reports menu.
//!
//! Excel reads a CSV file without the UTF-8 mark in the code page of the computer, so `Odpor 10 kΩ` or `Kondenzátor`
//! come out garbled. The mark goes only into these files. A file for production (Pick and Place, pin list, the order
//! package, OutJob and release outputs) stays without it: a manufacturer's importer may take the three bytes as part
//! of the first column's name.

/// The UTF-8 byte order mark, the first three bytes of a CSV file for a spreadsheet.
pub const UTF8_MARK: &str = "\u{feff}";

/// `csv` with the UTF-8 mark in front, once.
pub fn marked(csv: &[u8]) -> Vec<u8> {
    let mark = UTF8_MARK.as_bytes();
    let text = csv.strip_prefix(mark).unwrap_or(csv);
    [mark, text].concat()
}

/// Who reads the CSV files of an output run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CsvReader {
    /// A person in a spreadsheet: the files carry the UTF-8 mark.
    Person,
    /// A manufacturer's or another program: plain UTF-8.
    Program,
}

impl CsvReader {
    /// The bytes to write for the output file `name`.
    pub(crate) fn bytes(self, name: &str, bytes: Vec<u8>) -> Vec<u8> {
        if self == CsvReader::Person && name.ends_with(".csv") {
            marked(&bytes)
        } else {
            bytes
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_mark_is_written_once_and_only_into_a_csv_for_a_person() {
        let plain = "Část,10 kΩ\r\n".as_bytes().to_vec();
        let with = [&[0xEF, 0xBB, 0xBF], plain.as_slice()].concat();
        assert_eq!(marked(&plain), with);
        assert_eq!(marked(&with), with);
        let person = CsvReader::Person;
        assert_eq!(person.bytes("a BOM.csv", plain.clone()), with);
        assert_eq!(person.bytes("a BOM.xlsx", plain.clone()), plain);
        assert_eq!(CsvReader::Program.bytes("a.csv", plain.clone()), plain);
    }
}
