import {
  useCallback,
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
} from "react";
import { Navigate, Route, Routes, useLocation } from "react-router-dom";
import { AppShell } from "./components/AppShell";
import { Button } from "./components/ui/Button";
import type { AuthSession } from "./coreApi";
import {
  bootstrapOwner,
  CoreApiError,
  getAuthSession,
  logoutCurrentDevice,
  onUnauthorized,
  setupStatus,
} from "./coreApi";
import { useI18n } from "./i18n";
import { AgentOffice } from "./views/AgentOffice";
import { CampaignDetail } from "./views/CampaignDetail";
import { Campaigns } from "./views/Campaigns";
import { Charter } from "./views/Charter";
import { DecisionInbox } from "./views/DecisionInbox";
import { DevicePairClaim } from "./views/DevicePairClaim";
import { Director } from "./views/Director";
import { Home } from "./views/Home";
import { Issues } from "./views/Issues";
import { LicenseDecisions } from "./views/LicenseDecisions";
import { ProjectDetail } from "./views/ProjectDetail";
import { ProjectFiles } from "./views/ProjectFiles";
import { Projects } from "./views/Projects";
import { Requests } from "./views/Requests";
import { RequestWorkspace } from "./views/RequestWorkspace";
import { Runtime } from "./views/Runtime";
import { Settings } from "./views/Settings";
import { Skills } from "./views/Skills";
import { Specs } from "./views/Specs";
import { ToolGrants } from "./views/ToolGrants";

function BootstrapGate({
  onComplete,
  initial,
  available = true,
}: {
  onComplete: (session: AuthSession) => void;
  initial: boolean;
  available?: boolean;
}) {
  const { t } = useI18n();
  const [code, setCode] = useState("");
  const [deviceName, setDeviceName] = useState("");
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  return (
    <div className="gate">
      <div className="gate-brand">
        <span className="brand-mark" aria-hidden="true">
          SF
        </span>
        <span>
          <strong>Factory</strong>
          <span>Office</span>
        </span>
      </div>
      <h1>{initial ? t("app.setup.title") : t("app.recover.title")}</h1>
      <p className="muted">
        {initial
          ? t("app.setup.description")
          : available
            ? t("app.recover.description")
            : t("app.recover.unavailable")}
      </p>
      {available && (
        <form
          onSubmit={(event) => {
            event.preventDefault();
            setBusy(true);
            setError(null);
            void bootstrapOwner(code.trim(), deviceName.trim() || undefined)
              .then(onComplete)
              .catch((cause) => {
                setError(
                  cause instanceof CoreApiError
                    ? cause.message
                    : t("app.enroll.error"),
                );
              })
              .finally(() => setBusy(false));
          }}
        >
          <label className="ui-field">
            <span className="ui-field-label">{t("app.ownerCode.label")}</span>
            <input
              className="ui-input"
              type="password"
              value={code}
              onChange={(event) => setCode(event.target.value)}
              placeholder={t("app.ownerCode.placeholder")}
              autoComplete="off"
              aria-label={t("app.ownerCode.label")}
            />
          </label>
          <label className="ui-field">
            <span className="ui-field-label">{t("app.deviceName.label")}</span>
            <input
              className="ui-input"
              value={deviceName}
              onChange={(event) => setDeviceName(event.target.value)}
              placeholder={t("app.deviceName.placeholder")}
              autoComplete="off"
              maxLength={80}
            />
          </label>
          <Button
            type="submit"
            variant="primary"
            disabled={busy || code.trim() === ""}
          >
            {busy ? t("app.enrolling") : t("app.enroll")}
          </Button>
        </form>
      )}
      {error && (
        <p className="error" role="alert">
          {error}
        </p>
      )}
    </div>
  );
}

type BootstrapState =
  | { status: "loading" }
  | { status: "error"; cause: unknown }
  | { status: "ready" };

