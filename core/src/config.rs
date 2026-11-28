use rentnerproxy_app_runtime::{AppIdentity, Capability, UiBridge};
use serde::Deserialize;

/// The parts of `app.config.json` the backend checks at startup. The build packages the same
/// file as the app manifest, so the backend and the manifest cannot disagree.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppConfig {
    id: String,
    requires: Requires,
    ui: Option<serde_json::Value>,
    capabilities: Vec<CapabilityRequest>,
    data: Option<Data>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Requires {
    runtime_profile: String,
}

#[derive(Debug, Clone, Deserialize)]
struct CapabilityRequest {
    id: String,
    scope: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Data {
    target_version: u32,
}

impl AppConfig {
    /// The `app.config.json` this binary was built from.
    ///
    /// # Errors
    ///
    /// Returns the decoding error of a file that lacks the fields above.
    pub fn bundled() -> Result<Self, serde_json::Error> {
        serde_json::from_str(include_str!("../../app.config.json"))
    }

    pub fn id(&self) -> &str {
        &self.id
    }

    /// What the bootstrap must name: this app, its runtime profile and its UI bridge use.
    pub fn identity(&self) -> AppIdentity {
        let ui_bridge = match self.ui {
            Some(_) => UiBridge::Declared,
            None => UiBridge::Undeclared,
        };
        AppIdentity::new(&self.id, &self.requires.runtime_profile, ui_bridge)
    }

    /// The capabilities the manifest requests. The platform may grant fewer, never others.
    pub fn capabilities(&self) -> Vec<Capability> {
        self.capabilities
            .iter()
            .map(|capability| Capability::new(&capability.id, &capability.scope))
            .collect()
    }

    /// The data version the migrations reach, which readiness reports.
    pub fn data_version(&self) -> Option<u32> {
        self.data.as_ref().map(|data| data.target_version)
    }
}
