//! bitmesh-audit: audit records (master 6.4), telemetry events (11.3), the `TelemetrySink` trait and its
//! HTTP and null sinks. Audit kinds are the ones of master 6.4 only; network interruptions are telemetry only
//! [P-41].
mod audit;
mod http_sink;
mod telemetry;

pub use audit::{audit_kind_for, AuditLog};
pub use http_sink::{HttpTelemetrySink, NullSink, SinkError, TelemetrySink};
pub use telemetry::{EventBody, NodeMode, RoleName, TelemetryEvent};
