use base64::{Engine, engine::general_purpose::STANDARD};
use serde::{Deserialize, Serialize};
use std::path::Path;

const CONFIG_FILE: &str = ".timeline_github.json";

const GH_API: &str = "https://api.github.com";
const GH_ACCEPT: &str = "application/vnd.github+json";
const GH_API_VERSION: &str = "2022-11-28";

pub const CLIENT_ID: &str = match option_env!("GITHUB_CLIENT_ID") {
    Some(id) => id,
    None => "",
};

// ── Config stored per-project ─────────────────────────────────────────────────

#[derive(Clone, Serialize, Deserialize, Default)]
pub struct GitHubConfig {
    pub token: String,
    pub owner: String,
    pub repo: String,
    pub dev_branch: String,
    pub auto_deploy: bool,
    pub workflow_id: String,
}

pub fn load_config(project_path: &Path) -> Option<GitHubConfig> {
    let text = std::fs::read_to_string(project_path.join(CONFIG_FILE)).ok()?;
    serde_json::from_str(&text).ok()
}

pub fn save_config(project_path: &Path, cfg: &GitHubConfig) {
    if let Ok(json) = serde_json::to_string_pretty(cfg) {
        std::fs::write(project_path.join(CONFIG_FILE), json).ok();
    }
}

pub fn clear_config(project_path: &Path) {
    std::fs::remove_file(project_path.join(CONFIG_FILE)).ok();
}

// Not used on native (BonsaiDB already persists), but kept for API symmetry.
pub fn save_snapshot_backup(_project_path: &Path, _json: &str, _version: u64) {}
pub fn load_snapshot_backup(_project_path: &Path) -> Option<(String, u64)> { None }

// ── Device Flow ───────────────────────────────────────────────────────────────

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

pub fn device_flow_start(client_id: &str) -> Result<DeviceCodeResponse, String> {
    #[derive(Deserialize)]
    struct Resp {
        device_code: String,
        user_code: String,
        verification_uri: String,
        interval: u32,
    }
    let resp = ureq::post("https://github.com/login/device/code")
        .set("Accept", "application/json")
        .send_form(&[("client_id", client_id), ("scope", "repo")])
        .map_err(|e| e.to_string())?;
    let r: Resp = resp.into_json().map_err(|e| e.to_string())?;
    Ok(DeviceCodeResponse {
        device_code: r.device_code,
        user_code: r.user_code,
        verification_uri: r.verification_uri,
        interval: r.interval,
    })
}

pub fn device_flow_poll(client_id: &str, device_code: &str) -> Result<PollResult, String> {
    #[derive(Deserialize)]
    struct Resp {
        access_token: Option<String>,
        error: Option<String>,
        interval: Option<u32>,
    }
    let resp = ureq::post("https://github.com/login/oauth/access_token")
        .set("Accept", "application/json")
        .send_form(&[
            ("client_id", client_id),
            ("device_code", device_code),
            ("grant_type", "urn:ietf:params:oauth:grant-type:device_code"),
        ])
        .map_err(|e| e.to_string())?;
    let r: Resp = resp.into_json().map_err(|e| e.to_string())?;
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

pub fn verify_token(token: &str) -> Result<String, String> {
    #[derive(Deserialize)]
    struct Resp { login: String }
    let r: Resp = auth_get(token, "https://api.github.com/user")?
        .into_json()
        .map_err(|e| e.to_string())?;
    Ok(r.login)
}

pub fn list_user_repos(token: &str) -> Result<Vec<RepoSummary>, String> {
    let url = format!("{GH_API}/user/repos?per_page=100&sort=pushed&type=owner");
    auth_get(token, &url)?
        .into_json::<Vec<RepoSummary>>()
        .map_err(|e| e.to_string())
}

pub fn create_repo(token: &str, name: &str, private: bool) -> Result<RepoSummary, String> {
    let body = serde_json::json!({ "name": name, "private": private });
    with_auth(ureq::post(&format!("{GH_API}/user/repos")), token)
        .send_json(body)
        .map_err(|e| e.to_string())?
        .into_json::<RepoSummary>()
        .map_err(|e| e.to_string())
}

// ── GitHub Contents API ───────────────────────────────────────────────────────

pub fn fetch_file(
    token: &str,
    owner: &str,
    repo: &str,
    path: &str,
    branch: &str,
) -> Result<(String, String), String> {
    let url = format!("{GH_API}/repos/{owner}/{repo}/contents/{path}?ref={branch}");
    #[derive(Deserialize)]
    struct Resp { content: String, sha: String }
    let resp = auth_get(token, &url).map_err(|e| e.to_string())?;
    let r: Resp = resp.into_json().map_err(|e| e.to_string())?;
    let clean = r.content.replace('\n', "");
    let bytes = STANDARD.decode(&clean).map_err(|e| e.to_string())?;
    let text = String::from_utf8(bytes).map_err(|e| e.to_string())?;
    Ok((text, r.sha))
}

pub fn commit_file(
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
        match fetch_file(token, owner, repo, path, branch) {
            Ok((_, s)) => s,
            Err(_) => String::new(), // file doesn't exist yet — create
        }
    } else {
        sha.to_string()
    };

    let encoded = STANDARD.encode(content.as_bytes());
    let mut body = serde_json::json!({
        "message": message,
        "content": encoded,
        "branch": branch,
    });
    if !resolved_sha.is_empty() {
        body["sha"] = serde_json::json!(resolved_sha);
    }

    let url = format!("{GH_API}/repos/{owner}/{repo}/contents/{path}");
    #[derive(Deserialize)]
    struct Resp { content: RespContent }
    #[derive(Deserialize)]
    struct RespContent { sha: String }

    let resp = with_auth(ureq::put(&url), token)
        .send_json(body)
        .map_err(|e| e.to_string())?;
    let r: Resp = resp.into_json().map_err(|e| e.to_string())?;
    Ok(r.content.sha)
}

