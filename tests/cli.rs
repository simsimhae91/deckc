//! Command tests (spec/tests.md 5): exit codes, build/preview file behaviour, stdin, closed
//! stdout, and (on macOS) the same cases under `sandbox-exec` with no network, fork or exec.

mod common;

use common::*;
use std::collections::BTreeMap;
use std::path::Path;
use std::process::{Command, Stdio};

/// What a run produced: exit code, stdout, stderr (folder path replaced by `{dir}`) and every
/// file in the folder except the `fonts/` links and `assets/` copies.
#[derive(Debug, PartialEq)]
struct Out {
    code: Option<i32>,
    stdout: String,
    stderr: String,
    files: BTreeMap<String, Vec<u8>>,
}

fn snapshot(dir: &Path) -> BTreeMap<String, Vec<u8>> {
    fn walk(base: &Path, d: &Path, out: &mut BTreeMap<String, Vec<u8>>) {
        for e in std::fs::read_dir(d).unwrap() {
            let p = e.unwrap().path();
            let rel = p.strip_prefix(base).unwrap().to_string_lossy().to_string();
            if rel == "fonts" || rel == "assets" {
                continue;
            }
            if p.is_dir() {
                out.insert(format!("{rel}/"), vec![]);
                walk(base, &p, out);
            } else {
                out.insert(rel, std::fs::read(&p).unwrap());
            }
        }
    }
    let mut m = BTreeMap::new();
    walk(dir, dir, &mut m);
    m
}

const NO_NETWORK_FORK_EXEC: &str = "(version 1)(allow default)(deny network* (with send-signal SIGKILL))(deny process-fork (with send-signal SIGKILL))(deny process-exec (with send-signal SIGKILL))(allow process-exec (literal \"{EXE}\"))";

fn profile(exe: &Path) -> String {
    NO_NETWORK_FORK_EXEC.replace("{EXE}", &exe.to_string_lossy())
}

#[derive(Clone, Copy)]
enum Stdout {
    Piped,
    /// A pipe whose read end is already closed.
    Closed,
}

struct Case {
    name: &'static str,
    setup: fn(&Work),
    args: &'static [&'static str],
    stdin: Option<fn() -> Vec<u8>>,
    stdout: Stdout,
    check: fn(&Work, &Out),
}

fn run_case(c: &Case, sandbox: bool) -> (Work, Out) {
    let w = Work::new();
    (c.setup)(&w);
    let mut cmd = if sandbox {
        let mut x = Command::new("/usr/bin/sandbox-exec");
        x.arg("-p").arg(profile(&deckc())).arg(deckc());
        x
    } else {
        Command::new(deckc())
    };
    cmd.args(c.args).current_dir(w.dir()).stderr(Stdio::piped());
    cmd.stdin(if c.stdin.is_some() { Stdio::piped() } else { Stdio::null() });
    let mut reader = None;
    match c.stdout {
        Stdout::Piped => {
            cmd.stdout(Stdio::piped());
        }
        Stdout::Closed => {
            let (r, wr) = std::io::pipe().unwrap();
            drop(r);
            cmd.stdout(wr);
        }
    }
    let mut child = cmd.spawn().unwrap();
    drop(cmd);
    if let Some(f) = c.stdin {
        use std::io::Write;
        child.stdin.take().unwrap().write_all(&f()).unwrap();
    }
    if let Some(s) = child.stdout.take() {
        reader = Some(s);
    }
    let mut stdout = Vec::new();
    if let Some(mut s) = reader {
        use std::io::Read;
        s.read_to_end(&mut stdout).unwrap();
    }
    let o = child.wait_with_output().unwrap();
    let out = Out {
        code: o.status.code(),
        stdout: w.strip_dir(&String::from_utf8(stdout).unwrap()),
        stderr: w.strip_dir(&String::from_utf8(o.stderr).unwrap()),
        files: snapshot(w.dir()),
    };
    assert!(!out.stderr.contains("panicked"), "{}: panic\n{}", c.name, out.stderr);
    (w, out)
}

