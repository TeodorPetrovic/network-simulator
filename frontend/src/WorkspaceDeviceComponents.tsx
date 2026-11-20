import { useState } from "react";
import { Activity, Check, Pause, Pencil, Play, Plus, Power, Settings2, Terminal, Trash2 } from "lucide-react";
import type { Link, Node, RuntimeTemplate } from "./api";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { canApplyLifecycle } from "./lifecycle";
import type { LifecycleAction } from "./lifecycle";
import { TemplateSettingsDialog } from "./TemplateSettingsDialog";
import { iconForType, imageName, portCount, portLabel, templateDescription } from "./map/TopologyCanvas";

export function DeviceTemplateCard({ template, onAdd, onSave }: { template: RuntimeTemplate; onAdd: () => void; onSave: (id: string, patch: Record<string, unknown>) => Promise<void> }) {
  const Icon = iconForType(template.template_type);
  const [settingsOpen, setSettingsOpen] = useState(false);
  return <>
  <div className="group flex items-center gap-2 rounded-md border border-transparent px-2 py-2 hover:border-border hover:bg-accent/50" draggable onDragStart={(event) => {
    event.dataTransfer.effectAllowed = "copy";
    event.dataTransfer.setData("application/x-network-simulator-template", template.template_id);
    event.dataTransfer.setData("text/plain", template.name);
    event.dataTransfer.setDragImage(event.currentTarget, 24, 18);
  }}>
    <span className="grid size-8 shrink-0 place-items-center rounded-md bg-muted text-muted-foreground" draggable={false} style={{ pointerEvents: "none" }}><Icon size={17} /></span>
    <span className="flex min-w-0 flex-1 flex-col"><b className="truncate text-xs font-medium" title={template.name}>{template.name}</b><small className="truncate text-[11px] text-muted-foreground">{templateDescription(template)}</small></span>
    <Button variant="ghost" size="icon-xs" onClick={() => setSettingsOpen(true)} aria-label={`Configure ${template.name} template`} title="Configure template"><Settings2 /></Button>
    <Button variant="ghost" size="icon-xs" onClick={onAdd} aria-label={`Add ${template.name}`} title="Add to topology"><Plus /></Button>
  </div>
    <TemplateSettingsDialog template={template} open={settingsOpen} onOpenChange={setSettingsOpen} onSave={onSave} />
  </>;
}

export function NodeInspector({ node, links, nodes, onLifecycle, onOpenConsole, onRename, onConfigure, onDelete }: {
  node: Node;
  links: Link[];
  nodes: Node[];
  onLifecycle: (id: string, action: LifecycleAction) => void;
  onOpenConsole: (node: Node, auxiliary?: boolean) => void;
  onRename: (id: string, name: string) => void;
  onConfigure: () => void;
  onDelete: () => void;
}) {
  const [editing, setEditing] = useState(false);
  const [name, setName] = useState(node.name);
  const [saving, setSaving] = useState(false);
  const connections = links.flatMap((link) => link.nodes.filter((endpoint) => endpoint.node_id === node.node_id).map((endpoint) => ({
    endpoint,
    linkId: link.link_id,
    peers: link.nodes.filter((peer) => peer.node_id !== node.node_id).map((peer) => nodes.find((item) => item.node_id === peer.node_id)?.name ?? "Unknown device"),
  })));
  const canOpenConsole = ["docker", "qemu", "vpcs", "dynamips"].includes(node.node_type ?? "") && node.status === "started";

  async function saveName() {
    const trimmed = name.trim();
    if (!trimmed || trimmed === node.name) { setEditing(false); setName(node.name); return; }
    setSaving(true);
    try { await onRename(node.node_id, trimmed); setEditing(false); }
    catch { /* The parent reports the controller error in the application status area. */ }
    finally { setSaving(false); }
  }

  const configurable = ["qemu", "docker", "vpcs", "dynamips", "iou", "ethernet_switch", "ethernet_hub", "hub", "cloud", "nat"].includes(node.node_type ?? "");
  return <div className="border-y bg-accent/20 px-3 py-1.5 text-xs">
    <div className="flex items-center gap-1">
      {editing ? <><Input data-rename-node autoFocus className="h-6 text-xs" value={name} onChange={(event) => setName(event.target.value)} onKeyDown={(event) => { if (event.key === "Enter") void saveName(); if (event.key === "Escape") { setEditing(false); setName(node.name); } }} aria-label="Device name" /><Button size="icon-xs" disabled={saving || !name.trim()} onClick={() => void saveName()} aria-label="Save device name"><Check /></Button></> : <><h3 className="min-w-0 flex-1 truncate font-semibold" title={node.name}>{node.name}</h3><Button variant="ghost" size="icon-xs" onClick={() => { setName(node.name); setEditing(true); }} aria-label="Rename device"><Pencil /></Button></>}
      <Button variant="ghost" size="icon-xs" onClick={onDelete} aria-label="Delete device"><Trash2 /></Button>
    </div>
    <p className="truncate text-muted-foreground" title={imageName(node)}>{node.node_type ?? "device"} · {node.status ?? "stopped"} · {imageName(node)} · {portCount(node)} ports · <code className="font-mono text-[10px]">{node.node_id.slice(0, 8)}</code></p>
    {node.runtime_supported === false && <p role="status" className="text-destructive">Runtime unavailable</p>}
    {node.node_type === "iou" && node.runtime_supported === false && <p role="status" className="text-warning">IOU configuration is saved with this project. Install an IOU runtime binary to start this node.</p>}
    <div className="mt-1.5 flex flex-wrap gap-1">
      {configurable && <Button variant="outline" size="xs" onClick={onConfigure}><Settings2 />Configure</Button>}
      {canApplyLifecycle(node, "start") && <Button size="xs" disabled={Boolean(node.runtime_missing)} onClick={() => onLifecycle(node.node_id, "start")}><Play />Start</Button>}
      {canApplyLifecycle(node, "stop") && <Button variant="outline" size="xs" onClick={() => onLifecycle(node.node_id, "stop")}><Power />Stop</Button>}
      {canOpenConsole && <Button variant="outline" size="xs" onClick={() => onOpenConsole(node)}><Terminal />Open console</Button>}
      {canApplyLifecycle(node, "suspend") && <Button variant="outline" size="icon-xs" onClick={() => onLifecycle(node.node_id, "suspend")} aria-label="Suspend device" title="Suspend"><Pause /></Button>}
      {canApplyLifecycle(node, "reload") && <Button variant="outline" size="icon-xs" onClick={() => onLifecycle(node.node_id, "reload")} aria-label="Restart device" title="Restart"><Activity /></Button>}
    </div>
    {connections.length > 0 && <ul className="mt-1.5 space-y-0.5" aria-label="Connections">{connections.map(({ endpoint, peers, linkId }) => <li className="flex items-center justify-between gap-2" key={`${linkId}:${endpoint.adapter_number}:${endpoint.port_number}`}><span className="truncate"><b>{portLabel(node, endpoint)}</b> <span className="text-muted-foreground">→ {peers.join(", ")}</span></span><code className="shrink-0 text-[10px] text-muted-foreground">{linkId.slice(0, 6)}</code></li>)}</ul>}
  </div>;
}
