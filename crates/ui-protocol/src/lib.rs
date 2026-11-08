//! Rust ↔ WebView2 的受控 RPC 契约（方法白名单 + 大小限制 + 版本）。
//! 页面只能调用这里列出的方法，不允许 runShell / readAnyFile / evalJs 之类的万能桥。

use agent_signal_core::StateSnapshot;
use serde::{Deserialize, Serialize};

pub const PROTOCOL_VERSION: u32 = 1;
/// 单条请求最大字节数（防止超大 payload）
pub const MAX_REQUEST_BYTES: usize = 256 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Method {
    #[serde(rename = "app.get_capabilities")]
    AppGetCapabilities,
    #[serde(rename = "settings.get")]
    SettingsGet,
    #[serde(rename = "settings.patch")]
    SettingsPatch,
    #[serde(rename = "providers.list")]
    ProvidersList,
    #[serde(rename = "providers.probe")]
    ProvidersProbe,
    #[serde(rename = "providers.install_preview")]
    ProvidersInstallPreview,
    #[serde(rename = "providers.install_confirm")]
    ProvidersInstallConfirm,
    #[serde(rename = "providers.uninstall_preview")]
    ProvidersUninstallPreview,
    #[serde(rename = "providers.uninstall_confirm")]
    ProvidersUninstallConfirm,
    #[serde(rename = "sessions.list")]
    SessionsList,
    #[serde(rename = "sessions.get")]
    SessionsGet,
    #[serde(rename = "events.page")]
    EventsPage,
    #[serde(rename = "monitor.snapshot")]
    MonitorSnapshot,
    #[serde(rename = "monitor.subscribe")]
    MonitorSubscribe,
    #[serde(rename = "monitor.unsubscribe")]
    MonitorUnsubscribe,
    #[serde(rename = "diagnostics.get")]
    DiagnosticsGet,
    #[serde(rename = "diagnostics.export_redacted")]
    DiagnosticsExportRedacted,
    #[serde(rename = "app.open_external_confirmed")]
    AppOpenExternalConfirmed,
}

impl Method {
    /// 显式白名单：未列出的字符串一律拒绝
    pub fn parse(name: &str) -> Option<Self> {
        let m = match name {
            "app.get_capabilities" => Method::AppGetCapabilities,
            "settings.get" => Method::SettingsGet,
            "settings.patch" => Method::SettingsPatch,
            "providers.list" => Method::ProvidersList,
            "providers.probe" => Method::ProvidersProbe,
            "providers.install_preview" => Method::ProvidersInstallPreview,
            "providers.install_confirm" => Method::ProvidersInstallConfirm,
            "providers.uninstall_preview" => Method::ProvidersUninstallPreview,
            "providers.uninstall_confirm" => Method::ProvidersUninstallConfirm,
            "sessions.list" => Method::SessionsList,
            "sessions.get" => Method::SessionsGet,
            "events.page" => Method::EventsPage,
            "monitor.snapshot" => Method::MonitorSnapshot,
            "monitor.subscribe" => Method::MonitorSubscribe,
            "monitor.unsubscribe" => Method::MonitorUnsubscribe,
            "diagnostics.get" => Method::DiagnosticsGet,
            "diagnostics.export_redacted" => Method::DiagnosticsExportRedacted,
            "app.open_external_confirmed" => Method::AppOpenExternalConfirmed,
            _ => return None,
        };
        Some(m)
    }

    /// 敏感操作必须预览 + 显式确认
    pub fn is_sensitive(self) -> bool {
        matches!(
            self,
            Method::ProvidersInstallConfirm
                | Method::ProvidersUninstallConfirm
                | Method::DiagnosticsExportRedacted
                | Method::AppOpenExternalConfirmed
        )
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RpcRequest {
    pub v: u32,
    pub id: String,
    pub method: String,
    #[serde(default)]
    pub params: serde_json::Value,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RpcError {
    pub code: String,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RpcResponse {
    pub v: u32,
    pub id: String,
    pub ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub result: Option<serde_json::Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<RpcError>,
}

impl RpcResponse {
    pub fn ok(id: &str, result: serde_json::Value) -> Self {
        Self {
            v: PROTOCOL_VERSION,
            id: id.into(),
            ok: true,
            result: Some(result),
            error: None,
        }
    }
    pub fn fail(id: &str, code: &str, message: &str) -> Self {
        Self {
            v: PROTOCOL_VERSION,
            id: id.into(),
            ok: false,
            result: None,
            error: Some(RpcError {
                code: code.into(),
                message: message.into(),
            }),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MonitorSnapshotPayload {
    pub snapshot_revision: u64,
    pub sessions: Vec<StateSnapshot>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn whitelist_rejects_unknown() {
        assert!(Method::parse("runShell").is_none());
        assert!(Method::parse("readAnyFile").is_none());
        assert_eq!(Method::parse("settings.get"), Some(Method::SettingsGet));
    }

    #[test]
    fn sensitive_flags() {
        assert!(Method::ProvidersInstallConfirm.is_sensitive());
        assert!(!Method::MonitorSnapshot.is_sensitive());
    }

    #[test]
    fn response_shape() {
        let r = RpcResponse::fail("req-1", "E_UNKNOWN_METHOD", "unknown");
        let j = serde_json::to_value(&r).unwrap();
        assert_eq!(j["ok"], serde_json::Value::Bool(false));
        assert_eq!(j["error"]["code"], "E_UNKNOWN_METHOD");
        assert!(j.get("result").is_none());
    }
}
