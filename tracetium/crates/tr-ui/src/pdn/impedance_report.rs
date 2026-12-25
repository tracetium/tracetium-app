//! The impedance on paper: the rails with a result of now, as `tr-pdn-report` takes them, and the page with them alone.

use std::path::PathBuf;
use std::sync::Arc;

use tr_model::our_id::OurId;
use tr_pdn::NetKey;
use tr_pdn_ac::TargetImpedance;
use tr_pdn_report::{LimitBasis, PageAbout, RailImpedance};

use super::impedance::Answer;
use super::impedance_view::ImpedanceView;
use super::proposal::Proposal;
use super::session::{today, version};
use crate::{tab_name, TracetiumApp};

/// One rail whose sweep fits the board and the values of now.
pub(super) struct Rail {
    net: NetKey,
    answer: Arc<Answer>,
    target: Option<TargetImpedance>,
    proposal: Option<Arc<Proposal>>,
    notes: Vec<String>,
}

impl Rail {
    /// `None`: there is no sweep, or it is outdated.
    fn of(z: ImpedanceView) -> Option<Rail> {
        z.swept().filter(|_| z.swept_fits)?;
        Some(Rail {
            net: NetKey(z.net(z.supply).to_string()),
            target: z.target,
            proposal: z.proposal.filter(|_| z.proposal_fits),
            notes: z.notes,
            answer: z.answer?,
        })
    }

    pub(super) fn for_report(&self) -> Option<RailImpedance<'_>> {
        let swept = self.answer.swept.as_ref()?;
        Some(RailImpedance {
            net: &self.net,
            seen_from: &swept.seen_from,
            pdn: &swept.pdn,
            capacitor_names: &swept.capacitors,
            sweep: &swept.sweep,
            // the three values are the user's; the voltage of the power tree is, too
            target: self.target.map(|t| (t, &LimitBasis::Confirmed)),
            design: self.proposal.as_ref().map(|p| (&p.input, &p.design)),
            assumptions: &self.notes,
        })
    }
}

impl TracetiumApp {
    /// The rails of a board for a page, by net name, and the names of those whose result is outdated.
    pub(super) fn impedance_of_board(&mut self, board: &str) -> (Vec<Rail>, Vec<String>) {
        let runs = self.pdn.runs.impedance.iter();
        let calculated = runs.filter(|((b, _), o)| {
            let answer = o.answer.as_ref();
            b == board && answer.is_some_and(|a| a.swept.is_some())
        });
        let supplies: Vec<OurId> = calculated.map(|((_, id), _)| *id).collect();
        let (mut rails, mut old) = (Vec::new(), Vec::new());
        for id in supplies {
            // a net that is no supply any more has nothing to show
            let Ok(z) = self.impedance_now(board, id) else {
                continue;
            };
            let net = z.net(id).to_string();
            match Rail::of(z) {
                Some(r) => rails.push(r),
                None => old.push(net),
            }
        }
        rails.sort_by(|a, b| tr_conn::natural(&a.net.0, &b.net.0));
        (rails, old)
    }

    /// `Write Report…` of the Impedance part: the page `Impedance - <board>.html` in the output folder of the project.
    pub fn write_impedance_report(&mut self, board: &str) -> Result<PathBuf, String> {
        let (rails, old) = self.impedance_of_board(board);
        let rails: Vec<_> = rails.iter().filter_map(Rail::for_report).collect();
        if rails.is_empty() {
            return Err("Calculate the impedance first".into());
        }
        let about = PageAbout {
            board: tab_name(board),
            project: &self.project_stem(),
            date: &today(),
            version: &version(),
        };
        let page = tr_pdn_report::impedance_html(&about, &rails, &old);
        self.write_output(&tr_pdn_report::impedance_file_name(board), &page)
    }

    pub(super) fn impedance_report_command(&mut self, board: &str) {
        let written = self.write_impedance_report(board);
        self.report_written(board, written);
    }
}