fn none(_: &Work) {}
fn showcase(w: &Work) {
    w.deck("showcase.json");
}
fn overflow(w: &Work) {
    w.deck("overflow-ko-en.json");
}
fn ppt_text(w: &Work) {
    w.deck("ppt-text.json");
}
fn broken(w: &Work) {
    w.write("broken.json", "{\"version\": 1,\n  \"slides\": [\n");
}
fn showcase_bytes() -> Vec<u8> {
    std::fs::read(root().join("tests/fixtures/showcase.json")).unwrap()
}
fn preview_blocked(w: &Work) {
    w.deck("showcase.json");
    std::fs::create_dir_all(w.dir().join("p/slide-2.png")).unwrap();
    std::fs::write(w.dir().join("p/slide-1.png"), b"old").unwrap();
    std::fs::write(w.dir().join("p/.slide-1.png.tmp"), b"someone else's").unwrap();
}
fn file_in_the_way(w: &Work) {
    w.deck("showcase.json");
    std::fs::write(w.dir().join("taken"), b"x").unwrap();
}

fn last_line(s: &str) -> &str {
    s.lines().last().unwrap_or("")
}

fn new_files(o: &Out, deck: &str) -> Vec<String> {
    o.files.keys().filter(|k| k.as_str() != deck).cloned().collect()
}

