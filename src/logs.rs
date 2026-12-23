//! Bounded local diagnostic log ring and optional remote OTLP forwarding.
//!
//! Nothing else the app prints leaves the machine. Messages and attributes must
//! never carry user-entered text, raw error strings or hardware identifiers.
use std::borrow::Cow;
use std::collections::VecDeque;
use std::sync::Mutex;

const MAX_LOCAL_LINES: usize = 200;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum LogValue {
    Str(Cow<'static, str>),
    Int(i64),
    Bool(bool),
}

impl From<&'static str> for LogValue {
    fn from(value: &'static str) -> Self {
        Self::Str(Cow::Borrowed(value))
    }
}

impl From<String> for LogValue {
    fn from(value: String) -> Self {
        Self::Str(Cow::Owned(value))
    }
}

impl From<Cow<'static, str>> for LogValue {
    fn from(value: Cow<'static, str>) -> Self {
        Self::Str(value)
    }
}

impl From<i64> for LogValue {
    fn from(value: i64) -> Self {
        Self::Int(value)
    }
}

impl From<u32> for LogValue {
    fn from(value: u32) -> Self {
        Self::Int(i64::from(value))
    }
}

impl From<usize> for LogValue {
    fn from(value: usize) -> Self {
        Self::Int(i64::try_from(value).unwrap_or(i64::MAX))
    }
}

impl From<bool> for LogValue {
    fn from(value: bool) -> Self {
        Self::Bool(value)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Severity {
    Info,
    Error,
}

impl Severity {
    pub(crate) const fn number(self) -> u8 {
        match self {
            Self::Info => 9,
            Self::Error => 17,
        }
    }

    pub(crate) const fn text(self) -> &'static str {
        match self {
            Self::Info => "INFO",
            Self::Error => "ERROR",
        }
    }
}

pub(crate) fn info<const N: usize>(
    message: &'static str,
    attributes: [(&'static str, LogValue); N],
) {
    emit(Severity::Info, message, attributes.into_iter().collect());
}

pub(crate) fn error_with(message: &'static str, attributes: Vec<(&'static str, LogValue)>) {
    emit(Severity::Error, message, attributes);
}

/// Appends an error line to the local in-memory diagnostics ring only, without
/// forwarding remotely (used inside the telemetry worker itself).
pub(crate) fn local_error(message: &'static str) {
    let mut lines = LOCAL.lock().unwrap_or_else(|poison| poison.into_inner());
    if lines.len() >= MAX_LOCAL_LINES {
        lines.pop_front();
    }
    let time = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    lines.push_back(format_local_line(
        time,
        Severity::Error.text(),
        message,
        &[],
    ));
}

fn emit(severity: Severity, message: &'static str, attributes: Vec<(&'static str, LogValue)>) {
    let mut lines = LOCAL.lock().unwrap_or_else(|poison| poison.into_inner());
    if lines.len() >= MAX_LOCAL_LINES {
        lines.pop_front();
    }
    let time = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    lines.push_back(format_local_line(
        time,
        severity.text(),
        message,
        &attributes,
    ));
    drop(lines);

    crate::analytics::enqueue_log(severity, message, attributes);
}

fn format_local_line(
    unix_secs: u64,
    severity: &str,
    message: &str,
    attributes: &[(&'static str, LogValue)],
) -> String {
    if attributes.is_empty() {
        return format!("{unix_secs} {severity} {message}");
    }
    let mut out = format!("{unix_secs} {severity} {message}");
    for (key, value) in attributes {
        out.push(' ');
        out.push_str(key);
        out.push('=');
        match value {
            LogValue::Str(text) => out.push_str(text),
            LogValue::Int(number) => out.push_str(&number.to_string()),
            LogValue::Bool(flag) => out.push_str(if *flag { "true" } else { "false" }),
        }
    }
    out
}

static LOCAL: Mutex<VecDeque<String>> = Mutex::new(VecDeque::new());

pub(crate) fn export(path: &std::path::Path, package: bool) -> anyhow::Result<()> {
    use std::io::Write;
    let lines = LOCAL
        .lock()
        .unwrap_or_else(|poison| poison.into_inner())
        .iter()
        .cloned()
        .collect::<Vec<_>>()
        .join("\n");
    let report = format!(
        "DisplayRig {} / {} / Unix timestamps (UTC)\n{lines}\n",
        env!("CARGO_PKG_VERSION"),
        crate::analytics::channel()
    );
    let mut file =
        tempfile::NamedTempFile::new_in(path.parent().unwrap_or(std::path::Path::new(".")))?;
    if package {
        let mut archive = zip::ZipWriter::new(file.as_file_mut());
        archive.start_file(
            "diagnostics.txt",
            zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Deflated),
        )?;
        archive.write_all(report.as_bytes())?;
        archive.finish()?;
    } else {
        file.write_all(report.as_bytes())?;
    }
    file.persist(path)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn export_is_bounded_and_works_without_consent() -> anyhow::Result<()> {
        assert!(!crate::analytics::enabled());
        for i in 0..205_i64 {
            error_with("Test diagnostic", vec![("number", i.into())]);
        }
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("diagnostics.txt");
        export(&path, false)?;
        let report = std::fs::read_to_string(path)?;
        assert!(report.starts_with("DisplayRig "));
        assert_eq!(report.lines().count(), 201);
        assert!(report.contains("Test diagnostic"));
        assert!(!report.contains("phc_"));
        let package = dir.path().join("report.zip");
        export(&package, true)?;
        let mut archive = zip::ZipArchive::new(std::fs::File::open(package)?)?;
        assert_eq!(archive.len(), 1);
        assert_eq!(
            std::io::read_to_string(archive.by_name("diagnostics.txt")?)?,
            report
        );
        Ok(())
    }
}
