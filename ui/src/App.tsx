import { NavLink, Outlet } from "react-router-dom";
import { cn } from "@/lib/utils";

const nav = [
  { to: "/settings", label: "设置", icon: "⚙" },
  { to: "/sessions/demo", label: "会话详情", icon: "▤" },
];

export default function App() {
  return (
    <div className="flex h-full">
      <aside className="flex w-[196px] flex-col border-r border-stroke bg-[#f0f2f5] px-3 py-4">
        <div className="mb-6 flex items-center gap-2 px-2 text-[13px] font-semibold tracking-tight">
          <span className="flex gap-1">
            <i className="h-[7px] w-[7px] rounded-full bg-status-working" />
            <i className="h-[7px] w-[7px] rounded-full bg-status-waiting" />
            <i className="h-[7px] w-[7px] rounded-full bg-status-failed" />
          </span>
          AgentSignal
        </div>
        <nav className="flex flex-col gap-0.5">
          {nav.map((n) => (
            <NavLink
              key={n.to}
              to={n.to}
              className={({ isActive }) =>
                cn(
                  "flex items-center gap-2 rounded-md px-2.5 py-2 text-[12.5px] text-muted transition-colors hover:bg-black/[0.04]",
                  isActive && "bg-white font-medium text-action shadow-sm",
                )
              }
            >
              <span className="w-4 text-center opacity-70">{n.icon}</span>
              {n.label}
            </NavLink>
          ))}
        </nav>
        <div className="mt-auto px-2 text-[11px] leading-relaxed text-muted/80">
          本机监控 · 只读
          <br />
          无云端 · 不干预 Agent
        </div>
      </aside>
      <main className="min-w-0 flex-1 overflow-auto bg-canvas">
        <Outlet />
      </main>
    </div>
  );
}
