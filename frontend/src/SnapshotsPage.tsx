import { useEffect, useMemo, useState } from "react";
import type { FormEvent } from "react";
import { useNavigate } from "@tanstack/react-router";
import { ArrowLeft, Pencil, Plus, RotateCcw, Search, Trash2 } from "lucide-react";
import type { ProjectSnapshot } from "./api";
import { api } from "./api";
import { PagesShell, PageLayout, PageTitle } from "./PagesShell";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Textarea } from "@/components/ui/textarea";
import { Label } from "@/components/ui/label";
import { useConfirm } from "@/components/confirm-dialog";
import { Dialog, DialogContent, DialogDescription, DialogFooter, DialogHeader, DialogTitle } from "@/components/ui/dialog";
import { DataTable, SortHeader } from "@/components/ui/data-table";

const errorMessage = (reason: unknown) => reason instanceof Error ? reason.message : "Request failed";
export function SnapshotsPage({ projectId }: { projectId: string }) {
  const navigate = useNavigate();
  const [snapshots, setSnapshots] = useState<ProjectSnapshot[]>([]);
  const [projectName, setProjectName] = useState(projectId);
  const [filter, setFilter] = useState("");
  const [loading, setLoading] = useState(true);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const [createOpen, setCreateOpen] = useState(false);
  const [name, setName] = useState("");
  const [description, setDescription] = useState("");
  const [editing, setEditing] = useState<ProjectSnapshot | null>(null);
  const [editDescription, setEditDescription] = useState("");
  const [confirm, confirmDialog] = useConfirm();

  async function refresh() {
    setLoading(true); setError("");
    try { const [items, topology] = await Promise.all([api.snapshots(projectId), api.topology(projectId).catch(() => null)]); setSnapshots(items); if (topology) setProjectName(topology.project.name); }
    catch (reason) { setError(`Snapshots are unavailable: ${errorMessage(reason)}`); }
    finally { setLoading(false); }
  }
  useEffect(() => { void refresh(); }, [projectId]);
  const rows = useMemo(() => snapshots.filter((item) => item.name.toLocaleLowerCase().includes(filter.toLocaleLowerCase())), [snapshots, filter]);

  async function create(event: FormEvent<HTMLFormElement>) {
    event.preventDefault(); if (!name.trim()) return;
    setBusy(true); setError("");
    try { await api.createSnapshot(projectId, name.trim(), description.trim() || undefined); setName(""); setDescription(""); setCreateOpen(false); await refresh(); }
    catch (reason) { setError(`Snapshot creation is unavailable: ${errorMessage(reason)}`); }
    finally { setBusy(false); }
  }
  function openEdit(snapshot: ProjectSnapshot) {
    setEditing(snapshot); setEditDescription(snapshot.description ?? ""); setError("");
  }
  async function saveDescription(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (!editing) return;
    setBusy(true); setError("");
    try {
      const updated = await api.updateSnapshotDescription(projectId, editing.snapshot_id, editDescription.trim());
      setSnapshots((current) => current.map((item) => item.snapshot_id === editing.snapshot_id ? updated : item));
      setEditing(null);
    }
    catch (reason) { setError(`Snapshot description could not be saved: ${errorMessage(reason)}`); }
    finally { setBusy(false); }
  }
  async function restore(snapshot: ProjectSnapshot) {
    if (!(await confirm({ title: "Restore snapshot?", description: `Restore “${snapshot.name}”? The current project topology will be replaced.`, confirmLabel: "Restore", destructive: true }))) return;
    setBusy(true); setError("");
    try { await api.restoreSnapshot(projectId, snapshot.snapshot_id); await navigate({ to: "/projects/$projectId", params: { projectId } }); }
    catch (reason) { setError(`Snapshot restore is unavailable: ${errorMessage(reason)}`); }
    finally { setBusy(false); }
  }
  async function remove(snapshot: ProjectSnapshot) {
    if (!(await confirm({ title: "Delete snapshot?", description: `Delete snapshot “${snapshot.name}”?`, confirmLabel: "Delete", destructive: true }))) return;
    setBusy(true); setError("");
    try { await api.deleteSnapshot(projectId, snapshot.snapshot_id); setSnapshots((current) => current.filter((item) => item.snapshot_id !== snapshot.snapshot_id)); }
    catch (reason) { setError(`Snapshot deletion is unavailable: ${errorMessage(reason)}`); }
    finally { setBusy(false); }
  }

  return <PagesShell active="Projects"><PageLayout>{confirmDialog}<PageTitle eyebrow="PROJECT ARCHIVE" title="Snapshots" description={`Saved topology states for ${projectName}.`} actions={<><Button variant="outline" onClick={() => void navigate({ to: "/projects/$projectId", params: { projectId } })}><ArrowLeft size={15} />Back to project</Button><Button onClick={() => setCreateOpen(true)}><Plus size={15} />Create snapshot</Button></>} />
    {error && <div role="alert" className="rounded-md border border-destructive/40 bg-destructive/10 px-4 py-3 text-sm text-destructive">{error}</div>}
    <div className="my-5 flex flex-wrap items-center gap-3"><Label className="flex min-w-56 max-w-lg flex-1 items-center gap-2"><Search size={15} /><Input aria-label="Filter snapshots" placeholder="Filter snapshots…" value={filter} onChange={(event) => setFilter(event.target.value)} /></Label></div>
    <DataTable<ProjectSnapshot>
      data={rows}
      getRowId={(snapshot) => snapshot.snapshot_id}
      loading={loading}
      loadingMessage="Loading snapshots…"
      emptyMessage={filter ? "No snapshots match this filter." : "No snapshots have been saved for this project."}
      initialSorting={[{ id: "name", desc: false }]}
      columns={[
        { id: "name", accessorFn: (snapshot) => snapshot.name.toLocaleLowerCase(), header: ({ column }) => <SortHeader column={column}>Name</SortHeader>, cell: ({ row }) => <><div className="font-medium">{row.original.name}</div>{row.original.description && <div className="text-sm text-muted-foreground">{row.original.description}</div>}<div className="text-xs text-muted-foreground">{row.original.snapshot_id}</div></> },
        { id: "date", accessorFn: (snapshot) => typeof snapshot.created_at === "number" ? snapshot.created_at : 0, header: ({ column }) => <SortHeader column={column}>Date</SortHeader>, cell: ({ row }) => typeof row.original.created_at === "number" && Number.isFinite(row.original.created_at) ? new Date(row.original.created_at * 1000).toLocaleString() : "—" },
        { id: "actions", header: "Actions", enableSorting: false, cell: ({ row }) => { const snapshot = row.original; return (<div className="flex justify-end gap-1"><Button size="icon-sm" variant="ghost" aria-label={`Edit description of snapshot ${snapshot.name}`} disabled={busy} onClick={() => openEdit(snapshot)}><Pencil size={15} /></Button><Button size="sm" variant="outline" disabled={busy} onClick={() => void restore(snapshot)}><RotateCcw size={14} />Restore</Button><Button size="icon-sm" variant="ghost" aria-label={`Delete snapshot ${snapshot.name}`} disabled={busy} onClick={() => void remove(snapshot)}><Trash2 size={15} /></Button></div>); } },
      ]}
    />
    <Dialog open={createOpen} onOpenChange={setCreateOpen}><DialogContent><DialogHeader><DialogTitle>Create snapshot</DialogTitle><DialogDescription>Save the current topology state for later restoration.</DialogDescription></DialogHeader><form className="grid gap-3" onSubmit={(event) => void create(event)}><Label className="grid gap-1.5"><Label htmlFor="snapshot-name">Name</Label><Input id="snapshot-name" value={name} onChange={(event) => setName(event.target.value)} required /></Label><Label className="grid gap-1.5"><Label htmlFor="snapshot-description">Description</Label><Textarea id="snapshot-description" value={description} onChange={(event) => setDescription(event.target.value)} rows={3} placeholder="Optional" /></Label><DialogFooter><Button type="button" variant="ghost" onClick={() => setCreateOpen(false)}>Cancel</Button><Button type="submit" disabled={busy || !name.trim()}>{busy ? "Creating…" : "Create snapshot"}</Button></DialogFooter></form></DialogContent></Dialog>
    <Dialog open={editing !== null} onOpenChange={(open) => { if (!open) setEditing(null); }}><DialogContent><DialogHeader><DialogTitle>Edit snapshot</DialogTitle><DialogDescription>{editing ? `Change the description of “${editing.name}”.` : ""}</DialogDescription></DialogHeader><form className="grid gap-3" onSubmit={(event) => void saveDescription(event)}><Label className="grid gap-1.5"><Label htmlFor="snapshot-edit-description">Description</Label><Textarea id="snapshot-edit-description" value={editDescription} onChange={(event) => setEditDescription(event.target.value)} rows={3} placeholder="Optional" /></Label><DialogFooter><Button type="button" variant="ghost" onClick={() => setEditing(null)}>Cancel</Button><Button type="submit" disabled={busy}>{busy ? "Saving…" : "Save description"}</Button></DialogFooter></form></DialogContent></Dialog>
  </PageLayout></PagesShell>;
}
