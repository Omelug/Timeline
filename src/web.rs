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

async fn fetch_snapshot() -> Result<ProjectSnapshot, String> {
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
    serde_json::from_str::<ProjectSnapshot>(&text).map_err(|e| format!("invalid data.json: {e}"))
}

#[wasm_bindgen(start)]
pub async fn start() -> Result<(), JsValue> {
    set_status("Loading timeline…");

    let snapshot = match fetch_snapshot().await {
        Ok(snapshot) => snapshot,
        Err(message) => {
            set_status(&format!("Could not load timeline data: {message}"));
            return Ok(());
        }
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
                Ok(Box::new(App::from_snapshot(snapshot)))
            }),
        )
        .await?;

    // Keep the runner alive for the lifetime of the page.
    std::mem::forget(runner);
    Ok(())
}
