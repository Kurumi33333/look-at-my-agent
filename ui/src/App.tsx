import { Link, Outlet } from "react-router-dom";

export default function App() {
  return (
    <div className="mx-auto max-w-3xl p-8">
      <header className="mb-6 flex items-center justify-between">
        <div className="flex items-center gap-2 font-semibold">
          <span className="flex gap-1">
            <i className="h-2 w-2 rounded-full bg-status-working" />
            <i className="h-2 w-2 rounded-full bg-status-waiting" />
            <i className="h-2 w-2 rounded-full bg-status-failed" />
          </span>
          AgentSignal
        </div>
        <nav className="flex gap-3 text-sm text-muted">
          <Link className="hover:text-ink" to="/settings">设置</Link>
          <Link className="hover:text-ink" to="/sessions/demo">会话详情</Link>
        </nav>
      </header>
      <div className="rounded-lg border border-stroke bg-surface p-6">
        <h1 className="text-lg font-semibold">本地 Agent 观测器</h1>
        <p className="mt-2 text-sm text-muted">
          只读 · 不干预 Agent · 无云端。UI 只消费 Rust 推送的状态快照，不自行推断状态。
        </p>
        <Outlet />
      </div>
    </div>
  );
}
