import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import "./App.test-utils";
import { TemplateEditor } from "./PreferencesPage";
import { TemplateSettingsDialog } from "./TemplateSettingsDialog";
import type { RuntimeTemplate } from "./api";

const dockerTemplate: RuntimeTemplate = {
  template_id: "docker-1",
  name: "Alpine Docker",
  template_type: "docker",
  image: "alpine:latest",
  image_digest: "sha256:test",
  adapters: 1,
  memory: 0,
  cpus: 0,
};

describe("Docker template image validation", () => {
  it("rejects blank and whitespace-only images when creating and saves a valid image", async () => {
    const onSave = vi.fn().mockResolvedValue(undefined);
    render(<TemplateEditor runtime="docker" open onOpenChange={vi.fn()} onSave={onSave} creating />);
    fireEvent.change(await screen.findByLabelText("Template name"), { target: { value: "Alpine lab" } });
    const create = screen.getByRole("button", { name: "Create template" });

    expect(create).toBeDisabled();
    expect(screen.getByText("Docker image is required")).toBeInTheDocument();

    fireEvent.change(screen.getByLabelText("Image name"), { target: { value: "   " } });
    expect(create).toBeDisabled();
    expect(screen.getByText("Docker image is required")).toBeInTheDocument();

    fireEvent.change(screen.getByLabelText("Image name"), { target: { value: "alpine:latest" } });
    expect(create).toBeEnabled();
    fireEvent.click(create);
    await waitFor(() => expect(onSave).toHaveBeenCalledWith(expect.objectContaining({
      name: "Alpine lab",
      image: "alpine:latest",
    })));
  });

  it("rejects blank and whitespace-only images when editing and saves a valid image", async () => {
    const onSave = vi.fn().mockResolvedValue(undefined);
    render(<TemplateEditor template={dockerTemplate as never} runtime="docker" open onOpenChange={vi.fn()} onSave={onSave} />);
    const image = await screen.findByLabelText("Image name");
    expect(image).toHaveValue("alpine:latest");
    const save = screen.getByRole("button", { name: "Save template" });

    fireEvent.change(image, { target: { value: "" } });
    expect(save).toBeDisabled();
    expect(screen.getByText("Docker image is required")).toBeInTheDocument();

    fireEvent.change(image, { target: { value: " \t " } });
    expect(save).toBeDisabled();
    expect(screen.getByText("Docker image is required")).toBeInTheDocument();

    fireEvent.change(image, { target: { value: "alpine:3.20" } });
    expect(save).toBeEnabled();
    fireEvent.click(save);
    await waitFor(() => expect(onSave).toHaveBeenCalledWith(expect.objectContaining({
      image: "alpine:3.20",
    })));
  });

  it("rejects blank and whitespace-only images in the workspace template settings dialog", async () => {
    const onSave = vi.fn().mockResolvedValue(undefined);
    render(<TemplateSettingsDialog template={dockerTemplate} open onOpenChange={vi.fn()} onSave={onSave} />);
    const image = await screen.findByLabelText("Docker image");
    const save = screen.getByRole("button", { name: "Save template" });

    fireEvent.change(image, { target: { value: "   " } });
    expect(save).toBeDisabled();
    expect(screen.getByText("Docker image is required")).toBeInTheDocument();

    fireEvent.change(image, { target: { value: "alpine:3.20" } });
    expect(save).toBeEnabled();
    fireEvent.click(save);
    await waitFor(() => expect(onSave).toHaveBeenCalledWith("docker-1", expect.objectContaining({
      image: "alpine:3.20",
    })));
  });
});
