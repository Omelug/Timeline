use crate::plugin::*;
use std::collections::HashMap;

pub struct YtCommentsPlugin;

const API_KEY_SETTING: &str = "yt_comments::api_key";

impl SourcePlugin for YtCommentsPlugin {
    fn name(&self) -> &str { "YouTube Comments" }
    fn plugin_id(&self) -> &str { "yt_comments" }
    fn description(&self) -> &str { "Import video comments — one source per author, each comment an event" }
    fn readme(&self) -> &str { include_str!("README.md") }
    fn import_kind(&self) -> ImportKind { ImportKind::Url }

    fn render_url_ui(&self, ui: &mut egui::Ui, state: &mut HashMap<String, String>, _ctx: &PluginCtx) -> (Option<String>, bool) {
        let mut save = false;
        ui.horizontal(|ui| {
            ui.label("YouTube Data API v3 key:");
            if !state.contains_key(API_KEY_SETTING) { state.insert(API_KEY_SETTING.to_string(), String::new()); }
            let val = state.get_mut(API_KEY_SETTING).unwrap();
            let r = ui.add(egui::TextEdit::singleline(val).password(true).desired_width(200.0));
            if r.lost_focus() { save = true; }
        });
        if !state.contains_key("yt_comments::_url") { state.insert("yt_comments::_url".to_string(), String::new()); }
        let url = state.get_mut("yt_comments::_url").unwrap();
        ui.label("Video URL:");
        ui.text_edit_singleline(url);
        let trigger = ui.button("Import").clicked();
        (trigger.then(|| url.clone()), save)
    }

    fn import_url(&self, url: &str, settings: &HashMap<String, String>) -> Result<Vec<ImportData>, String> {
        let api_key = settings.get(API_KEY_SETTING)
            .filter(|k| !k.is_empty())
            .ok_or("YouTube API key not set — enter it in plugin settings")?;

        let video_id = extract_video_id(url)?;
        let video_title = fetch_video_title(&video_id, api_key)
            .unwrap_or_else(|_| video_id.clone());

        // Fetch up to 1000 top-level comments across pages
        // ponytail: cap at 1000, raise if needed
        let mut comments: Vec<CommentEntry> = Vec::new();
        let mut page_token: Option<String> = None;
        loop {
            let (batch, next) = fetch_page(&video_id, api_key, page_token.as_deref())?;
            comments.extend(batch);
            if comments.len() >= 1000 { break; }
            match next { Some(t) => page_token = Some(t), None => break }
        }

        // Group by author channel ID
        let mut by_author: HashMap<String, (String, Vec<CommentEntry>)> = HashMap::new();
        for c in comments {
            by_author.entry(c.author_channel_id.clone())
                .or_insert_with(|| (c.author_name.clone(), Vec::new()))
                .1.push(c);
        }

        let mention_re = regex::Regex::new(r"@[\w-]+").unwrap();

        let result = by_author.into_iter().map(|(channel_id, (author_name, entries))| {
            let mut events = Vec::new();
            let mut connections = Vec::new();

            for entry in &entries {
                let ev_name = event_name(&video_title, &author_name, entry);
                let time = chrono::DateTime::parse_from_rfc3339(&entry.published_at)
                    .ok().map(|dt| dt.with_timezone(&chrono::Utc));

                events.push(EventImport {
                    name: ev_name.clone(),
                    time,
                    tags: vec![format!("youtube::{}", video_id)],
                    description: String::new(),
                });

                for m in mention_re.find_iter(&entry.text) {
                    connections.push(ConnectionImport {
                        name: format!("{} {}", author_name, m.as_str()),
                        tags: vec![],
                        event_names: vec![ev_name.clone()],
                    });
                }
            }

            ImportData {
                source_name: author_name,
                source_id: format!("yt_author::{}", channel_id),
                events,
                connections,
            }
        }).collect();

        Ok(result)
    }
}

struct CommentEntry {
    author_name: String,
    author_channel_id: String,
    text: String,
    published_at: String,
}

fn event_name(video_title: &str, author: &str, c: &CommentEntry) -> String {
    let text = c.text.replace('\n', " ");
    let date = c.published_at.split('T').next().unwrap_or("");
    let truncated: String = text.chars().take(100).collect();
    let ellipsis = if text.chars().count() > 100 { "…" } else { "" };
    format!("[{video_title}] {author} ({date}): {truncated}{ellipsis}")
}

fn extract_video_id(url: &str) -> Result<String, String> {
    if let Some(pos) = url.find("v=") {
        let id: String = url[pos + 2..].chars().take_while(|&c| c != '&' && c != '#').collect();
        if !id.is_empty() { return Ok(id); }
    }
    if let Some(pos) = url.find("youtu.be/") {
        let id: String = url[pos + 9..].chars().take_while(|&c| c != '?' && c != '#').collect();
        if !id.is_empty() { return Ok(id); }
    }
    Err(format!("cannot extract video ID from: {url}"))
}

fn api_call(url: &str) -> Result<serde_json::Value, String> {
    let body = match ureq::get(url).call() {
        Ok(resp) => resp.into_string().map_err(|e| e.to_string())?,
        Err(ureq::Error::Status(code, resp)) => {
            let body = resp.into_string().unwrap_or_default();
            let msg = serde_json::from_str::<serde_json::Value>(&body)
                .ok()
                .and_then(|v| v["error"]["message"].as_str().map(str::to_string))
                .unwrap_or(body);
            return Err(format!("YouTube API {code}: {msg}"));
        }
        Err(e) => return Err(e.to_string()),
    };
    serde_json::from_str(&body).map_err(|e| e.to_string())
}

fn fetch_video_title(video_id: &str, api_key: &str) -> Result<String, String> {
    let url = format!(
        "https://www.googleapis.com/youtube/v3/videos?part=snippet&id={video_id}&key={api_key}"
    );
    let v = api_call(&url)?;
    v["items"][0]["snippet"]["title"].as_str()
        .map(str::to_string)
        .ok_or_else(|| "video not found".into())
}

fn fetch_page(video_id: &str, api_key: &str, page_token: Option<&str>) -> Result<(Vec<CommentEntry>, Option<String>), String> {
    let mut url = format!(
        "https://www.googleapis.com/youtube/v3/commentThreads\
         ?part=snippet&videoId={video_id}&key={api_key}&maxResults=100&textFormat=plainText"
    );
    if let Some(t) = page_token { url.push_str(&format!("&pageToken={t}")); }

    let v = api_call(&url)?;
    let mut entries = Vec::new();
    if let Some(items) = v["items"].as_array() {
        for item in items {
            let s = &item["snippet"]["topLevelComment"]["snippet"];
            entries.push(CommentEntry {
                author_name: s["authorDisplayName"].as_str().unwrap_or("Unknown").to_string(),
                author_channel_id: s["authorChannelId"]["value"].as_str().unwrap_or("").to_string(),
                text: s["textDisplay"].as_str().unwrap_or("").to_string(),
                published_at: s["publishedAt"].as_str().unwrap_or("").to_string(),
            });
        }
    }
    Ok((entries, v["nextPageToken"].as_str().map(str::to_string)))
}
