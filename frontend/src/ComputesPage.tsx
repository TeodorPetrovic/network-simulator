import { useEffect, useState } from "react";
import { Plug, Unplug, Pencil, Plus, RefreshCw, Search, Server, Trash2 } from "lucide-react";
import type { Compute } from "./api";
import { api } from "./api";
import { PagesShell, PageLayout, PageTitle } from "./PagesShell";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { DataTable, SortHeader } from "@/components/ui/data-table";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { Dialog, DialogContent, DialogDescription, DialogFooter, DialogHeader, DialogTitle } from "@/components/ui/dialog";
import { useConfirm } from "@/components/confirm-dialog";

const errorMessage = (reason: unknown) => reason instanceof Error ? reason.message : "Request failed";

export function ComputesPage() {
  const [computes, setComputes] = useState<Compute[]>([]);
  const [computeError, setComputeError] = useState("");
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);
  const [query, setQuery] = useState("");
  const [editing, setEditing] = useState<Compute | null>(null);
  const [formOpen, setFormOpen] = useState(false);
  const [formError, setFormError] = useState("");
  const [confirm, confirmDialog] = useConfirm();
  const [form, setForm] = useState({ name: "", protocol: "http", host: "", port: "3080", user: "", password: "", compute_id: "" });

  async function refresh() {
    setBusy(true); setError("");
    const [computeResult] = await Promise.allSettled([api.computes()]);
    if (computeResult.status === "fulfilled") { setComputes(computeResult.value); setComputeError(""); }
    else { setComputes([]); setComputeError(`Compute management unavailable: ${errorMessage(computeResult.reason)}`); }
    setBusy(false);
  }
  useEffect(() => { void refresh(); }, []);
  function openForm(compute?: Compute) {
    setFormOpen(true);
    setEditing(compute ?? null); setFormError("");
    setForm({ name: compute?.name ?? "", protocol: compute?.protocol ?? "http", host: compute?.host ?? "", port: String(compute?.port ?? 3080), user: String(compute?.user ?? ""), password: "", compute_id: compute?.compute_id ?? "" });
  }
  async function saveCompute(event: React.FormEvent) {
    event.preventDefault(); setFormError("");
    const payload = { ...form, port: Number(form.port) };
    try { if (editing) await api.updateCompute(editing.compute_id, payload); else await api.createCompute(payload); setEditing(null); setFormOpen(false); await refresh(); }
    catch (reason) { setFormError(errorMessage(reason)); }
  }
  async function toggleConnection(compute: Compute) {
    try { if (compute.connected) await api.disconnectCompute(compute.compute_id); else await api.connectCompute(compute.compute_id); setComputeError(""); }
    catch (reason) { setComputeError(errorMessage(reason)); }
    await refresh();
  }
  async function removeCompute(compute: Compute) {
    if (!(await confirm({ title: "Delete compute?", description: `Delete compute ${compute.name}?`, confirmLabel: "Delete", destructive: true }))) return;
    try { await api.deleteCompute(compute.compute_id); await refresh(); } catch (reason) { setComputeError(errorMessage(reason)); }
  }

  const visible = computes.filter((compute) => { const needle = query.trim().toLocaleLowerCase(); return !needle || `${compute.name} ${compute.compute_id} ${compute.host ?? ""}`.toLocaleLowerCase().includes(needle); });
  return <PagesShell active="Computes"><PageLayout>{confirmDialog}
    <PageTitle eyebrow="CONTROLLER" title="Computes" description="Register and inspect the compute endpoints used by this controller." actions={<Button variant="outline" onClick={() => void refresh()} disabled={busy}><RefreshCw size={15} />Refresh computes</Button>} />
    {error && <div role="alert" className="rounded-md border border-destructive/40 bg-destructive/10 px-4 py-3 text-sm text-destructive">{error}</div>}
    {computeError && <div role="alert" className="rounded-md border border-destructive/40 bg-destructive/10 px-4 py-3 text-sm text-destructive">{computeError}</div>}
    <div className="my-5 flex flex-wrap items-center gap-3"><Button onClick={() => openForm()}><Plus size={16} />Add compute</Button><div className="relative min-w-56 flex-1"><Search size={15} aria-hidden="true" className="pointer-events-none absolute left-2.5 top-2.5 text-muted-foreground" /><Input className="pl-8" aria-label="Search computes by name" placeholder="Search by name…" value={query} onChange={(event) => setQuery(event.target.value)} /></div></div>
    <DataTable<Compute>
      data={visible}
      getRowId={(compute) => compute.compute_id}
      loading={busy && !computes.length}
      loadingMessage="Loading computes…"
      emptyMessage={computeError ? "" : query ? "No computes match this search." : "No registered computes were returned."}
      initialSorting={[{ id: "name", desc: false }]}
      columns={[
        { id: "name", accessorFn: (compute) => compute.name.toLocaleLowerCase(), header: ({ column }) => <SortHeader column={column}>Compute</SortHeader>, meta: { className: "w-full max-w-0" }, cell: ({ row }) => { const compute = row.original; return (<div className="flex items-center gap-2"><Server size={16} className="shrink-0 text-primary" /><div className="min-w-0"><div className="truncate font-medium" title={compute.name}>{compute.name}</div><div className="truncate text-xs text-muted-foreground">{compute.compute_id}</div>{typeof compute.last_error === "string" && <div className="truncate text-xs text-destructive" title={compute.last_error}>{compute.last_error}</div>}</div></div>); } },
        { id: "location", accessorFn: (compute) => compute.compute_id === "local" ? "Local" : "Remote", header: ({ column }) => <SortHeader column={column}>Location</SortHeader> },
        { id: "endpoint", accessorFn: (compute) => compute.host ? `${compute.host}:${compute.port ?? ""}` : "—", header: ({ column }) => <SortHeader column={column}>Endpoint</SortHeader> },
        { id: "connection", accessorFn: (compute) => compute.connected ? "Connected" : "Disconnected", header: ({ column }) => <SortHeader column={column}>Status</SortHeader>, cell: ({ row }) => <Badge variant={row.original.connected ? "default" : "secondary"}>{row.original.connected ? "Connected" : "Disconnected"}</Badge> },
        { id: "actions", header: "Actions", enableSorting: false, meta: { className: "whitespace-nowrap" }, cell: ({ row }) => { const compute = row.original; return (<div className="flex flex-nowrap items-center justify-end gap-1"><Button size="icon-sm" variant="ghost" title={compute.connected ? "Disconnect compute" : "Connect compute"} aria-label={`${compute.connected ? "Disconnect" : "Connect"} ${compute.name}`} disabled={compute.compute_id === "local"} onClick={() => void toggleConnection(compute)}>{compute.connected ? <Unplug size={15} /> : <Plug size={15} />}</Button><Button size="icon-sm" variant="ghost" title="Edit compute" aria-label={`Edit ${compute.name}`} disabled={compute.compute_id === "local"} onClick={() => openForm(compute)}><Pencil size={15} /></Button><Button size="icon-sm" variant="ghost" title="Delete compute" aria-label={`Delete ${compute.name}`} disabled={compute.compute_id === "local"} onClick={() => void removeCompute(compute)}><Trash2 size={15} /></Button></div>); } },
      ]}
    />
    <Dialog open={formOpen} onOpenChange={(open) => { if (!open) { setEditing(null); setFormError(""); setFormOpen(false); } }}><DialogContent aria-label={editing ? "Edit compute" : "Add compute"}><DialogHeader><DialogTitle>{editing ? "Edit compute" : "Add compute"}</DialogTitle><DialogDescription>Configure the compute endpoint registered with the controller.</DialogDescription></DialogHeader><form onSubmit={saveCompute} className="space-y-3">{formError && <p role="alert" className="text-sm text-destructive">{formError}</p>}{([ ["Name","name"], ["Host","host"], ["Port","port"], ["Protocol","protocol"], ["User","user"], ["Password","password"], ["Compute ID","compute_id"] ] as const).map(([label,key]) => <Label key={key} className="grid gap-1 text-sm">{label}<Input required={key === "name" || key === "host" || key === "port"} type={key === "password" ? "password" : key === "port" ? "number" : "text"} min={key === "port" ? 1 : undefined} max={key === "port" ? 65535 : undefined} value={form[key]} onChange={(event) => setForm({ ...form, [key]: event.target.value })} /></Label>)}<DialogFooter><Button type="button" variant="outline" onClick={() => { setEditing(null); setFormError(""); setFormOpen(false); }}>Cancel</Button><Button type="submit">Save</Button></DialogFooter></form></DialogContent></Dialog>
  </PageLayout></PagesShell>;
}
