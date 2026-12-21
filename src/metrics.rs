use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MetricsSnapshot {
    pub active: u64,
    pub total: u64,
    pub completed: u64,
    pub failed: u64,
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub input_bytes: u64,
    pub output_bytes: u64,
    pub last_latency_ms: u64,
    pub average_latency_ms: u64,
    pub total_latency_ms: u64,
    pub last_output_tokens: u64,
}
