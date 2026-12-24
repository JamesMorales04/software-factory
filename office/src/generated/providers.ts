// @generated from native/src/bin/core.rs provider extra-usage responses.
// Do not edit: regenerate from the Rust contract and verify with
// src/contracts/rustDtoDrift.test.ts (npm test).

export interface ProviderExtraUsageDeclarationView {
  declarationId: string;
  declaredAt: string;
  declaredBy: string;
  statement: string;
  revokedAt: string | null;
}

export interface ProviderExtraUsageView {
  provider: string;
  baseUrl: string;
  credentialBound: boolean;
  active: boolean;
  declaration: ProviderExtraUsageDeclarationView | null;
}
