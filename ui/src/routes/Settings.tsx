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
    <div className="mx-auto max-w-[760px] px-8 py-7">
      <header className="mb-6">
        <h1 className="text-[20px] font-semibold tracking-tight">设置</h1>
        <p className="mt-1 text-[12.5px] text-muted">所有写入由 Rust 校验并原子提交，界面不自行宣称成功。</p>
      </header>

      {err && (
        <p className="mb-4 rounded-md border border-status-failed/30 bg-status-failed/5 px-3 py-2 text-xs text-status-failed">
          {err}（浏览器预览模式为预期）
        </p>
      )}

      {cfg && (
        <div className="space-y-5">
          <Section title="通用" hint="启动与窗口行为">
            <Row title="开机启动" desc="默认关闭，不在用户同意前写入启动项">
              <Switch label="开机启动" checked={cfg.general.launch_at_login} onCheckedChange={(v) => patch({ general: { launch_at_login: v } })} />
            </Row>
            <Row title="关闭到托盘" desc="关闭管理窗口后 Core 继续运行">
              <Switch label="关闭到托盘" checked={cfg.general.close_to_tray} onCheckedChange={(v) => patch({ general: { close_to_tray: v } })} />
            </Row>
          </Section>

          <Section title="状态灯" hint="安全优先，不遮挡系统按钮">
            <Row title="显示方式" desc="空间不足或系统冲突时自动转托盘">
              <span className="rounded border border-stroke bg-canvas px-2 py-1 text-[11.5px] text-muted">{cfg.taskbar.mode} · 最多 {cfg.taskbar.max_visible} 盏</span>
            </Row>
            <Row title="灯位预览" desc="绿 工作 · 黄 等待 · 红 失败 · 灰 空闲 · 灰? 未知">
              <span className="flex items-center gap-3 rounded-full border border-[#3a4256] bg-[#1c2029] px-3 py-1.5">
                <Dot c="bg-status-working" />
                <Dot c="bg-status-waiting" />
                <Dot c="bg-status-failed" />
                <Dot c="bg-status-idle" />
                <span className="text-[10px] text-white/50">?</span>
              </span>
            </Row>
          </Section>

          <Section title="隐私与数据" hint="完全本地，日志不出机器">
            <Row title="敏感信息遮盖" desc="默认开启；状态灯不允许关闭脱敏">
              <Switch label="敏感信息遮盖" checked={cfg.privacy.redact_secrets} onCheckedChange={(v) => patch({ privacy: { redact_secrets: v } })} />
            </Row>
            <Row title="本地保留" desc="仅 AgentSignal 自己的索引与诊断">
              <span className="text-[11.5px] text-muted">{cfg.privacy.history_retention_days} 天</span>
            </Row>
          </Section>

          <div className="flex items-center justify-between">
            <Button variant="outline" onClick={() => bridge.invoke("monitor.snapshot").catch(() => setToast("宿主未连接（预览模式）"))}>
              刷新快照
            </Button>
            {toast && <span className="text-[11.5px] text-muted">{toast}</span>}
          </div>
        </div>
      )}
    </div>
  );
}

function Section({ title, hint, children }: { title: string; hint: string; children: ReactNode }) {
  return (
    <section>
      <div className="mb-2 flex items-baseline gap-2">
        <h2 className="text-[13px] font-semibold">{title}</h2>
        <span className="text-[11px] text-muted">{hint}</span>
      </div>
      <Card className="divide-y divide-stroke overflow-hidden">{children}</Card>
    </section>
  );
}

function Row({ title, desc, children }: { title: string; desc: string; children: ReactNode }) {
  return (
    <div className="flex items-center justify-between gap-6 px-4 py-3.5">
      <div className="min-w-0">
        <b className="block text-[12.5px] font-medium">{title}</b>
        <small className="mt-0.5 block text-[11.5px] leading-relaxed text-muted">{desc}</small>
      </div>
      <div className="shrink-0">{children}</div>
    </div>
  );
}

function Dot({ c }: { c: string }) {
  return <i className={`h-2.5 w-2.5 rounded-full ${c}`} />;
}
