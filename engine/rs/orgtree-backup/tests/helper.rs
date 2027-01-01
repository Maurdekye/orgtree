//! The helper as the engine uses it: the real program, one JSON line per command.
use std::fs::{self, File};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

use serde_json::{json, Value};

struct Helper {
    child: Child,
    to: Option<ChildStdin>,
    from: BufReader<ChildStdout>,
}

impl Helper {
    fn start(repo: &Path) -> Self {
        let mut child = Command::new(env!("CARGO_BIN_EXE_orgtree-backup")).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
        let to = child.stdin.take();
        let from = BufReader::new(child.stdout.take().unwrap());
        let mut h = Self { child, to, from };
        h.ok(json!({"cmd": "open", "repo": repo, "key": "test-key", "create": true}));
        h
    }
    fn send(&mut self, v: &Value) {
        writeln!(self.to.as_mut().unwrap(), "{v}").unwrap();
    }
    fn answer(&mut self) -> Value {
        loop {
            let mut line = String::new();
            assert!(self.from.read_line(&mut line).unwrap() > 0, "the helper ended");
            let v: Value = serde_json::from_str(&line).unwrap();
            if v["ev"] != "progress" {
                return v;
            }
        }
    }
    fn call(&mut self, v: Value) -> Value {
        self.send(&v);
        self.answer()
    }
    fn ok(&mut self, v: Value) -> Value {
        let a = self.call(v);
        assert_eq!(a["ev"], "done", "{a}");
        a["result"].clone()
    }
    fn part(&mut self, run: &str, src: &Path) -> Value {
        self.ok(json!({"cmd": "part", "name": "files", "run": run, "roots": [{"src": src, "as": "data"}], "skip_regenerable": true}))
    }
    /// one part, tied up as a backup; its snapshot
    fn backup(&mut self, run: &str, src: &Path) -> Value {
        let p = self.part(run, src);
        self.ok(json!({"cmd": "finish", "run": run, "info": {"parts": [p["snapshot"]]}}));
        p
    }
    fn restore(&mut self, part: &Value, to: &Path) -> Value {
        self.ok(json!({"cmd": "restore", "parts": [part["snapshot"]], "to": to, "strip": "data"}))
    }
}

impl Drop for Helper {
    fn drop(&mut self) {
        self.to.take();
        let _ = self.child.wait();
    }
}

struct Dirs {
    _t: tempfile::TempDir,
    src: PathBuf,
    repo: PathBuf,
    out: PathBuf,
}

fn dirs() -> Dirs {
    let t = tempfile::tempdir().unwrap();
    let d = Dirs { src: t.path().join("src"), repo: t.path().join("repo"), out: t.path().join("out"), _t: t };
    fs::create_dir_all(&d.src).unwrap();
    d
}

/// bytes that neither compress nor repeat
fn noise(seed: u64, n: usize) -> Vec<u8> {
    let mut x = seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1;
    let mut v = Vec::with_capacity(n + 8);
    while v.len() < n {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        v.extend_from_slice(&x.to_le_bytes());
    }
    v.truncate(n);
    v
}

fn all_files(dir: &Path) -> Vec<(String, Vec<u8>)> {
    fn go(top: &Path, dir: &Path, out: &mut Vec<(String, Vec<u8>)>) {
        for e in fs::read_dir(dir).unwrap() {
            let p = e.unwrap().path();
            let name = p.strip_prefix(top).unwrap().to_string_lossy().replace('\\', "/");
            if p.is_dir() {
                out.push((name + "/", vec![]));
                go(top, &p, out);
            } else {
                out.push((name, fs::read(&p).unwrap()));
            }
        }
    }
    let mut out = vec![];
    go(dir, dir, &mut out);
    out.sort();
    out
}

