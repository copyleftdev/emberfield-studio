//! Google credentials and the access tokens made from them.
//!
//! Two kinds: the file `gcloud auth application-default login` writes (a person's refresh token),
//! and a service account key file (a private key that signs a request for a token). Nothing here
//! is ever logged or printed: the `Debug` forms show no secret.

use crate::{Error, Failure};
use aws_lc_rs::rand::SystemRandom;
use aws_lc_rs::rsa::KeyPair;
use aws_lc_rs::signature::RSA_PKCS1_SHA256;
use base64::Engine as _;
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use core::fmt;
use tokio::sync::Mutex;
use tokio::time::{Duration, Instant};

/// Where Google's services live. Tests point these at local fakes; nothing else changes them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Endpoints {
    /// The OAuth token endpoint.
    pub token: String,
    /// Firestore's data API, over gRPC.
    pub firestore: String,
    /// Firestore's admin API, over REST: the database list.
    pub firestore_admin: String,
    /// Resource Manager, for the project list.
    pub resource_manager: String,
}

impl Default for Endpoints {
    fn default() -> Self {
        Self {
            token: "https://oauth2.googleapis.com/token".to_owned(),
            firestore: "https://firestore.googleapis.com".to_owned(),
            firestore_admin: "https://firestore.googleapis.com".to_owned(),
            resource_manager: "https://cloudresourcemanager.googleapis.com".to_owned(),
        }
    }
}

/// The time, as whole seconds since 1970-01-01 UTC. Passed in by the shell, which reads the
/// system clock at one marked place; a service-account assertion carries it.
#[derive(Debug, Clone, Copy)]
pub struct Clock(pub fn() -> u64);

impl Default for Clock {
    /// A clock stopped at 2026-01-01T00:00:00Z, for tests. Google would refuse an assertion made
    /// with it; a shell always supplies the real one.
    fn default() -> Self {
        Self(|| 1_767_225_600)
    }
}

/// A credential this app can work with: a person's gcloud login, or a service account's key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Credential {
    /// What `gcloud auth application-default login` writes.
    User(UserCredential),
    /// A service account key file.
    ServiceAccount(ServiceAccountKey),
}

/// A person's refresh token and the OAuth client it belongs to.
#[derive(Clone, PartialEq, Eq)]
pub struct UserCredential {
    /// The OAuth client ID.
    pub client_id: String,
    /// The OAuth client secret; kept out of every log.
    pub client_secret: String,
    /// The refresh token: the secret.
    pub refresh_token: String,
    /// The project that requests are counted against, when the credential names one.
    pub quota_project: Option<String>,
    /// The account's email address, when the credential file records it. For display only.
    pub account: Option<String>,
}

impl fmt::Debug for UserCredential {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("UserCredential")
            .field("account", &self.account)
            .field("quota_project", &self.quota_project)
            .finish_non_exhaustive()
    }
}

/// A service account and its private key.
#[derive(Clone, PartialEq, Eq)]
pub struct ServiceAccountKey {
    /// The service account's email address: who requests are made as.
    pub client_email: String,
    /// The project the service account belongs to, offered as the first choice.
    pub project_id: Option<String>,
    /// The key's ID, sent so Google knows which key signed.
    pub private_key_id: Option<String>,
    /// The project that requests are counted against, when the key file names one.
    pub quota_project: Option<String>,
    /// The private key, PKCS#8 DER: the secret.
    private_key: Vec<u8>,
}

impl fmt::Debug for ServiceAccountKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ServiceAccountKey")
            .field("client_email", &self.client_email)
            .field("project_id", &self.project_id)
            .finish_non_exhaustive()
    }
}

/// The DER bytes inside a PEM `PRIVATE KEY` block.
fn pem_to_der(pem: &str) -> Result<Vec<u8>, Error> {
    let body: String = pem
        .lines()
        .map(str::trim)
        .filter(|line| !line.starts_with("-----"))
        .collect();
    if !pem.contains("-----BEGIN PRIVATE KEY-----") || body.is_empty() {
        return Err(Error::credential(
            "the key file's private key is not a PEM \"PRIVATE KEY\" block",
        ));
    }
    STANDARD
        .decode(body)
        .map_err(|_| Error::credential("the key file's private key is not valid base64"))
}

