//! JSON-RPC used by the admin CLI. Reads, simulation, and send are separate
//! methods so a dry run cannot call send.

use std::time::Duration;

use base64::engine::general_purpose::STANDARD;
use base64::Engine;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Simulation {
    pub ok: bool,
    pub err: Option<String>,
    pub logs: Vec<String>,
}

#[derive(Debug)]
pub enum ClusterError {
    Transport,
    Response,
}

impl std::fmt::Display for ClusterError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Transport => write!(f, "RPC request failed"),
            Self::Response => write!(f, "RPC response was not usable"),
        }
    }
}

impl std::error::Error for ClusterError {}

pub trait Cluster {
    fn genesis_hash(&self) -> Result<String, ClusterError>;
    fn latest_blockhash(&self) -> Result<String, ClusterError>;
    fn account_data(&self, address: &str) -> Result<Option<Vec<u8>>, ClusterError>;
    fn simulate(&self, transaction_base64: &str) -> Result<Simulation, ClusterError>;
    fn send(&self, transaction_base64: &str) -> Result<String, ClusterError>;
}

pub struct HttpCluster {
    url: String,
    agent: ureq::Agent,
}

impl HttpCluster {
    pub fn new(url: &str) -> Self {
        let agent = ureq::AgentBuilder::new()
            .timeout(Duration::from_secs(30))
            .build();
        Self {
            url: url.to_string(),
            agent,
        }
    }

    fn call(
        &self,
        method: &str,
        params: serde_json::Value,
    ) -> Result<serde_json::Value, ClusterError> {
        let body = serde_json::json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": method,
            "params": params,
        });
        let response = self
            .agent
            .post(&self.url)
            .set("Content-Type", "application/json")
            .set("Accept", "application/json")
            .send_string(&body.to_string())
            .map_err(|_| ClusterError::Transport)?;
        let text = response
            .into_string()
            .map_err(|_| ClusterError::Transport)?;
        if text.len() > 1_048_576 {
            return Err(ClusterError::Response);
        }
        let value: serde_json::Value =
            serde_json::from_str(&text).map_err(|_| ClusterError::Response)?;
        if value.get("error").is_some() {
            return Err(ClusterError::Response);
        }
        value.get("result").cloned().ok_or(ClusterError::Response)
    }
}

impl Cluster for HttpCluster {
    fn genesis_hash(&self) -> Result<String, ClusterError> {
        let result = self.call("getGenesisHash", serde_json::json!([]))?;
        result
            .as_str()
            .map(str::to_string)
            .ok_or(ClusterError::Response)
    }

    fn latest_blockhash(&self) -> Result<String, ClusterError> {
        let result = self.call(
            "getLatestBlockhash",
            serde_json::json!([{"commitment": "confirmed"}]),
        )?;
        result
            .pointer("/value/blockhash")
            .and_then(serde_json::Value::as_str)
            .map(str::to_string)
            .ok_or(ClusterError::Response)
    }

    fn account_data(&self, address: &str) -> Result<Option<Vec<u8>>, ClusterError> {
        let result = self.call(
            "getAccountInfo",
            serde_json::json!([address, {"encoding": "base64", "commitment": "confirmed"}]),
        )?;
        let Some(value) = result.get("value") else {
            return Err(ClusterError::Response);
        };
        if value.is_null() {
            return Ok(None);
        }
        let encoded = value
            .pointer("/data/0")
            .and_then(serde_json::Value::as_str)
            .ok_or(ClusterError::Response)?;
        let bytes = STANDARD
            .decode(encoded)
            .map_err(|_| ClusterError::Response)?;
        Ok(Some(bytes))
    }

    fn simulate(&self, transaction_base64: &str) -> Result<Simulation, ClusterError> {
        let result = self.call(
            "simulateTransaction",
            serde_json::json!([
                transaction_base64,
                {"encoding": "base64", "commitment": "confirmed", "sigVerify": true}
            ]),
        )?;
        let value = result.get("value").ok_or(ClusterError::Response)?;
        let logs = value
            .get("logs")
            .and_then(serde_json::Value::as_array)
            .map(|rows| {
                rows.iter()
                    .filter_map(|row| row.as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default();
        let err = value.get("err").filter(|err| !err.is_null()).map(|err| {
            let text = err.to_string();
            if text.len() > 500 {
                format!("{}…", &text[..500])
            } else {
                text
            }
        });
        Ok(Simulation {
            ok: err.is_none(),
            err,
            logs,
        })
    }

    fn send(&self, transaction_base64: &str) -> Result<String, ClusterError> {
        let result = self.call(
            "sendTransaction",
            serde_json::json!([
                transaction_base64,
                {"encoding": "base64", "skipPreflight": false, "preflightCommitment": "confirmed"}
            ]),
        )?;
        result
            .as_str()
            .map(str::to_string)
            .ok_or(ClusterError::Response)
    }
}
