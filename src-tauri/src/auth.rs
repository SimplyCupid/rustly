use std::collections::HashMap;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine as _};
use reqwest::Client;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::sync::RwLock;
use url::Url;
use uuid::Uuid;

use crate::models::{AppError, SessionStatus, SpotifyUser};

pub const DEFAULT_REDIRECT_PORT: u16 = 43821;
pub const SPOTIFY_SCOPES: &str = "user-read-private user-read-email user-library-read playlist-read-private playlist-read-collaborative user-read-playback-state user-modify-playback-state user-read-currently-playing user-read-recently-played";

#[derive(Debug, Clone)]
pub struct AuthSession {
    pub client_id: String,
    pub access_token: String,
    pub refresh_token: Option<String>,
    pub expires_at_epoch: u64,
    pub user: Option<SpotifyUser>,
}

#[derive(Debug, Deserialize)]
struct TokenResponse {
    access_token: String,
    refresh_token: Option<String>,
    expires_in: u64,
}

#[derive(Debug, Deserialize)]
struct SpotifyErrorPayload {
    error: Option<String>,
    error_description: Option<String>,
}

/// Strictly in-memory OAuth 2.0 PKCE session holder.
/// Credentials and tokens are never written to disk, cache files, or OS keyrings.
#[derive(Clone)]
pub struct InMemoryAuth {
    session: Arc<RwLock<Option<AuthSession>>>,
    http: Client,
}

impl InMemoryAuth {
    pub fn new(http: Client) -> Self {
        Self {
            session: Arc::new(RwLock::new(None)),
            http,
        }
    }

    pub async fn status(&self) -> SessionStatus {
        let guard = self.session.read().await;
        match guard.as_ref() {
            Some(sess) => SessionStatus {
                connected: true,
                user: sess.user.clone(),
                client_id_hint: Some(mask_client_id(&sess.client_id)),
                expires_at_epoch: Some(sess.expires_at_epoch),
                is_ephemeral_memory_only: true,
            },
            None => SessionStatus {
                connected: false,
                user: None,
                client_id_hint: None,
                expires_at_epoch: None,
                is_ephemeral_memory_only: true,
            },
        }
    }

    pub async fn wipe(&self) {
        let mut guard = self.session.write().await;
        if let Some(mut old) = guard.take() {
            // Zero out sensitive strings before drop.
            old.access_token.clear();
            if let Some(mut rt) = old.refresh_token.take() {
                rt.clear();
            }
            old.client_id.clear();
        }
    }

    pub async fn set_user(&self, user: SpotifyUser) {
        let mut guard = self.session.write().await;
        if let Some(sess) = guard.as_mut() {
            sess.user = Some(user);
        }
    }

    pub async fn get_valid_token(&self) -> Result<String, AppError> {
        let needs_refresh = {
            let guard = self.session.read().await;
            let sess = guard.as_ref().ok_or(AppError::NotAuthenticated)?;
            now_epoch() + 60 >= sess.expires_at_epoch
        };

        if needs_refresh {
            self.refresh_token().await?;
        }

        let guard = self.session.read().await;
        guard
            .as_ref()
            .map(|s| s.access_token.clone())
            .ok_or(AppError::NotAuthenticated)
    }

    pub async fn refresh_token(&self) -> Result<String, AppError> {
        let (client_id, refresh_token) = {
            let guard = self.session.read().await;
            let sess = guard.as_ref().ok_or(AppError::NotAuthenticated)?;
            let rt = sess.refresh_token.clone().ok_or_else(|| {
                AppError::Message("Spotify session expired and no refresh token was issued.".into())
            })?;
            (sess.client_id.clone(), rt)
        };

        let mut form = HashMap::new();
        form.insert("grant_type", "refresh_token");
        form.insert("refresh_token", refresh_token.as_str());
        form.insert("client_id", client_id.as_str());

        let resp = self
            .http
            .post("https://accounts.spotify.com/api/token")
            .form(&form)
            .send()
            .await?;

        if !resp.status().is_success() {
            let status = resp.status().as_u16();
            let text = resp.text().await.unwrap_or_default();
            return Err(AppError::SpotifyApi {
                status,
                message: parse_oauth_error(&text),
            });
        }

        let tokens: TokenResponse = resp.json().await?;
        let mut guard = self.session.write().await;
        if let Some(sess) = guard.as_mut() {
            sess.access_token = tokens.access_token.clone();
            if tokens.refresh_token.is_some() {
                sess.refresh_token = tokens.refresh_token;
            }
            sess.expires_at_epoch = now_epoch() + tokens.expires_in;
            Ok(sess.access_token.clone())
        } else {
            Err(AppError::NotAuthenticated)
        }
    }