#[test]
fn everything_comes_back_and_a_second_backup_stores_only_what_changed() {
    let d = dirs();
    fs::create_dir_all(d.src.join("a/deep/er")).unwrap();
    fs::create_dir_all(d.src.join("empty folder")).unwrap();
    fs::write(d.src.join("a/big.bin"), noise(1, 6_000_000)).unwrap();
    fs::write(d.src.join("a/deep/er/päper \u{1f4c4}.txt"), "hello").unwrap();
    fs::write(d.src.join("a.txt"), "beside a").unwrap(); // sorts between `a` and `a/…` if compared as text
    fs::write(d.src.join("empty.txt"), "").unwrap();
    let mut h = Helper::start(&d.repo);
    let first = h.backup("r1", &d.src);
    assert_eq!(first["problems"], json!([]));
    fs::write(d.src.join("new.txt"), "new").unwrap();
    let second = h.backup("r2", &d.src);
    assert!(second["stored"].as_u64().unwrap() < 20_000, "{second}");
    assert_eq!((&second["new_files"], &second["changed_files"]), (&json!(1), &json!(0)));
    h.restore(&second, &d.out);
    assert_eq!(all_files(&d.out), all_files(&d.src));
    let when = |p: &Path| fs::metadata(p.join("a/big.bin")).unwrap().modified().unwrap();
    assert_eq!(when(&d.out), when(&d.src));
    // again into the same folder: nothing is written twice
    assert_eq!(h.restore(&second, &d.out)["already_there"], 5);
}

#[test]
fn only_a_finished_run_is_a_backup_and_the_key_is_needed() {
    let d = dirs();
    fs::write(d.src.join("x"), "x").unwrap();
    let mut h = Helper::start(&d.repo);
    h.part("r1", &d.src);
    assert_eq!(h.ok(json!({"cmd": "list"}))["backups"], json!([]));
    h.ok(json!({"cmd": "finish", "run": "r1", "info": {"by": "user"}}));
    let l = h.ok(json!({"cmd": "list"}));
    assert_eq!((&l["backups"][0]["run"], &l["backups"][0]["info"]["by"]), (&json!("r1"), &json!("user")));
    let no = h.call(json!({"cmd": "open", "repo": d.repo, "key": "another"}));
    assert_eq!(no["ev"], "failed");
    assert!(no["error"].as_str().unwrap().contains("recovery key"), "{no}");
}

#[test]
fn one_writes_and_others_may_look() {
    let d = dirs();
    fs::write(d.src.join("a.txt"), "a").unwrap();
    let mut h = Helper::start(&d.repo);
    h.backup("r1", &d.src);
    // what the first one is writing just now
    fs::create_dir_all(d.repo.join("unfinished")).unwrap();
    fs::write(d.repo.join("unfinished/x"), "half").unwrap();
    let mut second = Helper::start(&d.repo);
    assert_eq!(second.ok(json!({"cmd": "list"}))["backups"].as_array().unwrap().len(), 1);
    let no = second.call(json!({"cmd": "forget", "runs": []}));
    assert!(no["error"].as_str().unwrap().contains("another Orgtree"), "{no}");
    assert!(d.repo.join("unfinished/x").exists());
    drop(h);
    second.ok(json!({"cmd": "forget", "runs": []}));
    assert!(!d.repo.join("unfinished/x").exists());
}

#[test]
fn folders_that_programs_make_again_are_left_out() {
    let d = dirs();
    for (dir, file) in [("p/node_modules/m", "i.js"), ("p/target", "o.rlib"), ("p/made", "o.o"), ("p/__pycache__", "c.pyc")] {
        fs::create_dir_all(d.src.join(dir)).unwrap();
        fs::write(d.src.join(dir).join(file), "x").unwrap();
    }
    fs::write(d.src.join("p/made/CACHEDIR.TAG"), "Signature: 8a477f597d28d172789f06886806bc55\n# cargo").unwrap();
    let mut h = Helper::start(&d.repo);
    let p = h.backup("r1", &d.src);
    h.restore(&p, &d.out);
    let names: Vec<_> = all_files(&d.out).into_iter().map(|f| f.0).collect();
    // a folder that is only called target may be the user's own work
    assert_eq!(names, ["p/", "p/target/", "p/target/o.rlib"]);
}

/// A listing on Windows still shows the old size and date then.
#[test]
fn a_file_that_a_program_keeps_open_is_saved_as_it_is_now() {
    let d = dirs();
    let p = d.src.join("talk.jsonl");
    let mut f = File::create(&p).unwrap();
    f.write_all(b"one\n").unwrap();
    let mut h = Helper::start(&d.repo);
    h.backup("r1", &d.src);
    std::thread::sleep(std::time::Duration::from_millis(50));
    f.write_all(b"two\n").unwrap();
    let second = h.backup("r2", &d.src);
    h.restore(&second, &d.out);
    assert_eq!(fs::read_to_string(d.out.join("talk.jsonl")).unwrap(), "one\ntwo\n");
}

