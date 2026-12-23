//! Test-support policy probe for the `core-e2e` image only.
//!
//! It exercises the compiled licence evaluator and the real
//! `EnvironmentPlan::validate` with a valid inventory and with stale/forged
//! catalogue/policy hashes on throw-away state. It is not the production
//! `factory-core` binary and is never built into the production Core image.

#[cfg(not(feature = "test-support"))]
fn main() {
    eprintln!("factory-policy-probe is test-support only");
    std::process::exit(2);
}

#[cfg(feature = "test-support")]
fn main() {
    use factory_native::planning::environment::{EnvironmentBlockerCode, policy_probe_plan};
    use factory_native::planning::license_policy::{
        LicenseContext, LicensePolicySnapshot, binding_sha256, default_catalog, evaluate,
        policy_sha256,
    };

    let catalog = default_catalog();
    let policy = LicensePolicySnapshot::from(&factory_native::lead::LicensePolicy::default());
    let expected_catalog = "edef68e16ad7c465eb8a263d5a74e23c361b8aa7a7eb9186197699265c1e9a49";

    let mut failures = Vec::new();
    if catalog.sha256 != expected_catalog {
        failures.push(format!(
            "catalog hash {} != {expected_catalog}",
            catalog.sha256
        ));
    }
    if let Err(error) = policy.validate() {
        failures.push(format!("default project policy is invalid: {error}"));
    }

    let mut matrix = serde_json::Map::new();
    for context in [
        LicenseContext::Selected,
        LicenseContext::Closure,
        LicenseContext::Build,
        LicenseContext::DevTest,
        LicenseContext::RuntimeDistributed,
    ] {
        let mut row = serde_json::Map::new();
        for identifier in catalog.entries.keys() {
            row.insert(
                identifier.clone(),
                serde_json::json!(evaluate(identifier, context, catalog, &policy).as_str()),
            );
        }
        matrix.insert(context.as_str().to_owned(), serde_json::Value::Object(row));
    }

    let mut valid_plan = match policy_probe_plan() {
        Ok(plan) => plan,
        Err(error) => {
            failures.push(format!("probe plan build failed: {error}"));
            print_result(&matrix, &failures);
            std::process::exit(1);
        }
    };
    let valid_plan_ok = match valid_plan.validate(chrono::Utc::now()) {
        Ok(()) => true,
        Err(error) => {
            failures.push(format!("valid plan rejected: {error}"));
            false
        }
    };

    let mut stale_catalog_rejected = false;
    let mut stale_policy_rejected = false;
    for field in ["catalog", "policy"] {
        let mut tampered = valid_plan.clone();
        if field == "catalog" {
            tampered.license_inventory.catalog_sha256 = "0".repeat(64);
        } else {
            tampered.license_inventory.policy_sha256 = "0".repeat(64);
        }
        tampered.license_inventory.refresh_hashes(&tampered.plan_id);
        tampered.license_inventory_sha256 = tampered.license_inventory.inventory_sha256.clone();
        tampered.refresh_hash();
        match tampered.validate(chrono::Utc::now()) {
            Err(error) if error.code == EnvironmentBlockerCode::EnvironmentHashMismatch => {
                if field == "catalog" {
                    stale_catalog_rejected = true;
                } else {
                    stale_policy_rejected = true;
                }
            }
            other => failures.push(format!(
                "{field} stale inventory was not rejected: {other:?}"
            )),
        }
    }
    valid_plan.refresh_hash();

    let output = serde_json::json!({
        "probe": "factory-policy-probe",
        "features": ["test-support"],
        "catalogSha256": catalog.sha256,
        "policySha256": policy_sha256(&policy),
        "bindingSha256": binding_sha256(catalog, &policy),
        "licensePolicy": policy,
        "matrix": serde_json::Value::Object(matrix),
        "validPlan": valid_plan_ok,
        "staleCatalogRejected": stale_catalog_rejected,
        "stalePolicyRejected": stale_policy_rejected,
        "failures": failures,
    });
    println!(
        "{}",
        serde_json::to_string_pretty(&output).expect("probe output serializes")
    );
    if !output["failures"]
        .as_array()
        .is_some_and(|failures| failures.is_empty())
    {
        std::process::exit(1);
    }
}

#[cfg(feature = "test-support")]
fn print_result(matrix: &serde_json::Map<String, serde_json::Value>, failures: &[String]) {
    let output = serde_json::json!({
        "probe": "factory-policy-probe",
        "features": ["test-support"],
        "matrix": serde_json::Value::Object(matrix.clone()),
        "failures": failures,
    });
    println!(
        "{}",
        serde_json::to_string_pretty(&output).expect("probe output serializes")
    );
}
