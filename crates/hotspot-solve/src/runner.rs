//! Launching the engines' programs, and finding them.
//!
//! [`ToolRunner`] is the seam between an engine and the operating system: the real
//! [`ProcessRunner`] starts a process and keeps its full output in log files in the work folder;
//! tests use a fake that writes the files a program would have written.

use crate::{SolveError, io_error};
use std::ffi::OsString;
use std::fs::File;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// One program to run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolCall {
    /// A short name for messages and log files (`gmsh`, `ccx`).
    pub name: String,
    /// The program.
    pub program: PathBuf,
    pub args: Vec<String>,
    /// The folder it runs in.
    pub cwd: PathBuf,
    /// Extra environment variables.
    pub env: Vec<(String, String)>,
}

/// How a program finished.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolOutcome {
    /// Whether it exited with status 0.
    pub success: bool,
    /// Its exit code, if it exited normally.
    pub code: Option<i32>,
    /// Where its standard output went.
    pub stdout_log: PathBuf,
    /// Where its standard error went.
    pub stderr_log: PathBuf,
}

/// Runs external programs.
pub trait ToolRunner {
    /// Runs `call` to completion, passing each line it prints on standard output to `on_line`.
    /// A program that runs and fails is an `Ok` outcome with `success: false`; an `Err` means
    /// it couldn't be started.
    fn run(
        &self,
        call: &ToolCall,
        on_line: &mut dyn FnMut(&str),
    ) -> Result<ToolOutcome, SolveError>;
}

/// The real runner: a child process per call, output logged to `<cwd>/<name>.log` and
/// `<cwd>/<name>.err.log`.
#[derive(Debug, Default, Clone, Copy)]
pub struct ProcessRunner;

impl ToolRunner for ProcessRunner {
    fn run(
        &self,
        call: &ToolCall,
        on_line: &mut dyn FnMut(&str),
    ) -> Result<ToolOutcome, SolveError> {
        let stdout_log = call.cwd.join(format!("{}.log", call.name));
        let stderr_log = call.cwd.join(format!("{}.err.log", call.name));
        let mut out_file =
            File::create(&stdout_log).map_err(|e| io_error("create", &stdout_log, &e))?;
        let err_file =
            File::create(&stderr_log).map_err(|e| io_error("create", &stderr_log, &e))?;
        let mut child = Command::new(&call.program)
            .args(&call.args)
            .current_dir(&call.cwd)
            .envs(call.env.iter().map(|(k, v)| (k, v)))
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| {
                SolveError::ToolMissing(format!(
                    "can't start {} ({}): {e}",
                    call.name,
                    call.program.display()
                ))
            })?;
        // Standard error is copied on its own thread so neither pipe can fill and stall.
        let stderr = child.stderr.take();
        let copier = std::thread::spawn(move || {
            if let Some(mut pipe) = stderr {
                let mut file = err_file;
                let _ = std::io::copy(&mut pipe, &mut file);
            }
        });
        if let Some(pipe) = child.stdout.take() {
            let mut reader = BufReader::new(pipe);
            let mut buf = Vec::new();
            loop {
                buf.clear();
                let n = reader
                    .read_until(b'\n', &mut buf)
                    .map_err(|e| io_error("read the output of", &call.program, &e))?;
                if n == 0 {
                    break;
                }
                out_file
                    .write_all(&buf)
                    .map_err(|e| io_error("write", &stdout_log, &e))?;
                let line = String::from_utf8_lossy(&buf);
                on_line(line.trim_end());
            }
        }
        let status = child
            .wait()
            .map_err(|e| io_error("wait for", &call.program, &e))?;
        let _ = copier.join();
        Ok(ToolOutcome {
            success: status.success(),
            code: status.code(),
            stdout_log,
            stderr_log,
        })
    }
}

/// The last `n` non-empty lines of a log, for error messages.
pub fn log_tail(path: &Path, n: usize) -> String {
    let mut text = String::new();
    if File::open(path)
        .and_then(|mut f| f.read_to_string(&mut text))
        .is_err()
    {
        return String::new();
    }
    let lines: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).collect();
    lines
        .get(lines.len().saturating_sub(n)..)
        .unwrap_or_default()
        .join(" | ")
}

/// Where the engines' programs are.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tools {
    /// The Gmsh mesher.
    pub gmsh: PathBuf,
    /// The CalculiX solver, `ccx`.
    pub ccx: PathBuf,
}

/// Where FreeCAD's macOS bundle keeps its copies of the programs.
const FREECAD_BIN: &str = "/Applications/FreeCAD.app/Contents/Resources/bin";

