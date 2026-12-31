//! One shape for every failure the command line and the MCP server report.
use iceberg_core::{ParseDiagnostic, ProjectionError};
use serde_json::{json, Value};

/// A failure as an exit code (1 for a bad request or file, 2 for a failed check) and a payload with what to do.
#[derive(Debug)]
pub struct Error {
    pub code: u8,
    pub payload: Value,
}

pub type Result<T> = std::result::Result<T, Error>;

impl Error {
    pub fn new(error: impl Into<String>, advice: impl Into<String>) -> Self {
        let (error, advice) = (error.into(), advice.into());
        Self {
            code: 1,
            payload: json!({"ok": false, "advice": advice, "error": error}),
        }
    }
    /// A check that failed. `more` holds what it found.
    pub fn failed(error: impl Into<String>, advice: impl Into<String>, more: Value) -> Self {
        let mut failure = Self::new(error, advice);
        failure.code = 2;
        if let Value::Object(more) = more {
            failure.payload.as_object_mut().unwrap().extend(more);
        }
        failure
    }
    pub fn options<T: Into<Value>>(mut self, valid: impl IntoIterator<Item = T>) -> Self {
        self.payload["valid_options"] = valid.into_iter().collect();
        self
    }
    /// A line that was dropped may be the one that hides or corrects a record, so nothing is answered without it.
    pub fn unread(errors: &[ParseDiagnostic]) -> Self {
        let rows: Vec<_> = errors
            .iter()
            .map(|e| {
                let mut row = json!(e);
                row["severity"] = "error".into();
                row
            })
            .collect();
        Self::failed(
            format!("{} line(s) cannot be read", errors.len()),
            &errors[0].advice,
            json!({"diagnostics": rows}),
        )
    }
}

impl From<ProjectionError> for Error {
    fn from(e: ProjectionError) -> Self {
        let error = e.to_string();
        let advice = match e {
            ProjectionError::NotFoundOrHidden => "Correct the ID, or search for it by name".into(),
            ProjectionError::Unreadable { .. } => "Run a check, and correct the record".into(),
            // It says what is wrong with the request.
            ProjectionError::Invalid(problem) => problem,
        };
        Error::new(error, advice)
    }
}

/// Say which file an I/O error is about.
pub fn at<T>(path: &std::path::Path, result: std::io::Result<T>) -> Result<T> {
    result.map_err(|e| {
        Error::new(
            format!("{}: {e}", path.display()),
            "Check the path and its permissions",
        )
    })
}
