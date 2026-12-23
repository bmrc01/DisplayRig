//! Lightweight PostHog Capture v1 and OTLP JSON HTTP transport over `ureq`.
//!
//! Uses only explicitly allowlisted resource attributes and headers — never
//! inherits ambient `OTEL_*` environment variables.
use std::collections::HashMap;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use uuid::Uuid;

use crate::logs::{LogValue, Severity};

const CAPTURE_PATH: &str = "/i/v1/analytics/events";
const LOGS_PATH: &str = "/i/v1/logs";
const REQUEST_TIMEOUT: Duration = Duration::from_secs(3);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(2);
const MAX_RETRY_AFTER: Duration = Duration::from_secs(86_400);

pub(crate) fn now_unix_millis() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis()
        .min(u128::from(u64::MAX)) as u64
}

pub(crate) fn now_unix_nanos() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos()
}

/// Formats UTC Unix milliseconds as RFC 3339 (`YYYY-MM-DDTHH:MM:SS.mmmZ`).
pub(crate) fn format_rfc3339_millis(unix_millis: u64) -> String {
    let total_secs = unix_millis / 1000;
    let millis = unix_millis % 1000;
    let days = (total_secs / 86_400) as i64;
    let secs_of_day = total_secs % 86_400;
    let hour = secs_of_day / 3600;
    let minute = (secs_of_day % 3600) / 60;
    let second = secs_of_day % 60;
    let (year, month, day) = civil_from_days(days);
    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}.{millis:03}Z")
}

/// Howard Hinnant's proleptic Gregorian calendar conversion from Unix epoch days.
fn civil_from_days(days_since_epoch: i64) -> (i64, u32, u32) {
    let z = days_since_epoch + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = y + i64::from(m <= 2);
    (year, m as u32, d as u32)
}

