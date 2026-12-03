//! Runs a Hotspot [`Study`] with an FEA engine and summarises the results.
//!
//! An [`Engine`] turns a study into the engine's own inputs, runs the engine's programs as
//! separate processes (through a [`ToolRunner`], so tests can stand in for them), and returns
//! where the results are plus a [`Summary`]. Engines are external programs launched as
//! processes, never linked.
//!
//! The first engine is [`calculix::CalculixEngine`]: Gmsh meshes, CalculiX solves.

pub mod calculix;
pub mod runner;
pub mod summary;

pub use runner::{ProcessRunner, ToolCall, ToolOutcome, ToolRunner, Tools};
pub use summary::Summary;

use hotspot_study::Study;
use std::fmt;
use std::path::{Path, PathBuf};

/// Which part of a run a progress message is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stage {
    /// Writing the geometry and mesh script.
    Geometry,
    /// Meshing.
    Mesh,
    /// Choosing faces and writing the solver input.
    Deck,
    /// Solving.
    Solve,
    /// Reading results and summarising them.
    Results,
    /// A line an external program printed (verbose detail).
    ToolOutput,
}

impl Stage {
    /// A short lower-case label.
    pub fn label(self) -> &'static str {
        match self {
            Self::Geometry => "geometry",
            Self::Mesh => "mesh",
            Self::Deck => "deck",
            Self::Solve => "solve",
            Self::Results => "results",
            Self::ToolOutput => "tool",
        }
    }
}

/// One progress message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Progress {
    pub stage: Stage,
    pub message: String,
}

impl Progress {
    fn new(stage: Stage, message: impl Into<String>) -> Self {
        Self {
            stage,
            message: message.into(),
        }
    }
}

/// What a finished run produced.
#[derive(Debug, Clone)]
pub struct RunOutput {
    /// The engine's results file (e.g. CalculiX `.frd`).
    pub results: PathBuf,
    /// The summary, also written as `summary.json` in the work folder.
    pub summary: Summary,
    /// The summary file.
    pub summary_file: PathBuf,
}

/// Why a run failed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SolveError {
    /// The study can't be run as written.
    Study(String),
    /// Something not built yet.
    Unsupported(String),
    /// A program couldn't be found or started.
    ToolMissing(String),
    /// A program ran and failed; its log says why.
    ToolFailed {
        tool: String,
        message: String,
        log: PathBuf,
    },
    /// A file the run reads or writes.
    Io(String),
    /// An engine file that isn't as expected (what and where).
    Format(String),
}

impl fmt::Display for SolveError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Study(e) => write!(f, "{e}"),
            Self::Unsupported(e) => write!(f, "not supported yet: {e}"),
            Self::ToolMissing(e) => write!(f, "{e}"),
            Self::ToolFailed { tool, message, log } => {
                write!(f, "{tool} failed: {message} (log: {})", log.display())
            }
            Self::Io(e) => write!(f, "{e}"),
            Self::Format(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for SolveError {}

impl From<hotspot_study::StudyError> for SolveError {
    fn from(e: hotspot_study::StudyError) -> Self {
        match e {
            hotspot_study::StudyError::Unsupported(what) => Self::Unsupported(what),
            other => Self::Study(other.to_string()),
        }
    }
}

impl From<hotspot_study::SelectError> for SolveError {
    fn from(e: hotspot_study::SelectError) -> Self {
        match e {
            hotspot_study::SelectError::Unsupported(what) => Self::Unsupported(what),
            other => Self::Study(other.to_string()),
        }
    }
}

/// An FEA engine: study in, results and summary out.
pub trait Engine {
    /// A short stable name, e.g. `"calculix"`.
    fn name(&self) -> &'static str;

    /// Runs `study` in `workdir` (created if missing), reporting progress as it goes.
    fn solve(
        &self,
        study: &Study,
        workdir: &Path,
        progress: &mut dyn FnMut(Progress),
    ) -> Result<RunOutput, SolveError>;
}

pub(crate) fn io_error(what: &str, path: &Path, e: &std::io::Error) -> SolveError {
    SolveError::Io(format!("can't {what} {}: {e}", path.display()))
}
