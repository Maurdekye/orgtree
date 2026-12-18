//! K54 completion (lead m56fe91f19cc8; counts agreed with the tools seat, me90b02f980c1): a digest pass counts
//! only the rows `take_feed` really took. A row the pass read but did not take was deleted by an ending meanwhile
//! (unsubscribe, a lost right, a retire) or taken by another pass for the same agent: it is neither shown nor
//! counted, so nothing that left with a subscription alerts, and two passes never count one row twice.
//! `new_total = |kept ∩ taken| + |taken \ loaded|`; `wakes` from the kept rows and the taken rows beyond the loaded.
//! Pure: no database.
use super::{counts, Counted, Loaded};
use crate::domain::hub_feeds::Taken;

fn l(id: i64, kept: bool, wake: bool) -> Loaded {
    Loaded { id, kept, wake }
}

fn t(id: i64, wake: bool, read: bool) -> Taken {
    Taken { id, wake, read }
}

#[test]
fn rows_an_ending_deleted_before_the_take_are_neither_shown_nor_counted() {
    // three rows read and kept; an unsubscribe deleted 2 and 3 before the take, so only 1 was taken
    let loaded = [l(3, true, true), l(2, true, false), l(1, true, false)];
    let got = counts(&loaded, &[t(1, false, false)]);
    assert_eq!(got, Counted { kept: vec![1], total: 1, wakes: false }, "the waking row 3 went with the subscription: it neither shows nor wakes");
}

#[test]
fn a_second_pass_that_takes_nothing_writes_nothing() {
    // another pass for the same agent took every row first: this one counts none of what it read
    let loaded = [l(6, true, true), l(5, true, false)];
    let got = counts(&loaded, &[]);
    assert_eq!(got, Counted { kept: vec![], total: 0, wakes: false }, "no double count, no wake");
}

#[test]
fn the_rows_beyond_the_loaded_ones_count_from_the_take_and_the_recheck_drops_still_count_out() {
    // loaded 6 (kept) and 5 (dropped by the recheck); 3 and 4 were beyond the loaded ones and were taken too
    let loaded = [l(6, true, false), l(5, false, true)];
    let got = counts(&loaded, &[t(3, true, false), t(4, false, false), t(5, true, false), t(6, false, false)]);
    assert_eq!(got, Counted { kept: vec![6], total: 3, wakes: true }, "6 shown, 3 and 4 counted; row 3 beyond wakes");
    // the dropped row 5 wakes but is not delivered: it makes nothing wake
    let got = counts(&loaded, &[t(5, true, false), t(6, false, false)]);
    assert_eq!(got, Counted { kept: vec![6], total: 1, wakes: false }, "a dropped row never makes the digest wake");
}

#[test]
fn when_everything_read_was_taken_the_counts_are_todays() {
    let loaded = [l(9, true, false), l(8, false, false), l(7, true, true)];
    let got = counts(&loaded, &[t(7, true, false), t(8, false, false), t(9, false, false)]);
    assert_eq!(got, Counted { kept: vec![9, 7], total: 2, wakes: true });
}

/// The lead's point 2 (mad9982a32199), agreed with the tools seat (m7937ffd984b6): a taken row beyond the loaded
/// ones whose post the agent has read (it read the feed by hand while its posts were held, say) is neither counted
/// nor allowed to wake. The loaded ones are already right: `may_receive` drops a read post.
#[test]
fn a_taken_row_the_agent_has_read_is_neither_counted_nor_waking() {
    let loaded = [l(9, true, false)];
    let got = counts(&loaded, &[t(3, true, true), t(4, false, true), t(5, false, false), t(9, false, false)]);
    assert_eq!(got, Counted { kept: vec![9], total: 2, wakes: false }, "9 shown and 5 counted; 3 and 4 were read, and 3 does not wake");
}

/// And a loaded row whose post was read is not shown again (K55 point 5), here as in `may_receive`.
#[test]
fn a_loaded_row_the_agent_has_read_is_not_shown() {
    let loaded = [l(9, true, true), l(8, true, false)];
    let got = counts(&loaded, &[t(8, false, false), t(9, true, true)]);
    assert_eq!(got, Counted { kept: vec![8], total: 1, wakes: false });
}
