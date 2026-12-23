//! Declarative licence catalog and project-policy evaluator shared with the
//! builder.
//!
//! `license_catalog.json` classifies known identifiers (family, state,
//! obligations, provenance, aliases). Classification is not acceptance: the
//! project's frozen [`LicensePolicySnapshot`] decides selected/closure verdicts.
//! The evaluator is deterministic and never consumes model output.

use std::collections::BTreeMap;
use std::sync::OnceLock;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

const CATALOG_JSON: &str =
    include_str!("../../../deploy/environment-builder/policy/license_catalog.json");

pub const MAX_LICENSE_POLICY_ITEMS: usize = 256;
pub const MAX_LICENSE_POLICY_ID_CHARS: usize = 100;

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct CatalogDocument {
    schema: u32,
    revision: String,
    spdx_license_list_version: String,
    source_url: String,
    sha256: String,
    entries: Vec<CatalogEntry>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct CatalogEntry {
    pub id: String,
    pub family: String,
    pub state: String,
    pub spdx: bool,
    #[serde(default)]
    pub obligations: Vec<String>,
    #[serde(default)]
    pub provenance: Vec<String>,
    pub source_url: String,
    #[serde(default)]
    pub aliases: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct LicenseCatalog {
    pub revision: String,
    pub spdx_license_list_version: String,
    pub source_url: String,
    pub sha256: String,
    pub entries: BTreeMap<String, CatalogEntry>,
    pub alias_index: BTreeMap<String, String>,
}

/// Frozen project licence policy carried by a plan, inventory and spec.
///
/// `allowed` is an allowlist of normalized SPDX identifiers; `denied` always
/// prevails over `allowed`. Every identifier in either list must be a bounded,
/// whitespace-free token accepted by the project configuration contract.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct LicensePolicySnapshot {
    pub allowed: Vec<String>,
    pub denied: Vec<String>,
    pub allow_unfree: bool,
}

fn normalize_entries(values: &[String]) -> Vec<String> {
    let mut normalized = values.to_vec();
    normalized.sort();
    normalized.dedup();
    normalized
}

fn valid_identifier(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= MAX_LICENSE_POLICY_ID_CHARS
        && !value.chars().any(char::is_whitespace)
        && !value.chars().any(char::is_control)
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'+' | b'_'))
}

fn validate_entries(name: &str, values: &[String]) -> Result<(), String> {
    if values.len() > MAX_LICENSE_POLICY_ITEMS {
        return Err(format!(
            "{name} holds more than {MAX_LICENSE_POLICY_ITEMS} licences"
        ));
    }
    let mut seen = std::collections::BTreeSet::new();
    for value in values {
        if !valid_identifier(value) {
            return Err(format!(
                "{name} contains invalid licence identifier {value:?}"
            ));
        }
        if !seen.insert(value.as_str()) {
            return Err(format!(
                "{name} contains duplicate licence identifier {value:?}"
            ));
        }
    }
    Ok(())
}

impl LicensePolicySnapshot {
    pub fn from_project(policy: &crate::lead::LicensePolicy) -> Self {
        Self {
            allowed: normalize_entries(&policy.allowed),
            denied: normalize_entries(&policy.denied),
            allow_unfree: policy.allow_unfree,
        }
    }

    pub fn validate(&self) -> Result<(), String> {
        validate_entries("licensePolicy.allowed", &self.allowed)?;
        validate_entries("licensePolicy.denied", &self.denied)
    }

    pub fn normalized(&self) -> Result<Self, String> {
        self.validate()?;
        Ok(Self {
            allowed: normalize_entries(&self.allowed),
            denied: normalize_entries(&self.denied),
            allow_unfree: self.allow_unfree,
        })
    }

    pub fn sha256(&self) -> String {
        policy_sha256(self)
    }
}

