use base64::{Engine, engine::general_purpose::STANDARD};
use gloo_net::http::Request;
use gloo_storage::{LocalStorage, Storage};
use serde::{Deserialize, Serialize};

const CONFIG_KEY: &str = "timeline_github_config";
const BACKUP_KEY: &str = "timeline_snapshot_backup";
const BACKUP_VERSION_KEY: &str = "timeline_snapshot_backup_version";

const GH_API: &str = "https://api.github.com";
const GH_ACCEPT: &str = "application/vnd.github+json";
const GH_API_VERSION: &str = "2022-11-28";

// ── Config stored in localStorage ─────────────────────────────────────────────

#[derive(Clone, Serialize, Deserialize, Default)]
pub struct GitHubConfig {
    pub token: String,
    pub owner: String,
    pub repo: String,
    pub dev_branch: String,
    pub auto_deploy: bool,
    pub workflow_id: String,
}

pub fn load_config() -> Option<GitHubConfig> {
    LocalStorage::get::<GitHubConfig>(CONFIG_KEY).ok()
}

pub fn save_config(cfg: &GitHubConfig) {
    LocalStorage::set(CONFIG_KEY, cfg).ok();
}

pub fn clear_config() {
    LocalStorage::delete(CONFIG_KEY);
}

pub fn save_snapshot_backup(json: &str, data_version: u64) {
    LocalStorage::set(BACKUP_KEY, json).ok();
    LocalStorage::set(BACKUP_VERSION_KEY, &data_version).ok();
}

pub fn load_snapshot_backup() -> Option<(String, u64)> {
    let json = LocalStorage::get::<String>(BACKUP_KEY).ok()?;
    let version = LocalStorage::get::<u64>(BACKUP_VERSION_KEY).unwrap_or(0);
    Some((json, version))
}

// ── Device Flow ───────────────────────────────────────────────────────────────

/// Baked in at build time via GITHUB_CLIENT_ID env var.
pub const CLIENT_ID: &str = match option_env!("GITHUB_CLIENT_ID") {
    Some(id) => id,
    None => "",
};

#[derive(Clone)]
pub struct DeviceCodeResponse {
    pub device_code: String,
    pub user_code: String,
    pub verification_uri: String,
    pub interval: u32,
}

pub enum PollResult {
    Pending,
    AccessToken(String),
    SlowDown(u32),
    Expired,
    Denied,
}

pub async fn device_flow_start(client_id: &str) -> Result<DeviceCodeResponse, String> {
    #[derive(Deserialize)]
    struct Resp {
        device_code: String,
        user_code: String,
        verification_uri: String,
        interval: u32,
        #[allow(dead_code)]
        expires_in: u32,
    }
    let resp = Request::post("https://github.com/login/device/code")
        .header("Accept", "application/json")
        .header("Content-Type", "application/x-www-form-urlencoded")
        .body(format!("client_id={client_id}&scope=repo"))
        .map_err(|e| e.to_string())?
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if !resp.ok() {
        return Err(format!("device_flow_start HTTP {}", resp.status()));
    }
    let r: Resp = resp.json().await.map_err(|e| e.to_string())?;
    Ok(DeviceCodeResponse {
        device_code: r.device_code,
        user_code: r.user_code,
        verification_uri: r.verification_uri,
        interval: r.interval,
    })
}

pub async fn device_flow_poll(client_id: &str, device_code: &str) -> Result<PollResult, String> {
    #[derive(Deserialize)]
    struct Resp {
        access_token: Option<String>,
        error: Option<String>,
        interval: Option<u32>,
    }
    let resp = Request::post("https://github.com/login/oauth/access_token")
        .header("Accept", "application/json")
        .header("Content-Type", "application/x-www-form-urlencoded")
        .body(format!(
            "client_id={client_id}&device_code={device_code}\
             &grant_type=urn:ietf:params:oauth:grant-type:device_code"
        ))
        .map_err(|e| e.to_string())?
        .send()
        .await
        .map_err(|e| e.to_string())?;
    let r: Resp = resp.json().await.map_err(|e| e.to_string())?;
    if let Some(token) = r.access_token.filter(|t| !t.is_empty()) {
        return Ok(PollResult::AccessToken(token));
    }
    Ok(match r.error.as_deref() {
        Some("slow_down") => PollResult::SlowDown(r.interval.unwrap_or(10)),
        Some("expired_token") => PollResult::Expired,
        Some("access_denied") => PollResult::Denied,
        _ => PollResult::Pending,
    })
}

// ── Repo listing / creation ───────────────────────────────────────────────────

#[derive(Clone, Deserialize)]
pub struct RepoSummary {
    pub full_name: String,
    pub name: String,
    pub private: bool,
    pub default_branch: String,
}

pub async fn list_user_repos(token: &str) -> Result<Vec<RepoSummary>, String> {
    let url = format!("{GH_API}/user/repos?per_page=100&sort=pushed&type=owner");
    let resp = with_auth(Request::get(&url), token)
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if !resp.ok() {
        return Err(format!("list_user_repos HTTP {}", resp.status()));
    }
    resp.json::<Vec<RepoSummary>>().await.map_err(|e| e.to_string())
}

pub async fn create_repo(token: &str, name: &str, private: bool) -> Result<RepoSummary, String> {
    let body = serde_json::json!({ "name": name, "private": private });
    let resp = with_auth(Request::post(&format!("{GH_API}/user/repos")), token)
        .json(&body)
        .map_err(|e| e.to_string())?
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if !resp.ok() {
        let text = resp.text().await.unwrap_or_default();
        return Err(format!("create_repo HTTP {text}"));
    }
    resp.json::<RepoSummary>().await.map_err(|e| e.to_string())
}

