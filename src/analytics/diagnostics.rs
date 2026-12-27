//! Privacy-safe diagnostic classification and source-path sanitization.
//!
//! Never serializes raw `Display`/`Debug` error chains, panic messages,
//! usernames, local file paths, or hardware identifiers.
use std::borrow::Cow;

use crate::logs::LogValue;

include!(concat!(env!("OUT_DIR"), "/source-paths.rs"));

/// Maps a compiler-reported `Location::file()` string to an allowlisted
/// project-relative path, `"external"`, or `"unknown"`.
pub(crate) fn sanitize_source_path(raw: &str) -> &'static str {
    if raw.is_empty() || raw.len() > 1024 || raw.bytes().any(|b| b < 0x20 || b == 0x7f) {
        return "unknown";
    }

    let normalized = raw.replace('\\', "/");
    let normalized = normalized.strip_prefix("./").unwrap_or(&normalized);
    if normalized.split('/').any(|part| part == "..") {
        return "unknown";
    }

    if let Ok(index) = ALLOWED_SOURCE_PATHS.binary_search(&normalized) {
        return ALLOWED_SOURCE_PATHS[index];
    }

    // Only embed CARGO_MANIFEST_DIR in debug/test builds; release builds use
    // `--remap-path-prefix` so local workspace paths never enter the binary.
    #[cfg(any(debug_assertions, test))]
    {
        let manifest_prefix = env!("CARGO_MANIFEST_DIR").replace('\\', "/");
        let manifest_prefix = manifest_prefix.trim_end_matches('/');
        if let Some(rest) = normalized
            .strip_prefix(manifest_prefix)
            .and_then(|rest| rest.strip_prefix('/'))
            && let Ok(index) = ALLOWED_SOURCE_PATHS.binary_search(&rest)
        {
            return ALLOWED_SOURCE_PATHS[index];
        }
    }

    let lower = normalized.to_ascii_lowercase();
    if lower.contains("/.cargo/")
        || lower.contains("/cargo/registry/")
        || lower.contains("/rustc/")
        || lower.starts_with("library/")
        || lower.contains("/library/std/")
        || lower.contains("/library/core/")
        || lower.contains("/library/alloc/")
        || lower.starts_with("vendor/")
        || lower.contains("/vendor/")
    {
        return "external";
    }

    "unknown"
}

/// Validates and bounds a version string (e.g. from an update manifest) before
/// placing it into analytics properties.
pub(crate) fn sanitize_version(raw: &str) -> Cow<'static, str> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.len() > 32
        || !trimmed.as_bytes()[0].is_ascii_digit()
        || !trimmed.contains('.')
        || !trimmed
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'+'))
    {
        return Cow::Borrowed("invalid");
    }
    Cow::Owned(trimmed.to_owned())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct FailureInfo {
    pub(crate) category: &'static str,
    pub(crate) hresult: Option<u32>,
    pub(crate) win32_code: Option<u32>,
    pub(crate) io_kind: Option<&'static str>,
    pub(crate) update_kind: Option<&'static str>,
}

impl FailureInfo {
    pub(crate) fn unknown() -> Self {
        Self {
            category: "unknown",
            hresult: None,
            win32_code: None,
            io_kind: None,
            update_kind: None,
        }
    }

    pub(crate) fn event_properties(
        self,
        stage: &'static str,
    ) -> Vec<(&'static str, serde_json::Value)> {
        let mut props = vec![
            ("stage", stage.into()),
            ("error_category", self.category.into()),
        ];
        if let Some(hr) = self.hresult {
            props.push(("hresult", format!("0x{hr:08X}").into()));
        }
        if let Some(code) = self.win32_code {
            props.push(("win32_code", code.into()));
        }
        if let Some(kind) = self.io_kind {
            props.push(("io_kind", kind.into()));
        }
        if let Some(kind) = self.update_kind {
            props.push(("update_error", kind.into()));
        }
        props
    }

