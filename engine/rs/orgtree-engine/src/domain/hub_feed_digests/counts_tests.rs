//! K54 completion (lead m56fe91f19cc8; counts agreed with the tools seat, me90b02f980c1): a digest pass counts
//! only the rows `take_feed` really took. A row the pass read but did not take was deleted by an ending meanwhile
//! (unsubscribe, a lost right, a retire) or taken by another pass for the same agent: it is neither shown nor
//! counted, so nothing that left with a subscription alerts, and two passes never count one row twice.
//! `new_total = |kept ∩ taken| + |taken \ loaded|`; `wakes` from the kept rows and the taken rows beyond the loaded.
//! Pure: no database.
use super::{counts, Counted, Loaded};

fn l(id: i64, kept: bool, wake: bool) -> Loaded {
    Loaded { id, kept, wake }
}

#[test]
fn rows_an_ending_deleted_before_the_take_are_neither_shown_nor_counted() {
    // three rows read and kept; an unsubscribe deleted 2 and 3 before the take, so only 1 was taken
    let loaded = [l(3, true, true), l(2, true, false), l(1, true, false)];
    let got = counts(&loaded, &[(1, false)], 3, true);
    assert_eq!(got, Counted { kept: vec![1], total: 1, wakes: false }, "the waking row 3 went with the subscription: it neither shows nor wakes");
}

#[test]
fn a_second_pass_that_takes_nothing_writes_nothing() {
    // another pass for the same agent took every row first: this one counts none of what it read
    let loaded = [l(6, true, true), l(5, true, false)];
    let got = counts(&loaded, &[], 2, true);
    assert_eq!(got, Counted { kept: vec![], total: 0, wakes: false }, "no double count, no wake");
}

#[test]
fn the_rows_beyond_the_loaded_ones_count_from_the_take_and_the_recheck_drops_still_count_out() {
    // loaded 6 (kept) and 5 (dropped by the recheck); 3 and 4 were beyond the loaded ones and were taken too
    let loaded = [l(6, true, false), l(5, false, true)];
    let got = counts(&loaded, &[(3, true), (4, false), (5, true), (6, false)], 4, true);
    assert_eq!(got, Counted { kept: vec![6], total: 3, wakes: true }, "6 shown, 3 and 4 counted; row 3 beyond wakes");
    // the dropped row 5 wakes but is not delivered: it makes nothing wake
    let got = counts(&loaded, &[(5, true), (6, false)], 2, true);
    assert_eq!(got, Counted { kept: vec![6], total: 1, wakes: false }, "a dropped row never makes the digest wake");
}

#[test]
fn when_everything_read_was_taken_the_counts_are_todays() {
    let loaded = [l(9, true, false), l(8, false, false), l(7, true, true)];
    let got = counts(&loaded, &[(7, true), (8, false), (9, false)], 3, true);
    assert_eq!(got, Counted { kept: vec![9, 7], total: 2, wakes: true });
}
