//! The gaps of what Zeabur reads of other products' objects.
//!
//! Zeabur reads another operator's object through a type checked against the CRD of the release
//! the catalogue installs. A part of the object that does not read is a [`ViewGap`]: only the
//! conclusion that needs it is unknown, and the rest of the object still reads.

use zeabur_model::ViewGap;

/// `gaps` without repeats, in order.
pub(crate) fn unique(gaps: &[ViewGap]) -> Vec<ViewGap> {
    let mut out: Vec<ViewGap> = Vec::new();
    for gap in gaps {
        if !out.contains(gap) {
            out.push(gap.clone());
        }
    }
    out
}
