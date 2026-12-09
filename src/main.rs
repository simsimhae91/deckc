//! deckc: JSON deck → overflow-checked native .pptx and PNG previews (spec/cli.md).

mod chart;
mod check;
mod fonts;
mod image;
mod ir;
mod json;
mod layout;
mod lint;
mod ooxml;
mod preview;
mod report;
mod schema;
mod text;
#[cfg(test)]
mod text_ppt;
mod values;

use clap::{Parser, Subcommand};
use report::{Diag, counts, json_report, summary_line};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

#[derive(Parser)]
#[command(name = "deckc", version, about = "Compile a JSON deck into an editable .pptx with layout checks and PNG previews")]
struct Cli {
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Check the deck and print diagnostics
    Lint {
        /// Deck JSON file, or - for stdin
        deck: String,
        /// Print the report as JSON
        #[arg(long)]
        json: bool,
    },
    /// Check the deck and write a .pptx when there are no errors
    Build {
        /// Deck JSON file, or - for stdin
        deck: String,
        /// Output .pptx path
        #[arg(long)]
        out: PathBuf,
    },
    /// Draw every slide to <OUT_DIR>/slide-N.png (N from 1)
    Preview {
        /// Deck JSON file, or - for stdin
        deck: String,
        /// Output folder
        #[arg(long = "out-dir")]
        out_dir: PathBuf,
    },
    /// Print the input JSON Schema
    Schema,
}

/// A failed write: the message for stderr (exit code 4).
struct WriteError(String);

fn stdout(bytes: &[u8]) -> Result<(), WriteError> {
    let mut o = std::io::stdout().lock();
    o.write_all(bytes).and_then(|_| o.flush()).map_err(|e| WriteError(format!("error: cannot write stdout: {e}")))
}

fn stderr(s: &str) {
    let _ = std::io::stderr().lock().write_all(s.as_bytes());
}

fn human(diags: &[Diag]) -> String {
    let mut s = String::new();
    for d in diags {
        s.push_str(&d.human());
        s.push('\n');
    }
    s.push_str(&summary_line(diags));
    s.push('\n');
    s
}

fn cmd_lint(deck_arg: &str, as_json: bool) -> Result<ExitCode, WriteError> {
    let mut input = match check::read(deck_arg) {
        Ok(i) => i,
        Err(d) if as_json => return report_json(deck_arg, &d, 3),
        Err(d) => {
            stderr(&human(&d));
            return Ok(ExitCode::from(3));
        }
    };
    let check::Input { deck, fonts, images, base } = &mut input;
    let slides = layout::layout(deck, fonts, images, base, &mut layout::Cache::default());
    let diags = lint::lint(&slides, fonts, ir::slide_size(deck));
    let code = if counts(&diags).0 > 0 { 1 } else { 0 };
    if as_json {
        return report_json(deck_arg, &diags, code);
    }
    stdout(human(&diags).as_bytes())?;
    Ok(ExitCode::from(code))
}

fn report_json(deck_arg: &str, diags: &[Diag], code: u8) -> Result<ExitCode, WriteError> {
    let mut s = serde_json::to_string(&json_report(deck_arg, diags)).expect("report serializes");
    s.push('\n');
    stdout(s.as_bytes())?;
    Ok(ExitCode::from(code))
}

fn dir_of(p: &Path) -> PathBuf {
    match p.parent() {
        Some(d) if !d.as_os_str().is_empty() => d.to_path_buf(),
        _ => PathBuf::from("."),
    }
}

/// `error: cannot write {path}: {os error}` (cli.md 3.2).
fn write_err(path: &Path, e: std::io::Error) -> WriteError {
    WriteError(format!("error: cannot write {}: {e}", path.display()))
}

