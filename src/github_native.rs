use base64::{Engine, engine::general_purpose::STANDARD};
use serde::{Deserialize, Serialize};
use std::path::Path;

const CONFIG_FILE: &str = ".timeline_github.json";
const PROJECT_ID_FILE: &str = ".timeline_project_id";

pub const APP_VERSION: &str = env!("CARGO_PKG_VERSION");
pub const GIT_COMMIT: &str = match option_env!("GIT_COMMIT") { Some(c) => c, None => "unknown" };

const GH_API: &str = "https://api.github.com";
const GH_ACCEPT: &str = "application/vnd.github+json";
const GH_API_VERSION: &str = "2022-11-28";

pub const CLIENT_ID: &str = match option_env!("GITHUB_CLIENT_ID") {
    Some(id) => id,
    None => "",
};

// ── Config stored per-project ─────────────────────────────────────────────────

#[derive(Clone, Serialize, Deserialize, Default)]
#[serde(default)]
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

/// Returns a stable UUID for this Timeline project, creating one on first call.
/// Stored separately from the GitHub config so it survives disconnect/reconnect.
pub fn load_or_create_project_id(project_path: &Path) -> String {
    let path = project_path.join(PROJECT_ID_FILE);
    if let Ok(id) = std::fs::read_to_string(&path) {
        let id = id.trim().to_string();
        if !id.is_empty() { return id; }
    }
    let id = uuid::Uuid::new_v4().to_string();
    std::fs::write(&path, &id).ok();
    id
}

// Not used on native (BonsaiDB already persists), but kept for API symmetry.
pub fn save_snapshot_backup(_project_path: &Path, _json: &str, _version: u64) {}
pub fn load_snapshot_backup(_project_path: &Path) -> Option<(String, u64)> { None }

// ── Project identity guard ────────────────────────────────────────────────────

/// Check that `timeline_meta.json` in the clone belongs to this project,
/// or create it if missing. Staged but not committed — `local_commit` picks it up.
///
/// Returns Err with a human-readable message if a different project owns the repo.
pub fn check_or_init_meta(dest: &Path, project_id: &str, project_name: &str) -> Result<(), String> {
    let meta_path = dest.join("timeline_meta.json");
    if meta_path.exists() {
        let text = std::fs::read_to_string(&meta_path).map_err(|e| e.to_string())?;
        if let Ok(v) = serde_json::from_str::<serde_json::Value>(&text) {
            if let Some(id) = v.get("project_id").and_then(|x| x.as_str()) {
                if id != project_id {
                    // Different device accessing the same repo — adopt the repo's ID.
                    if let Some(project_path) = dest.parent() {
                        std::fs::write(project_path.join(PROJECT_ID_FILE), id).ok();
                    }
                }
                return Ok(());
            }
        }
        return Ok(()); // unparseable meta — don't block
    }
    let meta = serde_json::json!({
        "project_id": project_id,
        "project_name": project_name,
        "app_version": APP_VERSION,
        "git_commit": GIT_COMMIT,
    });
    std::fs::write(&meta_path, serde_json::to_string_pretty(&meta).unwrap())
        .map_err(|e| e.to_string())?;
    git_ok(dest, &["add", "timeline_meta.json"])
}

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
pub enum MergeResult { Success, UpToDate, Conflict, BaseMissing }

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
        Err(ureq::Error::Status(404, _)) => Ok(MergeResult::BaseMissing),
        Err(ureq::Error::Status(409, _)) => Ok(MergeResult::Conflict),
        Ok(r) => Err(format!("merge HTTP {}", r.status())),
        Err(e) => Err(e.to_string()),
    }
}

/// Create `new_branch` on the remote by pushing the current local HEAD to it.
pub fn create_branch(
    token: &str, owner: &str, repo: &str,
    new_branch: &str, _from_branch: &str, dest: &Path,
) -> Result<(), String> {
    let url = format!("https://oauth2:{token}@github.com/{owner}/{repo}.git");
    git_ok(dest, &["push", &url, &format!("HEAD:refs/heads/{new_branch}")])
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
        .arg("-c").arg("credential.helper=") // URL already contains token; disable system helper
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

/// Checkout an existing branch or create it if missing.
pub fn switch_branch(dest: &Path, branch: &str) -> Result<(), String> {
    if git_ok(dest, &["checkout", branch]).is_ok() { return Ok(()); }
    git_ok(dest, &["checkout", "-b", branch])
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

/// Fetch the remote branch and return the content of data.json from it.
/// Returns None if the remote branch or file doesn't exist yet.
/// On success also updates `refs/remotes/origin/{branch}` so `reset_to_remote` can use it.
pub fn fetch_remote_data(token: &str, owner: &str, repo: &str, branch: &str, dest: &Path) -> Result<Option<String>, String> {
    let url = format!("https://oauth2:{token}@github.com/{owner}/{repo}.git");
    let remote_ref = format!("refs/remotes/origin/{branch}");
    // Fetch silently; if branch doesn't exist on remote this may fail — that's fine.
    let _ = git_in(dest, &["fetch", &url, &format!("refs/heads/{branch}:{remote_ref}")]);
    let out = git_in(dest, &["show", &format!("{remote_ref}:data.json")])?;
    if out.status.success() {
        Ok(Some(String::from_utf8_lossy(&out.stdout).into_owned()))
    } else {
        Ok(None)
    }
}

/// Hard-reset the local branch to the fetched remote ref so push is fast-forward.
/// Call this AFTER saving local data.json content and BEFORE committing the merge result.
pub fn reset_to_remote(branch: &str, dest: &Path) -> Result<(), String> {
    let remote_ref = format!("refs/remotes/origin/{branch}");
    git_ok(dest, &["reset", "--hard", &remote_ref])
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