impl Credential {
    /// Read a credential from JSON: a gcloud application-default login or a service account key.
    ///
    /// # Errors
    /// The text is neither. The message never repeats any part of the secret.
    pub fn from_json(text: &str) -> Result<Self, Error> {
        let json: serde_json::Value = serde_json::from_str(text)
            .map_err(|_| Error::credential("the credential file is not JSON"))?;
        let field = |name: &str| {
            json.get(name)
                .and_then(serde_json::Value::as_str)
                .filter(|value| !value.is_empty())
                .map(str::to_owned)
        };
        let need = |name: &str| {
            field(name).ok_or_else(|| Error::credential(format!("the credential has no {name}")))
        };
        match field("type").unwrap_or_default().as_str() {
            "authorized_user" => Ok(Self::User(UserCredential {
                client_id: need("client_id")?,
                client_secret: field("client_secret").unwrap_or_default(),
                refresh_token: need("refresh_token")?,
                quota_project: field("quota_project_id"),
                account: field("account"),
            })),
            "service_account" => {
                let private_key = pem_to_der(&need("private_key")?)?;
                // Refuse a key that cannot sign now, not at the first request.
                let _usable = KeyPair::from_pkcs8(&private_key).map_err(|_| {
                    Error::credential("the key file's private key is not an RSA key")
                })?;
                Ok(Self::ServiceAccount(ServiceAccountKey {
                    client_email: need("client_email")?,
                    project_id: field("project_id"),
                    private_key_id: field("private_key_id"),
                    quota_project: field("quota_project_id"),
                    private_key,
                }))
            }
            other => Err(Error::credential(format!(
                "this is a \"{other}\" credential; Emberfield works with gcloud logins \
                 (\"authorized_user\") and service account keys (\"service_account\")"
            ))),
        }
    }

    /// The project requests are counted against, when the credential names one.
    #[must_use]
    pub fn quota_project(&self) -> Option<&str> {
        match self {
            Self::User(user) => user.quota_project.as_deref(),
            Self::ServiceAccount(key) => key.quota_project.as_deref(),
        }
    }

    /// The email address requests are made as, when known.
    #[must_use]
    pub fn email(&self) -> Option<&str> {
        match self {
            Self::User(user) => user.account.as_deref(),
            Self::ServiceAccount(key) => Some(&key.client_email),
        }
    }

    /// The project a service account belongs to.
    #[must_use]
    pub fn home_project(&self) -> Option<&str> {
        match self {
            Self::User(_) => None,
            Self::ServiceAccount(key) => key.project_id.as_deref(),
        }
    }
}

/// What a service account's token may do: read and write Firestore data, and list projects and
/// databases. IAM on the account still decides what is allowed.
const SERVICE_ACCOUNT_SCOPES: &str = "https://www.googleapis.com/auth/datastore \
                                      https://www.googleapis.com/auth/cloud-platform.read-only";

/// How long an assertion is valid. [P] Google, "Using OAuth 2.0 for server to server
/// applications": `exp` is at most one hour after `iat`.
const ASSERTION_SECONDS: u64 = 3600;

impl ServiceAccountKey {
    /// A signed JWT that asks `audience` (the token endpoint) for an access token (RFC 7523).
    fn assertion(&self, audience: &str, now: u64) -> Result<String, Error> {
        let mut header = serde_json::json!({"alg": "RS256", "typ": "JWT"});
        if let (Some(id), Some(map)) = (&self.private_key_id, header.as_object_mut()) {
            drop(map.insert("kid".to_owned(), serde_json::Value::from(id.as_str())));
        }
        let claims = serde_json::json!({
            "iss": self.client_email,
            "scope": SERVICE_ACCOUNT_SCOPES,
            "aud": audience,
            "iat": now,
            "exp": now.saturating_add(ASSERTION_SECONDS),
        });
        let signed = format!(
            "{}.{}",
            URL_SAFE_NO_PAD.encode(header.to_string()),
            URL_SAFE_NO_PAD.encode(claims.to_string())
        );
        let unusable = |_| Error::credential("the service account key could not sign");
        let pair = KeyPair::from_pkcs8(&self.private_key)
            .map_err(|_| Error::credential("the service account key could not sign"))?;
        let mut signature = vec![0_u8; pair.public_modulus_len()];
        pair.sign(
            &RSA_PKCS1_SHA256,
            &SystemRandom::new(),
            signed.as_bytes(),
            &mut signature,
        )
        .map_err(unusable)?;
        Ok(format!("{signed}.{}", URL_SAFE_NO_PAD.encode(signature)))
    }
}

/// How long before a token's stated expiry it is replaced. [P] google-auth-library-python
/// `_helpers.REFRESH_THRESHOLD`: 3 minutes 45 seconds.
const REFRESH_BEFORE: Duration = Duration::from_secs(225);

