//! Small sorted windows: insert and remove keep a slice sorted (used for sliding medians and percentiles).

/// Inserts `v` into `win[..len - 1]` (sorted), keeping `win[..len]` sorted.
pub(crate) fn sorted_insert(win: &mut [f32], v: f32) {
    let len = win.len();
    let at = win[..len - 1].partition_point(|x| x.total_cmp(&v).is_lt());
    win.copy_within(at..len - 1, at + 1);
    win[at] = v;
}

/// Removes one `v` from the sorted `win`; `win[..len - 1]` stays sorted.
pub(crate) fn sorted_remove(win: &mut [f32], v: f32) {
    let at = win.partition_point(|x| x.total_cmp(&v).is_lt());
    debug_assert!(
        at < win.len() && win[at].total_cmp(&v).is_eq(),
        "value not in window"
    );
    win.copy_within(at + 1.., at);
}
