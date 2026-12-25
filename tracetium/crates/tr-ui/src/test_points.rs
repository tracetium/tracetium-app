//! The files of a test point output: the IPC-D-356A netlist, the pin list and the report of the test points.

use tr_io_refeda::outjob::TestPointSettings;
use tr_out::test_points::{TestPointReport, TestSides};
use tr_out::OutFile;

/// The settings an output job gives its test point output.
#[derive(Debug, Clone)]
pub(crate) struct Job {
    pub settings: TestPointSettings,
    /// The output for assembly: its test points have flags of their own.
    pub assembly: bool,
}

/// Files and lines for Messages. Without `job` (the menu, MCP) every file is written, for the bare board and in mm. The
/// reports have the names of the reference tool; an output job, whose file names may differ only by their extension, gets
/// no pin list beside them.
pub(crate) fn files(
    board: &tr_model::Board,
    stem: &str,
    from: (i64, i64),
    job: Option<&Job>,
) -> (Vec<OutFile>, Vec<String>) {
    let set = job.map(|j| j.settings.clone()).unwrap_or_default();
    let sides = TestSides {
        top: set.top,
        bottom: set.bottom,
        assembly: job.is_some_and(|j| j.assembly),
    };
    let kind = if sides.assembly {
        "Assembly"
    } else {
        "Fabrication"
    };
    let name = format!("{kind} Testpoint Report for {stem}");
    let file = |name: String, bytes: Vec<u8>| OutFile {
        name,
        bytes,
        skipped: Vec::new(),
    };
    let mut files = Vec::new();
    if set.ipc {
        let r = tr_out::netlist::ipc356_with(board, from, sides);
        files.push(OutFile {
            name: job.map_or_else(|| format!("{stem}.ipc"), |_| format!("{name}.ipc")),
            bytes: r.bytes,
            // fields the 356A format had to truncate / clamp are reported like unrepresentable objects
            skipped: r.clamped.iter().map(|(k, n)| (*k, *n)).collect(),
        });
    }
    if job.is_none() {
        let pins = tr_out::netlist::netlist_csv(board);
        files.push(file(format!("{stem} Pin List.csv"), pins));
    }
    // the origin in model units again
    let origin = tr_model::Point::new(from.0.saturating_mul(100), from.1.saturating_mul(100));
    let report = TestPointReport::new(board, origin, set.metric, sides);
    if set.csv {
        files.push(file(format!("{name}.csv"), report.csv()));
    }
    if set.text {
        files.push(file(format!("{name}.txt"), report.text()));
    }
    let mut notes = Vec::new();
    if report.is_empty() {
        let kind = kind.to_lowercase();
        notes.push(format!(
            "[Info] Test points: no pad or via of the board is a test point for {kind} on a reported side"
        ));
    }
    (files, notes)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn output(kind: &str, record: &str) -> Job {
        let pairs = record.split('|').filter_map(|x| x.split_once('='));
        let record: Vec<(String, String)> =
            pairs.map(|(k, v)| (k.to_string(), v.to_string())).collect();
        let assembly = kind == "Assembly";
        Job {
            settings: TestPointSettings::from_record(&record, assembly),
            assembly,
        }
    }

    fn names(job: Option<&Job>) -> Vec<String> {
        let board = tr_model::Board::builder(2, tr_model::units::mm(1.6)).build();
        let (files, notes) = files(&board, "TB", (0, 0), job);
        assert_eq!(notes.len(), 1, "{notes:?}");
        files.into_iter().map(|f| f.name).collect()
    }

    /// The names of the reference tool; an output of the output job file writes the files that it asks for.
    #[test]
    fn an_output_job_writes_the_files_it_asks_for() {
        let menu = [
            "TB.ipc",
            "TB Pin List.csv",
            "Fabrication Testpoint Report for TB.csv",
            "Fabrication Testpoint Report for TB.txt",
        ];
        assert_eq!(names(None), menu);
        let text = "GenerateCSVFormat=False|GenerateTextFormat=True|GenerateIPCFormat=True";
        let fabrication = output("Fabrication", text);
        let want = [
            "Fabrication Testpoint Report for TB.ipc",
            "Fabrication Testpoint Report for TB.txt",
        ];
        assert_eq!(names(Some(&fabrication)), want);
    }

    /// The assembly output has keys of its own, those of the fabrication output do not count.
    #[test]
    fn the_assembly_output_reads_the_keys_with_its_prefix() {
        let record =
            "Units=Metric|GenerateCSVFormat=True|AssyUnits=Imperial|AssyGenerateCSVFormat=False\
                      |AssyGenerateIPCFormat=False|AssyReportBottomLayerTestpoints=False";
        let job = output("Assembly", record);
        assert!(!job.settings.metric && job.settings.top && !job.settings.bottom);
        assert_eq!(names(Some(&job)), ["Assembly Testpoint Report for TB.txt"]);
    }
}
