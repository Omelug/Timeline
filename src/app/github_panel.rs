use std::sync::{Arc, Mutex};
use std::time::Duration;

use super::{App, GitHubState};
use crate::github::{self, GitHubConfig, MergeResult};

const AUTO_COMMIT_SECS: u64 = 30;

impl App {
    // ── Called every frame ─────────────────────────────────────────────────────

    pub(super) fn poll_github(&mut self, ctx: &egui::Context) {
        // Poll device_flow_start result
        if let Some(arc) = self.gh_start_result.take() {
            if let Some(result) = arc.lock().unwrap().take() {
                match result {
                    Ok(device) => {
                        #[cfg(target_arch = "wasm32")]
                        if let Some(w) = web_sys::window() {
                            w.open_with_url_and_target(&device.verification_uri, "_blank").ok();
                        }
                        self.gh_poll_interval = device.interval;
                        self.gh_device = Some(device);
                        self.spawn_poll();
                    }
                    Err(e) => self.gh_setup_error = e,
                }
            } else {
                self.gh_start_result = Some(arc);
                ctx.request_repaint_after(Duration::from_millis(300));
            }
        }

        // Poll Device Flow token
        if let Some(arc) = self.gh_poll_result.take() {
            if let Some(result) = arc.lock().unwrap().take() {
                match result {
                    Ok(github::PollResult::AccessToken(token)) => {
                        self.gh_authed_token = token.clone();
                        self.gh_device = None;
                        // Persist token immediately so it survives a restart
                        // even before the user selects a repo.
                        #[cfg(target_arch = "wasm32")]
                        {
                            let mut cfg = github::load_config().unwrap_or_default();
                            cfg.token = token.clone();
                            github::save_config(&cfg);
                        }
                        #[cfg(not(target_arch = "wasm32"))]
                        {
                            let mut cfg = github::load_config(&self.project_path).unwrap_or_default();
                            cfg.token = token.clone();
                            github::save_config(&self.project_path, &cfg);
                        }
                        let t = token.clone();
                        let lc = Arc::new(Mutex::new(None::<Result<String, String>>));
                        let lc2 = Arc::clone(&lc);
                        #[cfg(target_arch = "wasm32")]
                        wasm_bindgen_futures::spawn_local(async move {
                            *lc2.lock().unwrap() = Some(github::verify_token(&t).await);
                        });
                        #[cfg(not(target_arch = "wasm32"))]
                        std::thread::spawn(move || {
                            *lc2.lock().unwrap() = Some(github::verify_token(&t));
                        });
                        self.gh_login_result = Some(lc);
                        let rc2 = Arc::new(Mutex::new(None::<Result<Vec<github::RepoSummary>, String>>));
                        let rc2c = Arc::clone(&rc2);
                        #[cfg(target_arch = "wasm32")]
                        wasm_bindgen_futures::spawn_local(async move {
                            *rc2c.lock().unwrap() = Some(github::list_user_repos(&token).await);
                        });
                        #[cfg(not(target_arch = "wasm32"))]
                        std::thread::spawn(move || {
                            *rc2c.lock().unwrap() = Some(github::list_user_repos(&token));
                        });
                        self.gh_repos_result = Some(rc2);
                    }
                    Ok(github::PollResult::SlowDown(new_interval)) => {
                        self.gh_poll_interval = new_interval;
                        self.spawn_poll();
                    }
                    Ok(github::PollResult::Pending) => self.spawn_poll(),
                    Ok(github::PollResult::Expired) => {
                        self.gh_device = None;
                        self.gh_setup_error = "Code expired. Please try again.".into();
                    }
                    Ok(github::PollResult::Denied) => {
                        self.gh_device = None;
                        self.gh_setup_error = "Access denied.".into();
                    }
                    Err(e) => {
                        self.gh_device = None;
                        self.gh_setup_error = e;
                    }
                }
            } else {
                self.gh_poll_result = Some(arc);
                ctx.request_repaint_after(Duration::from_millis(300));
            }
        }

        if let Some(arc) = self.gh_login_result.take() {
            if let Some(result) = arc.lock().unwrap().take() {
                if let Ok(login) = result {
                    self.gh_authed_login = login;
                }
            } else {
                self.gh_login_result = Some(arc);
                ctx.request_repaint_after(Duration::from_millis(300));
            }
        }

        if let Some(arc) = self.gh_repos_result.take() {
            if let Some(result) = arc.lock().unwrap().take() {
                match result {
                    Ok(repos) => self.gh_repos = repos,
                    Err(e) => self.gh_setup_error = e,
                }
            } else {
                self.gh_repos_result = Some(arc);
                ctx.request_repaint_after(Duration::from_millis(300));
            }
        }

        if let Some(arc) = self.gh_create_result.take() {
            if let Some(result) = arc.lock().unwrap().take() {
                match result {
                    Ok(repo) => {
                        // Add created repo to list so it shows up immediately
                        if !self.gh_repos.iter().any(|r| r.full_name == repo.full_name) {
                            self.gh_repos.insert(0, repo.clone());
                        }
                        let branch = self.gh_setup_branch.clone();
                        self.connect_to_repo(&repo.full_name.clone(), &branch);
                    }
                    Err(e) => self.gh_setup_error = e,
                }
            } else {
                self.gh_create_result = Some(arc);
                ctx.request_repaint_after(Duration::from_millis(300));
            }
        }

        // Poll commit result
        if let GitHubState::Connected { commit_result, .. } = &mut self.github_state {
            if let Some(arc) = commit_result.take() {
                if let Some(result) = arc.lock().unwrap().take() {
                    self.finish_commit(result);
                } else {
                    if let GitHubState::Connected { commit_result, .. } = &mut self.github_state {
                        *commit_result = Some(arc);
                    }
                    ctx.request_repaint_after(Duration::from_millis(300));
                }
            }
        }

        // Auto-commit: dirty && idle for AUTO_COMMIT_SECS
        let should_auto_commit = matches!(
            &self.github_state,
            GitHubState::Connected {
                dirty: true,
                committing: false,
                commit_result: None,
                last_edit,
                ..
            } if last_edit.elapsed() >= Duration::from_secs(AUTO_COMMIT_SECS)
        );
        if should_auto_commit {
            self.spawn_commit("auto-commit");
        }

        // Poll merge result
        let merge_done =
            if let GitHubState::Connected { merge_pending, .. } = &mut self.github_state {
                if let Some(arc) = merge_pending.take() {
                    if let Some(result) = arc.lock().unwrap().take() {
                        Some(result)
                    } else {
                        if let GitHubState::Connected { merge_pending, .. } = &mut self.github_state
                        {
                            *merge_pending = Some(arc);
                        }
                        ctx.request_repaint_after(Duration::from_millis(300));
                        None
                    }
                } else {
                    None
                }
            } else {
                None
            };
        if let Some(result) = merge_done {
            self.finish_merge(result);
        }

        // Poll push result (native only)
        #[cfg(not(target_arch = "wasm32"))]
        if let GitHubState::Connected { push_result, .. } = &mut self.github_state {
            if let Some(arc) = push_result.take() {
                if let Some(result) = arc.lock().unwrap().take() {
                    self.finish_push(result);
                } else {
                    if let GitHubState::Connected { push_result, .. } = &mut self.github_state {
                        *push_result = Some(arc);
                    }
                    ctx.request_repaint_after(Duration::from_millis(300));
                }
            }
        }
    }