fn cases() -> Vec<Case> {
    vec![
        // exit 0: lint with no errors (showcase), and every showcase command
        Case { name: "lint showcase", setup: showcase, args: &["lint", "showcase.json"], stdin: None, stdout: Stdout::Piped, check: |_, o| {
            assert_eq!(o.code, Some(0));
            assert_eq!(o.stdout, "0 error(s), 0 warning(s)\n");
            assert_eq!(o.stderr, "");
            assert_eq!(new_files(o, "showcase.json"), Vec::<String>::new());
        } },
        Case { name: "lint --json showcase", setup: showcase, args: &["lint", "showcase.json", "--json"], stdin: None, stdout: Stdout::Piped, check: |_, o| {
            assert_eq!(o.code, Some(0));
            let v: serde_json::Value = serde_json::from_str(&o.stdout).unwrap();
            assert_eq!(v["deck"], "showcase.json");
            assert_eq!(v["deckc"], env!("CARGO_PKG_VERSION"));
            assert_eq!(v["errors"], 0);
            assert!(o.stdout.ends_with("}\n"));
            assert_eq!(o.stderr, "");
        } },
        Case { name: "build showcase here", setup: showcase, args: &["build", "showcase.json", "--out", "s.pptx"], stdin: None, stdout: Stdout::Piped, check: |_, o| {
            assert_eq!(o.code, Some(0));
            assert_eq!(o.stdout, "wrote s.pptx (7 slides)\n");
            assert_eq!(o.stderr, "0 error(s), 0 warning(s)\n");
            assert_eq!(new_files(o, "showcase.json"), ["s.pptx"]);
            assert_eq!(&o.files["s.pptx"][..2], b"PK");
        } },
        Case { name: "preview showcase", setup: showcase, args: &["preview", "showcase.json", "--out-dir", "png/a"], stdin: None, stdout: Stdout::Piped, check: |_, o| {
            assert_eq!(o.code, Some(0));
            assert_eq!(o.stdout, "wrote 7 PNG files to png/a\n");
            assert_eq!(o.stderr, "");
            let want: Vec<String> = ["png/", "png/a/"].iter().map(|s| s.to_string()).chain((1..=7).map(|n| format!("png/a/slide-{n}.png"))).collect();
            let mut got = new_files(o, "showcase.json");
            got.sort();
            let mut want = want;
            want.sort();
            assert_eq!(got, want);
        } },
        Case { name: "schema", setup: none, args: &["schema"], stdin: None, stdout: Stdout::Piped, check: |_, o| {
            assert_eq!(o.code, Some(0));
            assert_eq!(o.stdout.as_bytes(), std::fs::read(root().join("schema/deck.schema.json")).unwrap());
        } },
        Case { name: "--version", setup: none, args: &["--version"], stdin: None, stdout: Stdout::Piped, check: |_, o| {
            assert_eq!(o.code, Some(0));
            assert_eq!(o.stdout, format!("deckc {}\n", env!("CARGO_PKG_VERSION")));
        } },
        Case { name: "--help", setup: none, args: &["--help"], stdin: None, stdout: Stdout::Piped, check: |_, o| {
            assert_eq!(o.code, Some(0));
            for c in ["lint", "build", "preview", "schema"] {
                assert!(o.stdout.contains(c), "{c} in help");
            }
            // every command's description on one line (clap reads "{n}" in help text as a line break)
            assert!(o.stdout.contains("Draw every slide to <OUT_DIR>/slide-N.png (N from 1)\n"), "{}", o.stdout);
            assert_eq!(o.stderr, "");
        } },
        // exit 1: lint errors; build writes nothing
        Case { name: "lint errors", setup: overflow, args: &["lint", "overflow-ko-en.json"], stdin: None, stdout: Stdout::Piped, check: |_, o| {
            assert_eq!(o.code, Some(1));
            assert!(last_line(&o.stdout).ends_with("warning(s)") && !last_line(&o.stdout).starts_with("0 error"));
        } },
        Case { name: "build errors", setup: overflow, args: &["build", "overflow-ko-en.json", "--out", "x.pptx"], stdin: None, stdout: Stdout::Piped, check: |_, o| {
            assert_eq!(o.code, Some(1));
            assert_eq!(o.stdout, "");
            assert!(o.stderr.lines().next().unwrap().starts_with("error["));
            assert_eq!(new_files(o, "overflow-ko-en.json"), Vec::<String>::new(), "no file on errors");
        } },
        // warnings only: build writes the file
        Case { name: "build warnings", setup: ppt_text, args: &["build", "ppt-text.json", "--out", "t.pptx"], stdin: None, stdout: Stdout::Piped, check: |_, o| {
            assert_eq!(o.code, Some(0));
            assert_eq!(last_line(&o.stderr), "0 error(s), 2 warning(s)");
            assert!(o.stderr.lines().all(|l| l.starts_with("warning[") || l.starts_with("0 error")));
            assert_eq!(o.stdout, "wrote t.pptx (3 slides)\n");
            assert!(o.files.contains_key("t.pptx"));
        } },
        // exit 2: unknown argument
        Case { name: "unknown argument", setup: showcase, args: &["lint", "showcase.json", "--frobnicate"], stdin: None, stdout: Stdout::Piped, check: |_, o| {
            assert_eq!(o.code, Some(2));
            assert_eq!(o.stdout, "");
            assert!(o.stderr.contains("--frobnicate"));
        } },
        // exit 3: input error, in every command that reads a deck
        Case { name: "lint input error", setup: broken, args: &["lint", "broken.json"], stdin: None, stdout: Stdout::Piped, check: |_, o| {
            assert_eq!(o.code, Some(3));
            assert_eq!(o.stdout, "");
            assert!(o.stderr.starts_with("error[json-syntax]: "), "{}", o.stderr);
            assert_eq!(last_line(&o.stderr), "1 error(s), 0 warning(s)");
        } },
        Case { name: "lint --json input error", setup: broken, args: &["lint", "broken.json", "--json"], stdin: None, stdout: Stdout::Piped, check: |_, o| {
            assert_eq!(o.code, Some(3));
            let v: serde_json::Value = serde_json::from_str(&o.stdout).unwrap();
            assert_eq!(v["diagnostics"][0]["kind"], "input");
            assert_eq!(o.stderr, "");
        } },
        Case { name: "build input error", setup: broken, args: &["build", "broken.json", "--out", "b.pptx"], stdin: None, stdout: Stdout::Piped, check: |_, o| {
            assert_eq!(o.code, Some(3));
            assert!(!o.files.contains_key("b.pptx"));
        } },
        Case { name: "preview input error", setup: broken, args: &["preview", "broken.json", "--out-dir", "p"], stdin: None, stdout: Stdout::Piped, check: |_, o| {
            assert_eq!(o.code, Some(3));
            assert_eq!(last_line(&o.stderr), "1 error(s), 0 warning(s)");
            assert!(!o.files.contains_key("p/"));
        } },
        Case { name: "missing deck file", setup: none, args: &["lint", "nope.json"], stdin: None, stdout: Stdout::Piped, check: |_, o| {
            assert_eq!(o.code, Some(3));
            assert!(o.stderr.starts_with("error[file-unreadable]: cannot read nope.json: "), "{}", o.stderr);
        } },
        // exit 4: paths that cannot be written
        Case { name: "build into a missing folder", setup: showcase, args: &["build", "showcase.json", "--out", "no/such/dir/s.pptx"], stdin: None, stdout: Stdout::Piped, check: |_, o| {
            assert_eq!(o.code, Some(4));
            assert_eq!(o.stderr, "0 error(s), 0 warning(s)\nerror: cannot write no/such/dir: No such file or directory (os error 2)\n");
            assert_eq!(new_files(o, "showcase.json"), Vec::<String>::new());
        } },
        Case { name: "preview over a file", setup: file_in_the_way, args: &["preview", "showcase.json", "--out-dir", "taken/p"], stdin: None, stdout: Stdout::Piped, check: |_, o| {
            assert_eq!(o.code, Some(4));
            assert!(o.stderr.starts_with("error: cannot write taken/p: "), "{}", o.stderr);
            assert_eq!(o.files["taken"], b"x");
        } },
        Case { name: "preview rename fails", setup: preview_blocked, args: &["preview", "showcase.json", "--out-dir", "p"], stdin: None, stdout: Stdout::Piped, check: |_, o| {
            assert_eq!(o.code, Some(4));
            assert!(o.stderr.starts_with("error: cannot write p/slide-2.png: "), "{}", o.stderr);
            assert_eq!(o.stdout, "");
            let in_p: Vec<&String> = o.files.keys().filter(|k| k.starts_with("p/")).collect();
            assert_eq!(in_p, ["p/", "p/.slide-1.png.tmp", "p/slide-1.png", "p/slide-2.png/"], "no temp files left");
            assert_eq!(o.files["p/.slide-1.png.tmp"], b"someone else's");
            assert_eq!(&o.files["p/slide-1.png"][1..4], b"PNG", "slide-1.png is new");
        } },
        // stdin deck: relative paths from the working folder
        Case { name: "lint from stdin", setup: none, args: &["lint", "-"], stdin: Some(showcase_bytes), stdout: Stdout::Piped, check: |_, o| {
            assert_eq!(o.code, Some(0), "{}", o.stderr);
            assert_eq!(o.stdout, "0 error(s), 0 warning(s)\n");
        } },
        Case { name: "lint --json from stdin", setup: none, args: &["lint", "-", "--json"], stdin: Some(showcase_bytes), stdout: Stdout::Piped, check: |_, o| {
            let v: serde_json::Value = serde_json::from_str(&o.stdout).unwrap();
            assert_eq!(v["deck"], "-");
            assert_eq!(o.code, Some(0));
        } },
        Case { name: "build from stdin", setup: none, args: &["build", "-", "--out", "s.pptx"], stdin: Some(showcase_bytes), stdout: Stdout::Piped, check: |_, o| {
            assert_eq!(o.code, Some(0), "{}", o.stderr);
            assert!(o.files.contains_key("s.pptx"));
        } },
        Case { name: "stdin unreadable", setup: none, args: &["lint", "-"], stdin: Some(|| vec![0xff, 0xfe]), stdout: Stdout::Piped, check: |_, o| {
            assert_eq!(o.code, Some(3));
        } },
        // closed stdout: exit 4, no panic; build/preview have already written their files
        Case { name: "closed stdout lint", setup: showcase, args: &["lint", "showcase.json"], stdin: None, stdout: Stdout::Closed, check: closed_ok },
        Case { name: "closed stdout lint --json", setup: showcase, args: &["lint", "showcase.json", "--json"], stdin: None, stdout: Stdout::Closed, check: closed_ok },
        Case { name: "closed stdout build", setup: showcase, args: &["build", "showcase.json", "--out", "s.pptx"], stdin: None, stdout: Stdout::Closed, check: |w, o| {
            closed_ok(w, o);
            assert!(o.files.contains_key("s.pptx"));
        } },
        Case { name: "closed stdout preview", setup: showcase, args: &["preview", "showcase.json", "--out-dir", "p"], stdin: None, stdout: Stdout::Closed, check: |w, o| {
            closed_ok(w, o);
            assert!((1..=7).all(|n| o.files.contains_key(&format!("p/slide-{n}.png"))));
        } },
        Case { name: "closed stdout schema", setup: none, args: &["schema"], stdin: None, stdout: Stdout::Closed, check: closed_ok },
        Case { name: "closed stdout --help", setup: none, args: &["--help"], stdin: None, stdout: Stdout::Closed, check: closed_ok },
        Case { name: "closed stdout --version", setup: none, args: &["--version"], stdin: None, stdout: Stdout::Closed, check: closed_ok },
    ]
}

