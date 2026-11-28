import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { useEffect } from "react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { CaptureWindow } from "./CaptureWindow";

const viewerLifecycle = vi.hoisted(() => ({ mounted: vi.fn(), unmounted: vi.fn() }));

vi.mock("./CaptureViewer", () => ({
  CaptureViewer: () => {
    useEffect(() => {
      viewerLifecycle.mounted();
      return () => viewerLifecycle.unmounted();
    }, []);
    return <div>Mock capture viewer</div>;
  },
}));

afterEach(() => {
  cleanup();
  viewerLifecycle.mounted.mockClear();
  viewerLifecycle.unmounted.mockClear();
});

describe("CaptureWindow", () => {
  it("keeps the capture viewer mounted while it is minimized and restored", () => {
    render(<CaptureWindow url="/stream" title="Capture" onClose={() => undefined} />);
    expect(viewerLifecycle.mounted).toHaveBeenCalledTimes(1);

    fireEvent.click(screen.getByRole("button", { name: "Minimize capture viewer" }));
    const viewer = screen.getByText("Mock capture viewer");
    expect(viewer.parentElement).toHaveClass("hidden");
    expect(viewerLifecycle.unmounted).not.toHaveBeenCalled();

    fireEvent.click(screen.getByRole("button", { name: "Restore capture viewer" }));
    expect(screen.getByText("Mock capture viewer").parentElement).not.toHaveClass("hidden");
    expect(viewerLifecycle.mounted).toHaveBeenCalledTimes(1);
    expect(viewerLifecycle.unmounted).not.toHaveBeenCalled();
  });
});
