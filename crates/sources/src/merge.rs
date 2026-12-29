//! One source file changed by two sides, joined as git joins it (ADR-0048).

use civ5vp_core::{BoundaryError, SourceMerge};
use gix::merge::blob::Resolution;
use gix::merge::blob::builtin_driver::text::{Conflict, ConflictStyle, Labels, Options};

/// A length no line of source code begins with by chance, so that finding the first marker finds
/// the first conflict.
const MARKER_SIZE: std::num::NonZeroU8 = std::num::NonZeroU8::new(40).unwrap();

pub(crate) fn merge(base: &[u8], ours: &[u8], theirs: &[u8]) -> Result<SourceMerge, BoundaryError> {
    let mut merged = Vec::new();
    let mut input = Default::default();
    let resolution = gix::merge::blob::builtin_driver::text(
        &mut merged,
        &mut input,
        Labels::default(),
        ours,
        base,
        theirs,
        Options {
            conflict: Conflict::Keep {
                style: ConflictStyle::Merge,
                marker_size: MARKER_SIZE,
            },
            ..Options::default()
        },
    );
    if resolution == Resolution::Complete {
        return Ok(SourceMerge::Merged(merged));
    }
    let marker = [b'<'; MARKER_SIZE.get() as usize];
    let line = merged
        .split(|byte| *byte == b'\n')
        .position(|line| line.starts_with(&marker))
        .map_or(1, |index| index + 1);
    Ok(SourceMerge::Conflict { line })
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    const BASE: &[u8] = b"a\nb\nc\nd\ne\nf\ng\n";

    #[test]
    fn changes_in_different_places_are_joined() {
        let merged = merge(BASE, b"A\nb\nc\nd\ne\nf\ng\n", b"a\nb\nc\nd\ne\nf\nnew\ng\n").unwrap();
        assert_eq!(merged, SourceMerge::Merged(b"A\nb\nc\nd\ne\nf\nnew\ng\n".to_vec()));
    }

    #[test]
    fn the_same_change_on_both_sides_is_one_change() {
        let changed = b"a\nb\nc\nX\ne\nf\ng\n";
        assert_eq!(
            merge(BASE, changed, changed).unwrap(),
            SourceMerge::Merged(changed.to_vec())
        );
    }

    #[test]
    fn one_line_changed_two_ways_is_a_conflict_with_its_line() {
        assert_eq!(
            merge(BASE, b"a\nb\nc\nX\ne\nf\ng\n", b"a\nb\nc\nY\ne\nf\ng\n").unwrap(),
            SourceMerge::Conflict { line: 4 }
        );
    }

    /// Git leaves these two to a person, and so does the launcher.
    #[test]
    fn a_line_deleted_on_one_side_and_changed_on_the_other_is_a_conflict() {
        assert!(matches!(
            merge(BASE, b"a\nb\nc\ne\nf\ng\n", b"a\nb\nc\nY\ne\nf\ng\n").unwrap(),
            SourceMerge::Conflict { .. }
        ));
    }
}
