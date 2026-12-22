//! Sign-in through OIDC, and the app's own sessions.
//!
//! The identity provider is only involved at sign-in. After that the app
//! issues its own long-lived session cookie, so an expiring provider session
//! never interrupts the PWA. When this session does end, the API answers a
//! plain 401, which the client treats as being offline. See docs/design.md.

use anyhow::Context as _;
use axum::{
    Json,
    extract::{FromRequestParts, Query, State},
    http::{StatusCode, request::Parts},
    response::Redirect,
};
use axum_extra::extract::cookie::{Cookie, CookieJar, SameSite};
use chrono::{Duration, Utc};
use openidconnect::{
    AuthorizationCode, ClientId, ClientSecret, CsrfToken, EndpointMaybeSet, EndpointNotSet, EndpointSet, IssuerUrl,
    Nonce, PkceCodeChallenge, PkceCodeVerifier, RedirectUrl, Scope, TokenResponse,
    core::{CoreAuthenticationFlow, CoreClient, CoreProviderMetadata},
    reqwest,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tokio::sync::OnceCell;
use uuid::Uuid;

use crate::{AppState, config::Config, error::AppError};

pub const SESSION_COOKIE: &str = "halflife_session";

/// How long a sign-in may take between leaving for the provider and coming
/// back. Long enough for a second factor, short enough that abandoned
/// attempts are swept promptly.
const LOGIN_TTL_MINUTES: i64 = 15;

/// The client type `from_provider_metadata` produces: the auth URL comes from
/// discovery, the token and userinfo endpoints only "maybe".
type Client =
    CoreClient<EndpointSet, EndpointNotSet, EndpointNotSet, EndpointNotSet, EndpointMaybeSet, EndpointMaybeSet>;

pub struct Oidc {
    http: reqwest::Client,
    client: OnceCell<Client>,
    issuer: String,
    client_id: String,
    client_secret: String,
    redirect_url: String,
}

impl Oidc {
    pub fn new(config: &Config) -> anyhow::Result<Self> {
        let http = reqwest::ClientBuilder::new()
            // The openidconnect docs require this: following redirects from
            // the token endpoint would expose the request to SSRF.
            .redirect(reqwest::redirect::Policy::none())
            .timeout(std::time::Duration::from_secs(10))
            .build()
            .context("building the OIDC HTTP client")?;
        Ok(Self {
            http,
            client: OnceCell::new(),
            issuer: config.oidc.issuer.clone(),
            client_id: config.oidc.client_id.clone(),
            client_secret: config.oidc.client_secret.clone(),
            redirect_url: config.redirect_url().to_string(),
        })
    }

    /// Discovers the provider on first use rather than at startup. The app
    /// then starts and serves its shell, so offline logging works, even
    /// while the provider is down. Only signing in needs it.
    async fn client(&self) -> Result<&Client, AppError> {
        self.client
            .get_or_try_init(|| async {
                let issuer = IssuerUrl::new(self.issuer.clone())
                    .map_err(|e| AppError::Internal(anyhow::anyhow!("OIDC_ISSUER is not a valid URL: {e}")))?;
                let metadata = CoreProviderMetadata::discover_async(issuer, &self.http)
                    .await
                    .map_err(|e| AppError::Unavailable(format!("OIDC discovery failed: {e}")))?;
                let redirect = RedirectUrl::new(self.redirect_url.clone())
                    .map_err(|e| AppError::Internal(anyhow::anyhow!("bad redirect URL: {e}")))?;
                Ok(CoreClient::from_provider_metadata(
                    metadata,
                    ClientId::new(self.client_id.clone()),
                    Some(ClientSecret::new(self.client_secret.clone())),
                )
                .set_redirect_uri(redirect))
            })
            .await
    }
}

/// Starts a sign-in: records what the callback will need, then sends the
/// browser to the provider.
pub async fn login(State(state): State<AppState>) -> Result<Redirect, AppError> {
    let client = state.oidc.client().await?;
    let (challenge, verifier) = PkceCodeChallenge::new_random_sha256();
    let (url, csrf, nonce) = client
        .authorize_url(CoreAuthenticationFlow::AuthorizationCode, CsrfToken::new_random, Nonce::new_random)
        .add_scope(Scope::new("profile".to_owned()))
        .set_pkce_challenge(challenge)
        .url();

    sqlx::query("DELETE FROM oidc_logins WHERE created_at < now() - make_interval(mins => $1)")
        .bind(LOGIN_TTL_MINUTES as i32)
        .execute(&state.db)
        .await?;
    sqlx::query("INSERT INTO oidc_logins (csrf_state, pkce_verifier, nonce) VALUES ($1, $2, $3)")
        .bind(csrf.secret())
        .bind(verifier.secret())
        .bind(nonce.secret())
        .execute(&state.db)
        .await?;

    Ok(Redirect::to(url.as_str()))
}

#[derive(Deserialize)]
pub struct CallbackParams {
    code: Option<String>,
    state: Option<String>,
    error: Option<String>,
    error_description: Option<String>,
}

/// Finishes a sign-in: checks the state, exchanges the code, verifies the ID
/// token, then creates a session and returns to the app.
pub async fn callback(
    State(state): State<AppState>,
    jar: CookieJar,
    Query(params): Query<CallbackParams>,
) -> Result<(CookieJar, Redirect), AppError> {
    if let Some(error) = params.error {
        let detail = params.error_description.unwrap_or_default();
        tracing::warn!(error, detail, "provider refused sign-in");
        return Err(AppError::BadRequest(format!("sign-in was refused: {error} {detail}")));
    }
    let (Some(code), Some(csrf)) = (params.code, params.state) else {
        return Err(AppError::BadRequest("missing code or state".to_owned()));
    };

    // Deleting as it is read makes each state single-use.
    let pending: Option<(String, String)> = sqlx::query_as(
        "DELETE FROM oidc_logins WHERE csrf_state = $1
           AND created_at >= now() - make_interval(mins => $2)
         RETURNING pkce_verifier, nonce",
    )
    .bind(&csrf)
    .bind(LOGIN_TTL_MINUTES as i32)
    .fetch_optional(&state.db)
    .await?;
    let Some((verifier, nonce)) = pending else {
        return Err(AppError::BadRequest("this sign-in has expired; please start again".to_owned()));
    };

    let client = state.oidc.client().await?;
    let token = client
        .exchange_code(AuthorizationCode::new(code))
        .map_err(|e| AppError::Internal(anyhow::anyhow!("provider has no token endpoint: {e}")))?
        .set_pkce_verifier(PkceCodeVerifier::new(verifier))
        .request_async(&state.oidc.http)
        .await
        .map_err(|e| AppError::Internal(anyhow::anyhow!("exchanging the authorization code: {e}")))?;
    let id_token =
        token.id_token().ok_or_else(|| AppError::Internal(anyhow::anyhow!("provider returned no ID token")))?;
    let claims = id_token
        .claims(&client.id_token_verifier(), &Nonce::new(nonce))
        .map_err(|e| AppError::Internal(anyhow::anyhow!("ID token failed verification: {e}")))?;

    let subject = claims.subject().as_str();
    let display_name = claims.preferred_username().map(|u| u.as_str().to_owned());
    let issuer = claims.issuer().as_str();

    let user_id: Uuid = sqlx::query_scalar(
        "INSERT INTO users (id, oidc_issuer, oidc_subject, display_name) VALUES ($1, $2, $3, $4)
         ON CONFLICT (oidc_issuer, oidc_subject) DO UPDATE SET display_name = EXCLUDED.display_name
         RETURNING id",
    )
    .bind(Uuid::new_v4())
    .bind(issuer)
    .bind(subject)
    .bind(&display_name)
    .fetch_one(&state.db)
    .await?;

    let token = new_session_token();
    sqlx::query("INSERT INTO sessions (token_hash, user_id, expires_at) VALUES ($1, $2, $3)")
        .bind(hash_token(&token))
        .bind(user_id)
        .bind(Utc::now() + Duration::days(state.config.session_days))
        .execute(&state.db)
        .await?;
    sqlx::query("DELETE FROM sessions WHERE expires_at < now()").execute(&state.db).await?;

    tracing::info!(%user_id, "signed in");
    Ok((jar.add(session_cookie(&state.config, token)), Redirect::to("/")))
}

pub async fn logout(State(state): State<AppState>, jar: CookieJar) -> Result<(CookieJar, StatusCode), AppError> {
    if let Some(cookie) = jar.get(SESSION_COOKIE) {
        sqlx::query("DELETE FROM sessions WHERE token_hash = $1")
            .bind(hash_token(cookie.value()))
            .execute(&state.db)
            .await?;
    }
    let removal = Cookie::build(SESSION_COOKIE).path("/").build();
    Ok((jar.remove(removal), StatusCode::NO_CONTENT))
}

/// The signed-in user. A handler that takes this argument can't be reached
/// without a valid session: extraction fails with a 401 first.
#[derive(Clone, Copy, Debug)]
pub struct CurrentUser {
    pub id: Uuid,
}

impl FromRequestParts<AppState> for CurrentUser {
    type Rejection = AppError;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self, Self::Rejection> {
        let jar = CookieJar::from_headers(&parts.headers);
        let token = jar.get(SESSION_COOKIE).ok_or(AppError::Unauthorized)?;
        let session_days = state.config.session_days;

        // Sliding expiry: a session used at least once in each half of its
        // lifetime never ends, but the extension is written at most about
        // once per half-lifetime, not on every request.
        let id: Option<Uuid> = sqlx::query_scalar(
            "UPDATE sessions
                SET expires_at = CASE
                    WHEN expires_at < now() + make_interval(days => $2) / 2
                    THEN now() + make_interval(days => $2)
                    ELSE expires_at END
              WHERE token_hash = $1 AND expires_at > now()
              RETURNING user_id",
        )
        .bind(hash_token(token.value()))
        .bind(session_days as i32)
        .fetch_optional(&state.db)
        .await?;

        id.map(|id| CurrentUser { id }).ok_or(AppError::Unauthorized)
    }
}

#[derive(Serialize)]
pub struct Me {
    id: Uuid,
    display_name: Option<String>,
}

pub async fn me(State(state): State<AppState>, user: CurrentUser) -> Result<Json<Me>, AppError> {
    let display_name: Option<String> =
        sqlx::query_scalar("SELECT display_name FROM users WHERE id = $1").bind(user.id).fetch_one(&state.db).await?;
    Ok(Json(Me { id: user.id, display_name }))
}

fn new_session_token() -> String {
    hex::encode(rand::random::<[u8; 32]>())
}

/// Only this hash is stored, so the sessions table holds nothing that works
/// as a cookie.
pub fn hash_token(token: &str) -> Vec<u8> {
    Sha256::digest(token.as_bytes()).to_vec()
}

/// The cookie outlives any real session. The server's expires_at is what
/// decides; a long cookie just means sliding renewal never needs to
/// re-send it.
fn session_cookie(config: &Config, token: String) -> Cookie<'static> {
    Cookie::build((SESSION_COOKIE, token))
        .path("/")
        .http_only(true)
        .secure(config.secure_cookies())
        // Lax, not Strict: the callback arrives as a cross-site redirect from
        // the provider, and the cookie set there must be sent on the next
        // navigation. Lax still withholds it from cross-site POSTs.
        .same_site(SameSite::Lax)
        .max_age(cookie::time::Duration::days(400))
        .build()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tokens_are_unique_and_long() {
        let (a, b) = (new_session_token(), new_session_token());
        assert_ne!(a, b);
        assert_eq!(a.len(), 64);
    }

    #[test]
    fn the_stored_hash_is_not_the_token() {
        let token = new_session_token();
        let hash = hash_token(&token);
        assert_eq!(hash.len(), 32);
        assert_ne!(hex::encode(&hash), token);
        assert_eq!(hash, hash_token(&token));
    }
}