    pub(crate) fn log_attributes(self, stage: &'static str) -> Vec<(&'static str, LogValue)> {
        let mut attrs = vec![
            ("stage", stage.into()),
            ("error_category", self.category.into()),
        ];
        if let Some(hr) = self.hresult {
            attrs.push(("hresult", format!("0x{hr:08X}").into()));
        }
        if let Some(code) = self.win32_code {
            attrs.push(("win32_code", code.into()));
        }
        if let Some(kind) = self.io_kind {
            attrs.push(("io_kind", kind.into()));
        }
        if let Some(kind) = self.update_kind {
            attrs.push(("update_error", kind.into()));
        }
        attrs
    }
}

pub(crate) fn classify_anyhow(error: &anyhow::Error) -> FailureInfo {
    for cause in error.chain() {
        if let Some(win) = cause.downcast_ref::<windows::core::Error>() {
            return classify_windows_error(win);
        }
        if let Some(vpk) = cause.downcast_ref::<velopack::Error>() {
            return classify_velopack(vpk);
        }
        if let Some(io) = cause.downcast_ref::<std::io::Error>() {
            return classify_io_error(io);
        }
    }
    FailureInfo::unknown()
}

pub(crate) fn classify_windows_error(error: &windows::core::Error) -> FailureInfo {
    classify_hresult(error.code().0 as u32)
}

fn classify_hresult(hr: u32) -> FailureInfo {
    let win32_code = hresult_to_win32(hr);
    FailureInfo {
        category: "windows",
        hresult: Some(hr),
        win32_code,
        io_kind: None,
        update_kind: None,
    }
}

pub(crate) fn classify_io_error(error: &std::io::Error) -> FailureInfo {
    let win32_code = error
        .raw_os_error()
        .and_then(|code| u32::try_from(code).ok());
    FailureInfo {
        category: "io",
        hresult: None,
        win32_code,
        io_kind: Some(io_kind_str(error.kind())),
        update_kind: None,
    }
}

pub(crate) fn classify_velopack(error: &velopack::Error) -> FailureInfo {
    match error {
        velopack::Error::Win32(win) => {
            let mut info = classify_hresult(win.code().0 as u32);
            info.category = "update";
            info.update_kind = Some("win32");
            info
        }
        velopack::Error::Io(io) => {
            let mut info = classify_io_error(io);
            info.category = "update";
            info.update_kind = Some("io");
            info
        }
        other => {
            let kind = match other {
                velopack::Error::FileNotFound(_) => "file_not_found",
                velopack::Error::ChecksumInvalid(..) => "checksum_invalid",
                velopack::Error::SizeInvalid(..) => "size_invalid",
                velopack::Error::Zip(_) => "zip",
                velopack::Error::Network(_) => "network",
                velopack::Error::Json(_) => "json",
                velopack::Error::Semver(_) => "semver",
                velopack::Error::InvalidPackage(_) => "invalid_package",
                velopack::Error::NotInstalled(_) => "not_installed",
                velopack::Error::NotSupported(_) => "not_supported",
                velopack::Error::Other(_) => "other",
                velopack::Error::Io(_) | velopack::Error::Win32(_) => unreachable!(),
            };
            FailureInfo {
                category: "update",
                hresult: None,
                win32_code: None,
                io_kind: None,
                update_kind: Some(kind),
            }
        }
    }
}

fn hresult_to_win32(hresult: u32) -> Option<u32> {
    // FACILITY_WIN32 == 7, failure bit == 0x8000_0000
    if (hresult & 0x8000_0000) != 0 && ((hresult >> 16) & 0x1FFF) == 7 {
        Some(hresult & 0xFFFF)
    } else {
        None
    }
}