/// Writes `bytes` to a new temporary file in `dir` (a unique new name; existing files are not
/// touched). The file is opened here rather than by `tempfile`, whose errors carry the random
/// temp path, so a failure reports the plain OS error.
fn temp_with(dir: &Path, bytes: &[u8]) -> Result<tempfile::NamedTempFile, WriteError> {
    let mut os_error = None;
    let mut t = tempfile::Builder::new()
        .make_in(dir, |p| {
            let mut o = std::fs::OpenOptions::new();
            o.write(true).create_new(true);
            // 0666 before umask, like a file made with File::create
            #[cfg(unix)]
            std::os::unix::fs::OpenOptionsExt::mode(&mut o, 0o666);
            let r = o.open(p);
            if let Err(e) = &r {
                os_error = e.raw_os_error().map(std::io::Error::from_raw_os_error);
            }
            r
        })
        .map_err(|e| write_err(dir, os_error.take().unwrap_or(e)))?;
    t.as_file_mut().write_all(bytes).map_err(|e| write_err(t.path(), e))?;
    Ok(t)
}

fn cmd_build(deck_arg: &str, out: &Path) -> Result<ExitCode, WriteError> {
    let mut input = match check::read(deck_arg) {
        Ok(i) => i,
        Err(d) => {
            stderr(&human(&d));
            return Ok(ExitCode::from(3));
        }
    };
    let check::Input { deck, fonts, images, base } = &mut input;
    let slides = layout::layout(deck, fonts, images, base, &mut layout::Cache::default());
    let diags = lint::lint(&slides, fonts, ir::slide_size(deck));
    stderr(&human(&diags));
    if counts(&diags).0 > 0 {
        return Ok(ExitCode::from(1));
    }
    let bytes = ooxml::build(deck, images, &slides);
    let tmp = temp_with(&dir_of(out), &bytes)?;
    tmp.persist(out).map_err(|e| write_err(out, e.error))?;
    stdout(format!("wrote {} ({} slides)\n", out.display(), slides.len()).as_bytes())?;
    Ok(ExitCode::SUCCESS)
}

fn cmd_preview(deck_arg: &str, dir: &Path) -> Result<ExitCode, WriteError> {
    let mut input = match check::read(deck_arg) {
        Ok(i) => i,
        Err(d) => {
            stderr(&human(&d));
            return Ok(ExitCode::from(3));
        }
    };
    let mut cache = layout::Cache::default();
    let mut swash = cosmic_text::SwashCache::new();
    let check::Input { deck, fonts, images, base } = &mut input;
    let slides = layout::layout(deck, fonts, images, base, &mut cache);
    let pngs: Vec<Vec<u8>> = slides.iter().map(|sl| preview::render(deck, fonts, images, sl, &mut swash)).collect();
    std::fs::create_dir_all(dir).map_err(|e| write_err(dir, e))?;
    // all temporary files first; dropping them on failure removes them
    let mut temps = Vec::new();
    for png in &pngs {
        temps.push(temp_with(dir, png)?);
    }
    for (i, t) in temps.into_iter().enumerate() {
        let target = dir.join(format!("slide-{}.png", i + 1));
        t.persist(&target).map_err(|e| write_err(&target, e.error))?;
    }
    stdout(format!("wrote {} PNG files to {}\n", pngs.len(), dir.display()).as_bytes())?;
    Ok(ExitCode::SUCCESS)
}

fn main() -> ExitCode {
    let cli = match Cli::try_parse() {
        Ok(c) => c,
        Err(e) => {
            use clap::error::ErrorKind;
            return match e.kind() {
                ErrorKind::DisplayHelp | ErrorKind::DisplayVersion | ErrorKind::DisplayHelpOnMissingArgumentOrSubcommand if !e.use_stderr() => {
                    match stdout(e.render().to_string().as_bytes()) {
                        Ok(()) => ExitCode::SUCCESS,
                        Err(WriteError(m)) => {
                            stderr(&format!("{m}\n"));
                            ExitCode::from(4)
                        }
                    }
                }
                _ => {
                    let _ = e.print();
                    ExitCode::from(2)
                }
            };
        }
    };
    let res = match &cli.cmd {
        Cmd::Lint { deck, json } => cmd_lint(deck, *json),
        Cmd::Build { deck, out } => cmd_build(deck, out),
        Cmd::Preview { deck, out_dir } => cmd_preview(deck, out_dir),
        Cmd::Schema => stdout(schema::DECK_SCHEMA).map(|_| ExitCode::SUCCESS),
    };
    match res {
        Ok(c) => c,
        Err(WriteError(m)) => {
            stderr(&format!("{m}\n"));
            ExitCode::from(4)
        }
    }
}