// ── Branch management ─────────────────────────────────────────────────────────

#[derive(Clone, PartialEq)]
pub enum MergeResult { Success, UpToDate, Conflict }

pub fn merge_branches(
    token: &str,
    owner: &str,
    repo: &str,
    base: &str,
    head: &str,
) -> Result<MergeResult, String> {
    let url = format!("{GH_API}/repos/{owner}/{repo}/merges");
    let body = serde_json::json!({ "base": base, "head": head });
    let result = with_auth(ureq::post(&url), token).send_json(body);
    match result {
        Ok(r) if r.status() == 201 => Ok(MergeResult::Success),
        Ok(r) if r.status() == 204 => Ok(MergeResult::UpToDate),
        Err(ureq::Error::Status(409, _)) => Ok(MergeResult::Conflict),
        Ok(r) => Err(format!("merge HTTP {}", r.status())),
        Err(e) => Err(e.to_string()),
    }
}

// ── GitHub Actions ────────────────────────────────────────────────────────────

pub fn dispatch_workflow(
    token: &str,
    owner: &str,
    repo: &str,
    workflow_id: &str,
    branch: &str,
) -> Result<(), String> {
    let url = format!("{GH_API}/repos/{owner}/{repo}/actions/workflows/{workflow_id}/dispatches");
    let body = serde_json::json!({ "ref": branch });
    with_auth(ureq::post(&url), token)
        .send_json(body)
        .map(|_| ())
        .map_err(|e| e.to_string())
}

// ── Local git operations ──────────────────────────────────────────────────────

fn git_in(dir: &std::path::Path, args: &[&str]) -> Result<std::process::Output, String> {
    std::process::Command::new("git")
        .arg("-C").arg(dir)
        .args(args)
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_ASKPASS", "echo")
        .output()
        .map_err(|e| e.to_string())
}

fn git_ok(dir: &std::path::Path, args: &[&str]) -> Result<(), String> {
    let out = git_in(dir, args)?;
    if out.status.success() { return Ok(()); }
    let stderr = String::from_utf8_lossy(&out.stderr);
    Err(format!("git {}: {}", args.first().unwrap_or(&""), stderr.trim()))
}

/// Clone the repo, or silently succeed if already cloned.
/// Handles three cases: branch exists, branch missing on non-empty repo, empty repo.
pub fn clone_or_init(token: &str, owner: &str, repo: &str, branch: &str, dest: &Path) -> Result<(), String> {
    std::fs::create_dir_all(dest).map_err(|e| e.to_string())?;
    if dest.join(".git").exists() {
        return Ok(());
    }
    let url = format!("https://oauth2:{token}@github.com/{owner}/{repo}.git");
    // Try cloning the specific branch directly
    if git_in(dest, &["clone", "--branch", branch, "--depth", "50", &url, "."])?.status.success() {
        return Ok(());
    }
    // Branch doesn't exist — clone default branch, create dev branch locally
    if git_in(dest, &["clone", "--depth", "50", &url, "."])?.status.success() {
        git_ok(dest, &["checkout", "-b", branch])?;
        return Ok(());
    }
    // Empty repo — init locally and add remote
    git_ok(dest, &["init", "-b", branch])?;
    git_ok(dest, &["remote", "add", "origin", &url])?;
    git_ok(dest, &["config", "user.email", "timeline@localhost"])?;
    git_ok(dest, &["config", "user.name", "Timeline App"])?;
    Ok(())
}

/// Write data.json and commit it locally. Returns Ok(true) if a commit was made.
pub fn local_commit(dest: &Path, json: &str, message: &str) -> Result<bool, String> {
    std::fs::write(dest.join("data.json"), json).map_err(|e| e.to_string())?;
    git_ok(dest, &["add", "data.json"])?;
    // Nothing staged → nothing to commit
    if git_in(dest, &["diff", "--cached", "--quiet"])?.status.success() {
        return Ok(false);
    }
    git_ok(dest, &["commit", "-m", message, "--author", "Timeline App <timeline@localhost>"])?;
    Ok(true)
}

/// Push the current branch to GitHub.
pub fn push_branch(token: &str, owner: &str, repo: &str, branch: &str, dest: &Path) -> Result<(), String> {
    let url = format!("https://oauth2:{token}@github.com/{owner}/{repo}.git");
    git_ok(dest, &["push", "-u", &url, &format!("HEAD:refs/heads/{branch}")])
}

// ── Helpers ───────────────────────────────────────────────────────────────────

fn with_auth(req: ureq::Request, token: &str) -> ureq::Request {
    let r = req
        .set("Accept", GH_ACCEPT)
        .set("X-GitHub-Api-Version", GH_API_VERSION);
    if token.is_empty() { r } else { r.set("Authorization", &format!("Bearer {token}")) }
}

fn auth_get(token: &str, url: &str) -> Result<ureq::Response, String> {
    with_auth(ureq::get(url), token).call().map_err(|e| e.to_string())
}