    pub async fn exchange_code(
        &self,
        client_id: &str,
        code: &str,
        redirect_uri: &str,
        code_verifier: &str,
    ) -> Result<(), AppError> {
        let mut form = HashMap::new();
        form.insert("grant_type", "authorization_code");
        form.insert("code", code);
        form.insert("redirect_uri", redirect_uri);
        form.insert("client_id", client_id);
        form.insert("code_verifier", code_verifier);

        let resp = self
            .http
            .post("https://accounts.spotify.com/api/token")
            .form(&form)
            .send()
            .await?;

        if !resp.status().is_success() {
            let status = resp.status().as_u16();
            let text = resp.text().await.unwrap_or_default();
            return Err(AppError::SpotifyApi {
                status,
                message: parse_oauth_error(&text),
            });
        }

        let tokens: TokenResponse = resp.json().await?;
        let mut guard = self.session.write().await;
        *guard = Some(AuthSession {
            client_id: client_id.to_string(),
            access_token: tokens.access_token,
            refresh_token: tokens.refresh_token,
            expires_at_epoch: now_epoch() + tokens.expires_in,
            user: None,
        });
        Ok(())
    }
}

pub fn generate_pkce_pair() -> (String, String) {
    let verifier = format!("{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple());
    let challenge = compute_s256_challenge(&verifier);
    (verifier, challenge)
}

pub fn compute_s256_challenge(verifier: &str) -> String {
    let digest = Sha256::digest(verifier.as_bytes());
    URL_SAFE_NO_PAD.encode(digest)
}

pub fn build_authorize_url(
    client_id: &str,
    redirect_uri: &str,
    state: &str,
    code_challenge: &str,
) -> Result<String, AppError> {
    let trimmed = client_id.trim();
    if trimmed.is_empty() {
        return Err(AppError::Message("Spotify Client ID cannot be empty.".into()));
    }

    let mut url = Url::parse("https://accounts.spotify.com/authorize")
        .map_err(|e| AppError::Message(e.to_string()))?;
    url.query_pairs_mut()
        .append_pair("response_type", "code")
        .append_pair("client_id", trimmed)
        .append_pair("scope", SPOTIFY_SCOPES)
        .append_pair("redirect_uri", redirect_uri)
        .append_pair("state", state)
        .append_pair("code_challenge_method", "S256")
        .append_pair("code_challenge", code_challenge)
        .append_pair("show_dialog", "true");

    Ok(url.to_string())
}

pub fn parse_oauth_callback(request_line: &str, expected_state: &str) -> Result<String, AppError> {
    let path_and_query = request_line
        .split_whitespace()
        .nth(1)
        .ok_or_else(|| AppError::Message("Malformed OAuth callback request.".into()))?;

    let full_url = Url::parse(&format!("http://127.0.0.1{path_and_query}"))
        .map_err(|e| AppError::Message(format!("Invalid callback URL: {e}")))?;

    if full_url.path() != "/callback" {
        return Err(AppError::Message("Unexpected callback path.".into()));
    }

    let params: HashMap<String, String> = full_url.query_pairs().into_owned().collect();

    if let Some(err) = params.get("error") {
        return Err(AppError::Message(format!("Spotify sign-in cancelled or failed: {err}")));
    }

    let returned_state = params
        .get("state")
        .ok_or_else(|| AppError::Message("Missing OAuth state parameter.".into()))?;
    if returned_state != expected_state {
        return Err(AppError::Message("OAuth state mismatch; rejected callback.".into()));
    }

    params
        .get("code")
        .cloned()
        .filter(|c| !c.is_empty())
        .ok_or_else(|| AppError::Message("Missing authorization code from Spotify.".into()))
}

pub async fn listen_for_callback(port: u16, expected_state: String) -> Result<String, AppError> {
    let addr = format!("127.0.0.1:{port}");
    let listener = TcpListener::bind(&addr).await.map_err(|e| {
        AppError::Message(format!(
            "Could not bind loopback callback listener on {addr} ({e}). Ensure port {port} is free."
        ))
    })?;

    let deadline = tokio::time::sleep(std::time::Duration::from_secs(180));
    tokio::pin!(deadline);

    loop {
        tokio::select! {
            _ = &mut deadline => {
                return Err(AppError::Message("Spotify sign-in timed out after 3 minutes.".into()));
            }
            accepted = listener.accept() => {
                let (mut stream, _) = accepted?;
                let mut buf = [0u8; 4096];
                let n = stream.read(&mut buf).await?;
                if n == 0 {
                    continue;
                }
                let raw = String::from_utf8_lossy(&buf[..n]);
                let first_line = raw.lines().next().unwrap_or("");
                if first_line.contains("/favicon.ico") {
                    let _ = stream.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n").await;
                    continue;
                }

                match parse_oauth_callback(first_line, &expected_state) {
                    Ok(code) => {
                        let html = callback_html(
                            "Connected to Rustly",
                            "Your Spotify session is held strictly in RAM for this session and is never written to disk. You can close this browser tab."
                        );
                        let response = format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                            html.len(),
                            html
                        );
                        let _ = stream.write_all(response.as_bytes()).await;
                        return Ok(code);
                    }
                    Err(err) => {
                        let html = callback_html("Sign-In Failed", &err.to_string());
                        let response = format!(
                            "HTTP/1.1 400 Bad Request\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                            html.len(),
                            html
                        );
                        let _ = stream.write_all(response.as_bytes()).await;
                        return Err(err);
                    }
                }
            }
        }
    }
}

