import { useEffect, useState, type ReactNode } from "react";
import { Card, Switch, Button } from "@/components/ui";
import { bridge } from "@/lib/bridge";

type Cfg = {
  revision: number;
  general: { launch_at_login: boolean; close_to_tray: boolean; theme: string };
  taskbar: { mode: string; max_visible: number };
  privacy: { redact_secrets: boolean; history_retention_days: number };
};

export default function Settings() {
  const [cfg, setCfg] = useState<Cfg | null>(null);
  const [err, setErr] = useState<string | null>(null);
  const [toast, setToast] = useState<string | null>(null);

  useEffect(() => {
    bridge.invoke<Cfg>("settings.get").then(setCfg).catch((e) => setErr(e?.message ?? "读取失败"));
  }, []);

  async function patch(p: unknown) {
    if (!cfg) return;
    try {
      const next = await bridge.invoke<Cfg>("settings.patch", { expected_revision: cfg.revision, patch: p });
      setCfg(next);
      setToast("已由 Rust 确认写入");
    } catch (e: any) {
      setToast(`未保存：${e?.code ?? "E_UNKNOWN"} ${e?.message ?? ""}`);
    }
    setTimeout(() => setToast(null), 2600);
  }

  return (
    <div className="mt-6 space-y-4">
      <h2 className="text-base font-semibold">设置中心</h2>
      {err && <p className="rounded-md bg-status-failed/10 p-3 text-xs text-status-failed">{err}（浏览器预览模式为预期）</p>}
      {cfg && (
        <>
          <Card className="divide-y divide-stroke">
            <Row title="开机启动" desc="默认关闭，不在用户同意前写入启动项">
              <Switch label="开机启动" checked={cfg.general.launch_at_login} onCheckedChange={(v) => patch({ general: { launch_at_login: v } })} />
            </Row>
            <Row title="关闭到托盘" desc="关闭管理窗口后 Core 继续运行">
              <Switch label="关闭到托盘" checked={cfg.general.close_to_tray} onCheckedChange={(v) => patch({ general: { close_to_tray: v } })} />
            </Row>
            <Row title="敏感信息遮盖" desc="默认开启；状态灯不允许关闭脱敏">
              <Switch label="敏感信息遮盖" checked={cfg.privacy.redact_secrets} onCheckedChange={(v) => patch({ privacy: { redact_secrets: v } })} />
            </Row>
            <Row title="任务栏模式" desc="空间不足/系统冲突时自动转托盘">
              <span className="text-xs text-muted">{cfg.taskbar.mode} · 最多 {cfg.taskbar.max_visible} 盏</span>
            </Row>
          </Card>
          <div className="flex justify-end">
            <Button variant="outline" onClick={() => bridge.invoke("monitor.snapshot").catch(() => setToast("宿主未连接"))}>
              刷新快照
            </Button>
          </div>
        </>
      )}
      {toast && <p className="text-xs text-muted">{toast}</p>}
    </div>
  );
}

function Row({ title, desc, children }: { title: string; desc: string; children: ReactNode }) {
  return (
    <div className="flex items-center justify-between gap-4 p-4">
      <div>
        <b className="block text-[13px]">{title}</b>
        <small className="block text-xs text-muted">{desc}</small>
      </div>
      {children}
    </div>
  );
}
