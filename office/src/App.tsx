import { Navigate, Route, Routes } from "react-router-dom";
import { AppShell } from "./components/AppShell";
import { AgentOffice } from "./views/AgentOffice";
import { CampaignDetail } from "./views/CampaignDetail";
import { Campaigns } from "./views/Campaigns";
import { Charter } from "./views/Charter";
import { DecisionInbox } from "./views/DecisionInbox";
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

export function App() {
  return (
    <AppShell>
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
