//! Copper layers of the stack-up in metres.

use tr_model::{Board, StackEntry};
use tr_pdn::{CopperLayer, LayerIndex, PdnError};

use crate::extract::metres;

/// The copper layers of the board with thickness and height, ready for [`tr_pdn::DcProblem::layers`].
///
/// A copper layer without thickness, or no dielectric between two copper layers, is [`PdnError::MissingData`]:
/// resistances computed from a guessed value would look measured.
pub fn copper_layers(b: &Board) -> Result<Vec<CopperLayer>, PdnError> {
    let st = b.stackup();
    let mut above_bottom: i64 = 0;
    let mut out = Vec::new();
    let mut gap: Option<i64> = None;
    for e in st.entries.iter().rev() {
        match e {
            StackEntry::Dielectric { thickness, .. } => {
                if *thickness < 0 {
                    return Err(PdnError::InvalidInput {
                        field: "stack-up dielectric thickness".into(),
                        reason: "negative".into(),
                    });
                }
                above_bottom = above_bottom.saturating_add(*thickness);
                gap = gap.map(|g| g.saturating_add(*thickness));
            }
            StackEntry::Copper {
                index,
                name,
                thickness,
                ..
            } => {
                if *thickness <= 0 {
                    return Err(PdnError::MissingData {
                        what: format!("copper thickness of layer {name}"),
                    });
                }
                if gap == Some(0) {
                    return Err(PdnError::MissingData {
                        what: format!("dielectric thickness below layer {name}"),
                    });
                }
                out.push(CopperLayer {
                    index: LayerIndex(u32::from(*index)),
                    thickness_m: metres(*thickness),
                    z_m: metres(above_bottom) + metres(*thickness) / 2.0,
                });
                above_bottom = above_bottom.saturating_add(*thickness);
                gap = Some(0);
            }
        }
    }
    out.reverse();
    if out.is_empty() {
        return Err(PdnError::MissingData {
            what: "copper layers of the stack-up".into(),
        });
    }
    if (0u32..).zip(&out).any(|(i, l)| l.index.0 != i) {
        return Err(PdnError::InvalidInput {
            field: "stack-up".into(),
            reason: "copper layers are not numbered from the top".into(),
        });
    }
    Ok(out)
}
