// Rust ↔ WebView2 受控桥接（前端侧契约）
// 生产版由宿主注入 window.__AS_BRIDGE__；浏览器里没有则返回降级实现。
export type RpcError = { code: string; message: string };
export type RpcResponse<T> = { v: number; id: string; ok: boolean; result?: T; error?: RpcError };

export interface NativeBridge {
  invoke<T>(method: string, params?: unknown): Promise<T>;
  subscribe(topic: string, onMessage: (data: unknown) => void): () => void;
}

declare global {
  interface Window {
    __AS_BRIDGE__?: NativeBridge;
  }
}

let seq = 0;

const fallback: NativeBridge = {
  async invoke<T>(method: string): Promise<T> {
    // 浏览器预览用：只返回演示数据，绝不伪造“已保存”
    if (method === "settings.get") {
      return {
        schema_version: 1,
        revision: 1,
        general: { language: "zh-CN", theme: "system", launch_at_login: false, close_to_tray: true },
        taskbar: { mode: "auto", max_visible: 5, compact: false, show_provider_label: true },
        monitoring: { enabled_providers: [], poll_interval_ms: 45000, freshness_policy: "conservative" },
        privacy: { redact_secrets: true, history_retention_days: 7, diagnostics_enabled: false },
        notifications: { turn_done: false, permission_wait: false, turn_failed: false },
      } as unknown as T;
    }
    throw { code: "E_NO_BRIDGE", message: "未连接到 AgentSignal 宿主（浏览器预览模式）" } as RpcError;
  },
  subscribe() {
    return () => {};
  },
};

export const bridge: NativeBridge = window.__AS_BRIDGE__ ?? fallback;
export const nextId = () => `req-${++seq}`;