impl From<&crate::lead::LicensePolicy> for LicensePolicySnapshot {
    fn from(policy: &crate::lead::LicensePolicy) -> Self {
        Self::from_project(policy)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LicenseContext {
    Selected,
    Closure,
    Build,
    DevTest,
    RuntimeDistributed,
}

impl LicenseContext {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Selected => "selected",
            Self::Closure => "closure",
            Self::Build => "build",
            Self::DevTest => "devTest",
            Self::RuntimeDistributed => "runtimeDistributed",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LicenseDecision {
    Allowed,
    Denied,
    Unknown,
    NotEvaluated,
}

impl LicenseDecision {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Allowed => "allowed",
            Self::Denied => "denied",
            Self::Unknown => "unknown",
            Self::NotEvaluated => "notEvaluated",
        }
    }
}

fn sha256_hex(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

fn canonical(value: &serde_json::Value) -> String {
    format!(
        "{}\n",
        serde_json::to_string(value).expect("canonical JSON is serializable")
    )
}

fn is_known_family(value: &str) -> bool {
    matches!(
        value,
        "permissive"
            | "weak-copyleft"
            | "strong-copyleft"
            | "network-copyleft"
            | "source-available"
            | "public-domain"
    )
}

impl LicenseCatalog {
    pub fn from_json(raw: &str) -> Result<Self, String> {
        let document: CatalogDocument = serde_json::from_str(raw)
            .map_err(|error| format!("invalid licence catalog JSON: {error}"))?;
        if document.schema != 1 {
            return Err("unsupported licence catalog schema".into());
        }
        let value: serde_json::Value = serde_json::from_str(raw)
            .map_err(|error| format!("invalid licence catalog JSON: {error}"))?;
        let entries_value = value
            .get("entries")
            .cloned()
            .ok_or_else(|| "licence catalog entries are missing".to_owned())?;
        if sha256_hex(canonical(&entries_value).as_bytes()) != document.sha256 {
            return Err("licence catalog hash is inconsistent".into());
        }
        let mut entries = BTreeMap::new();
        let mut alias_index = BTreeMap::new();
        for entry in document.entries {
            if entry.id.is_empty() || entries.contains_key(&entry.id) {
                return Err("licence catalog ids are invalid or duplicated".into());
            }
            if !is_known_family(&entry.family) {
                return Err(format!(
                    "licence catalog family is invalid for {}",
                    entry.id
                ));
            }
            for name in std::iter::once(&entry.id).chain(entry.aliases.iter()) {
                if alias_index.insert(name.clone(), entry.id.clone()).is_some() {
                    return Err(format!("licence catalog alias {name:?} is duplicated"));
                }
            }
            entries.insert(entry.id.clone(), entry);
        }
        Ok(Self {
            revision: document.revision,
            spdx_license_list_version: document.spdx_license_list_version,
            source_url: document.source_url,
            sha256: document.sha256,
            entries,
            alias_index,
        })
    }

    pub fn contains(&self, identifier: &str) -> bool {
        self.entries.contains_key(identifier)
    }
}

pub fn default_catalog() -> &'static LicenseCatalog {
    static CATALOG: OnceLock<LicenseCatalog> = OnceLock::new();
    CATALOG.get_or_init(|| {
        LicenseCatalog::from_json(CATALOG_JSON)
            .expect("the shared licence catalog is valid and hash-bound")
    })
}

pub fn default_catalog_sha256() -> &'static str {
    &default_catalog().sha256
}

/// Deterministic digest of the normalized project licence policy.
pub fn policy_sha256(policy: &LicensePolicySnapshot) -> String {
    let normalized = LicensePolicySnapshot {
        allowed: normalize_entries(&policy.allowed),
        denied: normalize_entries(&policy.denied),
        allow_unfree: policy.allow_unfree,
    };
    let value = serde_json::to_value(&normalized).expect("licence policy is serializable");
    sha256_hex(canonical(&value).as_bytes())
}