/// Verify a token is valid — returns the GitHub login name on success.
pub async fn verify_token(token: &str) -> Result<String, String> {
    let resp = with_auth(Request::get("https://api.github.com/user"), token)
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if !resp.ok() {
        return Err(format!("token invalid (HTTP {})", resp.status()));
    }
    #[derive(Deserialize)]
    struct UserResp {
        login: String,
    }
    let u: UserResp = resp.json().await.map_err(|e| e.to_string())?;
    Ok(u.login)
}

// ── GitHub Contents API ───────────────────────────────────────────────────────

fn with_auth(builder: gloo_net::http::RequestBuilder, token: &str) -> gloo_net::http::RequestBuilder {
    let b = builder
        .header("Accept", GH_ACCEPT)
        .header("X-GitHub-Api-Version", GH_API_VERSION);
    if token.is_empty() {
        b
    } else {
        b.header("Authorization", &format!("Bearer {token}"))
    }
}

/// Returns (decoded content, sha).
pub async fn fetch_file(
    token: &str,
    owner: &str,
    repo: &str,
    path: &str,
    branch: &str,
) -> Result<(String, String), String> {
    let url = format!("{GH_API}/repos/{owner}/{repo}/contents/{path}?ref={branch}");
    let resp = with_auth(Request::get(&url), token)
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if !resp.ok() {
        return Err(format!("fetch_file HTTP {}: {}", resp.status(), url));
    }
    #[derive(Deserialize)]
    struct ContentsResp {
        content: String,
        sha: String,
    }
    let cr: ContentsResp = resp.json().await.map_err(|e| e.to_string())?;
    let clean = cr.content.replace('\n', "");
    let bytes = STANDARD.decode(&clean).map_err(|e| e.to_string())?;
    let text = String::from_utf8(bytes).map_err(|e| e.to_string())?;
    Ok((text, cr.sha))
}

/// Commits content to path, returns new sha.
/// If `sha` is empty, fetches the current sha first.
pub async fn commit_file(
    token: &str,
    owner: &str,
    repo: &str,
    path: &str,
    branch: &str,
    sha: &str,
    content: &str,
    message: &str,
) -> Result<String, String> {
    let resolved_sha = if sha.is_empty() {
        let (_, current_sha) = fetch_file(token, owner, repo, path, branch).await?;
        current_sha
    } else {
        sha.to_string()
    };

    let encoded = STANDARD.encode(content.as_bytes());
    let body = serde_json::json!({
        "message": message,
        "content": encoded,
        "sha": resolved_sha,
        "branch": branch,
    });
    let url = format!("{GH_API}/repos/{owner}/{repo}/contents/{path}");
    let resp = with_auth(Request::put(&url), token)
        .json(&body)
        .map_err(|e| e.to_string())?
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if !resp.ok() {
        let text = resp.text().await.unwrap_or_default();
        return Err(format!("commit_file HTTP {}: {text}", resp.status()));
    }
    #[derive(Deserialize)]
    struct CommitResp {
        content: CommitContent,
    }
    #[derive(Deserialize)]
    struct CommitContent {
        sha: String,
    }
    let cr: CommitResp = resp.json().await.map_err(|e| e.to_string())?;
    Ok(cr.content.sha)
}

// ── Branch management ─────────────────────────────────────────────────────────

#[derive(Clone, PartialEq)]
pub enum MergeResult {
    Success,
    UpToDate,
    Conflict,
}

pub async fn merge_branches(
    token: &str,
    owner: &str,
    repo: &str,
    base: &str,
    head: &str,
) -> Result<MergeResult, String> {
    let url = format!("{GH_API}/repos/{owner}/{repo}/merges");
    let body = serde_json::json!({ "base": base, "head": head });
    let resp = with_auth(Request::post(&url), token)
        .json(&body)
        .map_err(|e| e.to_string())?
        .send()
        .await
        .map_err(|e| e.to_string())?;
    match resp.status() {
        201 => Ok(MergeResult::Success),
        204 => Ok(MergeResult::UpToDate),
        409 => Ok(MergeResult::Conflict),
        s => {
            let text = resp.text().await.unwrap_or_default();
            Err(format!("merge HTTP {s}: {text}"))
        }
    }
}

// ── GitHub Actions ────────────────────────────────────────────────────────────

#[derive(Clone, Deserialize)]
pub struct WorkflowSummary {
    pub id: u64,
    pub name: String,
    pub path: String,
}

pub async fn list_workflows(
    token: &str,
    owner: &str,
    repo: &str,
) -> Result<Vec<WorkflowSummary>, String> {
    let url = format!("{GH_API}/repos/{owner}/{repo}/actions/workflows");
    let resp = with_auth(Request::get(&url), token)
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if !resp.ok() {
        return Err(format!("list_workflows HTTP {}", resp.status()));
    }
    #[derive(Deserialize)]
    struct ListResp {
        workflows: Vec<WorkflowSummary>,
    }
    let lr: ListResp = resp.json().await.map_err(|e| e.to_string())?;
    Ok(lr.workflows)
}

pub async fn dispatch_workflow(
    token: &str,
    owner: &str,
    repo: &str,
    workflow_id: &str,
    branch: &str,
) -> Result<(), String> {
    let url = format!("{GH_API}/repos/{owner}/{repo}/actions/workflows/{workflow_id}/dispatches");
    let body = serde_json::json!({ "ref": branch });
    let resp = with_auth(Request::post(&url), token)
        .json(&body)
        .map_err(|e| e.to_string())?
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if resp.ok() {
        Ok(())
    } else {
        let text = resp.text().await.unwrap_or_default();
        Err(format!("dispatch_workflow HTTP {}: {text}", resp.status()))
    }
}
