//! Custom terminal log formatter.
//!
//! HTTP access logs (events with target `http`, emitted by the request
//! tracing middleware) are rendered in the style of Go's Gin logger:
//!
//! ```text
//! [HTTP] 2026/12/24 - 10:27:07 | 200 |      1.514ms |       127.0.0.1 | GET     "/api/health"
//! ```
//!
//! Every other event uses a compact aligned line:
//!
//! ```text
//! 10:23:40.398  INFO   main       listening on http://127.0.0.1:8787
//! ```
//!
//! Colors follow `log.color` in `config.yml`: `auto` (only when stdout is a
//! terminal, the default), `always` or `never`.

use std::fmt::{self, Write as _};
use std::io::IsTerminal;
use crate::config::LogSection;
use tracing::field::{Field, Visit};
use tracing::{Event, Level, Subscriber};
use tracing_subscriber::EnvFilter;
use tracing_subscriber::fmt::format::Writer;
use tracing_subscriber::fmt::{FmtContext, FormatEvent, FormatFields};
use tracing_subscriber::layer::SubscriberExt;
use tracing_subscriber::registry::LookupSpan;
use tracing_subscriber::util::SubscriberInitExt;

const RESET: &str = "\x1b[0m";
const DIM: &str = "\x1b[2m";
const RED: &str = "\x1b[31m";
const GREEN: &str = "\x1b[32m";
const YELLOW: &str = "\x1b[33m";
const BLUE: &str = "\x1b[34m";
const MAGENTA: &str = "\x1b[35m";
const CYAN: &str = "\x1b[36m";

/// Target column width for non-HTTP lines. Longer targets are not truncated.
const TARGET_WIDTH: usize = 10;

/// Filter used when `log.filter` is not set: `info` with PostgreSQL's
/// `CREATE TABLE IF NOT EXISTS` notices muted.
const DEFAULT_FILTER: &str = "info,sqlx::postgres::notice=off";

/// Installs the global logger from the `log` section of `config.yml`.
pub fn init(section: &LogSection) -> anyhow::Result<()> {
    let filter = EnvFilter::try_new(
        section
            .filter
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(DEFAULT_FILTER),
    )?;
    let ansi = match section.color.as_deref().map(str::trim).filter(|s| !s.is_empty()).unwrap_or("auto") {
        "always" => true,
        "never" => false,
        "auto" => std::io::stdout().is_terminal(),
        other => anyhow::bail!("log.color must be auto, always or never (got {other:?})"),
    };
    tracing_subscriber::registry()
        .with(filter)
        .with(
            tracing_subscriber::fmt::layer()
                .with_ansi(ansi)
                .event_format(PrettyFormatter),
        )
        .init();
    Ok(())
}

struct PrettyFormatter;

impl<S, N> FormatEvent<S, N> for PrettyFormatter
where
    S: Subscriber + for<'a> LookupSpan<'a>,
    N: for<'a> FormatFields<'a> + 'static,
{
    fn format_event(
        &self,
        _ctx: &FmtContext<'_, S, N>,
        mut writer: Writer<'_>,
        event: &Event<'_>,
    ) -> fmt::Result {
        let meta = event.metadata();
        let ansi = writer.has_ansi_escapes();
        let mut out = String::with_capacity(128);

        let mut fields = Fields::default();
        event.record(&mut fields);

        if meta.target() == "http" {
            format_http_line(&mut out, ansi, &fields);
            return writer.write_str(&out);
        }

        // Local wall-clock time with milliseconds.
        if ansi {
            out.push_str(DIM);
        }
        let _ = write!(out, "{}", chrono::Local::now().format("%H:%M:%S%.3f"));
        if ansi {
            out.push_str(RESET);
        }
        out.push_str("  ");

        // Level, padded to five columns.
        let (level, color) = match *meta.level() {
            Level::ERROR => ("ERROR", RED),
            Level::WARN => ("WARN ", YELLOW),
            Level::INFO => ("INFO ", GREEN),
            Level::DEBUG => ("DEBUG", BLUE),
            Level::TRACE => ("TRACE", MAGENTA),
        };
        push_colored(&mut out, ansi, color, level);
        out.push_str("  ");

        // Module target, with the crate prefix stripped.
        push_colored(&mut out, ansi, CYAN, &format!("{:<TARGET_WIDTH$}", short_target(meta.target())));

        // Message followed by any extra structured fields.
        if !fields.message.is_empty() {
            out.push(' ');
            out.push_str(&fields.message);
        }
        for (key, value) in &fields.extra {
            let _ = write!(out, " {key}={value}");
        }
        out.push('\n');

        writer.write_str(&out)
    }
}

