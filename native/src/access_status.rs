//! Non-auth Tailscale access status projection.
//!
//! The single-user local product has no device pairing, enrollment, sessions or
//! recovery codes. Tailscale remains a private-network topology boundary
//! (ADR-0027): Core reports the configured exact HTTPS endpoint as
//! `CONFIGURED` without probing the Tailscale control plane and never trusts
//! Tailscale identity headers.

use std::env;

use serde_json::json;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TailscaleStatus {
    pub enabled: bool,
    pub status: &'static str,
    pub https_endpoint: Option<String>,
    pub error: Option<String>,
}

/// Project the configured Tailscale endpoint without claiming a live probe.
pub fn tailscale_status(configured_origin: Option<&str>) -> TailscaleStatus {
    let Some(configured_origin) = configured_origin.filter(|value| !value.trim().is_empty()) else {
        return TailscaleStatus {
            enabled: false,
            status: "DISABLED",
            https_endpoint: None,
            error: None,
        };
    };
    if !valid_private_origin(configured_origin) {
        return TailscaleStatus {
            enabled: true,
            status: "UNKNOWN",
            https_endpoint: None,
            error: Some("configured Tailscale HTTPS origin is invalid".to_owned()),
        };
    }
    TailscaleStatus {
        enabled: true,
        status: "CONFIGURED",
        https_endpoint: Some(configured_origin.to_owned()),
        error: None,
    }
}

/// Read the configured Tailscale origin from `FACTORY_TAILSCALE_ORIGIN`.
pub fn configured_tailscale_status() -> TailscaleStatus {
    tailscale_status(env::var("FACTORY_TAILSCALE_ORIGIN").ok().as_deref())
}

/// Non-auth access projection for health/readiness surfaces.
pub fn access_status() -> serde_json::Value {
    let tailscale = configured_tailscale_status();
    json!({
        "local": {"status": "AVAILABLE"},
        "tailscale": {
            "enabled": tailscale.enabled,
            "status": tailscale.status,
            "httpsEndpoint": tailscale.https_endpoint,
            "error": tailscale.error
        }
    })
}

fn valid_private_origin(value: &str) -> bool {
    reqwest::Url::parse(value).is_ok_and(|url| {
        url.scheme() == "https"
            && !url.host_str().unwrap_or_default().is_empty()
            && url.username().is_empty()
            && url.password().is_none()
            && (url.path().is_empty() || url.path() == "/")
            && url.query().is_none()
            && url.fragment().is_none()
    })
}

#[cfg(test)]
mod access_tests {
    use super::tailscale_status;

    const PRIVATE_ORIGIN: &str = "https://factory.example.ts.net";

    #[test]
    fn configured_tailscale_reports_configuration_without_a_live_probe() {
        let status = tailscale_status(Some(PRIVATE_ORIGIN));

        assert!(status.enabled);
        assert_eq!(status.status, "CONFIGURED");
        assert_eq!(status.https_endpoint.as_deref(), Some(PRIVATE_ORIGIN));
        assert!(status.error.is_none());
    }

    #[test]
    fn invalid_or_missing_tailscale_origin_fails_closed() {
        let invalid = tailscale_status(Some("http://factory.example.ts.net"));
        assert!(invalid.enabled);
        assert_eq!(invalid.status, "UNKNOWN");
        assert!(invalid.https_endpoint.is_none());
        assert_eq!(
            invalid.error.as_deref(),
            Some("configured Tailscale HTTPS origin is invalid")
        );

        let disabled = tailscale_status(None);
        assert!(!disabled.enabled);
        assert_eq!(disabled.status, "DISABLED");
        assert!(disabled.https_endpoint.is_none());
        assert!(disabled.error.is_none());
    }
}
