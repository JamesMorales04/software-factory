// @generated from native/src/delivery.rs and native/src/bin/core.rs.
// Do not edit: regenerate from the Rust contract and verify with
// src/contracts/rustDtoDrift.test.ts (npm test).

import type { ProjectGitHubBinding } from "../coreApi";

export type DeliveryMode = "MANUAL" | "RISK_TIERED";

export interface DeliveryPolicy {
  schemaVersion: number;
  projectId: string;
  revision: number;
  policySha256: string;
  mode: DeliveryMode;
  r1Enabled: boolean;
  autoMergeBaseBranch: string;
  manualBaseBranches: string[];
  requiredChecks: string[];
  mergeMethod: string;
  postMergeCheckRequired: boolean;
  postMergeCheckId: string;
  postMergeTimeoutSecs: number;
  killSwitch: boolean;
  createdBy: string;
  createdAt: string;
  expiresAt: string | null;
}

export interface ProjectDeliveryPolicyView {
  policy: DeliveryPolicy | null;
  revisions: DeliveryPolicy[];
  binding: ProjectGitHubBinding | null;
  default_branch: string | null;
  merge_method: string;
  source: string;
}

export interface DeliveryPolicyWrite {
  enabled: boolean;
  r1_enabled: boolean;
  merge_method: "squash" | "merge" | "rebase";
  required_checks: string[];
  post_merge_check_id: string;
  post_merge_timeout_secs: number;
  kill_switch: boolean;
  expires_at: string | null;
  manual_base_branches?: string[];
}

export interface DeliveryPolicyUpdateResult {
  policy: DeliveryPolicy;
  created: boolean;
  binding: ProjectGitHubBinding;
  source: string;
}
