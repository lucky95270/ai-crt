use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

#[derive(Clone, Copy, Debug)]
pub(crate) enum SessionKind {
    Ssh,
    Telnet,
    Demo,
}

const SESSION_LABELS: [&str; 3] = ["ssh", "telnet", "demo"];

impl SessionKind {
    fn index(self) -> usize {
        match self {
            Self::Ssh => 0,
            Self::Telnet => 1,
            Self::Demo => 2,
        }
    }
}

/// Process-wide counters rendered on `GET /metrics` in Prometheus text format.
#[derive(Debug, Default)]
pub(crate) struct Metrics {
    sessions_total: [AtomicU64; 3],
    sessions_active: [AtomicU64; 3],
    ws_input_bytes: AtomicU64,
    ws_output_bytes: AtomicU64,
    file_operations: AtomicU64,
}

/// Increments the active-session gauge for the lifetime of a session.
pub(crate) struct SessionGuard {
    metrics: Arc<Metrics>,
    index: usize,
}

impl SessionGuard {
    pub(crate) fn start(metrics: Arc<Metrics>, kind: SessionKind) -> Self {
        let index = kind.index();
        metrics.sessions_total[index].fetch_add(1, Ordering::Relaxed);
        metrics.sessions_active[index].fetch_add(1, Ordering::Relaxed);
        Self { metrics, index }
    }
}

impl Drop for SessionGuard {
    fn drop(&mut self) {
        self.metrics.sessions_active[self.index].fetch_sub(1, Ordering::Relaxed);
    }
}

impl Metrics {
    pub(crate) fn add_input_bytes(&self, bytes: usize) {
        self.ws_input_bytes
            .fetch_add(bytes as u64, Ordering::Relaxed);
    }

    pub(crate) fn add_output_bytes(&self, bytes: usize) {
        self.ws_output_bytes
            .fetch_add(bytes as u64, Ordering::Relaxed);
    }

    pub(crate) fn record_file_operation(&self) {
        self.file_operations.fetch_add(1, Ordering::Relaxed);
    }

    pub(crate) fn render(&self) -> String {
        let mut output = String::new();
        output.push_str("# HELP ai_crt_build_info Build and protocol version information.\n");
        output.push_str("# TYPE ai_crt_build_info gauge\n");
        output.push_str(&format!(
            "ai_crt_build_info{{version=\"{}\",protocol=\"{}\"}} 1\n",
            env!("CARGO_PKG_VERSION"),
            ai_crt_protocol::PROTOCOL_VERSION
        ));

        output.push_str("# HELP ai_crt_sessions_total Sessions started, by protocol.\n");
        output.push_str("# TYPE ai_crt_sessions_total counter\n");
        for (index, label) in SESSION_LABELS.iter().enumerate() {
            output.push_str(&format!(
                "ai_crt_sessions_total{{protocol=\"{label}\"}} {}\n",
                self.sessions_total[index].load(Ordering::Relaxed)
            ));
        }

        output.push_str("# HELP ai_crt_sessions_active Sessions currently open, by protocol.\n");
        output.push_str("# TYPE ai_crt_sessions_active gauge\n");
        for (index, label) in SESSION_LABELS.iter().enumerate() {
            output.push_str(&format!(
                "ai_crt_sessions_active{{protocol=\"{label}\"}} {}\n",
                self.sessions_active[index].load(Ordering::Relaxed)
            ));
        }

        output.push_str(
            "# HELP ai_crt_ws_input_bytes_total Terminal input bytes forwarded to sessions.\n",
        );
        output.push_str("# TYPE ai_crt_ws_input_bytes_total counter\n");
        output.push_str(&format!(
            "ai_crt_ws_input_bytes_total {}\n",
            self.ws_input_bytes.load(Ordering::Relaxed)
        ));

        output.push_str(
            "# HELP ai_crt_ws_output_bytes_total Terminal output bytes sent to browsers.\n",
        );
        output.push_str("# TYPE ai_crt_ws_output_bytes_total counter\n");
        output.push_str(&format!(
            "ai_crt_ws_output_bytes_total {}\n",
            self.ws_output_bytes.load(Ordering::Relaxed)
        ));

        output.push_str("# HELP ai_crt_file_operations_total SFTP file commands processed.\n");
        output.push_str("# TYPE ai_crt_file_operations_total counter\n");
        output.push_str(&format!(
            "ai_crt_file_operations_total {}\n",
            self.file_operations.load(Ordering::Relaxed)
        ));
        output
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_prometheus_text_with_expected_metrics() {
        let metrics = Metrics::default();
        let rendered = metrics.render();
        assert!(rendered.contains("# TYPE ai_crt_build_info gauge"));
        assert!(rendered.contains("ai_crt_build_info{version=\""));
        assert!(rendered.contains("ai_crt_sessions_total{protocol=\"ssh\"} 0"));
        assert!(rendered.contains("ai_crt_sessions_active{protocol=\"telnet\"} 0"));
        assert!(rendered.contains("ai_crt_ws_input_bytes_total 0"));
        assert!(rendered.contains("ai_crt_file_operations_total 0"));
    }

    #[test]
    fn session_guard_tracks_totals_and_active_sessions() {
        let metrics = Arc::new(Metrics::default());
        {
            let _guard = SessionGuard::start(Arc::clone(&metrics), SessionKind::Ssh);
            let rendered = metrics.render();
            assert!(rendered.contains("ai_crt_sessions_total{protocol=\"ssh\"} 1"));
            assert!(rendered.contains("ai_crt_sessions_active{protocol=\"ssh\"} 1"));
            assert!(rendered.contains("ai_crt_sessions_active{protocol=\"telnet\"} 0"));
        }
        let rendered = metrics.render();
        assert!(rendered.contains("ai_crt_sessions_total{protocol=\"ssh\"} 1"));
        assert!(rendered.contains("ai_crt_sessions_active{protocol=\"ssh\"} 0"));

        metrics.add_input_bytes(120);
        metrics.add_output_bytes(80);
        metrics.record_file_operation();
        let rendered = metrics.render();
        assert!(rendered.contains("ai_crt_ws_input_bytes_total 120"));
        assert!(rendered.contains("ai_crt_ws_output_bytes_total 80"));
        assert!(rendered.contains("ai_crt_file_operations_total 1"));
    }
}