/// Digest binding the versioned catalogue to the frozen project policy.
pub fn binding_sha256(catalog: &LicenseCatalog, policy: &LicensePolicySnapshot) -> String {
    let payload = serde_json::json!({
        "catalogSha256": catalog.sha256,
        "policySha256": policy_sha256(policy),
    });
    sha256_hex(canonical(&payload).as_bytes())
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Expr {
    Atom(String),
    And(Vec<Expr>),
    Or(Vec<Expr>),
    With(Box<Expr>, String),
}

fn tokenize(value: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut current = String::new();
    for character in value.chars() {
        match character {
            '(' | ')' => {
                if !current.is_empty() {
                    tokens.push(std::mem::take(&mut current));
                }
                tokens.push(character.to_string());
            }
            character if character.is_whitespace() => {
                if !current.is_empty() {
                    tokens.push(std::mem::take(&mut current));
                }
            }
            character => current.push(character),
        }
    }
    if !current.is_empty() {
        tokens.push(current);
    }
    tokens
}

struct ExpressionParser {
    tokens: Vec<String>,
    position: usize,
}

impl ExpressionParser {
    fn new(value: &str) -> Self {
        Self {
            tokens: tokenize(value),
            position: 0,
        }
    }

    fn peek(&self) -> Option<&str> {
        self.tokens.get(self.position).map(String::as_str)
    }

    fn take(&mut self) -> Option<String> {
        let token = self.tokens.get(self.position).cloned();
        if token.is_some() {
            self.position += 1;
        }
        token
    }

    fn parse(&mut self) -> Result<Expr, String> {
        let expression = self.parse_or()?;
        if self.position != self.tokens.len() {
            return Err("trailing licence expression tokens".into());
        }
        Ok(expression)
    }

    fn parse_or(&mut self) -> Result<Expr, String> {
        let mut branches = vec![self.parse_and()?];
        while self.peek() == Some("OR") {
            self.position += 1;
            branches.push(self.parse_and()?);
        }
        Ok(if branches.len() == 1 {
            branches.remove(0)
        } else {
            Expr::Or(branches)
        })
    }

    fn parse_and(&mut self) -> Result<Expr, String> {
        let mut factors = vec![self.parse_atom()?];
        loop {
            match self.peek() {
                Some("AND") => {
                    self.position += 1;
                    factors.push(self.parse_atom()?);
                }
                Some("OR") | Some(")") | None => break,
                // Adjacent SPDX atoms (and a WITH exception) are implicitly AND.
                Some(_) => factors.push(self.parse_atom()?),
            }
        }
        Ok(if factors.len() == 1 {
            factors.remove(0)
        } else {
            Expr::And(factors)
        })
    }

    fn parse_atom(&mut self) -> Result<Expr, String> {
        let base = match self.take().as_deref() {
            Some("(") => {
                let expression = self.parse_or()?;
                if self.take().as_deref() != Some(")") {
                    return Err("unbalanced licence expression parentheses".into());
                }
                expression
            }
            Some(")") | Some("AND") | Some("OR") | Some("WITH") | None => {
                return Err("invalid licence expression atom".into());
            }
            Some(atom) => Expr::Atom(atom.to_string()),
        };
        if self.peek() != Some("WITH") {
            return Ok(base);
        }
        self.position += 1;
        // SPDX WITH is a postfix on one licence id: base WITH exception.
        if !matches!(base, Expr::Atom(_)) {
            return Err("WITH must bind to a single licence id".into());
        }
        let exception = match self.take().as_deref() {
            Some(exception)
                if !matches!(exception, "(" | ")" | "AND" | "OR" | "WITH")
                    && !exception.starts_with('-') =>
            {
                exception.to_string()
            }
            _ => return Err("WITH requires an exception identifier".into()),
        };
        if self.peek() == Some("WITH") {
            return Err("nested WITH is invalid".into());
        }
        Ok(Expr::With(Box::new(base), exception))
    }
}

fn normalized_identifier<'a>(value: &'a str, catalog: &'a LicenseCatalog) -> &'a str {
    catalog
        .alias_index
        .get(value)
        .map(String::as_str)
        .unwrap_or(value)
}

fn policy_contains(
    policy: &LicensePolicySnapshot,
    identifier: &str,
    catalog: &LicenseCatalog,
    field: fn(&LicensePolicySnapshot) -> &[String],
) -> bool {
    field(policy)
        .iter()
        .any(|value| normalized_identifier(value, catalog) == identifier)
}

fn atom_decision(
    atom: &str,
    catalog: &LicenseCatalog,
    policy: &LicensePolicySnapshot,
) -> LicenseDecision {
    if atom == "LLVM-exception" || atom.ends_with("-exception") || atom.ends_with("-exception-2.0")
    {
        // An exception is never a standalone licence and is never silently
        // ignored; only the postfix WITH form can consume a recognised one.
        return LicenseDecision::Unknown;
    }
    let identifier = normalized_identifier(atom, catalog);
    if policy_contains(policy, identifier, catalog, |policy| &policy.denied) {
        return LicenseDecision::Denied;
    }
    let Some(entry) = catalog.entries.get(identifier) else {
        return LicenseDecision::Unknown;
    };
    if entry.state != "active" {
        return LicenseDecision::Unknown;
    }
    if policy_contains(policy, identifier, catalog, |policy| &policy.allowed) {
        LicenseDecision::Allowed
    } else {
        LicenseDecision::Unknown
    }
}

fn evaluate_expression(
    expression: &Expr,
    catalog: &LicenseCatalog,
    policy: &LicensePolicySnapshot,
) -> LicenseDecision {
    match expression {
        Expr::Atom(atom) => atom_decision(atom, catalog, policy),
        Expr::And(factors) => {
            let mut unknown = false;
            let mut not_evaluated = false;
            for factor in factors {
                match evaluate_expression(factor, catalog, policy) {
                    LicenseDecision::Denied => return LicenseDecision::Denied,
                    LicenseDecision::Unknown => unknown = true,
                    LicenseDecision::NotEvaluated => not_evaluated = true,
                    LicenseDecision::Allowed => {}
                }
            }
            if unknown {
                LicenseDecision::Unknown
            } else if not_evaluated {
                LicenseDecision::NotEvaluated
            } else {
                LicenseDecision::Allowed
            }
        }
        Expr::Or(branches) => {
            let mut denied = false;
            let mut unknown = false;
            let mut not_evaluated = false;
            for branch in branches {
                match evaluate_expression(branch, catalog, policy) {
                    LicenseDecision::Allowed => return LicenseDecision::Allowed,
                    LicenseDecision::Denied => denied = true,
                    LicenseDecision::Unknown => unknown = true,
                    LicenseDecision::NotEvaluated => not_evaluated = true,
                }
            }
            // Unknown (including an exception-only branch) is never an allow;
            // a denied branch is reported only when no branch is unknown.
            if unknown {
                LicenseDecision::Unknown
            } else if denied {
                LicenseDecision::Denied
            } else if not_evaluated {
                LicenseDecision::NotEvaluated
            } else {
                LicenseDecision::Unknown
            }
        }
        Expr::With(base, exception) => {
            if !matches!(exception.as_str(), "LLVM-exception") {
                return LicenseDecision::Unknown;
            }
            match base.as_ref() {
                Expr::Atom(atom) if !atom.ends_with("-exception") => {
                    atom_decision(atom, catalog, policy)
                }
                _ => LicenseDecision::Unknown,
            }
        }
    }
}

/// Deterministic verdict for one context under the frozen project policy.
/// `denied` always prevails over `allowed`; an unknown or disallowed licence
/// blocks. No model input is accepted.
pub fn evaluate(
    value: &str,
    context: LicenseContext,
    catalog: &LicenseCatalog,
    policy: &LicensePolicySnapshot,
) -> LicenseDecision {
    let value = value.trim();
    if value.is_empty() || matches!(value, "NONE" | "NOASSERTION" | "UNLICENSED" | "UNKNOWN") {
        return LicenseDecision::Unknown;
    }
    if context == LicenseContext::RuntimeDistributed {
        // Runtime-distribution review is a separate explicit context; it is
        // never silently treated as evaluated by the build/selected policy.
        return LicenseDecision::NotEvaluated;
    }
    if let Some(identifier) = catalog.alias_index.get(value) {
        return atom_decision(identifier, catalog, policy);
    }
    let expression = match ExpressionParser::new(value).parse() {
        Ok(expression) => expression,
        Err(_) => return LicenseDecision::Unknown,
    };
    evaluate_expression(&expression, catalog, policy)
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALLOWED_IDS: &[&str] = &[
        "0BSD",
        "Apache-2.0",
        "BSD-2-Clause",
        "BSD-3-Clause",
        "BSL-1.0",
        "CC0-1.0",
        "ISC",
        "LGPL-2.1-only",
        "LGPL-2.1-or-later",
        "LGPL-3.0-only",
        "LGPL-3.0-or-later",
        "MIT",
        "MIT-0",
        "MPL-2.0",
        "Unlicense",
        "Zlib",
    ];
    const CLOSURE_ONLY_IDS: &[&str] = &[
        "BSD-4-Clause",
        "BSD-4-Clause-UC",
        "GPL-2.0-only",
        "GPL-2.0-or-later",
        "GPL-3.0-only",
        "GPL-3.0-or-later",
        "LGPL-2.0-only",
        "LGPL-2.0-or-later",
        "NCSA",
        "OpenSSL",
        "PostgreSQL",
        "Python-2.0",
        "curl",
        "publicDomain",
    ];
    const DENIED_IDS: &[&str] = &[
        "AGPL-3.0-only",
        "AGPL-3.0-or-later",
        "BUSL-1.1",
        "Commons-Clause",
        "SSPL-1.0",
    ];
    const UTIL_LINUX: &str = "GPL-2.0-only AND GPL-2.0-or-later AND GPL-3.0-or-later \
        AND LGPL-2.1-or-later AND BSD-3-Clause AND BSD-4-Clause-UC AND publicDomain";

    fn policy(allowed: &[&str], denied: &[&str], allow_unfree: bool) -> LicensePolicySnapshot {
        LicensePolicySnapshot {
            allowed: allowed.iter().map(|value| (*value).to_owned()).collect(),
            denied: denied.iter().map(|value| (*value).to_owned()).collect(),
            allow_unfree,
        }
    }

    fn closure_policy() -> LicensePolicySnapshot {
        let mut allowed = ALLOWED_IDS.to_vec();
        allowed.extend_from_slice(CLOSURE_ONLY_IDS);
        policy(&allowed, DENIED_IDS, false)
    }

    #[test]
    fn shared_catalog_is_hash_bound_and_policy_hash_is_deterministic() {
        let catalog = default_catalog();
        assert_eq!(catalog.entries.len(), 36);
        assert_eq!(
            catalog.sha256,
            "edef68e16ad7c465eb8a263d5a74e23c361b8aa7a7eb9186197699265c1e9a49"
        );
        assert_eq!(
            catalog.alias_index.get("Public Domain"),
            Some(&"publicDomain".to_owned())
        );
        let first = policy(&["MIT", "Apache-2.0"], &[], false);
        let reordered = policy(&["Apache-2.0", "MIT"], &[], false);
        assert_eq!(first.sha256(), reordered.sha256());
        assert_ne!(
            first.sha256(),
            policy(&["MIT", "Apache-2.0"], &[], true).sha256()
        );
        assert_eq!(
            binding_sha256(catalog, &first),
            binding_sha256(catalog, &reordered)
        );
    }

    #[test]
    fn project_policy_allows_configured_ids_and_blocks_others() {
        let catalog = default_catalog();
        let policy = policy(&["MIT", "Apache-2.0", "BSD-3-Clause"], &[], false);
        for identifier in ["MIT", "Apache-2.0", "BSD-3-Clause"] {
            for context in [LicenseContext::Selected, LicenseContext::Closure] {
                assert_eq!(
                    evaluate(identifier, context, catalog, &policy),
                    LicenseDecision::Allowed
                );
            }
        }
        for identifier in ["GPL-3.0-or-later", "AGPL-3.0-only", "LGPL-2.1-only"] {
            assert_eq!(
                evaluate(identifier, LicenseContext::Selected, catalog, &policy),
                LicenseDecision::Unknown
            );
            assert_eq!(
                evaluate(identifier, LicenseContext::Closure, catalog, &policy),
                LicenseDecision::Unknown
            );
        }
        for identifier in ["Not-A-License", "LicenseRef-Custom", "NOASSERTION", ""] {
            assert_eq!(
                evaluate(identifier, LicenseContext::Closure, catalog, &policy),
                LicenseDecision::Unknown
            );
        }
        assert_eq!(
            evaluate(
                "MIT OR GPL-3.0-or-later",
                LicenseContext::Closure,
                catalog,
                &policy
            ),
            LicenseDecision::Allowed
        );
        assert_eq!(
            evaluate(
                "MIT AND GPL-3.0-or-later",
                LicenseContext::Closure,
                catalog,
                &policy
            ),
            LicenseDecision::Unknown
        );
    }

    #[test]
    fn denied_prevails_over_allowed_and_unknown() {
        let catalog = default_catalog();
        let denied_policy = policy(&["MIT", "BUSL-1.1"], &["BUSL-1.1", "MIT"], false);
        assert_eq!(
            evaluate("MIT", LicenseContext::Selected, catalog, &denied_policy),
            LicenseDecision::Denied
        );
        assert_eq!(
            evaluate("BUSL-1.1", LicenseContext::Closure, catalog, &denied_policy),
            LicenseDecision::Denied
        );
        assert_eq!(
            evaluate(
                "MIT AND BUSL-1.1",
                LicenseContext::Closure,
                catalog,
                &denied_policy
            ),
            LicenseDecision::Denied
        );
        let gpl_policy = policy(&["MIT"], &[], false);
        assert_eq!(
            evaluate(
                "GPL-3.0-or-later",
                LicenseContext::Selected,
                catalog,
                &gpl_policy
            ),
            LicenseDecision::Unknown
        );
    }

    #[test]
    fn runtime_distribution_remains_not_evaluated() {
        let catalog = default_catalog();
        let policy = policy(&["MIT"], &[], false);
        for identifier in catalog.entries.keys() {
            assert_eq!(
                evaluate(
                    identifier,
                    LicenseContext::RuntimeDistributed,
                    catalog,
                    &policy
                ),
                LicenseDecision::NotEvaluated
            );
        }
    }

    #[test]
    fn closure_policy_accepts_the_real_33_entry_inventory() {
        #[derive(Deserialize)]
        struct Fixture {
            count: usize,
            entries: Vec<FixtureEntry>,
        }
        #[derive(Deserialize)]
        struct FixtureEntry {
            license: String,
        }
        let fixture: Fixture = serde_json::from_str(include_str!(
            "../../../deploy/environment-builder/tests/fixtures/closure-license-inventory-33.json"
        ))
        .unwrap();
        assert_eq!(fixture.count, 33);
        let catalog = default_catalog();
        let policy = closure_policy();
        for entry in &fixture.entries {
            assert_eq!(
                evaluate(&entry.license, LicenseContext::Closure, catalog, &policy),
                LicenseDecision::Allowed,
                "{}",
                entry.license
            );
        }
        assert_eq!(
            evaluate(UTIL_LINUX, LicenseContext::Closure, catalog, &policy),
            LicenseDecision::Allowed
        );
    }

    #[test]
    fn expressions_and_with_postfix_fail_closed() {
        let catalog = default_catalog();
        let policy = closure_policy();
        for (expression, expected) in [
            ("MIT OR BUSL-1.1", LicenseDecision::Allowed),
            ("AGPL-3.0-only OR MIT", LicenseDecision::Allowed),
            ("AGPL-3.0-only AND MIT", LicenseDecision::Denied),
            ("AGPL-3.0-only OR BUSL-1.1", LicenseDecision::Denied),
            (
                "(MIT OR Apache-2.0) AND BSD-3-Clause",
                LicenseDecision::Allowed,
            ),
            ("MIT AND (Apache-2.0 OR BUSL-1.1)", LicenseDecision::Allowed),
            ("MIT OR LicenseRef-Unknown", LicenseDecision::Allowed),
            ("MIT AND LicenseRef-Unknown", LicenseDecision::Unknown),
            ("MIT WITH LLVM-exception", LicenseDecision::Allowed),
            ("MIT WITH Classpath-exception-2.0", LicenseDecision::Unknown),
            ("LLVM-exception", LicenseDecision::Unknown),
            ("MIT WITH", LicenseDecision::Unknown),
            ("BUSL-1.1 WITH LLVM-exception", LicenseDecision::Denied),
            ("MIT AND AGPL-3.0-only", LicenseDecision::Denied),
            ("AGPL-3.0-only AND MIT", LicenseDecision::Denied),
            (
                "Unknown-Proprietary AND AGPL-3.0-only",
                LicenseDecision::Denied,
            ),
        ] {
            assert_eq!(
                evaluate(expression, LicenseContext::Closure, catalog, &policy),
                expected,
                "{expression}"
            );
        }
    }

    #[test]
    fn policy_validation_rejects_malformed_and_duplicate_identifiers() {
        let invalid = [
            policy(&["MIT OR Apache-2.0"], &[], false),
            policy(&[""], &[], false),
            policy(&["MIT"], &["MIT", "MIT"], false),
            policy(&["MIT"], &["bad id"], false),
        ];
        for value in invalid {
            assert!(value.validate().is_err(), "{value:?}");
        }
        let valid = policy(&["MIT"], &[], true);
        assert!(valid.validate().is_ok());
        let duplicate = LicensePolicySnapshot {
            allowed: vec!["Zlib".into(), "MIT".into(), "Zlib".into()],
            denied: vec![],
            allow_unfree: true,
        };
        assert!(duplicate.normalized().is_err());
        let normalized = LicensePolicySnapshot {
            allowed: vec!["Zlib".into(), "MIT".into()],
            denied: vec![],
            allow_unfree: true,
        }
        .normalized()
        .unwrap();
        assert_eq!(
            normalized.allowed,
            vec!["MIT".to_owned(), "Zlib".to_owned()]
        );
        assert!(normalized.allow_unfree);
    }

    #[test]
    fn malformed_catalog_schema_fails_closed() {
        for malformed in ["true", "false", "1.0", "\"1\"", "null", "-1", "0"] {
            let raw =
                CATALOG_JSON.replacen("\"schema\": 1", &format!("\"schema\": {malformed}"), 1);
            assert!(LicenseCatalog::from_json(&raw).is_err(), "{malformed}");
        }
        LicenseCatalog::from_json(CATALOG_JSON).unwrap();
    }
}
