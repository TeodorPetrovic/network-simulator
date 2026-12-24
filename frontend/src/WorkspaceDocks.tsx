import { useState } from "react";
import type { ReactNode } from "react";
import { ChevronDown, ChevronUp, Cpu, MemoryStick, Radio, X } from "lucide-react";
import type { Link, ResourceMonitor, TopologySnapshot } from "./api";
import type { SimulatorWorkspaceProps } from "./SimulatorWorkspace";
import { Button } from "@/components/ui/button";
import { ScrollArea } from "@/components/ui/scroll-area";
import { NodeInspector } from "./WorkspaceDeviceComponents";
import { ContextMenu, ContextMenuTrigger } from "@/components/ui/context-menu";

import { deviceState } from "./projectHealth";

const stateColors = { running: "bg-success", stopped: "bg-muted-foreground/50", suspended: "bg-warning", unavailable: "bg-destructive", unknown: "bg-warning" };

export type WorkspaceDocksProps = {
  workspace: SimulatorWorkspaceProps;
  topology: TopologySnapshot;
  topologyOpen: boolean;
  serversOpen: boolean;
  onCloseTopology: () => void;
  onCloseServers: () => void;
  selectedLink: Link | null | undefined;
  onConfigureNode: () => void;
  onOpenLinkProperties: () => void;
  onToggleLinkSuspend: (link: Link) => void;
  onOpenCaptureViewer: (link: Link) => void;
  renderNodeContextMenu: (nodeId: string) => ReactNode;
  overlay?: boolean;
};

export function WorkspaceDocks({ workspace, topology, topologyOpen, serversOpen, onCloseTopology, onCloseServers, selectedLink, onConfigureNode, onOpenLinkProperties, onToggleLinkSuspend, onOpenCaptureViewer, renderNodeContextMenu, overlay = false }: WorkspaceDocksProps) {
  return <aside className={`${overlay ? "absolute inset-y-0 right-0 z-30 w-[min(18rem,calc(100%-3rem))] shadow-xl" : "col-start-3 row-start-1"} flex min-h-0 min-w-0 flex-col overflow-y-auto border-l bg-background`} aria-label="Workspace docks">
    {topologyOpen && <section className="flex min-h-0 flex-col overflow-hidden border-b bg-background" aria-label="Topology Summary">
      <header className="flex min-h-11 items-center justify-between gap-2 border-b border-sidebar-border px-3"><b className="shrink-0 whitespace-nowrap text-[11px] font-semibold">Topology Summary</b><span className="ml-auto min-w-0 truncate text-xs text-muted-foreground">{topology.nodes.length} devices · {topology.links.length} links</span><Button className="shrink-0" variant="ghost" size="icon-xs" aria-label="Close Topology Summary" onClick={onCloseTopology}><X /></Button></header>
      <ScrollArea className="min-h-0 flex-1">
        {topology.nodes.length ? topology.nodes.map((node) => <div key={node.node_id} className={workspace.selectedNode?.node_id === node.node_id ? "bg-primary/10" : ""}>
          <ContextMenu><ContextMenuTrigger asChild><Button variant="ghost" className="h-6 w-full justify-start gap-2 rounded-none px-3 py-0 text-left hover:bg-accent/50" onClick={() => workspace.onSelectNode(node.node_id)}>
            <span className={`size-2 shrink-0 rounded-full ${stateColors[deviceState(node)]}`} />
            <span className="flex min-w-0 flex-1 items-baseline gap-2"><b className="truncate text-xs font-medium">{node.name}</b><small className="ml-auto shrink-0 text-[10px] text-muted-foreground">{node.node_type ?? "device"} · {deviceState(node)}</small></span>
          </Button></ContextMenuTrigger>{renderNodeContextMenu(node.node_id)}</ContextMenu>
          {workspace.selectedNode?.node_id === node.node_id && <NodeInspector key={node.node_id} node={node} onLifecycle={workspace.onNodeLifecycle} onOpenConsole={workspace.onOpenConsole} onRename={workspace.onNodeRename} onConfigure={onConfigureNode} onDelete={workspace.onDeleteSelection} />}
        </div>) : <p className="p-4 text-center text-xs text-muted-foreground">No devices on this topology.</p>}
        {selectedLink && <div className="border-t px-3 py-1.5"><b className="text-xs">Ethernet segment</b><div className="mt-2 flex flex-wrap gap-1"><Button size="sm" variant="outline" onClick={onOpenLinkProperties}>Link properties</Button><Button size="sm" variant="outline" onClick={onOpenLinkProperties}>Packet capture</Button><Button size="sm" variant="outline" onClick={() => onOpenCaptureViewer(selectedLink)}><Radio />Capture</Button><Button size="sm" variant="outline" onClick={() => onToggleLinkSuspend(selectedLink)}>{selectedLink.suspend ? "Resume link" : "Suspend link"}</Button></div></div>}
      </ScrollArea>
    </section>}
    {serversOpen && <ServersSummary resources={workspace.resources} onClose={onCloseServers} />}
  </aside>;
}

function ServersSummary({ resources, onClose }: { resources: ResourceMonitor | null; onClose: () => void }) {
  const host = resources?.host;
  const [expanded, setExpanded] = useState(true);
  return <section className="overflow-hidden border-b bg-background" aria-label="Servers Summary">
    <header className="flex min-h-11 items-center justify-between border-b border-sidebar-border px-3"><b className="text-[11px] font-semibold">Servers Summary</b><div><Button variant="ghost" size="icon-xs" aria-label={expanded ? "Collapse Servers Summary" : "Expand Servers Summary"} onClick={() => setExpanded((value) => !value)}>{expanded ? <ChevronDown /> : <ChevronUp />}</Button><Button variant="ghost" size="icon-xs" aria-label="Close Servers Summary" onClick={onClose}><X /></Button></div></header>
    {expanded && <div className="grid grid-cols-2 gap-3 p-3 text-xs"><div className="flex flex-col gap-1"><Cpu className="size-4 text-muted-foreground" /><span>Local server</span><b>{host?.cpu_usage_percent == null ? "—" : `${host.cpu_usage_percent.toFixed(0)}%`}</b><small className="text-muted-foreground">CPU</small></div><div className="flex flex-col gap-1"><MemoryStick className="size-4 text-muted-foreground" /><span>Memory</span><b>{host?.memory_used_bytes == null || host.memory_total_bytes == null ? "—" : `${(host.memory_used_bytes / 1024 ** 3).toFixed(1)} / ${(host.memory_total_bytes / 1024 ** 3).toFixed(1)} GB`}</b><small className="text-muted-foreground">Used / total</small></div></div>}
  </section>;
}
