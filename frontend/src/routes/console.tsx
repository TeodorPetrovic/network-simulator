import { useState } from "react";
import { createFileRoute, useSearch } from "@tanstack/react-router";
import { X } from "lucide-react";
import { ConsoleSession } from "../ConsoleDock";
import type { ConsoleTarget } from "../ConsoleDock";

export const Route = createFileRoute("/console")({
  validateSearch: (search: Record<string, unknown>) => ({
    projectId: String(search.projectId ?? ""),
    nodeId: String(search.nodeId ?? ""),
    nodeName: String(search.nodeName ?? "Console"),
    nodeType: String(search.nodeType ?? "vpcs"),
    targets: typeof search.targets === "string" ? search.targets : "",
    active: String(search.active ?? ""),
    auxiliary: search.auxiliary === "1" || search.auxiliary === 1 || search.auxiliary === true,
  }),
  component: ConsoleRoute,
});

/** A whole console dock moved to its own window: every tab, with its own tab bar. */
function ConsoleWindow({ initial, active }: { initial: ConsoleTarget[]; active: string }) {
  const [targets, setTargets] = useState(initial);
  const [current, setCurrent] = useState(initial.some((t) => t.id === active) ? active : initial[0]?.id ?? "");
  const close = (id: string) => setTargets((list) => { const next = list.filter((t) => t.id !== id); if (id === current) setCurrent(next[0]?.id ?? ""); return next; });
  return <main className="fixed inset-0 flex flex-col bg-background text-foreground">
    <div className="flex h-9 shrink-0 overflow-x-auto border-b border-border" role="tablist" aria-label="Open consoles">
      {targets.map((t) => <div key={t.id} className={`flex min-w-28 shrink-0 items-center gap-1 border-r border-border pl-2.5 ${current === t.id ? "border-t-2 border-t-primary bg-card" : "border-t-2 border-t-transparent bg-muted/40"}`}>
        <button type="button" role="tab" aria-selected={current === t.id} className="flex min-w-0 flex-1 items-center gap-2 text-left text-xs font-medium" onClick={() => setCurrent(t.id)}><span className="size-1.5 shrink-0 rounded-full bg-success" /><span className="truncate">{t.nodeName}{t.auxiliary ? " · Aux" : ""}</span></button>
        <button type="button" aria-label={`Close ${t.nodeName} console`} className="px-1.5 text-muted-foreground hover:text-foreground" onClick={() => close(t.id)}><X size={12} /></button>
      </div>)}
    </div>
    <div className="relative flex min-h-0 flex-1">{targets.map((t) => <ConsoleSession key={t.id} target={t} active={t.id === current} />)}</div>
  </main>;
}

function ConsoleRoute() {
  const q = useSearch({ from: "/console" });
  if (q.targets) {
    try { const list = JSON.parse(q.targets) as ConsoleTarget[]; if (Array.isArray(list) && list.length) return <ConsoleWindow initial={list} active={q.active} />; } catch { /* fall through to the single console */ }
  }
  const target: ConsoleTarget = { id: q.nodeId, projectId: q.projectId, nodeId: q.nodeId, nodeName: q.nodeName, nodeType: q.nodeType as ConsoleTarget["nodeType"], auxiliary: q.auxiliary };
  return <main className="fixed inset-0 flex flex-col bg-background text-foreground">
    <div className="relative flex min-h-0 flex-1"><ConsoleSession target={target} active /></div>
  </main>;
}
