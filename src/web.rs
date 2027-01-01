use wasm_bindgen::JsCast;
use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::JsFuture;
use web_sys::{HtmlCanvasElement, Response};

use crate::app::App;
use crate::snapshot::ProjectSnapshot;

fn set_status(text: &str) {
    if let Some(doc) = web_sys::window().and_then(|w| w.document()) {
        if let Some(el) = doc.get_element_by_id("status") {
            el.set_text_content(Some(text));
        }
    }
}

fn hide_status() {
    if let Some(doc) = web_sys::window().and_then(|w| w.document()) {
        if let Some(el) = doc.get_element_by_id("status") {
            let _ = el.set_attribute("hidden", "");
        }
    }
}

/// Fetch the static data.json — used when no GitHub config is set.
async fn fetch_static_snapshot() -> Result<ProjectSnapshot, String> {
    let window = web_sys::window().ok_or_else(|| "no window".to_string())?;
    let resp_value = JsFuture::from(window.fetch_with_str("./data.json"))
        .await
        .map_err(|_| "failed to fetch data.json".to_string())?;
    let resp: Response = resp_value
        .dyn_into()
        .map_err(|_| "invalid fetch response".to_string())?;
    if !resp.ok() {
        return Err(format!(
            "failed to fetch data.json (HTTP {})",
            resp.status()
        ));
    }
    let text_value = JsFuture::from(
        resp.text()
            .map_err(|_| "failed to read data.json".to_string())?,
    )
    .await
    .map_err(|_| "failed to read data.json".to_string())?;
    let text = text_value
        .as_string()
        .ok_or_else(|| "data.json is not text".to_string())?;
    ProjectSnapshot::from_ndjson(&text).map_err(|e| format!("invalid data.json: {e}"))
}

#[wasm_bindgen(start)]
pub async fn start() -> Result<(), JsValue> {
    set_status("Loading timeline…");

    // Try server-provided config (injected at build time from `gh auth token`)
    // This allows local Linux builds to skip manual token entry.
    if let Ok(resp_val) = JsFuture::from(
        web_sys::window()
            .and_then(|w| Some(w.fetch_with_str("./github_config.json")))
            .ok_or_else(|| JsValue::from_str("no window"))?,
    )
    .await
    {
        if let Ok(resp) = resp_val.dyn_into::<Response>() {
            if resp.ok() {
                if let Ok(text_promise) = resp.text() {
                    if let Ok(text_val) = JsFuture::from(text_promise).await {
                        if let Some(text) = text_val.as_string() {
                            if let Ok(injected) =
                                serde_json::from_str::<crate::github::GitHubConfig>(&text)
                            {
                                if !injected.token.is_empty() {
                                    crate::github::save_config(&injected);
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    let snapshot = if let Some(cfg) = crate::github::load_config() {
        if cfg.owner.is_empty() || cfg.repo.is_empty() {
            // Repo not yet configured — start empty
            ProjectSnapshot::default()
        } else {
            set_status("Loading from GitHub…");
            match crate::github::fetch_file(
                &cfg.token,
                &cfg.owner,
                &cfg.repo,
                "data.json",
                &cfg.dev_branch,
            )
            .await
            {
                Ok((content, _sha)) => {
                    ProjectSnapshot::from_ndjson(&content).unwrap_or_default()
                }
                Err(e) => {
                    // Fall back to localStorage backup if available
                    if let Some((backup, _)) = crate::github::load_snapshot_backup() {
                        set_status(&format!(
                            "GitHub fetch failed ({e}); using local backup…"
                        ));
                        ProjectSnapshot::from_ndjson(&backup).unwrap_or_default()
                    } else {
                        // Try static data.json as last resort
                        fetch_static_snapshot().await.unwrap_or_default()
                    }
                }
            }
        }
    } else {
        // No GitHub config — try static data.json (read-only export mode)
        fetch_static_snapshot().await.unwrap_or_default()
    };

    let document = web_sys::window()
        .ok_or_else(|| JsValue::from_str("no window"))?
        .document()
        .ok_or_else(|| JsValue::from_str("no document"))?;
    let canvas = document
        .get_element_by_id("the_canvas_id")
        .ok_or_else(|| JsValue::from_str("canvas not found"))?
        .dyn_into::<HtmlCanvasElement>()?;

    hide_status();

    let runner = eframe::WebRunner::new();
    runner
        .start(
            canvas,
            eframe::WebOptions::default(),
            Box::new(move |cc| {
                App::configure_fonts(&cc.egui_ctx);
                egui_extras::install_image_loaders(&cc.egui_ctx);
                // from_snapshot initialises github_state from localStorage config internally
                Ok(Box::new(App::from_snapshot(snapshot)))
            }),
        )
        .await?;

    std::mem::forget(runner);
    Ok(())
}
