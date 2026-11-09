import { useParams } from "react-router-dom";
import { Card } from "@/components/ui";

type Row = { t: string; kind: "tool" | "model" | "text" | "turn"; title: string; info: string; tone?: "ok" | "warn" | "bad" | "muted" };

const rows: Row[] = [
  { t: "12:46", kind: "tool", title: "shell_command", info: "npm run build · exit 0 · 1.2s", tone: "ok" },
  { t: "12:45", kind: "model", title: "模型请求", info: "处理 React UI 组件", tone: "muted" },
  { t: "12:44", kind: "text", title: "回答", info: "已生成设置中心组件，等待构建结果", tone: "muted" },
  { t: "12:44", kind: "turn", title: "新回合", info: "prompt_id · 3f8a…20e1", tone: "ok" },
];

const toneMap = {
  ok: "bg-status-working",
  warn: "bg-status-waiting",
  bad: "bg-status-failed",
  muted: "bg-status-idle",
} as const;

export default function Sessions() {
  const { id } = useParams();
  return (
    <div className="mx-auto max-w-[820px] px-8 py-7">
      <header className="mb-5 flex items-start justify-between">
        <div>
          <h1 className="text-[20px] font-semibold tracking-tight">Codex · signal-ui</h1>
          <p className="mt-1 text-[11.5px] text-muted">
            会话 {id} · Turn 32 · Run 2 · 来源 Hook + Transcript
          </p>
        </div>
        <span className="inline-flex items-center gap-2 rounded-full border border-status-working/30 bg-status-working/10 px-3 py-1 text-[11.5px] font-medium text-status-working">
          <i className="h-2 w-2 rounded-full bg-status-working" />
          工作中 · WORKING
        </span>
      </header>

      <div className="grid grid-cols-[1fr_260px] gap-4">
        <Card className="overflow-hidden">
          <div className="flex items-center justify-between border-b border-stroke px-4 py-2.5 text-[11.5px] text-muted">
            <span>活动时间线</span>
            <span>全部 · 工具 · 回答 · 错误</span>
          </div>
          <ul className="divide-y divide-stroke">
            {rows.map((r) => (
              <li key={r.t + r.title} className="flex gap-3 px-4 py-3">
                <span className="w-12 shrink-0 pt-0.5 font-mono text-[11px] text-muted">{r.t}</span>
                <i className={`mt-1.5 h-1.5 w-1.5 shrink-0 rounded-full ${toneMap[r.tone ?? "muted"]}`} />
                <div className="min-w-0">
                  <b className="block text-[12px] font-medium">{r.title}</b>
                  <span className="mt-0.5 block truncate text-[11.5px] text-muted">{r.info}</span>
                </div>
              </li>
            ))}
          </ul>
        </Card>

        <div className="space-y-4">
          <Card className="p-4">
            <h3 className="mb-2 text-[12px] font-semibold">当前任务</h3>
            <p className="text-[11.5px] leading-relaxed text-muted">
              整理设置中心组件，构建已通过；接下来检查布局与交互动效。
            </p>
          </Card>
          <Card className="p-4">
            <h3 className="mb-2 text-[12px] font-semibold">证据</h3>
            <ul className="space-y-1.5 text-[11.5px] text-muted">
              <li>· 最近工具：shell_command exit 0</li>
              <li>· 最近事件：刚刚</li>
              <li>· 状态来源：Hook + Transcript</li>
            </ul>
          </Card>
        </div>
      </div>

      <p className="mt-4 text-[11px] text-muted">
        示例数据。生产版由 Rust 推送快照，虚拟列表分页加载，HTML/ANSI 按纯文本渲染。
      </p>
    </div>
  );
}