    fn spawn_poll(&mut self) {
        let Some(device) = self.gh_device.clone() else { return };
        if self.gh_poll_result.is_some() {
            return;
        }
        let cell = Arc::new(Mutex::new(None::<Result<github::PollResult, String>>));
        let cell_clone = Arc::clone(&cell);
        let interval = self.gh_poll_interval;
        #[cfg(target_arch = "wasm32")]
        wasm_bindgen_futures::spawn_local(async move {
            gloo_timers::future::sleep(Duration::from_secs(interval as u64)).await;
            let result = github::device_flow_poll(github::CLIENT_ID, &device.device_code).await;
            *cell_clone.lock().unwrap() = Some(result);
        });
        #[cfg(not(target_arch = "wasm32"))]
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_secs(interval as u64));
            let result = github::device_flow_poll(github::CLIENT_ID, &device.device_code);
            *cell_clone.lock().unwrap() = Some(result);
        });
        self.gh_poll_result = Some(cell);
    }

    fn connect_to_repo(&mut self, full_name: &str, branch: &str) {
        let (owner, repo_name) = full_name.split_once('/').unwrap_or(("", full_name));
        #[cfg(target_arch = "wasm32")]
        let existing = github::load_config().unwrap_or_default();
        #[cfg(not(target_arch = "wasm32"))]
        let existing = github::load_config(&self.project_path).unwrap_or_default();

        let cfg = GitHubConfig {
            token: self.gh_authed_token.clone(),
            owner: owner.to_string(),
            repo: repo_name.to_string(),
            dev_branch: if branch.is_empty() { "dev".into() } else { branch.to_string() },
            ..existing
        };

        #[cfg(target_arch = "wasm32")]
        {
            github::save_config(&cfg);
            if let Some(w) = web_sys::window() {
                w.location().reload().ok();
            }
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            github::save_config(&self.project_path, &cfg);
            let clone_path = self.project_path.join(".timeline_git");
            let dv = self.data_version;
            self.github_state = GitHubState::Connected {
                config: cfg,
                file_sha: String::new(),
                dirty: true,
                last_edit: web_time::Instant::now(),
                last_committed_data_version: dv.wrapping_sub(1),
                committing: false,
                commit_result: None,
                merge_pending: None,
                last_error: None,
                conflict_url: None,
                clone_path,
                needs_push: false,
                pushing: false,
                push_result: None,
            };
            self.show_github_setup = false;
        }
    }

    fn finish_commit(&mut self, result: Result<String, String>) {
        if let GitHubState::Connected {
            file_sha,
            dirty,
            committing,
            last_committed_data_version,
            last_error,
            #[cfg(not(target_arch = "wasm32"))]
            needs_push,
            ..
        } = &mut self.github_state
        {
            match result {
                Ok(new_sha) => {
                    *file_sha = new_sha;
                    *dirty = false;
                    *last_committed_data_version = self.data_version;
                    *last_error = None;
                    #[cfg(not(target_arch = "wasm32"))]
                    { *needs_push = true; }
                }
                Err(e) => {
                    *last_error = Some(format!("Commit failed: {e}"));
                    self.gh_pending_branch = None; // abort pending switch on commit failure
                }
            }
            *committing = false;
        }
        if let Some(new_branch) = self.gh_pending_branch.take() {
            self.apply_branch_switch(new_branch);
        }
        if self.gh_pending_merge {
            self.gh_pending_merge = false;
            self.spawn_merge();
        }
    }

    fn apply_branch_switch(&mut self, new_branch: String) {
        #[cfg(not(target_arch = "wasm32"))]
        if let GitHubState::Connected { clone_path, .. } = &self.github_state {
            let cp = clone_path.clone();
            let b = new_branch.clone();
            std::thread::spawn(move || { github::switch_branch(&cp, &b).ok(); });
        }
        if let GitHubState::Connected { config, .. } = &mut self.github_state {
            config.dev_branch = new_branch;
            #[cfg(target_arch = "wasm32")]
            github::save_config(config);
            #[cfg(not(target_arch = "wasm32"))]
            {
                let path = self.project_path.clone();
                github::save_config(&path, config);
            }
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn finish_push(&mut self, result: Result<(), String>) {
        if let GitHubState::Connected { pushing, needs_push, last_error, .. } = &mut self.github_state {
            *pushing = false;
            match result {
                Ok(()) => { *needs_push = false; *last_error = None; }
                Err(e) => { *last_error = Some(format!("Push failed: {e}")); }
            }
        }
    }

    fn finish_merge(&mut self, result: Result<MergeResult, String>) {
        let (owner, repo, branch, workflow_id, token) =
            if let GitHubState::Connected { config, .. } = &self.github_state {
                (
                    config.owner.clone(),
                    config.repo.clone(),
                    config.dev_branch.clone(),
                    config.workflow_id.clone(),
                    config.token.clone(),
                )
            } else {
                return;
            };

        match result {
            Ok(MergeResult::Success) | Ok(MergeResult::UpToDate) | Ok(MergeResult::BaseMissing) => {
                if let GitHubState::Connected { last_error, conflict_url, .. } = &mut self.github_state {
                    *last_error = None;
                    *conflict_url = None;
                }
                if !workflow_id.is_empty() {
                    #[cfg(target_arch = "wasm32")]
                    wasm_bindgen_futures::spawn_local(async move {
                        github::dispatch_workflow(&token, &owner, &repo, &workflow_id, "main")
                            .await
                            .ok();
                    });
                    #[cfg(not(target_arch = "wasm32"))]
                    std::thread::spawn(move || {
                        github::dispatch_workflow(&token, &owner, &repo, &workflow_id, "main").ok();
                    });
                }
            }
            Ok(MergeResult::Conflict) => {
                let url = format!("https://github.com/{owner}/{repo}/compare/main...{branch}");
                #[cfg(target_arch = "wasm32")]
                if let Some(w) = web_sys::window() {
                    w.open_with_url_and_target(&url, "_blank").ok();
                }
                if let GitHubState::Connected { last_error, conflict_url, .. } = &mut self.github_state {
                    *last_error = Some("Merge conflict — resolve on GitHub then merge again.".into());
                    *conflict_url = Some(url);
                }
            }
            Err(e) => {
                if let GitHubState::Connected { last_error, .. } = &mut self.github_state {
                    *last_error = Some(format!("Merge failed: {e}"));
                }
            }
        }
    }

    // ── Mutation hook ──────────────────────────────────────────────────────────

    pub(super) fn on_data_mutated(&mut self) {
        if let GitHubState::Connected {
            dirty,
            last_edit,
            last_committed_data_version,
            ..
        } = &mut self.github_state
        {
            if self.data_version != *last_committed_data_version {
                *dirty = true;
                *last_edit = web_time::Instant::now();
            }
        }
        #[cfg(target_arch = "wasm32")]
        {
            let json = self.snapshot_json();
            github::save_snapshot_backup(&json, self.data_version);
        }
    }

    // ── Async spawn helpers ────────────────────────────────────────────────────

    pub(super) fn spawn_commit(&mut self, message: &str) {
        let GitHubState::Connected {
            config,
            file_sha,
            committing,
            ..
        } = &mut self.github_state
        else {
            return;
        };
        if *committing {
            return;
        }

        let token = config.token.clone();
        let owner = config.owner.clone();
        let repo = config.repo.clone();
        let branch = config.dev_branch.clone();
        #[allow(unused_variables)]
        let sha = file_sha.clone();
        let json = self.snapshot_json();
        let msg = message.to_string();

        // Stable project identity — stored separately, survives disconnect/reconnect
        #[cfg(target_arch = "wasm32")]
        let project_id = github::load_or_create_project_id();
        #[cfg(not(target_arch = "wasm32"))]
        let project_id = github::load_or_create_project_id(&self.project_path);
        let project_name = format!("{owner}/{repo}");

        let cell = Arc::new(Mutex::new(None::<Result<String, String>>));
        let cell_clone = Arc::clone(&cell);

        #[cfg(target_arch = "wasm32")]
        wasm_bindgen_futures::spawn_local(async move {
            use crate::snapshot::ProjectSnapshot;
            if let Err(e) = github::check_or_init_meta(
                &token, &owner, &repo, &branch, &project_id, &project_name,
            ).await {
                *cell_clone.lock().unwrap() = Some(Err(e));
                return;
            }
            // Fetch current remote data.json and merge before committing
            let (commit_json, current_sha) = match github::fetch_file(
                &token, &owner, &repo, "data.json", &branch,
            ).await {
                Ok((remote_json, remote_sha)) => {
                    let local_snap = ProjectSnapshot::from_ndjson(&json).unwrap_or_default();
                    let remote_snap = ProjectSnapshot::from_ndjson(&remote_json).unwrap_or_default();
                    let merged = ProjectSnapshot::merge(local_snap, remote_snap).to_ndjson();
                    (merged, remote_sha)
                }
                Err(_) => (json, sha), // 404 or network error: commit local as-is
            };
            let result = github::commit_file(
                &token, &owner, &repo, "data.json", &branch, &current_sha, &commit_json, &msg,
            )
            .await;
            *cell_clone.lock().unwrap() = Some(result);
        });

        #[cfg(not(target_arch = "wasm32"))]
        {
            let clone_path = if let GitHubState::Connected { clone_path, .. } = &self.github_state {
                clone_path.clone()
            } else {
                return;
            };
            std::thread::spawn(move || {
                let result = github::clone_or_init(&token, &owner, &repo, &branch, &clone_path)
                    .and_then(|()| github::check_or_init_meta(&clone_path, &project_id, &project_name))
                    .and_then(|()| github::local_commit(&clone_path, &json, &msg))
                    .map(|_| String::new());
                *cell_clone.lock().unwrap() = Some(result);
            });
        }

        if let GitHubState::Connected { committing, commit_result, .. } = &mut self.github_state {
            *committing = true;
            *commit_result = Some(cell);
        }
    }

    /// Push local commits to GitHub (native only; WASM commits directly via API).
    /// Fetches the remote data.json, merges at the application level (no git conflicts),
    /// commits the result, then pushes.
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn spawn_push(&mut self) {
        let (token, owner, repo, branch, clone_path) =
                if let GitHubState::Connected { config, clone_path, pushing, .. } = &mut self.github_state {
                    if *pushing { return; }
                    (config.token.clone(), config.owner.clone(), config.repo.clone(), config.dev_branch.clone(), clone_path.clone())
                } else {
                    return;
                };

            let cell = Arc::new(Mutex::new(None::<Result<(), String>>));
            let cell_clone = Arc::clone(&cell);
            std::thread::spawn(move || {
                use crate::snapshot::ProjectSnapshot;
                let result = (|| {
                    // Save local data.json content BEFORE any reset
                    let local_json = std::fs::read_to_string(clone_path.join("data.json"))
                        .unwrap_or_default();
                    // Fetch remote; updates refs/remotes/origin/{branch}
                    let remote_data = github::fetch_remote_data(&token, &owner, &repo, &branch, &clone_path)?;
                    // Reset local HEAD to remote so push is fast-forward
                    if remote_data.is_some() {
                        github::reset_to_remote(&branch, &clone_path)?;
                    }
                    // Application-level merge using saved local + fetched remote
                    let merged_json = match remote_data {
                        None => local_json,
                        Some(remote_json) => {
                            let local_snap = ProjectSnapshot::from_ndjson(&local_json).unwrap_or_default();
                            let remote_snap = ProjectSnapshot::from_ndjson(&remote_json).unwrap_or_default();
                            ProjectSnapshot::merge(local_snap, remote_snap).to_ndjson()
                        }
                    };
                    // Commit merged result on top of (now up-to-date) local HEAD
                    github::local_commit(&clone_path, &merged_json, "sync: merge remote changes")?;
                    github::push_branch(&token, &owner, &repo, &branch, &clone_path)
                })();
                *cell_clone.lock().unwrap() = Some(result);
            });

            if let GitHubState::Connected { pushing, push_result, .. } = &mut self.github_state {
                *pushing = true;
                *push_result = Some(cell);
            }
    }

    pub(super) fn spawn_merge(&mut self) {
        let GitHubState::Connected { config, merge_pending, .. } = &mut self.github_state else { return };
        if merge_pending.is_some() { return; }

        let token = config.token.clone();
        let owner = config.owner.clone();
        let repo = config.repo.clone();
        let branch = config.dev_branch.clone();
        #[cfg(not(target_arch = "wasm32"))]
        let clone_path = if let GitHubState::Connected { clone_path, .. } = &self.github_state {
            clone_path.clone()
        } else { return };

        let cell = Arc::new(Mutex::new(None::<Result<MergeResult, String>>));
        let cell_clone = Arc::clone(&cell);
        #[cfg(target_arch = "wasm32")]
        wasm_bindgen_futures::spawn_local(async move {
            let result = match github::merge_branches(&token, &owner, &repo, "main", &branch).await {
                Ok(MergeResult::BaseMissing) =>
                    github::create_branch(&token, &owner, &repo, "main", &branch).await
                        .map(|()| MergeResult::Success),
                r => r,
            };
            *cell_clone.lock().unwrap() = Some(result);
        });
        #[cfg(not(target_arch = "wasm32"))]
        std::thread::spawn(move || {
            let result = match github::merge_branches(&token, &owner, &repo, "main", &branch) {
                Ok(MergeResult::BaseMissing) =>
                    github::create_branch(&token, &owner, &repo, "main", &branch, &clone_path)
                        .map(|()| MergeResult::Success),
                r => r,
            };
            *cell_clone.lock().unwrap() = Some(result);
        });

        if let GitHubState::Connected { merge_pending, .. } = &mut self.github_state {
            *merge_pending = Some(cell);
        }
    }

    // ── UI ─────────────────────────────────────────────────────────────────────

    pub(super) fn github_bottom_bar(&mut self, ctx: &egui::Context) {
        let visible = !matches!(&self.github_state, GitHubState::NeedsSetup)
            || matches!(&self.github_state, GitHubState::NeedsSetup);
        if !visible { return; }

        egui::TopBottomPanel::bottom("github_bar")
            .resizable(false)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    self.github_bar_contents(ui);
                });
            });
    }

    fn github_bar_contents(&mut self, ui: &mut egui::Ui) {
        match &self.github_state {
            GitHubState::NeedsSetup => {
                if ui.small_button("🔗 Connect GitHub").on_hover_text("Connect to GitHub for collaborative editing").clicked() {
                    self.show_github_setup = true;
                }
            }
            GitHubState::Connected {
                config, dirty, committing, merge_pending,
                last_error, conflict_url, ..
            } => {
                let dirty = *dirty;
                let committing = *committing;
                let merge_busy = merge_pending.is_some();
                let branch = config.dev_branch.clone();
                let owner = config.owner.clone();
                let repo = config.repo.clone();
                let workflow_id = config.workflow_id.clone();
                let token = config.token.clone();
                let read_only = token.is_empty();
                let err = last_error.clone();
                let conflict_url = conflict_url.clone();

                #[cfg(not(target_arch = "wasm32"))]
                let (needs_push, pushing) = if let GitHubState::Connected { needs_push, pushing, .. } = &self.github_state {
                    (*needs_push, *pushing)
                } else { (false, false) };

                // ── Repo label ────────────────────────────────────────────────
                let repo_url = format!("https://github.com/{owner}/{repo}/tree/{branch}");
                let repo_label = if read_only {
                    format!("{owner}/{repo} (read-only)")
                } else {
                    #[cfg(target_arch = "wasm32")]
                    { format!("{owner}/{branch}") }
                    #[cfg(not(target_arch = "wasm32"))]
                    {
                        if dirty { format!("● {owner}/{branch}") }
                        else if needs_push { format!("↑ {owner}/{branch}") }
                        else { format!("{owner}/{branch}") }
                    }
                };
                ui.hyperlink_to(repo_label, &repo_url)
                    .on_hover_text("Open branch on GitHub");

                if !read_only {
                    ui.separator();

                    // ── Save / Push ───────────────────────────────────────────
                    #[cfg(target_arch = "wasm32")]
                    {
                        if ui
                            .add_enabled(!committing, egui::Button::new(if dirty { "● Save" } else { "✓ Saved" }))
                            .on_hover_text(if dirty { "Commit to GitHub" } else { "No unsaved changes" })
                            .clicked()
                        {
                            self.spawn_commit("manual commit");
                        }
                        if committing { ui.spinner(); }
                    }
                    #[cfg(not(target_arch = "wasm32"))]
                    {
                        let push_label = if needs_push { "↑ Push" } else { "✓ Synced" };
                        let push_hint = if needs_push { "Push local commits to GitHub" } else { "Nothing to push" };
                        if ui
                            .add_enabled(!pushing && !committing, egui::Button::new(push_label))
                            .on_hover_text(push_hint)
                            .clicked()
                        {
                            if dirty { self.spawn_commit("pre-push commit"); }
                            self.spawn_push();
                        }
                        if pushing || committing { ui.spinner(); }
                    }

                    ui.separator();

                    // ── Publish (merge → main + optional workflow dispatch) ────
                    let publish_hint = if workflow_id.is_empty() {
                        "Merge dev branch into main"
                    } else {
                        "Merge dev branch into main and rebuild GitHub Pages"
                    };
                    if ui
                        .add_enabled(!merge_busy && !committing, egui::Button::new("⬆ Publish"))
                        .on_hover_text(publish_hint)
                        .clicked()
                    {
                        if dirty {
                            self.gh_pending_merge = true;
                            self.spawn_commit("pre-publish commit");
                        } else {
                            self.spawn_merge();
                        }
                    }
                    if merge_busy { ui.spinner(); }
                }

                ui.separator();
                if ui.small_button("⚙").on_hover_text("GitHub settings").clicked() {
                    if let GitHubState::Connected { config, .. } = &self.github_state {
                        self.gh_branch_input = config.dev_branch.clone();
                    }
                    self.show_github_setup = true;
                }

                // ── Error / conflict ──────────────────────────────────────────
                if let Some(url) = conflict_url {
                    ui.separator();
                    let conflict_url_c = url.clone();
                    if ui.small_button("🔀 Resolve conflict").on_hover_text("Open GitHub compare view").clicked() {
                        #[cfg(target_arch = "wasm32")]
                        if let Some(w) = web_sys::window() {
                            w.open_with_url_and_target(&conflict_url_c, "_blank").ok();
                        }
                        #[cfg(not(target_arch = "wasm32"))]
                        open_url(&conflict_url_c);
                        if let GitHubState::Connected { conflict_url, .. } = &mut self.github_state {
                            *conflict_url = None;
                        }
                    }
                } else if let Some(e) = err {
                    ui.separator();
                    let first_line = e.lines().next().unwrap_or(&e);
                    let summary = if first_line.len() > 55 {
                        format!("⚠ {}…", &first_line[..55])
                    } else {
                        format!("⚠ {first_line}")
                    };
                    ui.colored_label(egui::Color32::RED, &summary);
                    let popup_id = ui.make_persistent_id("gh_err_popup");
                    let btn = ui.small_button("▼");
                    if btn.clicked() {
                        ui.memory_mut(|m| m.toggle_popup(popup_id));
                    }
                    egui::popup_below_widget(ui, popup_id, &btn, egui::PopupCloseBehavior::CloseOnClickOutside, |ui| {
                        ui.set_min_width(400.0);
                        egui::ScrollArea::vertical().max_height(200.0).show(ui, |ui| {
                            ui.add(
                                egui::TextEdit::multiline(&mut e.as_str())
                                    .desired_width(f32::INFINITY)
                                    .font(egui::TextStyle::Monospace),
                            );
                        });
                    });
                    ui.separator();
                    if ui.small_button("✕").on_hover_text("Dismiss").clicked() {
                        if let GitHubState::Connected { last_error, .. } = &mut self.github_state {
                            *last_error = None;
                        }
                    }
                }
            }
        }
    }

    pub(super) fn github_setup_panel(&mut self, ctx: &egui::Context) {
        if !self.show_github_setup {
            return;
        }
        let mut open = true;
        egui::Window::new("GitHub Connection")
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .open(&mut open)
            .show(ctx, |ui| {
                ui.set_min_width(420.0);
                self.github_setup_contents(ui);
            });
        if !open { self.show_github_setup = false; }
    }

    fn github_setup_contents(&mut self, ui: &mut egui::Ui) {
        // ── Connected: show settings & disconnect ─────────────────────────────
        if matches!(&self.github_state, GitHubState::Connected { .. }) {
            let (owner, repo, branch) = if let GitHubState::Connected { config, .. } = &self.github_state {
                (config.owner.clone(), config.repo.clone(), config.dev_branch.clone())
            } else { unreachable!() };

            ui.heading("GitHub Settings");
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.label("Repository:");
                ui.strong(format!("{owner}/{repo}"));
                if ui.small_button("Change").on_hover_text("Switch to a different repository").clicked() {
                    let token = if let GitHubState::Connected { config, .. } = &self.github_state {
                        config.token.clone()
                    } else { String::new() };
                    self.gh_authed_token = token.clone();
                    self.github_state = GitHubState::NeedsSetup;
                    // Reload repo list if stale
                    if self.gh_repos.is_empty() || self.gh_repos_result.is_none() {
                        let lc = std::sync::Arc::new(std::sync::Mutex::new(None::<Result<Vec<github::RepoSummary>, String>>));
                        let lc2 = std::sync::Arc::clone(&lc);
                        #[cfg(target_arch = "wasm32")]
                        wasm_bindgen_futures::spawn_local(async move {
                            *lc2.lock().unwrap() = Some(github::list_user_repos(&token).await);
                        });
                        #[cfg(not(target_arch = "wasm32"))]
                        std::thread::spawn(move || {
                            *lc2.lock().unwrap() = Some(github::list_user_repos(&token));
                        });
                        self.gh_repos_result = Some(lc);
                        self.gh_repos.clear();
                    }
                }
            });
            let dirty = matches!(&self.github_state, GitHubState::Connected { dirty: true, .. });
            ui.horizontal(|ui| {
                ui.label("Dev branch:");
                ui.add(egui::TextEdit::singleline(&mut self.gh_branch_input).desired_width(120.0));
                let changed = self.gh_branch_input != branch && !self.gh_branch_input.is_empty();
                let busy = matches!(&self.github_state, GitHubState::Connected { committing: true, .. });
                if ui.add_enabled(changed && !busy, egui::Button::new("Switch"))
                    .on_hover_text(if dirty { "Commits current changes then switches branch" } else { "Switch to this branch" })
                    .clicked()
                {
                    let new_branch = self.gh_branch_input.clone();
                    if dirty {
                        self.gh_pending_branch = Some(new_branch);
                        self.spawn_commit("pre-branch-switch");
                    } else {
                        self.apply_branch_switch(new_branch);
                    }
                    self.show_github_setup = false;
                }
            });
            ui.add_space(8.0);
            self.github_setup_advanced(ui);
            ui.add_space(8.0);
            ui.separator();
            if ui.small_button("Disconnect").clicked() {
                #[cfg(target_arch = "wasm32")]
                github::clear_config();
                #[cfg(not(target_arch = "wasm32"))]
                github::clear_config(&self.project_path);
                self.github_state = GitHubState::NeedsSetup;
                self.show_github_setup = false;
            }
            return;
        }

        // ── Phase A: device code displayed ────────────────────────────────────
        if let Some(device) = self.gh_device.clone() {
            ui.heading("Authorize on GitHub");
            ui.add_space(8.0);
            ui.label("1. Open the link below and enter this code:");
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                let code = egui::RichText::new(&device.user_code).monospace().size(30.0).strong();
                ui.label(code);
                if ui.small_button("Copy").clicked() {
                    ui.output_mut(|o| o.copied_text = device.user_code.clone());
                }
            });
            ui.add_space(4.0);
            ui.hyperlink_to(&device.verification_uri, &device.verification_uri);
            ui.add_space(8.0);
            ui.horizontal(|ui| { ui.spinner(); ui.label("Waiting for authorization…"); });
            ui.add_space(6.0);
            if ui.button("Cancel").clicked() {
                self.gh_device = None;
                self.gh_poll_result = None;
            }
            return;
        }

        // ── Phase B: authenticated, pick or create repo ───────────────────────
        if !self.gh_authed_token.is_empty() {
            let login = self.gh_authed_login.clone();
            if login.is_empty() {
                ui.horizontal(|ui| { ui.spinner(); ui.label("Loading…"); });
            } else {
                ui.heading(format!("Logged in as {login}"));
            }
            ui.add_space(6.0);

            let repos_loading = self.gh_repos.is_empty() && self.gh_repos_result.is_some();
            if repos_loading {
                ui.horizontal(|ui| { ui.spinner(); ui.label("Loading repositories…"); });
            } else if !self.gh_repos.is_empty() {
                ui.label("Select a repository:");

                // Search filter
                ui.horizontal(|ui| {
                    ui.label("🔍");
                    ui.text_edit_singleline(&mut self.gh_repo_search)
                        .on_hover_text("Filter repositories");
                });

                let search = self.gh_repo_search.to_lowercase();
                egui::ScrollArea::vertical()
                    .id_salt("gh_repo_list")
                    .max_height(160.0)
                    .show(ui, |ui| {
                        let repos = self.gh_repos.clone();
                        let branch = self.gh_setup_branch.clone();
                        for r in repos.iter().filter(|r| search.is_empty() || r.full_name.to_lowercase().contains(&search)) {
                            let icon = if r.private { "🔒" } else { "📂" };
                            if ui.selectable_label(false, format!("{icon} {}", r.full_name)).clicked() {
                                let b = if branch.is_empty() { "dev".into() } else { branch.clone() };
                                self.connect_to_repo(&r.full_name.clone(), &b);
                            }
                        }
                    });
                ui.add_space(4.0);
            }

            ui.horizontal(|ui| {
                ui.label("Branch:");
                ui.text_edit_singleline(&mut self.gh_setup_branch)
                    .on_hover_text("Leave empty to use the repository's default branch");
            });

            ui.separator();
            ui.label("Or create a new repository:");
            ui.horizontal(|ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut self.gh_new_repo_name)
                        .hint_text("repository-name")
                        .desired_width(180.0),
                );
                ui.checkbox(&mut self.gh_new_repo_private, "Private");
                let busy = self.gh_create_result.is_some();
                if ui.add_enabled(!busy && !self.gh_new_repo_name.is_empty(), egui::Button::new("Create & connect")).clicked() {
                    let token = self.gh_authed_token.clone();
                    let name = self.gh_new_repo_name.clone();
                    let private = self.gh_new_repo_private;
                    let cell = Arc::new(Mutex::new(None::<Result<github::RepoSummary, String>>));
                    let cc = Arc::clone(&cell);
                    #[cfg(target_arch = "wasm32")]
                    wasm_bindgen_futures::spawn_local(async move {
                        *cc.lock().unwrap() = Some(github::create_repo(&token, &name, private).await);
                    });
                    #[cfg(not(target_arch = "wasm32"))]
                    std::thread::spawn(move || {
                        *cc.lock().unwrap() = Some(github::create_repo(&token, &name, private));
                    });
                    self.gh_create_result = Some(cell);
                }
                if self.gh_create_result.is_some() { ui.spinner(); }
            });

            if !self.gh_setup_error.is_empty() {
                ui.add_space(4.0);
                ui.colored_label(egui::Color32::RED, &self.gh_setup_error);
            }

            ui.add_space(6.0);
            if ui.small_button("← Log out").clicked() {
                self.gh_authed_token.clear();
                self.gh_authed_login.clear();
                self.gh_repos.clear();
                self.gh_repos_result = None;
                self.gh_setup_error.clear();
            }
            return;
        }

        // ── Phase C: not logged in ────────────────────────────────────────────
        ui.heading("Connect to GitHub");
        ui.add_space(6.0);

        if !self.gh_setup_error.is_empty() {
            ui.colored_label(egui::Color32::RED, &self.gh_setup_error);
            ui.add_space(4.0);
        }

        // WASM: GitHub OAuth endpoints block CORS — use Personal Access Token instead.
        #[cfg(target_arch = "wasm32")]
        {
            ui.label("Personal Access Token:");
            ui.add_space(2.0);
            let pat_resp = ui.add(
                egui::TextEdit::singleline(&mut self.gh_pat_input)
                    .password(true)
                    .hint_text("ghp_…")
                    .desired_width(300.0),
            );
            ui.add_space(4.0);
            ui.hyperlink_to(
                "Create a token (repo scope)",
                "https://github.com/settings/tokens/new?scopes=repo&description=Timeline",
            );
            ui.add_space(6.0);
            let busy = self.gh_login_result.is_some() || self.gh_repos_result.is_some();
            let can_connect = !self.gh_pat_input.is_empty() && !busy;
            if ui.add_enabled(can_connect, egui::Button::new("🔑 Connect")).clicked()
                || (pat_resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) && can_connect)
            {
                self.gh_setup_error.clear();
                let token = self.gh_pat_input.clone();
                let t2 = token.clone();
                let lc = Arc::new(Mutex::new(None::<Result<String, String>>));
                let lc2 = Arc::clone(&lc);
                wasm_bindgen_futures::spawn_local(async move {
                    *lc2.lock().unwrap() = Some(github::verify_token(&t2).await);
                });
                self.gh_login_result = Some(lc);
                let rc = Arc::new(Mutex::new(None::<Result<Vec<github::RepoSummary>, String>>));
                let rc2 = Arc::clone(&rc);
                wasm_bindgen_futures::spawn_local(async move {
                    *rc2.lock().unwrap() = Some(github::list_user_repos(&token).await);
                });
                self.gh_repos_result = Some(rc);
                self.gh_authed_token = self.gh_pat_input.clone();
                // Persist token so it survives a page reload
                let mut cfg = github::load_config().unwrap_or_default();
                cfg.token = self.gh_pat_input.clone();
                github::save_config(&cfg);
                self.gh_pat_input.clear();
            }
            if busy { ui.horizontal(|ui| { ui.spinner(); ui.label("Verifying…"); }); }
        }

        // Native: device flow works fine (no CORS restrictions).
        #[cfg(not(target_arch = "wasm32"))]
        {
            let starting = self.gh_start_result.is_some();
            if github::CLIENT_ID.is_empty() {
                ui.colored_label(egui::Color32::YELLOW, "⚠ Build with GITHUB_CLIENT_ID=… to enable login.");
                ui.add_space(4.0);
            }
            if ui
                .add_enabled(!github::CLIENT_ID.is_empty() && !starting, egui::Button::new("🔑 Login with GitHub"))
                .on_hover_text("Opens GitHub device authorization — no password stored")
                .clicked()
            {
                self.gh_setup_error.clear();
                let cell = Arc::new(Mutex::new(None::<Result<github::DeviceCodeResponse, String>>));
                let cc = Arc::clone(&cell);
                std::thread::spawn(move || {
                    *cc.lock().unwrap() = Some(github::device_flow_start(github::CLIENT_ID));
                });
                self.gh_start_result = Some(cell);
            }
            if starting {
                ui.horizontal(|ui| { ui.spinner(); ui.label("Connecting…"); });
            }
        }
    }

    fn github_setup_advanced(&mut self, ui: &mut egui::Ui) {
        let stored_workflow = if let GitHubState::Connected { config, .. } = &self.github_state {
            config.workflow_id.clone()
        } else {
            #[cfg(target_arch = "wasm32")]
            { github::load_config().unwrap_or_default().workflow_id }
            #[cfg(not(target_arch = "wasm32"))]
            { github::load_config(&self.project_path).unwrap_or_default().workflow_id }
        };
        // Default to pages.yml if never configured
        let current_workflow = if stored_workflow.is_empty() { "pages.yml".into() } else { stored_workflow };

        let mut workflow_id = current_workflow.clone();
        ui.label("GitHub Pages workflow (leave empty to disable):");
        ui.text_edit_singleline(&mut workflow_id).on_hover_text("e.g. pages.yml — triggered automatically on Publish");

        if workflow_id != current_workflow {
            if let GitHubState::Connected { config, .. } = &mut self.github_state {
                config.workflow_id = workflow_id.clone();
            }
            #[cfg(target_arch = "wasm32")]
            {
                let mut cfg = github::load_config().unwrap_or_default();
                cfg.workflow_id = workflow_id;
                github::save_config(&cfg);
            }
            #[cfg(not(target_arch = "wasm32"))]
            {
                let mut cfg = github::load_config(&self.project_path).unwrap_or_default();
                cfg.workflow_id = workflow_id;
                github::save_config(&self.project_path, &cfg);
            }
        }
    }
}

/// Open a URL in the default browser (native only).
#[cfg(not(target_arch = "wasm32"))]
fn open_url(url: &str) {
    #[cfg(target_os = "linux")]
    { std::process::Command::new("xdg-open").arg(url).spawn().ok(); }
    #[cfg(target_os = "macos")]
    { std::process::Command::new("open").arg(url).spawn().ok(); }
    #[cfg(target_os = "windows")]
    { std::process::Command::new("cmd").args(["/c", "start", "", url]).spawn().ok(); }
}
