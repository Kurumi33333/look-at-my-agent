import { useParams } from "react-router-dom";
import { Card } from "@/components/ui";

const DEMO = [
  { t: "12:46", ev: "工具开始", info: "shell_command · npm run build" },
  { t: "12:45", ev: "模型请求", info: "开始处理 React UI 组件" },
  { t: "12:44", ev: "收到新回合", info: "工作目录：signal-ui" },
];

export default function Sessions() {
  const { id } = useParams();
  return (
    <div className="mt-6 space-y-4">
      <h2 className="text-base font-semibold">会话详情 <span className="text-xs font-normal text-muted">#{id}</span></h2>
      <Card className="p-4">
        <div className="mb-3 flex items-center gap-2 text-xs text-muted">
          <i className="h-2.5 w-2.5 rounded-full bg-status-working" />
          工作中 · WORKING · 证据：Hook + Transcript
        </div>
        <ul className="space-y-2 text-[13px]">
          {DEMO.map((r) => (
            <li key={r.t} className="flex gap-3">
              <span className="w-14 text-xs text-muted">{r.t}</span>
              <b className="w-20">{r.ev}</b>
              <span className="text-muted">{r.info}</span>
            </li>
          ))}
        </ul>
      </Card>
      <p className="text-xs text-muted">生产版：事件分页 + 虚拟列表 + 原始 locator，HTML/ANSI 一律按纯文本渲染。</p>
    </div>
  );
}
