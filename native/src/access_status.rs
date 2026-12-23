//! Non-auth Tailscale access status projection.
//!
//! The single-user local product has no device pairing, enrollment, sessions or
//! recovery codes. Tailscale remains a private-network topology boundary
//! (ADR-0027): Core reports the configured exact HTTPS endpoint as
//! `CONFIGURED` without probing the Tailscale control plane and never trusts
//! Tailscale identity headers.

use std::env;

use serde_json::json;

use crate::portable_config::{AccessMode, AccessSection};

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

/// Non-auth access projection for one resolved portable access config.
pub fn access_status_for_config(config: &AccessSection) -> serde_json::Value {
    let configured_origin = (config.access_mode_is_tailscale() || config.tailscale.enabled)
        .then_some(config.tailscale.trusted_origin.as_str());
    let tailscale = tailscale_status(configured_origin);
    json!({
        "mode": config.mode.as_str(),
        "local": {"status": "AVAILABLE"},
        "tailscale": {
            "enabled": tailscale.enabled,
            "status": tailscale.status,
            "hostname": if config.tailscale.hostname.is_empty() {
                serde_json::Value::Null
            } else {
                json!(config.tailscale.hostname)
            },
            "httpsEndpoint": tailscale.https_endpoint,
            "error": tailscale.error,
            "funnel": false,
            "trustedIdentityHeaders": false
        }
    })
}

impl AccessSection {
    fn access_mode_is_tailscale(&self) -> bool {
        self.mode == AccessMode::Tailscale
    }
}

/// Non-auth access projection for health/readiness surfaces.
pub fn access_status() -> serde_json::Value {
    let mut config = AccessSection::default();
    if let Ok(origin) = env::var("FACTORY_TAILSCALE_ORIGIN")
        && !origin.trim().is_empty()
    {
        config.tailscale.enabled = true;
        config.tailscale.trusted_origin = origin;
    }
    access_status_for_config(&config)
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
    use super::{AccessMode, AccessSection, access_status_for_config, tailscale_status};
    use crate::portable_config::TailscaleConfig;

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

    #[test]
    fn resolved_access_projects_mode_and_never_trusts_identity_headers() {
        let local = access_status_for_config(&AccessSection::default());
        assert_eq!(local["mode"], "local");
        assert_eq!(local["tailscale"]["status"], "DISABLED");
        assert_eq!(local["tailscale"]["funnel"], false);
        assert_eq!(local["tailscale"]["trustedIdentityHeaders"], false);

        let config = AccessSection {
            mode: AccessMode::Tailscale,
            tailscale: TailscaleConfig {
                enabled: true,
                hostname: "factory-office".into(),
                trusted_origin: "https://factory-office.example.ts.net".into(),
                auth_key: String::new(),
            },
            remote_access_token: String::new(),
        };
        config.validate().unwrap();
        let projected = access_status_for_config(&config);
        assert_eq!(projected["mode"], "tailscale");
        assert_eq!(projected["tailscale"]["status"], "CONFIGURED");
        assert_eq!(
            projected["tailscale"]["httpsEndpoint"],
            "https://factory-office.example.ts.net"
        );
        assert_eq!(projected["tailscale"]["hostname"], "factory-office");
        assert!(!projected.to_string().contains("tailscale-user"));
    }

    #[test]
    fn tailscale_overlay_policy_serves_private_https_without_funnel_or_host_port() {
        let serve: serde_json::Value = serde_json::from_str(
            &std::fs::read_to_string(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../deploy/tailscale/serve.json"
            ))
            .unwrap(),
        )
        .unwrap();
        assert_eq!(serve["TCP"]["443"]["HTTPS"], true);
        assert_eq!(serve["AllowFunnel"]["${TS_CERT_DOMAIN}:443"], false);
        let handler = &serve["Web"]["${TS_CERT_DOMAIN}:443"]["Handlers"]["/"]["Proxy"];
        assert_eq!(handler, "unix:/office-socket/office.sock");
        let compose = std::fs::read_to_string(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../compose.tailscale.yaml"
        ))
        .unwrap();
        assert!(compose.contains("FACTORY_ACCESS_MODE: tailscale"));
        assert!(compose.contains("FACTORY_TAILSCALE_ENABLED: \"true\""));
        assert!(compose.contains("FACTORY_OFFICE_ACCESS_SOCKET: /office-socket/office.sock"));
        assert!(!compose.contains("ports:"));
    }
}
