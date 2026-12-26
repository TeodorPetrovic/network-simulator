import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { Node } from "./api";
import type { SimulatorWorkspaceProps } from "./SimulatorWorkspace";
import { WorkspaceContextMenu } from "./WorkspaceContextMenu";
import { ContextMenu } from "@/components/ui/context-menu";

afterEach(cleanup);

function commonProps(node: Node) {
  const workspace = { topology: { links: [] }, connecting: false } as unknown as SimulatorWorkspaceProps;
  return { workspace, selectedNode: node, selectedLink: null, selectedDrawing: null, setConfigureNode: vi.fn(), setConfigNode: vi.fn(), setSymbolNode: vi.fn(), toggleNodeIsolation: vi.fn(), toggleNodeLock: vi.fn(), setLinkPropertiesOpen: vi.fn(), toggleLinkSuspend: vi.fn(), setDrawingEditTool: vi.fn(), setDrawingEditValues: vi.fn(), valuesFromDrawing: vi.fn(), setDrawingEditOpen: vi.fn(), changeDrawingOrder: vi.fn(), removeDrawing: vi.fn(), onEditNodeName: vi.fn() };
}

function showFor(status: string, nodeType = "dynamips") {
  const node: Node = { node_id: "router", name: "R1", node_type: nodeType, status };
  return render(<ContextMenu open><WorkspaceContextMenu {...commonProps(node)} /></ContextMenu>);
}

describe("Dynamips context menu lifecycle", () => {
  it("shows Start for stopped routers", () => {
    showFor("stopped");
    expect(screen.getByText("Start device")).toBeInTheDocument();
    expect(screen.queryByText("Stop device")).not.toBeInTheDocument();
  });

  it("shows Stop, Suspend, and Reload for started routers", () => {
    showFor("started");
    expect(screen.getByText("Stop device")).toBeInTheDocument();
    expect(screen.getByText("Suspend device")).toBeInTheDocument();
    expect(screen.getByText("Reload device")).toBeInTheDocument();
  });
});

describe("Flowdeck is not a context-menu action", () => {
  it("is not offered for Open vSwitch nodes", () => {
    const { unmount } = render(<ContextMenu open><WorkspaceContextMenu {...commonProps({ node_id: "sw", name: "SW1", node_type: "docker", status: "started", image: "openvswitch/ovs:latest" })} /></ContextMenu>);
    expect(screen.queryByText("Open in Flowdeck")).not.toBeInTheDocument();
    unmount();
  });
});

describe("Startup config actions", () => {
  it("offers Edit config for VPCS and routers", () => {
    showFor("stopped", "vpcs");
    expect(screen.getByText("Edit config")).toBeInTheDocument();
  });

  it("offers config actions for Docker nodes", () => {
    showFor("stopped", "docker");
    expect(screen.getByText("Edit config")).toBeInTheDocument();
  });
});

describe("Edit device name", () => {
  it("requests renaming the selected node instead of looking for a dock tab", () => {
    const node: Node = { node_id: "node-1", name: "SW1", node_type: "ethernet_switch", status: "stopped" };
    const onEditNodeName = vi.fn();
    render(<ContextMenu open><WorkspaceContextMenu {...commonProps(node)} onEditNodeName={onEditNodeName} /></ContextMenu>);
    fireEvent.click(screen.getByRole("menuitem", { name: "Edit device name" }));
    expect(onEditNodeName).toHaveBeenCalledWith(node);
  });
});
