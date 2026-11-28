import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import type { ReactNode } from "react";
import { afterEach, describe, expect, it as registerTest, vi } from "vitest";
import { api } from "./api";
import { SnapshotsPage } from "./SnapshotsPage";

const it = (name: string, fn: any, timeout = 15_000) => registerTest(name, fn, timeout);

vi.mock("@tanstack/react-router", () => ({ useNavigate: () => vi.fn() }));
vi.mock("./PagesShell", () => ({
  PageLayout: ({ children }: { children: ReactNode }) => <div>{children}</div>,
  PagesShell: ({ children }: { children: ReactNode }) => <main>{children}</main>,
  PageTitle: ({ title, actions }: { title: string; actions?: ReactNode }) => <><h1>{title}</h1>{actions}</>,
}));

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

describe("SnapshotsPage", () => {
  it("renders the backend epoch-seconds timestamp as the snapshot date", async () => {
    const createdAt = 1_797_000_000;
    vi.spyOn(api, "snapshots").mockResolvedValue([{
      snapshot_id: "snapshot-1",
      name: "Before changes",
      created_at: createdAt,
    }]);
    vi.spyOn(api, "topology").mockResolvedValue({
      project: { project_id: "p1", name: "Core lab" },
      nodes: [],
      links: [],
      drawings: [],
      event_cursor: 0,
    });

    render(<SnapshotsPage projectId="p1" />);

    expect(await screen.findByRole("button", { name: "Restore" })).toBeInTheDocument();
    expect(screen.getByText(new Date(createdAt * 1000).toLocaleString())).toBeInTheDocument();
    expect(screen.queryByText(new Date(createdAt).toLocaleString())).not.toBeInTheDocument();
  });

  it("creates a snapshot with a description and shows it in the list", async () => {
    const topology = { project: { project_id: "p1", name: "Core lab" }, nodes: [], links: [], drawings: [], event_cursor: 0 };
    vi.spyOn(api, "snapshots").mockResolvedValueOnce([]).mockResolvedValue([{
      snapshot_id: "snapshot-2",
      name: "Before changes",
      description: "Pre-upgrade state",
      created_at: 1_797_000_000,
    }]);
    vi.spyOn(api, "topology").mockResolvedValue(topology);
    const createSnapshot = vi.spyOn(api, "createSnapshot").mockResolvedValue({ snapshot_id: "snapshot-2", name: "Before changes", description: "Pre-upgrade state" });

    render(<SnapshotsPage projectId="p1" />);
    fireEvent.click(await screen.findByRole("button", { name: "Create snapshot" }));
    fireEvent.change(screen.getByLabelText("Name", { selector: "input" }), { target: { value: "Before changes" } });
    fireEvent.change(screen.getByLabelText("Description", { selector: "textarea" }), { target: { value: "Pre-upgrade state" } });
    fireEvent.click(screen.getByRole("button", { name: "Create snapshot" }));

    await waitFor(() => expect(createSnapshot).toHaveBeenCalledWith("p1", "Before changes", "Pre-upgrade state"));
    expect(await screen.findByText("Pre-upgrade state")).toBeInTheDocument();
  });

  it("edits a snapshot description from the list", async () => {
    vi.spyOn(api, "snapshots").mockResolvedValueOnce([{
      snapshot_id: "snapshot-1",
      name: "Before changes",
      description: "Old note",
      created_at: 1_797_000_000,
    }]).mockResolvedValue([]);
    vi.spyOn(api, "topology").mockResolvedValue({ project: { project_id: "p1", name: "Core lab" }, nodes: [], links: [], drawings: [], event_cursor: 0 });
    const updateDescription = vi.spyOn(api, "updateSnapshotDescription").mockResolvedValue({
      snapshot_id: "snapshot-1",
      name: "Before changes",
      description: "New note",
      created_at: 1_797_000_000,
    });

    render(<SnapshotsPage projectId="p1" />);
    expect(await screen.findByText("Old note")).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Edit description of snapshot Before changes" }));
    const field = screen.getByLabelText("Description", { selector: "textarea" });
    expect(field).toHaveValue("Old note");
    fireEvent.change(field, { target: { value: "New note" } });
    fireEvent.click(screen.getByRole("button", { name: "Save description" }));

    await waitFor(() => expect(updateDescription).toHaveBeenCalledWith("p1", "snapshot-1", "New note"));
    expect(await screen.findByText("New note")).toBeInTheDocument();
    expect(screen.queryByText("Old note")).not.toBeInTheDocument();
  });
});