/// How long the token endpoint gets to answer. A bound on how long a request can stall on
/// sign-in, not a tuning value.
const TOKEN_TIMEOUT: Duration = Duration::from_secs(20);

/// An access token and when to stop using it.
struct Cached {
    value: String,
    replace_at: Instant,
}

/// Turns a credential into access tokens, asking Google again only when one is about to expire.
pub struct TokenSource {
    http: reqwest::Client,
    token_url: String,
    credential: Credential,
    clock: Clock,
    cached: Mutex<Option<Cached>>,
}

impl fmt::Debug for TokenSource {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TokenSource")
            .field("credential", &self.credential)
            .finish_non_exhaustive()
    }
}

impl TokenSource {
    /// A source for `credential`.
    #[must_use]
    pub fn new(
        http: reqwest::Client,
        endpoints: &Endpoints,
        credential: Credential,
        clock: Clock,
    ) -> Self {
        Self {
            http,
            token_url: endpoints.token.clone(),
            credential,
            clock,
            cached: Mutex::new(None),
        }
    }

    /// The credential this source refreshes.
    #[must_use]
    pub const fn credential(&self) -> &Credential {
        &self.credential
    }

    /// A token that is good for at least the refresh margin.
    ///
    /// # Errors
    /// Google refused the refresh token (sign in again), or could not be reached.
    pub async fn token(&self) -> Result<String, Error> {
        let mut cached = self.cached.lock().await;
        if let Some(token) = cached.as_ref().filter(|t| Instant::now() < t.replace_at) {
            return Ok(token.value.clone());
        }
        let (value, lifetime) = self.refresh().await?;
        let replace_at = Instant::now() + lifetime.saturating_sub(REFRESH_BEFORE);
        *cached = Some(Cached {
            value: value.clone(),
            replace_at,
        });
        Ok(value)
    }

    async fn refresh(&self) -> Result<(String, Duration), Error> {
        let assertion;
        let form: Vec<(&str, &str)> = match &self.credential {
            Credential::User(user) => vec![
                ("grant_type", "refresh_token"),
                ("client_id", user.client_id.as_str()),
                ("client_secret", user.client_secret.as_str()),
                ("refresh_token", user.refresh_token.as_str()),
            ],
            Credential::ServiceAccount(key) => {
                // The audience is always Google's token endpoint, whatever the key file says, so
                // a doctored file cannot send a signed assertion somewhere else.
                assertion = key.assertion(&self.token_url, (self.clock.0)())?;
                vec![
                    ("grant_type", "urn:ietf:params:oauth:grant-type:jwt-bearer"),
                    ("assertion", assertion.as_str()),
                ]
            }
        };
        let reply = self
            .http
            .post(&self.token_url)
            .timeout(TOKEN_TIMEOUT)
            .form(&form)
            .send()
            .await
            .map_err(|e| Error::Connect(format!("the sign-in service did not answer: {e}")))?;
        token_reply(reply, matches!(self.credential, Credential::User(_))).await
    }
}

/// Read a token endpoint's answer: `(access token, lifetime)`.
async fn token_reply(reply: reqwest::Response, person: bool) -> Result<(String, Duration), Error> {
    let status = reply.status();
    let json: serde_json::Value = reply
        .json()
        .await
        .map_err(|e| Error::credential(format!("the sign-in service sent no JSON: {e}")))?;
    let text = |name: &str| json.get(name).and_then(serde_json::Value::as_str);
    if !status.is_success() {
        let code = text("error").unwrap_or("error");
        let detail = text("error_description").unwrap_or_default();
        // invalid_grant: the refresh token was revoked or expired, or the organisation asks for
        // a fresh sign-in. All have one remedy.
        let message = if code == "invalid_grant" && person {
            format!(
                "Google no longer accepts this gcloud login ({detail}). Run \
                 `gcloud auth application-default login` again."
            )
        } else if code == "invalid_grant" {
            format!(
                "Google refused this service account key ({detail}). The key may have been \
                 deleted or the account disabled, or this computer's clock is wrong."
            )
        } else {
            format!("the sign-in service refused ({code}): {detail}")
        };
        return Err(Error::Status {
            failure: Failure::Unauthenticated,
            message,
        });
    }
    let value = text("access_token")
        .ok_or_else(|| Error::credential("the sign-in service sent no access token"))?;
    let seconds = json
        .get("expires_in")
        .and_then(serde_json::Value::as_u64)
        .unwrap_or(0);
    Ok((value.to_owned(), Duration::from_secs(seconds)))
}