pub(crate) fn normalize_and_validate_host(raw: &str, allow_http_loopback: bool) -> Result<String> {
    let trimmed = raw.trim().trim_end_matches('/');
    if trimmed.is_empty()
        || trimmed.bytes().any(|b| b <= 0x20 || b == 0x7f)
        || trimmed.contains('@')
        || trimmed.contains('?')
        || trimmed.contains('#')
    {
        bail!("Invalid telemetry host.");
    }
    let normalized = match trimmed {
        "https://app.posthog.com" | "https://us.posthog.com" => "https://us.i.posthog.com",
        "https://eu.posthog.com" => "https://eu.i.posthog.com",
        other => other,
    };
    if let Some(rest) = normalized.strip_prefix("https://") {
        if rest.is_empty() || rest.starts_with('/') {
            bail!("Invalid HTTPS telemetry host.");
        }
        return Ok(normalized.to_owned());
    }
    if allow_http_loopback
        && let Some(rest) = normalized.strip_prefix("http://")
        && (rest.starts_with("127.0.0.1")
            || rest.starts_with("[::1]")
            || rest.starts_with("localhost"))
    {
        return Ok(normalized.to_owned());
    }
    bail!("Telemetry host must use HTTPS.");
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct CaptureEvent {
    pub(crate) event: String,
    pub(crate) uuid: Uuid,
    pub(crate) distinct_id: String,
    pub(crate) timestamp: String,
    pub(crate) options: Map<String, Value>,
    pub(crate) properties: Map<String, Value>,
}

impl CaptureEvent {
    pub(crate) fn new_with_identity(
        event: &str,
        uuid: Uuid,
        distinct_id: Uuid,
        timestamp: String,
        properties: Map<String, Value>,
    ) -> Self {
        let mut options = Map::new();
        options.insert("process_person_profile".into(), Value::Bool(false));
        Self {
            event: event.to_owned(),
            uuid,
            distinct_id: distinct_id.to_string(),
            timestamp,
            options,
            properties,
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) struct OtlpLogRecord {
    pub(crate) time_unix_nano: u128,
    pub(crate) severity: Severity,
    pub(crate) body: &'static str,
    pub(crate) attributes: Vec<(&'static str, LogValue)>,
}

#[derive(Clone, Debug)]
pub(crate) struct LogResource {
    pub(crate) service_version: &'static str,
    pub(crate) channel: &'static str,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum EventVerdict {
    /// Server explicitly acknowledged the event (`"ok"` or `"warning"`).
    Accepted,
    /// Server permanently rejected the event (`"drop"` or non-retryable 4xx).
    Rejected,
    /// HTTP 2xx arrived, but response could not prove delivery of this UUID.
    Unacknowledged,
    /// Transient transport or server failure eligible for retry.
    Retryable,
}

#[derive(Clone, Debug)]
pub(crate) struct EventBatchOutcome {
    pub(crate) verdicts: HashMap<Uuid, EventVerdict>,
    pub(crate) retry_after: Option<Duration>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum LogVerdict {
    Accepted,
    Rejected,
    Retryable,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct LogBatchOutcome {
    pub(crate) verdict: LogVerdict,
    pub(crate) retry_after: Option<Duration>,
}

pub(crate) trait TelemetryTransport: Send + Sync {
    fn send_events(
        &self,
        batch: &[CaptureEvent],
        request_id: Uuid,
        attempt: u32,
        timeout: Option<Duration>,
    ) -> EventBatchOutcome;

    fn send_logs(
        &self,
        logs: &[OtlpLogRecord],
        resource: &LogResource,
        timeout: Option<Duration>,
    ) -> LogBatchOutcome;
}

pub(crate) struct UreqTransport {
    agent: ureq::Agent,
    host: String,
    token: String,
    user_agent: String,
}

impl UreqTransport {
    pub(crate) fn new(host: String, token: String) -> Self {
        let agent = ureq::Agent::config_builder()
            .timeout_global(Some(REQUEST_TIMEOUT))
            .timeout_connect(Some(CONNECT_TIMEOUT))
            .max_redirects(0)
            .http_status_as_error(false)
            .build()
            .into();
        let user_agent = format!("displayrig/{}", env!("CARGO_PKG_VERSION"));
        Self {
            agent,
            host,
            token,
            user_agent,
        }
    }

    fn effective_timeout(timeout: Option<Duration>) -> Duration {
        timeout.map_or(REQUEST_TIMEOUT, |limit| limit.min(REQUEST_TIMEOUT))
    }
}

#[derive(Serialize)]
struct CaptureBatchRequest<'a> {
    created_at: &'a str,
    batch: &'a [CaptureEvent],
}

#[derive(Deserialize)]
struct CaptureResponse {
    results: HashMap<Uuid, CaptureEventResult>,
}

#[derive(Deserialize)]
struct CaptureEventResult {
    result: String,
}

#[derive(Deserialize)]
struct OtlpLogsResponse {
    #[serde(default, rename = "partialSuccess")]
    partial_success: Option<OtlpPartialSuccess>,
}

#[derive(Deserialize)]
struct OtlpPartialSuccess {
    #[serde(default, rename = "rejectedLogRecords")]
    rejected_log_records: Option<Value>,
}

impl TelemetryTransport for UreqTransport {
    fn send_events(
        &self,
        batch: &[CaptureEvent],
        request_id: Uuid,
        attempt: u32,
        timeout: Option<Duration>,
    ) -> EventBatchOutcome {
        let mut verdicts: HashMap<Uuid, EventVerdict> = batch
            .iter()
            .map(|event| (event.uuid, EventVerdict::Retryable))
            .collect();
        if batch.is_empty() {
            return EventBatchOutcome {
                verdicts,
                retry_after: None,
            };
        }
        let now = format_rfc3339_millis(now_unix_millis());
        let request_id_str = request_id.to_string();
        let Ok(body) = serde_json::to_vec(&CaptureBatchRequest {
            created_at: &now,
            batch,
        }) else {
            for verdict in verdicts.values_mut() {
                *verdict = EventVerdict::Rejected;
            }
            return EventBatchOutcome {
                verdicts,
                retry_after: None,
            };
        };

        let url = format!("{}{}", self.host, CAPTURE_PATH);
        let response = self
            .agent
            .post(&url)
            .config()
            .timeout_global(Some(Self::effective_timeout(timeout)))
            .build()
            .header("Content-Type", "application/json")
            .header("Authorization", &format!("Bearer {}", self.token))
            .header("User-Agent", &self.user_agent)
            .header("posthog-sdk-info", &self.user_agent)
            .header("posthog-attempt", &attempt.to_string())
            .header("posthog-request-id", &request_id_str)
            .header("posthog-request-timestamp", &now)
            .send(body);

        let Ok(mut response) = response else {
            return EventBatchOutcome {
                verdicts,
                retry_after: None,
            };
        };
        let status = response.status().as_u16();
        let retry_after = parse_retry_after(
            response
                .headers()
                .get("retry-after")
                .and_then(|v| v.to_str().ok()),
        );
        if (200..300).contains(&status) {
            let parsed = response
                .body_mut()
                .read_to_vec()
                .ok()
                .and_then(|bytes| serde_json::from_slice::<CaptureResponse>(&bytes).ok());
            match parsed {
                Some(resp) => {
                    for event in batch {
                        let verdict = match resp.results.get(&event.uuid) {
                            Some(item)
                                if item.result.eq_ignore_ascii_case("ok")
                                    || item.result.eq_ignore_ascii_case("warning") =>
                            {
                                EventVerdict::Accepted
                            }
                            Some(item) if item.result.eq_ignore_ascii_case("drop") => {
                                EventVerdict::Rejected
                            }
                            Some(item) if item.result.eq_ignore_ascii_case("retry") => {
                                EventVerdict::Retryable
                            }
                            Some(_) | None => EventVerdict::Unacknowledged,
                        };
                        verdicts.insert(event.uuid, verdict);
                    }
                }
                None => {
                    for verdict in verdicts.values_mut() {
                        *verdict = EventVerdict::Unacknowledged;
                    }
                }
            }
        } else if is_permanent_client_error(status) {
            for verdict in verdicts.values_mut() {
                *verdict = EventVerdict::Rejected;
            }
        }
        EventBatchOutcome {
            verdicts,
            retry_after,
        }
    }

    fn send_logs(
        &self,
        logs: &[OtlpLogRecord],
        resource: &LogResource,
        timeout: Option<Duration>,
    ) -> LogBatchOutcome {
        if logs.is_empty() {
            return LogBatchOutcome {
                verdict: LogVerdict::Accepted,
                retry_after: None,
            };
        }
        let payload = build_otlp_logs_json(logs, resource);
        let Ok(body) = serde_json::to_vec(&payload) else {
            return LogBatchOutcome {
                verdict: LogVerdict::Rejected,
                retry_after: None,
            };
        };
        let url = format!("{}{}", self.host, LOGS_PATH);
        let response = self
            .agent
            .post(&url)
            .config()
            .timeout_global(Some(Self::effective_timeout(timeout)))
            .build()
            .header("Content-Type", "application/json")
            .header("Authorization", &format!("Bearer {}", self.token))
            .header("User-Agent", &self.user_agent)
            .send(body);
        let Ok(mut response) = response else {
            return LogBatchOutcome {
                verdict: LogVerdict::Retryable,
                retry_after: None,
            };
        };
        let status = response.status().as_u16();
        let retry_after = parse_retry_after(
            response
                .headers()
                .get("retry-after")
                .and_then(|v| v.to_str().ok()),
        );
        if (200..300).contains(&status) {
            if let Ok(bytes) = response.body_mut().read_to_vec()
                && let Ok(parsed) = serde_json::from_slice::<OtlpLogsResponse>(&bytes)
                && let Some(partial) = parsed.partial_success
                && let Some(rejected) = partial.rejected_log_records
            {
                let count = rejected
                    .as_u64()
                    .or_else(|| rejected.as_str().and_then(|s| s.parse().ok()))
                    .unwrap_or(0);
                if count > 0 {
                    crate::logs::local_error("Remote log batch had rejected records");
                }
            }
            LogBatchOutcome {
                verdict: LogVerdict::Accepted,
                retry_after: None,
            }
        } else if is_permanent_otlp_client_error(status) {
            LogBatchOutcome {
                verdict: LogVerdict::Rejected,
                retry_after: None,
            }
        } else {
            LogBatchOutcome {
                verdict: LogVerdict::Retryable,
                retry_after,
            }
        }
    }
}

fn is_permanent_client_error(status: u16) -> bool {
    (400..500).contains(&status) && !matches!(status, 404 | 408 | 429)
}

fn is_permanent_otlp_client_error(status: u16) -> bool {
    (400..500).contains(&status) && !matches!(status, 408 | 429)
}

fn parse_retry_after(header: Option<&str>) -> Option<Duration> {
    let secs = header?.trim().parse::<u64>().ok()?;
    if secs == 0 {
        return None;
    }
    Some(Duration::from_secs(secs).min(MAX_RETRY_AFTER))
}

pub(crate) fn build_otlp_logs_json(logs: &[OtlpLogRecord], resource: &LogResource) -> Value {
    let records: Vec<Value> = logs
        .iter()
        .map(|record| {
            let ts = record.time_unix_nano.to_string();
            let attributes: Vec<Value> = record
                .attributes
                .iter()
                .map(|(key, value)| {
                    json!({
                        "key": key,
                        "value": otlp_any_value(value),
                    })
                })
                .collect();
            json!({
                "timeUnixNano": ts,
                "observedTimeUnixNano": ts,
                "severityNumber": record.severity.number(),
                "severityText": record.severity.text(),
                "body": { "stringValue": record.body },
                "attributes": attributes,
            })
        })
        .collect();

    json!({
        "resourceLogs": [{
            "resource": {
                "attributes": [
                    { "key": "service.name", "value": { "stringValue": "displayrig" } },
                    { "key": "service.version", "value": { "stringValue": resource.service_version } },
                    { "key": "channel", "value": { "stringValue": resource.channel } }
                ]
            },
            "scopeLogs": [{
                "scope": { "name": "displayrig" },
                "logRecords": records
            }]
        }]
    })
}

fn otlp_any_value(value: &LogValue) -> Value {
    match value {
        LogValue::Str(text) => json!({ "stringValue": text }),
        LogValue::Int(number) => json!({ "intValue": number.to_string() }),
        LogValue::Bool(flag) => json!({ "boolValue": flag }),
    }
}

pub(crate) fn validate_production_host(raw: &str) -> Result<String> {
    normalize_and_validate_host(raw, false).context("Invalid telemetry ingestion host")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rfc3339_formatting_handles_epoch_leap_years_and_current_dates() {
        assert_eq!(format_rfc3339_millis(0), "1970-01-01T00:00:00.000Z");
        assert_eq!(
            format_rfc3339_millis(951_827_696_789),
            "2000-02-29T12:34:56.789Z"
        );
        assert_eq!(
            format_rfc3339_millis(1_709_251_199_005),
            "2024-02-29T23:59:59.005Z"
        );
        assert_eq!(
            format_rfc3339_millis(1_798_055_100_123),
            "2026-12-23T19:45:00.123Z"
        );
    }

    #[test]
    fn host_validation_enforces_https_in_production_and_normalizes_posthog_hosts() {
        assert_eq!(
            normalize_and_validate_host("https://us.posthog.com/", false).unwrap(),
            "https://us.i.posthog.com"
        );
        assert_eq!(
            normalize_and_validate_host("https://eu.posthog.com", false).unwrap(),
            "https://eu.i.posthog.com"
        );
        assert!(normalize_and_validate_host("http://us.i.posthog.com", false).is_err());
        assert!(normalize_and_validate_host("http://127.0.0.1:8080", false).is_err());
        assert_eq!(
            normalize_and_validate_host("http://127.0.0.1:8080/", true).unwrap(),
            "http://127.0.0.1:8080"
        );
        assert!(normalize_and_validate_host("https://user:pass@us.i.posthog.com", false).is_err());
    }

    #[test]
    fn retry_after_and_status_classification_match_capture_v1() {
        assert!(!is_permanent_client_error(302));
        assert!(!is_permanent_client_error(307));
        assert!(!is_permanent_client_error(404));
        assert!(!is_permanent_client_error(408));
        assert!(!is_permanent_client_error(429));
        assert!(!is_permanent_client_error(503));
        assert!(is_permanent_client_error(400));
        assert!(is_permanent_client_error(401));
        assert!(is_permanent_client_error(403));
        assert_eq!(parse_retry_after(Some("5")), Some(Duration::from_secs(5)));
        assert_eq!(
            parse_retry_after(Some("120")),
            Some(Duration::from_secs(120))
        );
        assert_eq!(parse_retry_after(Some("999999")), Some(MAX_RETRY_AFTER));
        assert_eq!(parse_retry_after(Some("invalid")), None);
    }

    #[test]
    fn otlp_json_encodes_64bit_ints_as_strings_and_only_allowlisted_resource_attrs() {
        let logs = vec![OtlpLogRecord {
            time_unix_nano: 1_798_055_100_123_456_789,
            severity: Severity::Error,
            body: "brightness_failed",
            attributes: vec![
                ("stage", "hardware".into()),
                ("win32_code", 5u32.into()),
                ("fatal", false.into()),
            ],
        }];
        let payload = build_otlp_logs_json(
            &logs,
            &LogResource {
                service_version: "0.7.0",
                channel: "github",
            },
        );
        let record = &payload["resourceLogs"][0]["scopeLogs"][0]["logRecords"][0];
        assert_eq!(record["timeUnixNano"], "1798055100123456789");
        assert_eq!(record["severityNumber"], 17);
        assert_eq!(record["severityText"], "ERROR");
        assert_eq!(record["body"]["stringValue"], "brightness_failed");
        assert_eq!(record["attributes"][1]["value"]["intValue"], "5");
        assert_eq!(record["attributes"][2]["value"]["boolValue"], false);
        let resource_attrs = payload["resourceLogs"][0]["resource"]["attributes"]
            .as_array()
            .unwrap();
        assert_eq!(resource_attrs.len(), 3);
    }
}