/// Renders an `http` event in Gin's access-log layout:
///
/// ```text
/// [HTTP] 2026/12/24 - 10:27:07 | 200 |      1.514ms |       127.0.0.1 | GET     "/api/health"
/// ```
fn format_http_line(out: &mut String, ansi: bool, fields: &Fields) {
    let get = |name: &str| {
        fields
            .extra
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.as_str())
    };
    let method = get("method").unwrap_or("-");
    let path = get("path").unwrap_or("/");
    let status: u16 = get("status").and_then(|v| v.parse().ok()).unwrap_or(0);
    let latency_us: u64 = get("latency_us").and_then(|v| v.parse().ok()).unwrap_or(0);
    let ip = get("ip").unwrap_or("-");

    let timestamp = chrono::Local::now().format("%Y/%m/%d - %H:%M:%S");
    push_colored(out, ansi, MAGENTA, "[HTTP]");
    let _ = write!(out, " {timestamp} |");
    push_colored(out, ansi, status_color(status), &format!(" {status:>3} "));
    let _ = write!(out, "| {:>13} | {ip:>15} | ", format_duration(latency_us));
    push_colored(out, ansi, method_color(method), &format!("{method:<7}"));
    let _ = writeln!(out, " {path:?}");
}

/// Status color by class, like Gin: 2xx green, 3xx cyan, 4xx yellow, 5xx red.
fn status_color(status: u16) -> &'static str {
    match status {
        200..=299 => GREEN,
        300..=399 => CYAN,
        400..=499 => YELLOW,
        _ => RED,
    }
}

/// Method color, like Gin.
fn method_color(method: &str) -> &'static str {
    match method {
        "GET" => BLUE,
        "POST" => CYAN,
        "PUT" | "PATCH" => YELLOW,
        "DELETE" => RED,
        "HEAD" => MAGENTA,
        "OPTIONS" => CYAN,
        _ => RESET,
    }
}

/// Human-readable duration, e.g. `820µs`, `1.514ms`, `2.031s`.
fn format_duration(micros: u64) -> String {
    if micros >= 1_000_000 {
        format!("{:.3}s", micros as f64 / 1_000_000.0)
    } else if micros >= 1_000 {
        format!("{:.3}ms", micros as f64 / 1_000.0)
    } else {
        format!("{micros}µs")
    }
}

fn push_colored(out: &mut String, ansi: bool, color: &str, text: &str) {
    if ansi {
        out.push_str(color);
    }
    out.push_str(text);
    if ansi {
        out.push_str(RESET);
    }
}

/// Maps `douyin_fire_backend::app::api` to `api` and the binary crate `backend`
/// to `main`, so the target column stays short and recognizable.
fn short_target(target: &str) -> &str {
    let target = target
        .strip_prefix("douyin_fire_backend::")
        .unwrap_or(target);
    if target == "backend" { "main" } else { target }
}

/// Collects the event's `message` separately from its other fields so the
/// message can be printed first.
#[derive(Default)]
struct Fields {
    message: String,
    extra: Vec<(String, String)>,
}

impl Fields {
    fn push(&mut self, field: &Field, rendered: String) {
        if field.name() == "message" {
            self.message.push_str(&rendered);
        } else {
            self.extra.push((field.name().to_string(), rendered));
        }
    }
}

impl Visit for Fields {
    fn record_str(&mut self, field: &Field, value: &str) {
        self.push(field, value.to_string());
    }

    fn record_debug(&mut self, field: &Field, value: &dyn fmt::Debug) {
        self.push(field, format!("{value:?}"));
    }
}