impl Tools {
    /// Finds each program: the `HOTSPOT_GMSH` / `HOTSPOT_CCX` environment variable if set, else
    /// the `PATH`, else FreeCAD's bundle.
    pub fn discover() -> Result<Self, SolveError> {
        Self::discover_with(&|k| std::env::var_os(k), &|p: &Path| p.is_file())
    }

    /// [`Tools::discover`] with the environment and the file system passed in (for tests).
    pub fn discover_with(
        env: &dyn Fn(&str) -> Option<OsString>,
        exists: &dyn Fn(&Path) -> bool,
    ) -> Result<Self, SolveError> {
        Ok(Self {
            gmsh: find("gmsh", "HOTSPOT_GMSH", env, exists)?,
            ccx: find("ccx", "HOTSPOT_CCX", env, exists)?,
        })
    }
}

fn find(
    program: &str,
    variable: &str,
    env: &dyn Fn(&str) -> Option<OsString>,
    exists: &dyn Fn(&Path) -> bool,
) -> Result<PathBuf, SolveError> {
    if let Some(set) = env(variable).filter(|v| !v.is_empty()) {
        let path = PathBuf::from(set);
        return if exists(&path) {
            Ok(path)
        } else {
            Err(SolveError::ToolMissing(format!(
                "{variable} names {}, which isn't a file",
                path.display()
            )))
        };
    }
    if let Some(path) = env("PATH") {
        for dir in std::env::split_paths(&path) {
            let candidate = dir.join(program);
            if exists(&candidate) {
                return Ok(candidate);
            }
        }
    }
    let bundled = Path::new(FREECAD_BIN).join(program);
    if exists(&bundled) {
        return Ok(bundled);
    }
    Err(SolveError::ToolMissing(format!(
        "can't find {program}: set {variable}, put it on the PATH, or install FreeCAD (which bundles it)"
    )))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn discover(vars: &[(&str, &str)], files: &[&str]) -> Result<Tools, SolveError> {
        let vars: HashMap<String, OsString> = vars
            .iter()
            .map(|(k, v)| ((*k).to_string(), OsString::from(v)))
            .collect();
        let files: Vec<PathBuf> = files.iter().map(PathBuf::from).collect();
        Tools::discover_with(&|k| vars.get(k).cloned(), &|p| files.iter().any(|f| f == p))
    }

    #[test]
    fn the_environment_wins_then_the_path_then_freecad() {
        let t = discover(
            &[("HOTSPOT_GMSH", "/opt/g"), ("PATH", "/usr/bin:/x")],
            &["/opt/g", "/x/ccx", "/x/gmsh"],
        )
        .unwrap();
        assert_eq!(t.gmsh, PathBuf::from("/opt/g"));
        assert_eq!(t.ccx, PathBuf::from("/x/ccx"));

        let t = discover(
            &[("PATH", "/usr/bin")],
            &[
                "/Applications/FreeCAD.app/Contents/Resources/bin/gmsh",
                "/Applications/FreeCAD.app/Contents/Resources/bin/ccx",
            ],
        )
        .unwrap();
        assert!(t.ccx.starts_with(FREECAD_BIN));
    }

    #[test]
    fn missing_programs_say_how_to_fix_it() {
        let e = discover(&[("HOTSPOT_CCX", "/nope")], &["/x/gmsh"]).unwrap_err();
        assert!(e.to_string().contains("can't find gmsh"));
        let e = discover(&[("HOTSPOT_GMSH", "/nope")], &[]).unwrap_err();
        assert!(e.to_string().contains("HOTSPOT_GMSH names /nope"));
    }

    #[test]
    fn the_process_runner_logs_and_streams_output() {
        let dir = tempfile::tempdir().unwrap();
        let call = ToolCall {
            name: "sh".into(),
            program: "/bin/sh".into(),
            args: vec![
                "-c".into(),
                "echo one; echo two; echo oops >&2; exit 3".into(),
            ],
            cwd: dir.path().to_path_buf(),
            env: vec![("HOTSPOT_TEST".into(), "1".into())],
        };
        let mut lines = Vec::new();
        let outcome = ProcessRunner
            .run(&call, &mut |l| lines.push(l.to_string()))
            .unwrap();
        assert_eq!(lines, ["one", "two"]);
        assert!(!outcome.success);
        assert_eq!(outcome.code, Some(3));
        assert_eq!(log_tail(&outcome.stderr_log, 5), "oops");
        assert_eq!(log_tail(&outcome.stdout_log, 1), "two");

        let missing = ToolCall {
            program: dir.path().join("no-such-program"),
            ..call
        };
        assert!(matches!(
            ProcessRunner.run(&missing, &mut |_| {}),
            Err(SolveError::ToolMissing(_))
        ));
    }
}
