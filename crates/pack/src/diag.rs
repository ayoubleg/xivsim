//! Diagnostics `severity code file:line:col message` (03 §5).

use std::fmt;

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Severity {
    Error,
    Warn,
    Info,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Diagnostic {
    pub severity: Severity,
    pub code: &'static str,
    /// "<layer>:<path>" (03 §2.1), or "" when no file applies
    pub file: String,
    /// 1-based; 0 = unknown
    pub line: u32,
    pub col: u32,
    pub message: String,
}

impl Diagnostic {
    pub fn error(code: &'static str, file: impl Into<String>, message: impl Into<String>) -> Diagnostic {
        Diagnostic { severity: Severity::Error, code, file: file.into(), line: 0, col: 0, message: message.into() }
    }
    pub fn warn(code: &'static str, file: impl Into<String>, message: impl Into<String>) -> Diagnostic {
        Diagnostic { severity: Severity::Warn, code, file: file.into(), line: 0, col: 0, message: message.into() }
    }
    pub fn info(code: &'static str, file: impl Into<String>, message: impl Into<String>) -> Diagnostic {
        Diagnostic { severity: Severity::Info, code, file: file.into(), line: 0, col: 0, message: message.into() }
    }
    /// The same diagnostic as a warning.
    pub fn into_warning(mut self) -> Diagnostic {
        self.severity = Severity::Warn;
        self
    }
    pub fn at(mut self, line: u32, col: u32) -> Diagnostic {
        self.line = line;
        self.col = col;
        self
    }
    /// Places the diagnostic on the first line of `src` containing `needle` (1:1 when absent).
    pub fn near(self, src: &str, needle: &str) -> Diagnostic {
        let (l, c) = locate(src, needle);
        self.at(l, c)
    }
    pub fn is_error(&self) -> bool {
        self.severity == Severity::Error
    }
}

impl fmt::Display for Diagnostic {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let sev = match self.severity {
            Severity::Error => "error",
            Severity::Warn => "warn",
            Severity::Info => "info",
        };
        write!(f, "{sev} {} {}:{}:{} {}", self.code, self.file, self.line, self.col, self.message)
    }
}

/// 1-based line and column (in chars) of a byte offset.
pub fn line_col(src: &str, offset: usize) -> (u32, u32) {
    let offset = offset.min(src.len());
    let before = &src[..floor_char_boundary(src, offset)];
    let line = before.matches('\n').count() as u32 + 1;
    let col = before.rsplit('\n').next().map(|l| l.chars().count()).unwrap_or(0) as u32 + 1;
    (line, col)
}

fn floor_char_boundary(s: &str, mut i: usize) -> usize {
    while i > 0 && !s.is_char_boundary(i) {
        i -= 1;
    }
    i
}

/// First occurrence of `needle` outside comments, as (line, col); (1, 1) when absent.
pub fn locate(src: &str, needle: &str) -> (u32, u32) {
    if needle.is_empty() {
        return (1, 1);
    }
    let mut offset = 0;
    for line in src.split_inclusive('\n') {
        let code = line.split('#').next().unwrap_or("");
        if let Some(i) = code.find(needle) {
            return line_col(src, offset + i);
        }
        offset += line.len();
    }
    match src.find(needle) {
        Some(i) => line_col(src, i),
        None => (1, 1),
    }
}

/// Diagnostic of a TOML parse / schema error: position from the error span when the parser gives one, else the first
/// back-quoted name of the message located in the source.
pub fn toml_error(code: &'static str, file: &str, src: &str, e: &toml::de::Error) -> Diagnostic {
    let msg = e.message().trim().to_string();
    let d = Diagnostic::error(code, file, msg.clone());
    // A span starting at 0 is the whole document (errors raised through `#[serde(flatten)]`): use the name instead.
    if let Some(span) = e.span().filter(|s| s.start > 0) {
        let (l, c) = line_col(src, span.start);
        return d.at(l, c);
    }
    if let Some(name) = msg.split('`').nth(1) {
        return d.near(src, name);
    }
    d.at(1, 1)
}
