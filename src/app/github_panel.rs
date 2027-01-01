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
            dev_branch: if branch.is_empty() { "main".into() } else { branch.to_string() },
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
                }
            }
            *committing = false;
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
        let (owner, repo, branch, auto_deploy, workflow_id, token) =
            if let GitHubState::Connected { config, .. } = &self.github_state {
                (
                    config.owner.clone(),
                    config.repo.clone(),
                    config.dev_branch.clone(),
                    config.auto_deploy,
                    config.workflow_id.clone(),
                    config.token.clone(),
                )
            } else {
                return;
            };

        match result {
            Ok(MergeResult::Success) | Ok(MergeResult::UpToDate) => {
                if let GitHubState::Connected { last_error, .. } = &mut self.github_state {
                    *last_error = None;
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
                #[cfg(not(target_arch = "wasm32"))]
                { let _ = url; }
                if let GitHubState::Connected { last_error, .. } = &mut self.github_state {
                    *last_error = Some("Merge conflict — open the GitHub compare link to resolve.".into());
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
        let sha = file_sha.clone();
        let json = self.snapshot_json();
        let msg = message.to_string();

        let cell = Arc::new(Mutex::new(None::<Result<String, String>>));
        let cell_clone = Arc::clone(&cell);

        #[cfg(target_arch = "wasm32")]
        wasm_bindgen_futures::spawn_local(async move {
            let result = github::commit_file(
                &token, &owner, &repo, "data.json", &branch, &sha, &json, &msg,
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
                // Clone on first use; subsequent calls are instant (clone exists)
                let result = github::clone_or_init(&token, &owner, &repo, &branch, &clone_path)
                    .and_then(|()| github::local_commit(&clone_path, &json, &msg))
                    .map(|_| String::new()); // sha unused on native
                *cell_clone.lock().unwrap() = Some(result);
            });
        }

        if let GitHubState::Connected { committing, commit_result, .. } = &mut self.github_state {
            *committing = true;
            *commit_result = Some(cell);
        }
    }

    /// Push local commits to GitHub (native only; WASM commits directly via API).
    pub(super) fn spawn_push(&mut self) {
        #[cfg(target_arch = "wasm32")]
        { return; }

        #[cfg(not(target_arch = "wasm32"))]
        {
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
                *cell_clone.lock().unwrap() = Some(github::push_branch(&token, &owner, &repo, &branch, &clone_path));
            });

            if let GitHubState::Connected { pushing, push_result, .. } = &mut self.github_state {
                *pushing = true;
                *push_result = Some(cell);
            }
        }
    }

    pub(super) fn spawn_merge(&mut self) {
        let GitHubState::Connected { config, merge_pending, .. } = &mut self.github_state else { return };
        if merge_pending.is_some() { return; }

        let token = config.token.clone();
        let owner = config.owner.clone();
        let repo = config.repo.clone();
        let branch = config.dev_branch.clone();

        let cell = Arc::new(Mutex::new(None::<Result<MergeResult, String>>));
        let cell_clone = Arc::clone(&cell);
        #[cfg(target_arch = "wasm32")]
        wasm_bindgen_futures::spawn_local(async move {
            let result = github::merge_branches(&token, &owner, &repo, "main", &branch).await;
            *cell_clone.lock().unwrap() = Some(result);
        });
        #[cfg(not(target_arch = "wasm32"))]
        std::thread::spawn(move || {
            let result = github::merge_branches(&token, &owner, &repo, "main", &branch);
            *cell_clone.lock().unwrap() = Some(result);
        });

        if let GitHubState::Connected { merge_pending, .. } = &mut self.github_state {
            *merge_pending = Some(cell);
        }
    }

    // ── UI ─────────────────────────────────────────────────────────────────────

    pub(super) fn github_status_bar(&mut self, ui: &mut egui::Ui) {
        match &self.github_state {
            GitHubState::NeedsSetup => {
                if ui.small_button("🔗 GitHub").on_hover_text("Connect to GitHub").clicked() {
                    self.show_github_setup = true;
                }
            }
            GitHubState::Connected {
                config,
                dirty,
                committing,
                merge_pending,
                last_error,
                ..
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

                #[cfg(not(target_arch = "wasm32"))]
                let (needs_push, pushing) = if let GitHubState::Connected { needs_push, pushing, .. } = &self.github_state {
                    (*needs_push, *pushing)
                } else { (false, false) };

                if ui.small_button("⚙").on_hover_text("GitHub settings").clicked() {
                    self.show_github_setup = true;
                }

                if !read_only {
                    ui.separator();
                    if ui
                        .add_enabled(!merge_busy && !committing, egui::Button::new("Merge → main"))
                        .on_hover_text("Merge dev branch into main on GitHub")
                        .clicked()
                    {
                        if dirty { self.spawn_commit("pre-merge commit"); }
                        self.spawn_merge();
                    }
                    if merge_busy { ui.spinner(); }
                    ui.separator();

                    // On WASM: Save = API commit. On native: Save = local commit + push.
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
                        // Push button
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

                    if !workflow_id.is_empty() {
                        ui.separator();
                        if ui.small_button("⟳").on_hover_text("Trigger GitHub Pages rebuild").clicked() {
                            let (t, o, r, w) = (token.clone(), owner.clone(), repo.clone(), workflow_id.clone());
                            #[cfg(target_arch = "wasm32")]
                            wasm_bindgen_futures::spawn_local(async move {
                                github::dispatch_workflow(&t, &o, &r, &w, "main").await.ok();
                            });
                            #[cfg(not(target_arch = "wasm32"))]
                            std::thread::spawn(move || {
                                github::dispatch_workflow(&t, &o, &r, &w, "main").ok();
                            });
                        }
                    }
                }

                ui.separator();
                ui.small(if read_only {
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
                });

                if let Some(e) = err {
                    ui.separator();
                    ui.colored_label(egui::Color32::RED, "⚠").on_hover_text(&e);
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
                                let b = if branch.is_empty() { r.default_branch.clone() } else { branch.clone() };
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
            #[cfg(target_arch = "wasm32")]
            wasm_bindgen_futures::spawn_local(async move {
                *cc.lock().unwrap() = Some(github::device_flow_start(github::CLIENT_ID).await);
            });
            #[cfg(not(target_arch = "wasm32"))]
            std::thread::spawn(move || {
                *cc.lock().unwrap() = Some(github::device_flow_start(github::CLIENT_ID));
            });
            self.gh_start_result = Some(cell);
        }
        if starting {
            ui.horizontal(|ui| { ui.spinner(); ui.label("Connecting…"); });
        }

        if let GitHubState::Connected { .. } = &self.github_state {
            ui.add_space(8.0);
            ui.separator();
            self.github_setup_advanced(ui);
        }

        ui.add_space(6.0);
        ui.separator();

        if matches!(&self.github_state, GitHubState::Connected { .. }) {
            if ui.small_button("Disconnect").clicked() {
                #[cfg(target_arch = "wasm32")]
                github::clear_config();
                #[cfg(not(target_arch = "wasm32"))]
                github::clear_config(&self.project_path);
                self.github_state = GitHubState::NeedsSetup;
                self.show_github_setup = false;
            }
        }
    }

    fn github_setup_advanced(&mut self, ui: &mut egui::Ui) {
        #[cfg(target_arch = "wasm32")]
        let mut cfg = github::load_config().unwrap_or_default();
        #[cfg(not(target_arch = "wasm32"))]
        let mut cfg = github::load_config(&self.project_path).unwrap_or_default();

        ui.checkbox(&mut cfg.auto_deploy, "Auto-deploy GitHub Pages on merge to main");
        if cfg.auto_deploy {
            ui.horizontal(|ui| {
                ui.label("Workflow file:");
                ui.text_edit_singleline(&mut cfg.workflow_id).on_hover_text("e.g. pages.yml");
            });
        }

        #[cfg(target_arch = "wasm32")]
        let saved = github::load_config().unwrap_or_default();
        #[cfg(not(target_arch = "wasm32"))]
        let saved = github::load_config(&self.project_path).unwrap_or_default();

        if cfg.auto_deploy != saved.auto_deploy || cfg.workflow_id != saved.workflow_id {
            #[cfg(target_arch = "wasm32")]
            github::save_config(&cfg);
            #[cfg(not(target_arch = "wasm32"))]
            github::save_config(&self.project_path, &cfg);
        }
    }
}
