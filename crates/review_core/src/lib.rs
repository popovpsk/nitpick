pub mod blame;
pub mod diff_link;
pub mod feed;
pub mod fuzzy;
pub mod hidden;
pub mod language;
pub mod line_map;
pub mod markdown_edit;
pub mod md_diff;
pub mod moved;
pub mod note;
pub mod overview;
pub mod rail;
pub mod svg;
pub mod timestamp;
pub mod tree;
pub mod viewed;

pub use diff_link::DiffLink;
pub use feed::{CollapseAnchor, FeedFocus, FeedItem, FeedViewport, HeaderRect, StickyHeader};
pub use fuzzy::{FuzzyMatch, Ranked, fuzzy_match, highlight_ranges, rank};
pub use hidden::{HideRules, RuleError};
pub use language::language_override;
pub use line_map::{
    Change, LineKind, LineMap, Side, Span, file_spans, line_maps, new_side_line, side_lines,
};
pub use moved::{MovedBlock, MovedSpan};
pub use note::{CopiedNote, NoteAnchor, format_notes};
pub use svg::{SvgError, check_svg, svg_canvas};
pub use timestamp::parse_timestamp;
pub use tree::{
    FileStatus, FileTree, Node, NodeKind, Progress, Row, SectionRow, TreeFile, TreeShape,
    section_entries, section_rows,
};
pub use viewed::{ViewedStore, fingerprint, fingerprint_blobs, run_fingerprint, write_atomic};

#[cfg(test)]
mod blame_tests;
#[cfg(test)]
mod diff_link_tests;
#[cfg(test)]
mod feed_tests;
#[cfg(test)]
mod fuzzy_tests;
#[cfg(test)]
mod hidden_tests;
#[cfg(test)]
mod markdown_edit_tests;
#[cfg(test)]
mod md_diff_tests;
#[cfg(test)]
mod moved_tests;
#[cfg(test)]
mod overview_tests;
#[cfg(test)]
mod rail_tests;
#[cfg(test)]
mod svg_tests;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod timestamp_tests;