fn callback_html(title: &str, body: &str) -> String {
    format!(
        r#"<!doctype html><html><head><meta charset="utf-8"><title>{title}</title>
<style>
body{{margin:0;min-height:100vh;display:grid;place-items:center;font-family:'Segoe UI',system-ui,sans-serif;background:radial-gradient(circle at 20% 20%,#1ed76055,transparent 45%),radial-gradient(circle at 80% 75%,#0a84ff55,transparent 50%),#0b0e14;color:#f5f7fa}}
.card{{max-width:440px;padding:32px;border-radius:26px;background:rgba(255,255,255,0.1);backdrop-filter:blur(28px) saturate(180%);border:1px solid rgba(255,255,255,0.22);box-shadow:inset 0 1px 0 rgba(255,255,255,0.35),0 24px 60px rgba(0,0,0,0.45);text-align:center}}
h1{{margin:0 0 12px;font-size:22px;font-weight:650}}p{{margin:0;line-height:1.5;color:rgba(245,247,250,0.82);font-size:14px}}
</style></head><body><div class="card"><h1>{title}</h1><p>{body}</p></div></body></html>"#
    )
}

fn parse_oauth_error(body: &str) -> String {
    if let Ok(parsed) = serde_json::from_str::<SpotifyErrorPayload>(body) {
        if let Some(desc) = parsed.error_description {
            return desc;
        }
        if let Some(err) = parsed.error {
            return err;
        }
    }
    if body.trim().is_empty() {
        "Authentication error".to_string()
    } else {
        body.to_string()
    }
}

fn mask_client_id(client_id: &str) -> String {
    let chars: Vec<char> = client_id.chars().collect();
    if chars.len() <= 8 {
        "••••".to_string()
    } else {
        let head: String = chars[..4].iter().collect();
        let tail: String = chars[chars.len() - 4..].iter().collect();
        format!("{head}••••{tail}")
    }
}

fn now_epoch() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pkce_challenge_matches_rfc7636_vector() {
        // RFC 7636 Appendix B test vector
        let verifier = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";
        let expected = "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM";
        assert_eq!(compute_s256_challenge(verifier), expected);
    }

    #[test]
    fn authorize_url_contains_pkce_and_loopback_redirect() {
        let url = build_authorize_url(
            "abc123",
            "http://127.0.0.1:43821/callback",
            "state-xyz",
            "chal-123",
        )
        .expect("url should build");
        assert!(url.starts_with("https://accounts.spotify.com/authorize?"));
        assert!(url.contains("code_challenge_method=S256"));
        assert!(url.contains("client_id=abc123"));
        assert!(url.contains("state=state-xyz"));
    }

    #[test]
    fn parse_callback_validates_state_and_extracts_code() {
        let code = parse_oauth_callback("GET /callback?code=my_code&state=s1 HTTP/1.1", "s1")
            .expect("valid callback");
        assert_eq!(code, "my_code");

        assert!(parse_oauth_callback("GET /callback?code=my_code&state=wrong HTTP/1.1", "s1").is_err());
        assert!(parse_oauth_callback("GET /callback?error=access_denied&state=s1 HTTP/1.1", "s1").is_err());
    }
}
