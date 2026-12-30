use std::collections::HashMap;
use uuid::Uuid;

/// Column assignments produced by [`assign_cols`].
pub struct ColAssignment {
    /// source_id → assigned column index
    pub src_cols: HashMap<Uuid, usize>,
    /// connection_id → assigned column index
    pub conn_cols: HashMap<Uuid, usize>,
    /// column for events that belong to no visible source (None if no such events)
    pub orphan_col: Option<usize>,
    /// total columns needed (≥ 1)
    pub total_cols: usize,
}

/// Compact (git-tree style) column assignment.
///
/// Each lane (source, orphan, connection) is active from `first_row` to `last_row`.
/// Columns are reused as soon as a lane ends, so you get the minimum number of columns.
///
/// Inputs are already sorted in display order (sources first, then orphan, then
/// connections).  Within the same `first_row`, earlier inputs stay left.
pub fn assign_cols(
    src_rows: &[(Uuid, Vec<usize>)],
    orphan_rows: &[usize],
    conn_rows: &[(Uuid, Vec<usize>)],
) -> ColAssignment {
    enum Kind {
        Src(Uuid),
        Orphan,
        Conn(Uuid),
    }

    // (first_row, last_row, original_priority, kind)
    let mut lanes: Vec<(usize, usize, usize, Kind)> = Vec::new();

    for (i, (id, rows)) in src_rows.iter().enumerate() {
        if let (Some(&f), Some(&l)) = (rows.first(), rows.last()) {
            lanes.push((f, l, i, Kind::Src(*id)));
        }
    }
    if let (Some(&f), Some(&l)) = (orphan_rows.first(), orphan_rows.last()) {
        lanes.push((f, l, src_rows.len(), Kind::Orphan));
    }
    for (i, (id, rows)) in conn_rows.iter().enumerate() {
        if let (Some(&f), Some(&l)) = (rows.first(), rows.last()) {
            lanes.push((f, l, src_rows.len() + 1 + i, Kind::Conn(*id)));
        }
    }

    // Sort: earlier first_row first; tie-break by original priority (preserves order)
    lanes.sort_unstable_by(|a, b| a.0.cmp(&b.0).then(a.2.cmp(&b.2)));

    // Greedy column assignment.
    // col_end[c] = the last row that column c is occupied.
    // A column is free for a lane starting at `first` when col_end[c] < first.
    let mut col_end: Vec<usize> = Vec::new();
    let mut assigned: Vec<usize> = Vec::with_capacity(lanes.len());

    for &(first, last, _, _) in &lanes {
        // Prefer the lowest-numbered free column (keeps lanes left-aligned)
        let col = col_end
            .iter()
            .enumerate()
            .find(|(_, e)| **e < first)
            .map(|(i, _)| i);
        let col = match col {
            Some(c) => {
                col_end[c] = last;
                c
            }
            None => {
                let c = col_end.len();
                col_end.push(last);
                c
            }
        };
        assigned.push(col);
    }

    let total_cols = col_end.len().max(1);
    let mut src_cols = HashMap::new();
    let mut conn_cols = HashMap::new();
    let mut orphan_col = None;

    for (i, (_, _, _, kind)) in lanes.iter().enumerate() {
        let col = assigned[i];
        match kind {
            Kind::Src(id) => {
                src_cols.insert(*id, col);
            }
            Kind::Conn(id) => {
                conn_cols.insert(*id, col);
            }
            Kind::Orphan => {
                orphan_col = Some(col);
            }
        }
    }

    ColAssignment {
        src_cols,
        conn_cols,
        orphan_col,
        total_cols,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use uuid::Uuid;

    fn src(id: Uuid, rows: &[usize]) -> (Uuid, Vec<usize>) {
        (id, rows.to_vec())
    }

    #[test]
    fn single_source_gets_col_zero() {
        let id = Uuid::new_v4();
        let a = assign_cols(&[src(id, &[0, 1, 2])], &[], &[]);
        assert_eq!(a.src_cols[&id], 0);
        assert_eq!(a.total_cols, 1);
    }

    #[test]
    fn two_overlapping_sources_get_different_cols() {
        let a = Uuid::new_v4();
        let b = Uuid::new_v4();
        let r = assign_cols(&[src(a, &[0, 1, 2]), src(b, &[1, 2, 3])], &[], &[]);
        assert_ne!(r.src_cols[&a], r.src_cols[&b]);
        assert_eq!(r.total_cols, 2);
    }

    #[test]
    fn non_overlapping_sources_reuse_column() {
        // a ends at row 2, b starts at row 3 → b can reuse column 0
        let a = Uuid::new_v4();
        let b = Uuid::new_v4();
        let r = assign_cols(&[src(a, &[0, 1, 2]), src(b, &[3, 4, 5])], &[], &[]);
        assert_eq!(
            r.src_cols[&a], r.src_cols[&b],
            "non-overlapping lanes should share a column"
        );
        assert_eq!(r.total_cols, 1);
    }

    #[test]
    fn orphan_rows_get_a_column() {
        let r = assign_cols(&[], &[0, 1, 2], &[]);
        assert!(r.orphan_col.is_some());
        assert_eq!(r.total_cols, 1);
    }

    #[test]
    fn conn_rows_get_assigned_after_sources() {
        let s = Uuid::new_v4();
        let c = Uuid::new_v4();
        // source rows 0–2, connection rows 0–2 → both need col 0 is taken, conn gets col 1
        let r = assign_cols(&[src(s, &[0, 1, 2])], &[], &[(c, vec![0, 1, 2])]);
        assert_ne!(r.src_cols[&s], r.conn_cols[&c]);
        assert_eq!(r.total_cols, 2);
    }

    #[test]
    fn empty_input_gives_one_col() {
        let r = assign_cols(&[], &[], &[]);
        assert_eq!(r.total_cols, 1);
        assert!(r.orphan_col.is_none());
    }

    #[test]
    fn three_lanes_packed_into_two_cols() {
        // a: rows 0–1, b: rows 2–3, c: rows 0–1
        // a and c overlap → different cols; b doesn't overlap a → reuses col 0 or 1
        let a = Uuid::new_v4();
        let b = Uuid::new_v4();
        let c = Uuid::new_v4();
        let r = assign_cols(
            &[src(a, &[0, 1]), src(b, &[2, 3]), src(c, &[0, 1])],
            &[],
            &[],
        );
        assert_ne!(r.src_cols[&a], r.src_cols[&c]);
        assert!(
            r.total_cols <= 2,
            "should pack into at most 2 cols, got {}",
            r.total_cols
        );
    }
}
