// @generated from native/src/funding_status.rs and native/src/execution_policy.rs.
// Do not edit: regenerate from the Rust contract and verify with
// src/contracts/rustDtoDrift.test.ts (npm test).

export type OwnerControlledExtraUsage = "DISABLED" | "UNKNOWN";

export type RequestFundingVerdict =
  | "ADMITTED_FOR_REQUEST"
  | "METERED_BILLABLE"
  | "SCOPE_REQUIRED"
  | "ADMISSION_MISSING"
  | "ADMISSION_INACTIVE"
  | "ADMISSION_EXPIRED"
  | "OWNER_ASSUMPTION_INVALID"
  | "PROVIDER_NOT_CONFIGURED"
  | "PROVIDER_DISABLED"
  | "SCOPE_MISMATCH"
  | "ROUTE_MISMATCH"
  | "SETTINGS_REVISION_MISMATCH"
  | "NON_CANONICAL_ROUTE"
  | "ROUTE_NOT_ADMITTED"
  | "EXTRA_USAGE_NOT_DISABLED"
  | "BINDING_REQUIRED";

export interface FundingQuotaStatus {
  state: string;
  reason: string;
}

export interface SubscriptionFundingStatus {
  scope: string;
  requestScoped: boolean;
  provider: string;
  adapter: string;
  route: string;
  configured: boolean;
  enabled: boolean;
  model: string;
  settingsRevision: number;
  authenticationClass: string;
  coreVerifiable: boolean;
  admissible: boolean;
  entitlement: string;
  extraUsage: string;
  balanceFallback: string;
  noChargeRoute: string;
  quota: FundingQuotaStatus;
  missingEvidence: string[];
  note: string;
}

export interface RequestFundingScope {
  intakeRequestId: string;
  leadRequestId: string;
  complete: boolean;
}

export interface RequestFundingRouteView {
  role: string;
  provider: string;
  model: string;
  settingsRevision: string;
  transport: string;
  valid: boolean;
}

export interface RequestFundingDeclarationView {
  declarationId: string;
  role: string;
  provider: string;
  model: string;
  settingsRevision: string;
}

export interface RequestFundingAdmissionView {
  admissionId: string;
  state: string;
  provider: string;
  model: string;
  settingsRevision: string;
  validUntilMs: number;
  campaignId: string | null;
  extraUsage: OwnerControlledExtraUsage;
  confirmedBy: string;
  statement: string;
  ownerExtraUsageDeclarations: RequestFundingDeclarationView[];
  routes: RequestFundingRouteView[];
  receiptSha256: string;
}

export interface RequestFundingStatus {
  schemaVersion: number;
  scope: RequestFundingScope;
  provider: string;
  model: string;
  requestScoped: boolean;
  coreVerifiable: boolean;
  requestScopedAdmissible: boolean;
  verdict: RequestFundingVerdict;
  admission: RequestFundingAdmissionView | null;
  missingEvidence: string[];
  recovery: string;
  provenance: string[];
  note: string;
}
