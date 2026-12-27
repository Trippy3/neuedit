//! Which part of the text being composed in an input method is the one being converted.
//!
//! On macOS an input method tells it by the underline: thick for the clause that the arrow
//! keys and the space bar work on, thin for the rest. Before converting, all of it is thin.

use std::ops::Range;

/// The kind of line in an `NSUnderlineStyle`, without its pattern and options.
const KIND: isize = 0x0f;
/// `NSUnderlineStyleThick`.
const THICK: isize = 0x02;

/// The clause being converted, of `runs`: parts of the text one after the other, each with
/// its `NSUnderlineStyle`.
pub fn converted(runs: impl IntoIterator<Item = (Range<usize>, isize)>) -> Option<Range<usize>> {
    runs.into_iter()
        .filter(|(range, style)| !range.is_empty() && style & KIND == THICK)
        .map(|(range, _)| range)
        // One clause may come in several parts, for other attributes. Another one apart from
        // it is not expected; the first counts.
        .reduce(|clause, next| {
            if next.start == clause.end {
                clause.start..next.end
            } else {
                clause
            }
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn is_the_part_with_a_thick_line() {
        assert_eq!(converted([(0..2, 1), (2..5, 2), (5..7, 1)]), Some(2..5));
        assert_eq!(converted([(0..4, 2)]), Some(0..4));
        // With a pattern: dots, by word.
        assert_eq!(converted([(0..1, 1), (1..3, 0x8102)]), Some(1..3));
    }

    #[test]
    fn is_none_before_converting() {
        assert_eq!(converted([]), None);
        assert_eq!(converted([(0..4, 1)]), None);
        assert_eq!(converted([(0..4, 0), (4..6, 9)]), None);
        assert_eq!(converted([(0..0, 2)]), None);
    }

    #[test]
    fn may_come_in_parts() {
        assert_eq!(converted([(0..2, 2), (2..3, 2), (3..5, 1)]), Some(0..3));
        assert_eq!(converted([(0..2, 2), (2..3, 1), (3..5, 2)]), Some(0..2));
    }
}