#[cfg(windows)]
#[test]
fn a_locked_file_is_named_and_the_rest_is_saved() {
    use std::os::windows::fs::OpenOptionsExt;
    let d = dirs();
    fs::write(d.src.join("ok.txt"), "ok").unwrap();
    let _locked = File::options().write(true).create(true).share_mode(0).open(d.src.join("locked.txt")).unwrap();
    let mut h = Helper::start(&d.repo);
    let p = h.backup("r1", &d.src);
    assert_eq!(p["problems"], json!([{"path": "data/locked.txt", "why": "another program has locked it"}]));
    h.restore(&p, &d.out);
    assert_eq!(all_files(&d.out), [("ok.txt".to_string(), b"ok".to_vec())]);
}

#[test]
fn a_database_that_is_being_written_comes_back_sound() {
    let d = dirs();
    let db = d.src.join("state.sqlite");
    let c = rusqlite::Connection::open(&db).unwrap();
    c.execute_batch("PRAGMA journal_mode=WAL; PRAGMA wal_autocheckpoint=20; CREATE TABLE t(id INTEGER PRIMARY KEY, b BLOB); CREATE INDEX i ON t(b);").unwrap();
    for i in 0..3000u64 {
        c.execute("INSERT INTO t(b) VALUES (?1)", [noise(i + 1, 2000)]).unwrap();
    }
    let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let (s2, db2) = (stop.clone(), db.clone());
    let writer = std::thread::spawn(move || {
        let c = rusqlite::Connection::open(db2).unwrap();
        c.busy_timeout(std::time::Duration::from_secs(5)).unwrap();
        c.execute_batch("PRAGMA wal_autocheckpoint=20").unwrap();
        let mut n = 0u64;
        while !s2.load(std::sync::atomic::Ordering::Relaxed) {
            c.execute("UPDATE t SET b=?1 WHERE id=?2", rusqlite::params![noise(n + 77, 2000), n % 3000 + 1]).unwrap();
            c.execute("INSERT INTO t(b) VALUES (?1)", [noise(n + 9_000_000, 500)]).unwrap();
            n += 1;
        }
        n
    });
    let mut h = Helper::start(&d.repo);
    for round in 0..6 {
        let before: i64 = c.query_row("SELECT count(*) FROM t", [], |r| r.get(0)).unwrap();
        let p = h.backup(&format!("r{round}"), &d.src);
        assert_eq!(p["problems"], json!([]));
        let out = d.out.join(round.to_string());
        h.restore(&p, &out);
        assert!(!out.join("state.sqlite-shm").exists());
        let r = rusqlite::Connection::open(out.join("state.sqlite")).unwrap();
        assert_eq!(r.query_row("PRAGMA integrity_check", [], |r| r.get::<_, String>(0)).unwrap(), "ok", "round {round}");
        assert!(r.query_row("SELECT count(*) FROM t", [], |r| r.get::<_, i64>(0)).unwrap() >= before, "round {round}");
    }
    stop.store(true, std::sync::atomic::Ordering::Relaxed);
    assert!(writer.join().unwrap() > 0);
}