fn closed_ok(_: &Work, o: &Out) {
    assert_eq!(o.code, Some(4), "{}", o.stderr);
    assert!(o.stderr.lines().any(|l| l.starts_with("error: cannot write stdout: ")), "{}", o.stderr);
}

#[test]
fn command_cases() {
    for c in cases() {
        let (w, o) = run_case(&c, false);
        eprintln!("case: {}", c.name);
        (c.check)(&w, &o);
    }
}

/// The same cases under a profile that kills the process on any network use, fork, or exec
/// other than deckc itself: none ends with 137 and every result equals the plain run.
/// `sandbox-exec` is macOS only.
#[cfg(target_os = "macos")]
#[test]
fn no_network_or_other_programs() {
    for c in cases() {
        let (_, plain) = run_case(&c, false);
        let (_, boxed) = run_case(&c, true);
        assert_ne!(boxed.code, None, "{}: killed by a signal\n{}", c.name, boxed.stderr);
        assert_ne!(boxed.code, Some(137), "{}", c.name);
        assert!(plain == boxed, "{}: sandboxed run differs\nplain: {:?} {:?}\nboxed: {:?} {:?}", c.name, plain.code, plain.stderr, boxed.code, boxed.stderr);
    }
}

/// Controls: the same profile shape really stops a fork/exec and a network connection.
#[cfg(target_os = "macos")]
#[test]
fn sandbox_controls() {
    let sh = Command::new("/usr/bin/sandbox-exec").arg("-p").arg(profile(Path::new("/bin/sh"))).args(["/bin/sh", "-c", "/bin/echo hi"]).output().unwrap();
    assert_eq!(killed(&sh.status), true, "sh -c echo: {:?}", sh.status);
    let nc = Command::new("/usr/bin/sandbox-exec").arg("-p").arg(profile(Path::new("/usr/bin/nc"))).args(["/usr/bin/nc", "-z", "127.0.0.1", "9"]).output().unwrap();
    assert_eq!(killed(&nc.status), true, "nc: {:?}", nc.status);
}

#[cfg(target_os = "macos")]
fn killed(s: &std::process::ExitStatus) -> bool {
    use std::os::unix::process::ExitStatusExt;
    s.code() == Some(137) || s.signal() == Some(9)
}
