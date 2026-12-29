import { useState } from "react";
import type { AgentToolCatalogEntry, ToolGatewayStatus } from "../../coreApi";
import { CoreApiError, coreApi } from "../../coreApi";
import { useI18n } from "../../i18n";
import { Button } from "../ui/Button";
import { Checkbox, Select } from "../ui/Field";
import { Panel } from "../ui/Surface";

type ToolGatewayTool = ToolGatewayStatus["tools"][number];

const DEFAULT_LOCAL_TOOLS = [
  "read_file",
  "list_dir",
  "grep",
  "write_file",
  "patch_file",
  "delete_file",
  "rename_file",
  "run_command",
];

function errorText(cause: unknown, t: ReturnType<typeof useI18n>["t"]): string {
  if (cause instanceof CoreApiError) {
    return t("toolGrants.requestForm.error", {
      status: cause.status,
      message: cause.message,
    });
  }
  if (cause instanceof Error && cause.message !== "") return cause.message;
  return t("toolGrants.requestForm.unknownError");
}

export function CampaignToolPackEditor({ campaignId }: { campaignId: string }) {
  const { t } = useI18n();
  const [open, setOpen] = useState(false);
  const [loading, setLoading] = useState(false);
  const [catalog, setCatalog] = useState<AgentToolCatalogEntry[] | null>(null);
  const [gatewayTools, setGatewayTools] = useState<ToolGatewayTool[]>([]);
  const [gatewayEnabled, setGatewayEnabled] = useState(false);
  const [role, setRole] = useState<"implementer" | "repairer">("implementer");
  const [selectedLocal, setSelectedLocal] =
    useState<string[]>(DEFAULT_LOCAL_TOOLS);
  const [selectedGateway, setSelectedGateway] = useState<string[]>([]);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);

  async function openEditor() {
    setOpen(true);
    setError(null);
    setNotice(null);
    if (catalog !== null) return;
    setLoading(true);
    try {
      const [catalogResult, gatewayResult] = await Promise.all([
        coreApi.listToolCatalog(),
        coreApi.getToolGatewayStatus(),
      ]);
      setCatalog(catalogResult.entries);
      setGatewayEnabled(gatewayResult.enabled);
      setGatewayTools(gatewayResult.tools);
      setSelectedLocal(
        DEFAULT_LOCAL_TOOLS.filter((id) =>
          catalogResult.entries.some(
            (entry) =>
              entry.toolId === id &&
              entry.enabled &&
              entry.toolKind !== "MCP_TOOL" &&
              entry.toolKind !== "GATEWAY_CALL",
          ),
        ),
      );
    } catch (cause) {
      setError(errorText(cause, t));
    } finally {
      setLoading(false);
    }
  }

  function toggleLocal(toolId: string, checked: boolean) {
    setSelectedLocal((current) =>
      checked
        ? [...current, toolId].filter(
            (value, index, values) => values.indexOf(value) === index,
          )
        : current.filter((value) => value !== toolId),
    );
  }

  function toggleGateway(toolId: string, checked: boolean) {
    setSelectedGateway((current) =>
      checked
        ? [...current, toolId].filter(
            (value, index, values) => values.indexOf(value) === index,
          )
        : current.filter((value) => value !== toolId),
    );
  }

  async function save() {
    setBusy(true);
    setError(null);
    setNotice(null);
    try {
      const chosenGateway = gatewayTools
        .filter((tool) => selectedGateway.includes(tool.id))
        .map((tool) => ({
          id: tool.id,
          server: tool.server,
          readOnly: tool.readOnly,
          hint: tool.hint,
        }));
      const allowedTools = [
        ...selectedLocal,
        ...(chosenGateway.length > 0 ? ["gateway_call"] : []),
      ].filter((value, index, values) => values.indexOf(value) === index);
      await coreApi.configureCampaignToolPack(campaignId, {
        role,
        allowedTools,
        gatewayTools: chosenGateway,
        skills: [],
      });
      setNotice(t("toolGrants.pack.saved"));
    } catch (cause) {
      setError(errorText(cause, t));
    } finally {
      setBusy(false);
    }
  }

  const localEntries = (catalog ?? []).filter(
    (entry) =>
      entry.enabled &&
      entry.toolKind !== "MCP_TOOL" &&
      entry.toolKind !== "GATEWAY_CALL" &&
      entry.toolId !== "exec",
  );

  return (
    <Panel data-testid="campaign-tool-pack">
      <div className="tool-grants-section-head">
        <div>
          <h2>{t("toolGrants.pack.title")}</h2>
          <p className="muted">{t("toolGrants.pack.description")}</p>
        </div>
        {!open && (
          <Button
            size="sm"
            variant="secondary"
            onClick={() => void openEditor()}
          >
            {t("toolGrants.pack.open")}
          </Button>
        )}
      </div>
      {open && (
        <form
          className="settings-form"
          onSubmit={(event) => {
            event.preventDefault();
            void save();
          }}
        >
          {loading && (
            <p className="muted" role="status">
              {t("toolGrants.pack.loading")}
            </p>
          )}
          {error && (
            <p className="ui-callout ui-callout--danger" role="alert">
              {error}
            </p>
          )}
          {notice && (
            <p className="notice" role="status">
              {notice}
            </p>
          )}
          <Select
            label={t("toolGrants.pack.role")}
            value={role}
            onChange={(event) =>
              setRole(
                event.target.value === "repairer" ? "repairer" : "implementer",
              )
            }
            disabled={busy || loading}
          >
            <option value="implementer">
              {t("toolGrants.pack.roleImplementer")}
            </option>
            <option value="repairer">
              {t("toolGrants.pack.roleRepairer")}
            </option>
          </Select>
          <fieldset className="tool-grants-fieldset">
            <legend>{t("toolGrants.pack.localTools")}</legend>
            <p className="muted">{t("toolGrants.pack.localHelp")}</p>
            <div className="settings-checks">
              {localEntries.map((entry) => (
                <Checkbox
                  key={entry.toolId}
                  label={`${entry.toolId} · ${entry.capabilityClass}`}
                  checked={selectedLocal.includes(entry.toolId)}
                  disabled={busy || loading}
                  onChange={(event) =>
                    toggleLocal(entry.toolId, event.target.checked)
                  }
                />
              ))}
            </div>
          </fieldset>
          <fieldset className="tool-grants-fieldset">
            <legend>{t("toolGrants.pack.gatewayTools")}</legend>
            <p className="muted">
              {gatewayEnabled
                ? t("toolGrants.pack.gatewayHelp")
                : t("toolGrants.pack.gatewayDisabled")}
            </p>
            <div className="settings-checks">
              {gatewayTools.map((tool) => (
                <Checkbox
                  key={tool.id}
                  label={`${tool.id} · ${tool.server} · ${
                    tool.readOnly ? "read-only" : "mutating"
                  }`}
                  checked={selectedGateway.includes(tool.id)}
                  disabled={busy || loading || !gatewayEnabled}
                  onChange={(event) =>
                    toggleGateway(tool.id, event.target.checked)
                  }
                />
              ))}
            </div>
          </fieldset>
          <div className="row">
            <Button
              type="submit"
              variant="primary"
              busy={busy}
              disabled={busy || loading}
            >
              {t("toolGrants.pack.save")}
            </Button>
            <Button
              type="button"
              variant="secondary"
              disabled={busy}
              onClick={() => setOpen(false)}
            >
              {t("toolGrants.pack.close")}
            </Button>
          </div>
        </form>
      )}
    </Panel>
  );
}