/// Without progress points an abrupt end lost everything (measured 2026-12-29).
#[test]
fn a_killed_run_keeps_what_it_had_saved() {
    let d = dirs();
    for i in 0..60 {
        fs::write(d.src.join(format!("f{i:02}")), noise(i + 1, 10_000_000)).unwrap();
    }
    let mut h = Helper::start(&d.repo);
    h.send(&json!({"cmd": "part", "name": "files", "run": "r1", "roots": [{"src": d.src, "as": "data"}], "point_s": 1}));
    let points = || fs::read_dir(d.repo.join("snapshots")).map_or(0, Iterator::count);
    let start = std::time::Instant::now();
    while points() == 0 {
        assert!(start.elapsed().as_secs() < 120, "no progress point");
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    h.child.kill().unwrap();
    h.child.wait().unwrap();
    drop(h);
    let mut h = Helper::start(&d.repo);
    let p = h.backup("r2", &d.src);
    assert_eq!(p["snapshot"].as_str().unwrap().len(), 64, "a shortened id can stand for two");
    let (stored, all) = (p["stored"].as_u64().unwrap(), 600_000_000);
    assert!(stored < all * 97 / 100, "{stored} of {all} stored a second time");
    assert!(p["new_files"].as_u64().unwrap() < 60, "{p}");
    h.restore(&p, &d.out);
    assert!(all_files(&d.out) == all_files(&d.src));
    assert_eq!(h.ok(json!({"cmd": "check", "n": 0, "of": 1}))["sound"], true);
}

#[test]
fn a_damaged_piece_is_found_and_costs_only_its_own_files() {
    let d = dirs();
    fs::write(d.src.join("a"), noise(1, 3_000_000)).unwrap();
    let mut h = Helper::start(&d.repo);
    let one = h.part("r1", &d.src);
    let big = walk_files(&d.repo.join("data")).into_iter().max_by_key(|p| fs::metadata(p).unwrap().len()).unwrap();
    fs::write(d.src.join("b"), noise(2, 3_000_000)).unwrap();
    let two = h.backup("r2", &d.src);
    assert_eq!(h.ok(json!({"cmd": "verify-new"}))["bad"], json!([]));
    let mut bytes = fs::read(&big).unwrap();
    bytes[1_000_000] ^= 1;
    let _ = fs::set_permissions(&big, { let mut p = fs::metadata(&big).unwrap().permissions(); p.set_readonly(false); p });
    fs::write(&big, bytes).unwrap();
    drop(h);
    let mut h = Helper::start(&d.repo);
    let c = h.ok(json!({"cmd": "check", "n": 0, "of": 1}));
    assert_eq!(c["sound"], false, "{c}");
    // remembered: the next night's check reads other pieces
    assert_eq!(h.ok(json!({"cmd": "damaged"}))["damaged"], 1);
    // also after a run that was stopped while it looked
    drop(h);
    let mut h = Helper::start(&d.repo);
    h.send(&json!({"cmd": "cancel"}));
    assert_eq!(h.call(json!({"cmd": "damaged"}))["ev"], "failed");
    drop(h);
    let mut h = Helper::start(&d.repo);
    assert_eq!(h.ok(json!({"cmd": "damaged"}))["damaged"], 1);
    let r = h.restore(&two, &d.out);
    assert_eq!(r["problems"].as_array().unwrap().len(), 1, "{r}");
    assert_eq!(r["problems"][0]["path"], "data/a");
    assert!(fs::read(d.out.join("b")).unwrap() == noise(2, 3_000_000));
    assert!(one["snapshot"].is_string());
}

/// A piece the disk spoiled while it was written, by a run that was killed too: the next run saves those files again.
#[test]
fn a_new_piece_that_went_bad_is_written_again() {
    let d = dirs();
    fs::write(d.src.join("a"), noise(1, 3_000_000)).unwrap();
    let mut h = Helper::start(&d.repo);
    h.part("r1", &d.src);
    drop(h);
    let big = walk_files(&d.repo.join("data")).into_iter().max_by_key(|p| fs::metadata(p).unwrap().len()).unwrap();
    let mut bytes = fs::read(&big).unwrap();
    bytes[1_000_000] ^= 1;
    fs::write(&big, bytes).unwrap();
    let mut h = Helper::start(&d.repo);
    h.part("r2", &d.src);
    assert_eq!(h.ok(json!({"cmd": "verify-new"}))["bad"].as_array().unwrap().len(), 1);
    // the file is another one by then, so nothing brings the old piece back
    fs::write(d.src.join("a"), noise(3, 3_000_000)).unwrap();
    let p = h.backup("r3", &d.src);
    assert_eq!(h.ok(json!({"cmd": "verify-new"}))["bad"], json!([]));
    assert_eq!(h.ok(json!({"cmd": "check", "n": 0, "of": 1}))["sound"], true);
    h.restore(&p, &d.out);
    assert!(all_files(&d.out) == all_files(&d.src));
}

/// What a run that never finished had saved can go at once, when its room is needed.
#[test]
fn unfinished_tries_go_when_asked() {
    let d = dirs();
    fs::write(d.src.join("a"), noise(1, 40_000_000)).unwrap();
    let mut h = Helper::start(&d.repo);
    h.part("r1", &d.src);
    let before = walk(&d.repo);
    h.ok(json!({"cmd": "forget", "runs": []}));
    assert!(walk(&d.repo) + 1_000_000 > before, "young ones help the next run");
    h.ok(json!({"cmd": "forget", "runs": [], "tries": true}));
    assert!(walk(&d.repo) + 35_000_000 < before, "{before} -> {}", walk(&d.repo));
}

fn walk_files(dir: &Path) -> Vec<PathBuf> {
    fs::read_dir(dir).unwrap().map(|e| e.unwrap().path()).flat_map(|p| if p.is_dir() { walk_files(&p) } else { vec![p] }).collect()
}

fn walk(dir: &Path) -> u64 {
    fs::read_dir(dir).unwrap().map(|e| e.unwrap().path()).map(|p| if p.is_dir() { walk(&p) } else { fs::metadata(&p).unwrap().len() }).sum()
}

#[test]
fn old_backups_go_and_the_kept_one_is_whole() {
    let d = dirs();
    fs::write(d.src.join("stays"), noise(1, 4_000_000)).unwrap();
    fs::write(d.src.join("goes"), noise(2, 40_000_000)).unwrap();
    let mut h = Helper::start(&d.repo);
    h.backup("r1", &d.src);
    fs::remove_file(d.src.join("goes")).unwrap();
    let two = h.backup("r2", &d.src);
    // sizes only: the lock file cannot be read while the helper runs
    let size = || walk(&d.repo);
    let before = size();
    assert_eq!(h.ok(json!({"cmd": "forget", "runs": ["r1"]}))["damaged"], 0);
    assert!(size() + 30_000_000 < before, "{before} -> {}", size());
    assert_eq!(h.ok(json!({"cmd": "list"}))["backups"].as_array().unwrap().len(), 1);
    assert_eq!(h.ok(json!({"cmd": "check", "n": 0, "of": 1}))["sound"], true);
    h.restore(&two, &d.out);
    assert!(all_files(&d.out) == all_files(&d.src));
}

/// Writing small packs anew mixes files of all folders, and a restore then has to read each spot many times.
#[test]
fn clearing_up_leaves_small_packs_as_they_are() {
    let d = dirs();
    let mut h = Helper::start(&d.repo);
    fs::write(d.src.join("big"), noise(100, 30_000_000)).unwrap();
    h.backup("r0", &d.src);
    // this one is half needed later and has to be written anew
    fs::write(d.src.join("goes"), noise(101, 4_000_000)).unwrap();
    fs::write(d.src.join("stays"), noise(102, 500_000)).unwrap();
    for n in 0..10 {
        fs::write(d.src.join(format!("f{n}")), noise(n, 50_000)).unwrap();
        h.backup(&format!("r{}", n + 1), &d.src);
    }
    fs::remove_file(d.src.join("goes")).unwrap();
    let last = h.backup("last", &d.src);
    let packs = |from: usize, to: usize| all_files(&d.repo.join("data")).into_iter().filter(|f| (from..to).contains(&f.1.len())).map(|f| f.0).collect::<Vec<_>>();
    let (small, half) = (packs(50_000, 60_000), packs(4_000_000, 5_000_000));
    assert_eq!((small.len(), half.len()), (9, 1), "the first of the ten lies with the two");
    let runs: Vec<String> = (0..11).map(|n| format!("r{n}")).collect();
    assert_eq!(h.ok(json!({"cmd": "forget", "runs": runs}))["damaged"], 0);
    assert_eq!(packs(4_000_000, 5_000_000), Vec::<String>::new(), "what nobody needs still goes");
    assert_eq!(packs(50_000, 60_000), small);
    h.restore(&last, &d.out);
    assert!(all_files(&d.out) == all_files(&d.src));
}

/// Small packs are never combined (above), so they must not pile up, nor what nobody needs any more.
#[test]
fn many_nights_stay_within_bounds() {
    const NIGHTS: u64 = 40;
    let d = dirs();
    let mut h = Helper::start(&d.repo);
    fs::write(d.src.join("big"), noise(1000, 20_000_000)).unwrap();
    let mut last = Value::Null;
    for n in 0..NIGHTS {
        fs::write(d.src.join(format!("stays{n}")), noise(2000 + n, 20_000)).unwrap();
        for f in 0..5 {
            fs::write(d.src.join(format!("changes{f}")), noise(3000 + n * 5 + f, 100_000)).unwrap();
        }
        fs::write(d.src.join(format!("goes{n}")), noise(4000 + n, 100_000)).unwrap();
        let _ = fs::remove_file(d.src.join(format!("goes{}", n.wrapping_sub(2))));
        last = h.backup(&format!("r{n}"), &d.src);
        let old: Vec<String> = n.checked_sub(7).map(|o| format!("r{o}")).into_iter().collect();
        assert_eq!(h.ok(json!({"cmd": "forget", "runs": old}))["damaged"], 0);
    }
    let packs: Vec<usize> = all_files(&d.repo.join("data")).into_iter().filter(|f| !f.0.ends_with('/')).map(|f| f.1.len()).collect();
    // packs with file contents are larger than 20,000 bytes here, those with folder lists smaller
    let (data, lists) = (packs.iter().filter(|s| **s > 20_000).count(), packs.iter().filter(|s| **s <= 20_000).count());
    let (size, used) = (packs.iter().sum::<usize>(), 20_000_000 + 40 * 20_000 + 7 * 600_000);
    println!("{data} packs with contents, {lists} with folder lists, {size} bytes of which about {used} are used");
    assert!(data <= NIGHTS as usize + 1 && lists <= 3 * 7, "{data} and {lists} packs");
    // 5% may stay unused; the nights wrote 44.8 MB in all
    assert!(size < used * 108 / 100, "{size} bytes for {used}");
    assert_eq!(h.ok(json!({"cmd": "check", "n": 0, "of": 1}))["sound"], true);
    h.restore(&last, &d.out);
    assert!(all_files(&d.out) == all_files(&d.src));
}

#[test]
fn single_folders_can_be_listed_and_taken_out() {
    let d = dirs();
    for f in ["o/one/a", "o/one2/b", "o/two/c"] {
        fs::create_dir_all(d.src.join(f).parent().unwrap()).unwrap();
        fs::write(d.src.join(f), f).unwrap();
    }
    let mut h = Helper::start(&d.repo);
    let p = h.backup("r1", &d.src);
    let l = h.ok(json!({"cmd": "ls", "parts": [p["snapshot"]], "path": "data/o"}));
    assert_eq!(l["entries"].as_array().unwrap().iter().map(|e| e["name"].as_str().unwrap()).collect::<Vec<_>>(), ["one", "one2", "two"]);
    h.ok(json!({"cmd": "restore", "parts": [p["snapshot"]], "to": d.out, "strip": "data/o", "only": ["data/o/one"]}));
    assert_eq!(all_files(&d.out).into_iter().map(|f| f.0).collect::<Vec<_>>(), ["one/", "one/a"]);
}

/// What PostgreSQL's backup mode needs: everything read every time, folders
/// that start empty, files the engine makes up.
#[test]
fn database_files_are_always_read() {
    let d = dirs();
    fs::create_dir_all(d.src.join("pg_wal")).unwrap();
    fs::write(d.src.join("pg_wal/0001"), "log").unwrap();
    fs::write(d.src.join("1259"), "old").unwrap();
    let when = fs::metadata(d.src.join("1259")).unwrap().modified().unwrap();
    let cmd = |run: &str| json!({"cmd": "part", "name": "db", "run": run, "database": true, "roots": [{"src": d.src, "as": "db"}], "empty": ["db/pg_wal"], "texts": [{"as": "db/backup_label", "text": "START\n"}]});
    let mut h = Helper::start(&d.repo);
    h.ok(cmd("r1"));
    // same size, same date
    fs::write(d.src.join("1259"), "new").unwrap();
    File::options().write(true).open(d.src.join("1259")).unwrap().set_modified(when).unwrap();
    let p = h.ok(cmd("r2"));
    h.ok(json!({"cmd": "restore", "parts": [p["snapshot"]], "to": d.out, "strip": "db"}));
    let want = [("1259", "new"), ("backup_label", "START\n"), ("pg_wal/", "")].map(|(n, t)| (n.to_string(), t.as_bytes().to_vec()));
    assert_eq!(all_files(&d.out), want);
}

#[test]
fn a_cancelled_part_ends_soon_and_is_no_backup() {
    let d = dirs();
    for i in 0..40 {
        fs::write(d.src.join(format!("f{i:02}")), noise(i + 1, 10_000_000)).unwrap();
    }
    let mut h = Helper::start(&d.repo);
    h.send(&json!({"cmd": "part", "name": "files", "run": "r1", "roots": [{"src": d.src, "as": "data"}]}));
    std::thread::sleep(std::time::Duration::from_millis(400));
    h.send(&json!({"cmd": "cancel"}));
    let a = h.answer();
    assert_eq!((&a["ev"], &a["cancelled"]), (&json!("failed"), &json!(true)), "{a}");
}
