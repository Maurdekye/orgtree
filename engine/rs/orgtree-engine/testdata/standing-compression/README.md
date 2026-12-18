# Standing-instruction wording fixtures

`seat-A.txt` and `seat-B.txt` are the complete, approved synthetic examples
from the 2026-10-20 proposal (user approval 20:03Z), not snapshots regenerated
from the implementation under test. UTF-8/LF lengths are now 10,739 and 10,751 bytes
(they were 10,389 and 10,401 when approved; later intentional wording updates
include the app and panel mention sentence of 2026-10-27, user m449dc0a35cbe,
presentations in the same rule, user m669486afd267, and the mail mention sentence of
2026-10-31, user mc8c2830e7a03; later paragraphs are listed in docs/skills/INSTRUCTIONS-TRIM.md, the latest the
FORMATTING paragraph of 2026-12-06, user m95493a722240, and the REACTIONS line of
2026-12-06, user ma51b02ef0fa9, after which they were 13,484 and 13,496 bytes, and the FEEDS note of
2026-12-18, coordinator-approved wording for 4.14.0-alpha.1 of the user-approved feeds design, after which they are
13,820 and 13,832 bytes).
The baseline at `3dc709564f7fb70e839d0a6a33606815facd9c03` rendered 11,649 and
11,661 bytes. Both fixtures use fake identities, paths and charters.

`legacy-3dc7095.json` records the baseline renderer's UTF-8 byte lengths and
SHA-256 fingerprints for 20 no-skills profiles. It protects legacy wording,
notes, paths and lane-specific behavior from accidental edits to shared text.
The test first undoes the approved later changes: the mention passages, the
Claude tool-loading correction, and the `orgtree_apps` entry that custom apps
(2026-10-25) add to the tool list of read-only scopes.
The matrix covers five lanes, top-level/subordinate seats and writable/
read-only scopes. Trimmed counterparts bring the render evidence to 40 profiles.

The tests in `runtime/identity/compression_tests.rs` use the real identity
builder without starting an engine, reading live data or opening a database.
Set `ORGTREE_IDENTITY_RENDER_DIR` to a disposable output directory and run the
`export_compression_profiles` test with `--nocapture` to obtain `profiles.json`
and the two example renders. Exact wording changes require an intentional
fixture update; byte-only changes are not evidence that a rule was preserved.

See [INSTRUCTIONS-TRIM](../../../../../docs/skills/INSTRUCTIONS-TRIM.md#14-approved-wording-compression-2026-10-20)
for the approved scope and the separate tool-description caps.