export function App() {
  const { t } = useI18n();
  const tRef = useRef(t);
  tRef.current = t;
  const [authSession, setAuthSession] = useState<AuthSession | null>(null);
  const authSessionRef = useRef<AuthSession | null>(null);
  authSessionRef.current = authSession;
  const [setupRequired, setSetupRequired] = useState<boolean | null>(null);
  const setupRequiredRef = useRef<boolean | null>(null);
  setupRequiredRef.current = setupRequired;
  const [bootstrap, setBootstrap] = useState<BootstrapState>({
    status: "loading",
  });
  const [authActionError, setAuthActionError] = useState<string | null>(null);
  const bootstrapInFlight = useRef(false);
  const lastUnauthorizedAt = useRef(0);
  const location = useLocation();

  const handlePairAuthenticated = useCallback((session: AuthSession) => {
    setSetupRequired(false);
    setAuthSession(session);
  }, []);

  const loadBootstrap = useCallback(
    async (options: { silent?: boolean; keepAuthenticated?: boolean } = {}) => {
      if (bootstrapInFlight.current) return;
      bootstrapInFlight.current = true;
      if (!options.silent) setBootstrap({ status: "loading" });
      try {
        const [status, session] = await Promise.all([
          setupStatus(),
          getAuthSession(),
        ]);
        setSetupRequired(status.required);
        setAuthSession(session);
        setBootstrap({ status: "ready" });
      } catch (cause) {
        if (cause instanceof CoreApiError && cause.status === 401) {
          setSetupRequired(false);
          setAuthSession({
            authenticated: false,
            bootstrapAvailable: false,
          });
          setBootstrap({ status: "ready" });
          return;
        }
        if (
          options.keepAuthenticated &&
          authSessionRef.current?.authenticated
        ) {
          // A transient Core/network failure must not replace an active
          // authenticated workspace with the bootstrap gate.
          return;
        }
        setBootstrap({ status: "error", cause });
      } finally {
        bootstrapInFlight.current = false;
      }
    },
    [],
  );

  useLayoutEffect(() => {
    if (location.pathname !== "/pair" || !location.search) return;
    const cleanHash = window.location.hash.split("?")[0];
    window.history.replaceState(
      null,
      "",
      `${window.location.pathname}${cleanHash}`,
    );
  }, [location.pathname, location.search]);

  useEffect(() => {
    void loadBootstrap();
  }, [loadBootstrap]);

  useEffect(
    () =>
      onUnauthorized(() => {
        if (setupRequiredRef.current === true) return;
        const now = Date.now();
        if (now - lastUnauthorizedAt.current < 1500) return;
        lastUnauthorizedAt.current = now;
        // Revalidate before gating: a confirmed expired session returns the
        // auth gate, while a transient network failure keeps the authenticated
        // workspace instead of discarding it.
        void loadBootstrap({ silent: true, keepAuthenticated: true });
      }),
    [loadBootstrap],
  );

  if (bootstrap.status === "loading") {
    return (
      <div className="gate">
        <p className="muted" role="status">
          {t("app.connecting")}
        </p>
      </div>
    );
  }
  if (bootstrap.status === "error") {
    const cause = bootstrap.cause;
    const message =
      cause instanceof CoreApiError ? cause.message : t("app.coreUnavailable");
    return (
      <div className="gate">
        <p className="muted" role="alert">
          {message}
        </p>
        <Button onClick={() => void loadBootstrap()}>
          {t("common.retry")}
        </Button>
      </div>
    );
  }
  if (setupRequired === null) {
    return (
      <div className="gate">
        <p className="muted" role="status">
          {t("app.connecting")}
        </p>
      </div>
    );
  }
  if (setupRequired) {
    return (
      <BootstrapGate
        initial
        onComplete={(session) => {
          setSetupRequired(false);
          setAuthSession(session);
        }}
      />
    );
  }
  if (location.pathname === "/pair")
    return <DevicePairClaim onAuthenticated={handlePairAuthenticated} />;
  if (authSession === null) return null;
  if (!authSession.authenticated) {
    return (
      <BootstrapGate
        initial={false}
        available={authSession.bootstrapAvailable === true}
        onComplete={setAuthSession}
      />
    );
  }

  return (
    <AppShell
      deviceName={authSession.device?.name}
      onLock={() => {
        setAuthActionError(null);
        void logoutCurrentDevice()
          .then(() => {
            setAuthSession({ authenticated: false, bootstrapAvailable: false });
          })
          .catch((cause) => {
            setAuthActionError(
              cause instanceof CoreApiError
                ? cause.message
                : tRef.current("app.lock.error"),
            );
          });
      }}
    >
      {authActionError && (
        <p className="ui-callout ui-callout--danger" role="alert">
          {authActionError}
        </p>
      )}
      <Routes>
        <Route path="/" element={<Home />} />
        <Route path="/requests" element={<Requests />} />
        <Route path="/director" element={<Director />} />
        <Route path="/requests/:requestId" element={<RequestWorkspace />} />
        <Route path="/inbox" element={<DecisionInbox />} />
        <Route path="/projects" element={<Projects />} />
        <Route path="/projects/:projectId" element={<ProjectDetail />} />
        <Route path="/projects/:projectId/files" element={<ProjectFiles />} />
        <Route path="/campaigns" element={<Campaigns />} />
        <Route path="/issues" element={<Issues />} />
        <Route path="/specs" element={<Specs />} />
        <Route path="/skills" element={<Skills />} />
        <Route path="/charter" element={<Charter />} />
        <Route path="/licenses" element={<LicenseDecisions />} />
        <Route path="/tool-grants" element={<ToolGrants />} />
        <Route path="/campaigns/:campaignId" element={<CampaignDetail />} />
        <Route path="/agents" element={<AgentOffice />} />
        <Route path="/agents/:participantId" element={<AgentOffice />} />
        <Route path="/runtime" element={<Runtime />} />
        <Route path="/settings" element={<Settings />} />
        <Route
          path="/overview"
          element={<Navigate to="/runtime?tab=overview" replace />}
        />
        <Route path="/actions" element={<Navigate to="/campaigns" replace />} />
        <Route
          path="/actions/:actionId"
          element={<Navigate to="/campaigns" replace />}
        />
        <Route path="/lead" element={<Navigate to="/requests" replace />} />
        <Route
          path="/delegations"
          element={<Navigate to="/settings?tab=profiles" replace />}
        />
        <Route
          path="/runs"
          element={<Navigate to="/runtime?tab=sessions" replace />}
        />
        <Route
          path="/workers"
          element={<Navigate to="/runtime?tab=overview" replace />}
        />
        <Route path="*" element={<Navigate to="/" replace />} />
      </Routes>
    </AppShell>
  );
}
