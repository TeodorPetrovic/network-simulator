import { useMemo, useState } from "react";
import type { FormEvent } from "react";
import { useNavigate } from "@tanstack/react-router";
import { ArrowLeft, ArrowRight, Check, Download, FileUp, Search } from "lucide-react";
import type { Gns3Appliance, Gns3ApplianceSearchResult } from "./api";
import { api } from "./api";
import { PagesShell, PageTitle } from "./PagesShell";
import { TemplateEditor } from "./PreferencesPage";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Card } from "@/components/ui/card";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from "@/components/ui/select";
import { Tabs, TabsContent, TabsList, TabsTrigger } from "@/components/ui/tabs";

type WizardMode = "choose" | "manual" | "install";
type RuntimeKey = "docker" | "qemu" | "vpcs" | "dynamips" | "cloud" | "nat" | "ethernet_hub" | "ethernet_switch";
const runtimes: Array<{ key: RuntimeKey; label: string }> = [
  { key: "docker", label: "Docker" }, { key: "qemu", label: "QEMU" }, { key: "vpcs", label: "VPCS" }, { key: "dynamips", label: "Dynamips (IOS router)" },
  { key: "cloud", label: "Cloud" }, { key: "nat", label: "NAT" }, { key: "ethernet_hub", label: "Ethernet hub" }, { key: "ethernet_switch", label: "Ethernet switch" },
];
const errorMessage = (reason: unknown) => reason instanceof Error ? reason.message : "Request failed";

