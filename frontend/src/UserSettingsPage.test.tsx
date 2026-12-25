import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { api } from "./api";
import { UserSettingsPage } from "./UserSettingsPage";

const { navigateMock } = vi.hoisted(() => ({ navigateMock: vi.fn() }));

vi.mock("@tanstack/react-router", () => ({ useNavigate: () => navigateMock }));

vi.mock("./PagesShell", async () => {
  const React = await import("react");
  return {
    PageLayout: ({ children }: { children: import("react").ReactNode }) => React.createElement("div", null, children),
    PagesShell: ({ children }: { children: import("react").ReactNode }) => React.createElement("main", null, children),
    PageTitle: ({ title, description, actions }: { title: string; description?: string; actions?: import("react").ReactNode }) => React.createElement("header", null, React.createElement("h1", null, title), description && React.createElement("p", null, description), actions),
  };
});

vi.mock("./api", () => ({
  api: {
    me: vi.fn(),
    authStatus: vi.fn(),
    apiKeys: vi.fn(),
    logout: vi.fn(),
    updateMe: vi.fn(),
    createApiKey: vi.fn(),
    revokeApiKey: vi.fn(),
    restoreApiKey: vi.fn(),
    deleteApiKey: vi.fn(),
  },
}));

beforeEach(() => {
  vi.mocked(api.apiKeys).mockResolvedValue([]);
  vi.mocked(api.logout).mockResolvedValue(undefined);
});

afterEach(() => { cleanup(); });

describe("UserSettingsPage", () => {
  it("shows local administrator context without a mandatory password change when authentication is disabled", async () => {
    vi.mocked(api.authStatus).mockResolvedValue({ auth_enabled: false });
    vi.mocked(api.me).mockResolvedValue({ user_id: "admin", username: "admin", is_active: true, is_superadmin: true, must_change_password: true });
    vi.mocked(api.apiKeys).mockResolvedValue([{ api_key_id: "key-1", name: "lab key", key_prefix: "ns_abc", revoked: false }]);

    render(<UserSettingsPage />);

    expect(await screen.findByText(/Authentication is disabled on this controller/)).toBeInTheDocument();
    expect(screen.getByText(/built-in local administrator account/)).toBeInTheDocument();
    expect(screen.queryByText("Set a new password before using this account.")).not.toBeInTheDocument();
    expect(screen.getByLabelText("New password")).not.toBeRequired();
    expect(screen.getByRole("button", { name: "Save changes" })).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Sign out" })).not.toBeInTheDocument();
    expect(await screen.findByText("API keys")).toBeInTheDocument();
    expect(await screen.findByText("lab key")).toBeInTheDocument();
  });

  it("signs out and navigates to the login page when authentication is enabled", async () => {
    vi.mocked(api.authStatus).mockResolvedValue({ auth_enabled: true });
    vi.mocked(api.me).mockResolvedValue({ user_id: "admin", username: "admin", is_active: true, is_superadmin: true, must_change_password: false });

    render(<UserSettingsPage />);

    const signOut = await screen.findByRole("button", { name: "Sign out" });
    expect(screen.queryByText(/Authentication is disabled/)).not.toBeInTheDocument();
    fireEvent.click(signOut);

    await waitFor(() => expect(api.logout).toHaveBeenCalledTimes(1));
    await waitFor(() => expect(navigateMock).toHaveBeenCalledWith({ to: "/login", search: { returnTo: "/" }, replace: true }));
  });

  it("keeps the mandatory password-change state when authentication requires it", async () => {
    vi.mocked(api.authStatus).mockResolvedValue({ auth_enabled: true });
    vi.mocked(api.me).mockResolvedValue({ user_id: "admin", username: "admin", is_active: true, is_superadmin: true, must_change_password: true });

    render(<UserSettingsPage />);

    expect(await screen.findByText("Set a new password before using this account.")).toBeInTheDocument();
    expect(screen.getByLabelText("New password (required)")).toBeRequired();
    expect(screen.getByRole("button", { name: "Set new password" })).toBeInTheDocument();
    expect(screen.queryByText("API keys")).not.toBeInTheDocument();
  });
});
