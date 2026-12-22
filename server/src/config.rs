//! Configuration, read once from the environment at startup.
//!
//! Environment variables only, so the image carries no deployment-specific
//! detail and the same build runs anywhere.

use std::{env, fmt, net::SocketAddr, path::PathBuf};

use anyhow::{Context, Result, bail};
use url::Url;

pub struct Config {
    pub database_url: String,
    /// The origin users reach the app at. The OIDC redirect URI is built from
    /// it, and its scheme decides whether cookies are marked Secure.
    pub public_url: Url,
    pub oidc: OidcConfig,
    pub listen_addr: SocketAddr,
    /// Serves /metrics and /readyz. Kept apart from the app listener so it
    /// can stay unpublished and unproxied.
    pub metrics_addr: SocketAddr,
    pub session_days: i64,
    /// The built frontend.
    pub static_dir: PathBuf,
}

pub struct OidcConfig {
    pub issuer: String,
    pub client_id: String,
    pub client_secret: String,
}

/// Written by hand so the secret can never end up in a log line.
impl fmt::Debug for OidcConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("OidcConfig")
            .field("issuer", &self.issuer)
            .field("client_id", &self.client_id)
            .finish_non_exhaustive()
    }
}

impl Config {
    pub fn from_env() -> Result<Self> {
        Self::from_lookup(|key| env::var(key).ok())
    }

    /// Takes the lookup as a function so tests can supply variables without
    /// touching the process environment.
    pub fn from_lookup(get: impl Fn(&str) -> Option<String>) -> Result<Self> {
        let required = |key: &str| get(key).filter(|v| !v.is_empty()).with_context(|| format!("{key} must be set"));
        let parse_addr = |key: &str, default: &str| -> Result<SocketAddr> {
            let raw = get(key).unwrap_or_else(|| default.to_owned());
            raw.parse().with_context(|| format!("{key} is not a socket address: {raw}"))
        };

        let public_url: Url = required("PUBLIC_URL")?.parse().context("PUBLIC_URL is not a URL")?;
        if !matches!(public_url.scheme(), "http" | "https") {
            bail!("PUBLIC_URL must be http or https");
        }

        let session_days = match get("SESSION_DAYS") {
            Some(raw) => raw.parse().with_context(|| format!("SESSION_DAYS is not a number: {raw}"))?,
            None => 90,
        };
        if session_days < 1 {
            bail!("SESSION_DAYS must be at least 1");
        }

        Ok(Self {
            database_url: required("DATABASE_URL")?,
            public_url,
            oidc: OidcConfig {
                issuer: required("OIDC_ISSUER")?,
                client_id: required("OIDC_CLIENT_ID")?,
                client_secret: required("OIDC_CLIENT_SECRET")?,
            },
            listen_addr: parse_addr("LISTEN_ADDR", "0.0.0.0:8080")?,
            metrics_addr: parse_addr("METRICS_ADDR", "0.0.0.0:9100")?,
            session_days,
            static_dir: get("STATIC_DIR").unwrap_or_else(|| "web".to_owned()).into(),
        })
    }

    pub fn redirect_url(&self) -> Url {
        self.public_url.join("/auth/callback").expect("joining a fixed path cannot fail")
    }

    pub fn secure_cookies(&self) -> bool {
        self.public_url.scheme() == "https"
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;

    fn lookup(pairs: &[(&str, &str)]) -> impl Fn(&str) -> Option<String> {
        let map: HashMap<String, String> = pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
        move |key| map.get(key).cloned()
    }

    const MINIMAL: &[(&str, &str)] = &[
        ("DATABASE_URL", "postgres://localhost/halflife"),
        ("PUBLIC_URL", "https://halflife.example"),
        ("OIDC_ISSUER", "https://auth.example"),
        ("OIDC_CLIENT_ID", "halflife"),
        ("OIDC_CLIENT_SECRET", "secret"),
    ];

    #[test]
    fn defaults_fill_everything_optional() {
        let config = Config::from_lookup(lookup(MINIMAL)).unwrap();
        assert_eq!(config.listen_addr, "0.0.0.0:8080".parse().unwrap());
        assert_eq!(config.metrics_addr, "0.0.0.0:9100".parse().unwrap());
        assert_eq!(config.session_days, 90);
        assert_eq!(config.redirect_url().as_str(), "https://halflife.example/auth/callback");
        assert!(config.secure_cookies());
    }

    #[test]
    fn a_missing_required_variable_is_named() {
        let pairs: Vec<_> = MINIMAL.iter().copied().filter(|(k, _)| *k != "OIDC_ISSUER").collect();
        let err = Config::from_lookup(lookup(&pairs)).err().unwrap();
        assert!(err.to_string().contains("OIDC_ISSUER"), "{err}");
    }

    #[test]
    fn plain_http_turns_off_secure_cookies() {
        let mut pairs = MINIMAL.to_vec();
        pairs.retain(|(k, _)| *k != "PUBLIC_URL");
        pairs.push(("PUBLIC_URL", "http://localhost:8080"));
        assert!(!Config::from_lookup(lookup(&pairs)).unwrap().secure_cookies());
    }

    #[test]
    fn the_secret_stays_out_of_debug_output() {
        let config = Config::from_lookup(lookup(MINIMAL)).unwrap();
        assert!(!format!("{:?}", config.oidc).contains("secret\""));
    }
}