export function TemplateWizardPage() {
  const navigate = useNavigate();
  const [mode, setMode] = useState<WizardMode>("choose");
  const [runtime, setRuntime] = useState<RuntimeKey>("docker");
  const [search, setSearch] = useState("");
  const [category, setCategory] = useState("all");
  const [results, setResults] = useState<Gns3ApplianceSearchResult[]>([]);
  const [selected, setSelected] = useState<Gns3Appliance | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const [notice, setNotice] = useState("");
  const [file, setFile] = useState<File | null>(null);
  const [creating, setCreating] = useState(false);
  const [pullTarget, setPullTarget] = useState<{ image: string; name: string; available: boolean } | null>(null);

  const categories = useMemo(() => ["all", ...new Set(results.map((item) => item.category).filter((value): value is string => Boolean(value)))], [results]);
  const visible = results.filter((item) => category === "all" || item.category === category);

  async function searchRegistry(event?: FormEvent<HTMLFormElement>) {
    event?.preventDefault(); setBusy(true); setError(""); setSelected(null);
    try { setResults(await api.searchGns3Appliances(search.trim())); }
    catch (reason) { setError(`Appliance registry is unavailable: ${errorMessage(reason)}`); setResults([]); }
    finally { setBusy(false); }
  }
  async function inspect(item: Gns3ApplianceSearchResult) {
    setBusy(true); setError("");
    try { setSelected(await api.gns3Appliance(item.file_name)); }
    catch (reason) { setError(`Appliance details are unavailable: ${errorMessage(reason)}`); }
    finally { setBusy(false); }
  }
  async function importSelected() {
    if (!selected) return;
    setBusy(true); setError(""); setNotice("");
    try { await api.importGns3Appliance(selected.file_name); setNotice(`Imported “${selected.name}” definition.`); offerDockerPull(selected); }
    catch (reason) { setError(`Appliance import is unavailable: ${errorMessage(reason)}`); }
    finally { setBusy(false); }
  }
  function offerDockerPull(appliance: Gns3Appliance) {
    const version = appliance.versions?.find((item) => item.template_type === "docker" && item.docker_image);
    setPullTarget(version?.docker_image ? { image: version.docker_image, name: appliance.name, available: Boolean(version.docker_image_available) } : null);
  }
  async function pullImage() {
    if (!pullTarget) return;
    setBusy(true); setError("");
    try { await api.pullDockerImage(pullTarget.image); setNotice(`Pulled ${pullTarget.image}. “${pullTarget.name}” is now available under Add device.`); setPullTarget({ ...pullTarget, available: true }); }
    catch (reason) { setError(`Could not pull ${pullTarget.image}: ${errorMessage(reason)}`); }
    finally { setBusy(false); }
  }
  async function importFile() {
    if (!file) return;
    setBusy(true); setError(""); setNotice("");
    try { const appliance = await api.importGns3ApplianceFile(file); setNotice(`Imported “${appliance.name}” definition.`); offerDockerPull(appliance); }
    catch (reason) { setError(`Appliance file import is unavailable: ${errorMessage(reason)}`); }
    finally { setBusy(false); }
  }
  async function createManual(patch: Record<string, unknown>) {
    const created = await api.createTemplate({ ...patch, template_type: runtime, name: String(patch.name ?? "New template") });
    setCreating(false); setNotice(`Created “${created.name}”.`);
  }
  function beginInstall() { setMode("install"); if (!results.length) void searchRegistry(); }

  return <PagesShell active="Preferences"><div className="mx-auto w-full max-w-7xl min-w-0 px-4 py-6 sm:px-6 lg:px-8 mx-auto w-full max-w-7xl px-4 py-6 sm:px-6 lg:px-8">
    <PageTitle eyebrow="TEMPLATE SETUP" title="New template wizard" description="Add a runtime template manually or import an appliance definition from the GNS3 registry or a local file." actions={<Button variant="outline" onClick={() => void navigate({ to: "/preferences" as never })}><ArrowLeft size={15} />Preferences</Button>} />
    {error && <div role="alert" className="rounded-md border border-destructive/40 bg-destructive/10 p-3 text-sm text-destructive">{error}</div>}{pullTarget && <div className="flex min-w-0 flex-wrap items-center gap-2 rounded-md border bg-muted/40 p-3 text-sm" role="group" aria-label="Docker image for the imported appliance"><span><b>{pullTarget.name}</b> runs <code>{pullTarget.image}</code>. {pullTarget.available ? "The image is already installed, so the template is ready under Add device." : "Docker only needs to pull this image to make the template available."}</span>{!pullTarget.available && <Button size="sm" disabled={busy} onClick={() => void pullImage()}>{busy ? "Pulling…" : "Pull image and add template"}</Button>}</div>}{notice && <div role="status" className="flex min-w-0 flex-wrap items-center gap-2 rounded-md border bg-muted/40 p-3 text-sm">{notice}<Button variant="ghost" size="sm" onClick={() => void navigate({ to: "/appliances" as never })}>Open appliance library</Button></div>}

    {mode === "choose" && <div className="grid gap-4 md:grid-cols-2"><Card className="grid gap-4 p-5" role="button" tabIndex={0} onClick={() => setMode("manual")} onKeyDown={(event) => event.key === "Enter" && setMode("manual")}><div className="grid size-10 place-items-center rounded-md bg-muted text-primary"><Check size={19} /></div><h2 className="text-base font-semibold">Manual template</h2><p className="text-sm text-muted-foreground">Choose a runtime and configure the fields this controller currently supports.</p><Button className="w-fit" onClick={(event) => { event.stopPropagation(); setMode("manual"); }}>Continue <ArrowRight size={15} /></Button></Card><Card className="grid gap-4 p-5" role="button" tabIndex={0} onClick={beginInstall} onKeyDown={(event) => event.key === "Enter" && beginInstall()}><div className="grid size-10 place-items-center rounded-md bg-muted text-primary"><Download size={19} /></div><h2 className="text-base font-semibold">Install appliance</h2><p className="text-sm text-muted-foreground">Import an appliance definition from the GNS3 registry or upload a .gns3a file.</p><Button className="w-fit" variant="outline" onClick={(event) => { event.stopPropagation(); beginInstall(); }}>Browse appliances <ArrowRight size={15} /></Button></Card></div>}

    {mode === "manual" && <Card className="grid gap-5 p-5"><div className="flex items-start justify-between gap-4"><div><h2 className="text-base font-semibold">Manual template</h2><p className="text-sm text-muted-foreground">Select a runtime to open its grouped settings form.</p></div><Button variant="ghost" onClick={() => setMode("choose")}><ArrowLeft size={15} />Back</Button></div><div className="grid max-w-lg gap-1.5"><Label htmlFor="manual-runtime">Runtime</Label><Select value={runtime} onValueChange={(value) => setRuntime(value as RuntimeKey)}><SelectTrigger id="manual-runtime"><SelectValue /></SelectTrigger><SelectContent>{runtimes.map((item) => <SelectItem key={item.key} value={item.key}>{item.label}</SelectItem>)}</SelectContent></Select><span className="text-xs text-muted-foreground">Fields tagged Pending backend are shown for parity and will not be sent.</span></div><div className="flex gap-2"><Button onClick={() => setCreating(true)}><ArrowRight size={15} />Configure template</Button><Button variant="outline" onClick={() => void navigate({ to: "/preferences" as never })}>Use existing templates</Button></div></Card>}

    {mode === "install" && <Card className="min-w-0 p-4 sm:p-6"><div className="mb-4 flex min-w-0 flex-wrap items-start justify-between gap-3"><div><h2 className="text-base font-semibold">Install appliance</h2><p className="mt-0.5 text-sm text-muted-foreground">Registry definitions can be imported. Image downloads and verification remain explicit in the appliance library.</p></div><Button variant="ghost" onClick={() => setMode("choose")}><ArrowLeft size={15} />Back</Button></div><Tabs defaultValue="registry"><TabsList><TabsTrigger value="registry">GNS3 registry</TabsTrigger><TabsTrigger value="file">Appliance file</TabsTrigger></TabsList><TabsContent value="registry" className="grid gap-4 pt-4"><form className="grid min-w-0 gap-3 sm:grid-cols-[minmax(0,1fr)_14rem_auto]" onSubmit={(event) => void searchRegistry(event)}><div className="grid min-w-0 flex-1 gap-1.5"><Label htmlFor="registry-query">Filter appliances</Label><Input id="registry-query" placeholder="Search by name" value={search} onChange={(event) => setSearch(event.target.value)} /></div><div className="grid w-56 gap-1.5"><Label htmlFor="registry-category">Category</Label><Select value={category} onValueChange={setCategory}><SelectTrigger id="registry-category"><SelectValue /></SelectTrigger><SelectContent>{categories.map((item) => <SelectItem key={item} value={item}>{item === "all" ? "All categories" : item}</SelectItem>)}</SelectContent></Select></div><Button type="submit" disabled={busy}><Search size={15} />Search</Button></form><div className="max-h-96 min-w-0 overflow-y-auto rounded-md border">{busy && !results.length ? <p className="p-4 text-sm text-muted-foreground">Searching the GNS3 registry…</p> : visible.length ? visible.map((item) => <Button key={item.file_name} variant="ghost" className={`h-auto w-full min-w-0 justify-between gap-3 rounded-none border-b p-3 text-left last:border-b-0 hover:bg-muted/50 ${selected?.file_name === item.file_name ? "border-border bg-accent" : "border-transparent"}`} onClick={() => void inspect(item)}><span><strong>{item.name}</strong><small>{item.category ?? "Uncategorized"} · {item.file_name}</small></span><Badge variant={item.imported ? "secondary" : "outline"}>{item.imported ? "Imported" : "Available"}</Badge></Button>) : <p className="p-4 text-sm text-muted-foreground">No registry appliances match this filter.</p>}</div>{selected && <div className="grid min-w-0 gap-3 rounded-md border p-4"><div><h3 className="text-sm font-semibold">{selected.name}</h3><p className="mt-0.5 text-sm text-muted-foreground">{selected.description || "No description supplied."}</p></div><dl><dt>Runtime</dt><dd>{selected.template_type ?? "Unknown runtime"}</dd><dt>Category</dt><dd>{selected.category ?? "Uncategorized"}</dd><dt>Status</dt><dd>{selected.status ?? "No status supplied"}</dd><dt>Required files</dt><dd>{selected.required_files?.length ?? 0}</dd>{selected.default_username && <><dt>Default username</dt><dd><code>{selected.default_username}</code></dd></>}{selected.default_password && <><dt>Default password</dt><dd><code>{selected.default_password}</code></dd></>}{selected.usage && <><dt>Usage</dt><dd className="whitespace-pre-wrap">{selected.usage}</dd></>}</dl><Button onClick={() => void importSelected()} disabled={busy || selected.imported}>{busy ? "Importing…" : selected.imported ? "Already imported" : "Import definition"}</Button></div>}</TabsContent><TabsContent value="file" className="grid max-w-xl gap-3 pt-4"><div className="grid gap-1.5"><Label htmlFor="appliance-file">Appliance definition (.gns3a / .gns3appliance)</Label><Input id="appliance-file" type="file" accept=".gns3a,.gns3appliance" onChange={(event) => setFile(event.target.files?.[0] ?? null)} /></div><p className="text-xs text-muted-foreground">The controller imports the definition only. Required runtime images are not installed or synthesized.</p><Button className="w-fit" onClick={() => void importFile()} disabled={!file || busy}><FileUp size={15} />{busy ? "Importing…" : "Import appliance definition"}</Button></TabsContent></Tabs></Card>}

    <TemplateEditor runtime={runtime} open={creating} onOpenChange={setCreating} onSave={createManual} creating />
  </div></PagesShell>;
}