fn io_kind_str(kind: std::io::ErrorKind) -> &'static str {
    use std::io::ErrorKind;
    match kind {
        ErrorKind::NotFound => "not_found",
        ErrorKind::PermissionDenied => "permission_denied",
        ErrorKind::ConnectionRefused => "connection_refused",
        ErrorKind::ConnectionReset => "connection_reset",
        ErrorKind::ConnectionAborted => "connection_aborted",
        ErrorKind::NotConnected => "not_connected",
        ErrorKind::AddrInUse => "addr_in_use",
        ErrorKind::AddrNotAvailable => "addr_not_available",
        ErrorKind::BrokenPipe => "broken_pipe",
        ErrorKind::AlreadyExists => "already_exists",
        ErrorKind::WouldBlock => "would_block",
        ErrorKind::InvalidInput => "invalid_input",
        ErrorKind::InvalidData => "invalid_data",
        ErrorKind::TimedOut => "timed_out",
        ErrorKind::WriteZero => "write_zero",
        ErrorKind::Interrupted => "interrupted",
        ErrorKind::Unsupported => "unsupported",
        ErrorKind::UnexpectedEof => "unexpected_eof",
        ErrorKind::OutOfMemory => "out_of_memory",
        _ => "other",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitize_source_path_allows_only_known_project_files() {
        assert_eq!(sanitize_source_path("src/analytics.rs"), "src/analytics.rs");
        assert_eq!(
            sanitize_source_path("./src/analytics.rs"),
            "src/analytics.rs"
        );
        assert_eq!(
            sanitize_source_path(r".\src\app\brightness.rs"),
            "src/app/brightness.rs"
        );
        assert_eq!(
            sanitize_source_path(r"src\app\brightness.rs"),
            "src/app/brightness.rs"
        );
        let full = format!(r"{}\src\main.rs", env!("CARGO_MANIFEST_DIR"));
        assert_eq!(sanitize_source_path(&full), "src/main.rs");

        // Personal paths, UNC paths, traversal and arbitrary names never leak.
        assert_eq!(
            sanitize_source_path(r"C:\Users\alice\secret-project\src\main.rs"),
            "unknown"
        );
        assert_eq!(
            sanitize_source_path(r"\\fileserver\share\bob\src\main.rs"),
            "unknown"
        );
        assert_eq!(sanitize_source_path("../src/main.rs"), "unknown");
        assert_eq!(
            sanitize_source_path(r"C:\Users\alice\.cargo\registry\src\foo\lib.rs"),
            "external"
        );
        assert_eq!(
            sanitize_source_path("/rustc/abc123/library/core/src/panicking.rs"),
            "external"
        );
    }

    #[test]
    fn sanitize_version_rejects_untrusted_text() {
        assert_eq!(sanitize_version("0.7.0"), "0.7.0");
        assert_eq!(sanitize_version(" 1.2.3-rc.1+build5 "), "1.2.3-rc.1+build5");
        assert_eq!(sanitize_version(""), "invalid");
        assert_eq!(sanitize_version("not-a-version"), "invalid");
        assert_eq!(sanitize_version("0.7.0\nsecret"), "invalid");
        assert_eq!(sanitize_version("0.7.0/../../etc"), "invalid");
        assert_eq!(sanitize_version(&"1.".repeat(20)), "invalid");
    }

    #[test]
    fn classify_extracts_numeric_codes_without_messages() {
        let win_err =
            windows::core::Error::from_hresult(windows::core::HRESULT(0x8007_0005u32 as i32));
        let wrapped = anyhow::Error::new(win_err).context("secret monitor serial XYZ-999");
        let info = classify_anyhow(&wrapped);
        assert_eq!(info.category, "windows");
        assert_eq!(info.hresult, Some(0x8007_0005));
        assert_eq!(info.win32_code, Some(5));
        let props = info.event_properties("hardware");
        let serialized = serde_json::to_string(&props).unwrap();
        assert!(!serialized.contains("XYZ-999"));
        assert!(serialized.contains("0x80070005"));

        let io_err = std::io::Error::from_raw_os_error(87);
        let info = classify_anyhow(&anyhow::Error::new(io_err));
        assert_eq!(info.category, "io");
        assert_eq!(info.win32_code, Some(87));
    }
}
