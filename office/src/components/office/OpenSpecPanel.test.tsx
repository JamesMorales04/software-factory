import { render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import {
  CoreApiError,
  type OpenSpecArchiveOutcome,
  type OpenSpecReadModel,
} from "../../coreApi";
import { I18nProvider } from "../../i18n";
import { OpenSpecPanel } from "./OpenSpecPanel";

const mocks = vi.hoisted(() => ({
  getAgenticOpenSpec: vi.fn(),
  archiveAgenticOpenSpec: vi.fn(),
}));

vi.mock("../../coreApi", async (importOriginal) => {
  const actual = await importOriginal<typeof import("../../coreApi")>();
  return { ...actual, coreApi: mocks };
});

const hash = (digit: string) => digit.repeat(64);

const projection: OpenSpecReadModel = {
  requestId: "request-1",
  changeId: "add-export",
  changePath: "openspec/changes/add-export",
  revision: 7,
  validated: true,
  archived: false,
  artifactContentSha256: hash("9"),
  hashes: {
    proposalSha256: hash("1"),
    specsSha256: hash("2"),
    designSha256: hash("3"),
    tasksSha256: hash("4"),
  },
  manifest: {
    changeId: "add-export",
    revision: 7,
    artifacts: [
      { path: "proposal.md", sha256: hash("1") },
      { path: "specs/export/spec.md", sha256: hash("2") },
      { path: "design.md", sha256: hash("3") },
      { path: "tasks.md", sha256: hash("4") },
    ],
  },
  files: [
    {
      path: "proposal.md",
      sha256: hash("1"),
      content: "# Proposal\n",
    },
    {
      path: "specs/export/spec.md",
      sha256: hash("2"),
      content: "# Spec\n",
    },
    {
      path: "design.md",
      sha256: hash("3"),
      content: "# Design\n",
    },
    {
      path: "tasks.md",
      sha256: hash("4"),
      content: "- [ ] Export\n",
    },
  ],
};

const archiveOutcome: OpenSpecArchiveOutcome = {
  requestId: "request-1",
  changeId: "add-export",
  revision: 7,
  archivePath: "openspec/changes/archive/add-export",
  archived: true,
  alreadyArchived: false,
  artifactContentSha256: hash("9"),
  hashes: projection.hashes,
};

function renderPanel(requestId = "request-1") {
  return render(
    <I18nProvider initialLocale="en">
      <OpenSpecPanel requestId={requestId} />
    </I18nProvider>,
  );
}

describe("OpenSpecPanel", () => {
  beforeEach(() => {
    localStorage.clear();
    mocks.getAgenticOpenSpec.mockReset();
    mocks.archiveAgenticOpenSpec.mockReset();
  });

  it("renders identity, revision, hashes and Core-reported states truthfully", async () => {
    mocks.getAgenticOpenSpec.mockResolvedValue(projection);
    renderPanel();

    expect(await screen.findByText("add-export")).toBeTruthy();
    expect(screen.getByText("openspec/changes/add-export")).toBeTruthy();
    expect(screen.getByText("7")).toBeTruthy();
    expect(screen.getByText(hash("9"))).toBeTruthy();
    expect(screen.getAllByText(hash("1")).length).toBeGreaterThan(0);
    expect(screen.getAllByText(hash("2")).length).toBeGreaterThan(0);
    expect(screen.getAllByText(hash("3")).length).toBeGreaterThan(0);
    expect(screen.getAllByText(hash("4")).length).toBeGreaterThan(0);
    expect(screen.getAllByText("Validated").length).toBeGreaterThan(0);
    expect(screen.getAllByText("Not archived").length).toBeGreaterThan(0);
    expect(screen.getAllByText("proposal.md").length).toBeGreaterThan(0);
    expect(screen.getAllByText("specs/export/spec.md").length).toBeGreaterThan(
      0,
    );

    const confirm = screen.getByRole("checkbox", {
      name: "I confirm archiving this exact OpenSpec change revision",
    }) as HTMLInputElement;
    const archive = screen.getByRole("button", {
      name: "Archive projection",
    }) as HTMLButtonElement;
    expect(confirm.checked).toBe(false);
    expect(confirm.disabled).toBe(false);
    expect(archive.disabled).toBe(true);
  });

  it("does not fabricate validation and disables archive for an unvalidated projection", async () => {
    mocks.getAgenticOpenSpec.mockResolvedValue({
      ...projection,
      validated: false,
    });
    renderPanel();

    expect(
      (await screen.findAllByText("Not validated")).length,
    ).toBeGreaterThan(0);
    expect(screen.queryByText("Validated")).toBeNull();
    expect(screen.getAllByText("Not archived").length).toBeGreaterThan(0);
    expect(
      screen.getByText(/This projection is not validated yet/),
    ).toBeTruthy();

    const confirm = screen.getByRole("checkbox", {
      name: "I confirm archiving this exact OpenSpec change revision",
    }) as HTMLInputElement;
    const archive = screen.getByRole("button", {
      name: "Archive projection",
    }) as HTMLButtonElement;
    expect(confirm.disabled).toBe(true);
    expect(archive.disabled).toBe(true);
  });

  it("calls archive only after confirmation, then refreshes the projection", async () => {
    mocks.getAgenticOpenSpec
      .mockResolvedValueOnce(projection)
      .mockResolvedValueOnce({ ...projection, archived: true });
    mocks.archiveAgenticOpenSpec.mockResolvedValue(archiveOutcome);
    const user = userEvent.setup();
    renderPanel();

    await screen.findByText("add-export");
    const confirm = screen.getByRole("checkbox", {
      name: "I confirm archiving this exact OpenSpec change revision",
    });
    const archive = screen.getByRole("button", {
      name: "Archive projection",
    }) as HTMLButtonElement;
    expect(archive.disabled).toBe(true);
    await user.click(archive);
    expect(mocks.archiveAgenticOpenSpec).not.toHaveBeenCalled();

    await user.click(confirm);
    expect(archive.disabled).toBe(false);
    await user.click(archive);

    await waitFor(() =>
      expect(mocks.archiveAgenticOpenSpec).toHaveBeenCalledWith("request-1", {
        changeId: "add-export",
        revision: 7,
        artifactContentSha256: hash("9"),
      }),
    );
    expect(
      await screen.findByText(
        "OpenSpec projection archived at openspec/changes/archive/add-export.",
      ),
    ).toBeTruthy();
    await waitFor(() =>
      expect(mocks.getAgenticOpenSpec).toHaveBeenCalledTimes(2),
    );
    expect(screen.getAllByText("Archived").length).toBeGreaterThan(0);
    expect(
      screen.queryByRole("button", { name: "Archive projection" }),
    ).toBeNull();
    expect(
      screen.queryByRole("checkbox", {
        name: "I confirm archiving this exact OpenSpec change revision",
      }),
    ).toBeNull();
    expect(
      screen.getByText("This OpenSpec projection is archived and immutable."),
    ).toBeTruthy();
  });

  it("shows a typed archive failure notice and keeps the current projection", async () => {
    mocks.getAgenticOpenSpec.mockResolvedValue(projection);
    mocks.archiveAgenticOpenSpec.mockRejectedValue(
      new CoreApiError(
        409,
        "the archive request does not bind the latest validated projection",
        { code: "OPENSPEC_ARCHIVE_STALE" },
      ),
    );
    const user = userEvent.setup();
    renderPanel();

    await screen.findByText("add-export");
    await user.click(
      screen.getByRole("checkbox", {
        name: "I confirm archiving this exact OpenSpec change revision",
      }),
    );
    await user.click(
      screen.getByRole("button", { name: "Archive projection" }),
    );

    const alert = await screen.findByRole("alert");
    expect(alert.textContent).toContain(
      "the archive request does not bind the latest validated projection",
    );
    expect(alert.textContent).toContain("OPENSPEC_ARCHIVE_STALE");
    expect(mocks.getAgenticOpenSpec).toHaveBeenCalledTimes(1);
    expect(screen.getByText("add-export")).toBeTruthy();
    expect(
      screen.getByRole("button", { name: "Archive projection" }),
    ).toBeTruthy();
  });

  it("shows an unavailable state for a missing projection and refreshes on demand", async () => {
    mocks.getAgenticOpenSpec
      .mockRejectedValueOnce(
        new CoreApiError(
          404,
          "no OpenSpec projection exists for this request",
          { code: "OPENSPEC_NOT_FOUND" },
        ),
      )
      .mockResolvedValueOnce(projection);
    const user = userEvent.setup();
    renderPanel();

    expect(
      await screen.findByText(
        "No OpenSpec projection has been generated for this request yet.",
      ),
    ).toBeTruthy();
    expect(screen.queryByText("Validated")).toBeNull();
    expect(screen.queryByText("Not validated")).toBeNull();
    expect(
      screen.queryByRole("button", { name: "Archive projection" }),
    ).toBeNull();
    expect(screen.queryByRole("alert")).toBeNull();

    await user.click(
      screen.getByRole("button", { name: "Refresh projection" }),
    );
    expect(await screen.findByText("add-export")).toBeTruthy();
    expect(screen.getAllByText("Validated").length).toBeGreaterThan(0);
  });

  it("shows a load error for a typed projection failure", async () => {
    mocks.getAgenticOpenSpec.mockRejectedValue(
      new CoreApiError(409, "stored artifact hashes do not match", {
        code: "OPENSPEC_PROJECTION_STALE",
      }),
    );
    renderPanel();

    const alert = await screen.findByRole("alert");
    expect(alert.textContent).toContain("stored artifact hashes do not match");
    expect(alert.textContent).toContain("OPENSPEC_PROJECTION_STALE");
    expect(
      screen.getByRole("button", { name: "Refresh projection" }),
    ).toBeTruthy();
  });
});
