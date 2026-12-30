use crate::plugin::*;
use std::collections::HashMap;

pub struct YtCommentsPlugin;

const API_KEY_SETTING: &str = "yt_comments::api_key";
const MODE_KEY: &str = "yt_comments::_mode";
const URL_KEY: &str = "yt_comments::_url";

impl SourcePlugin for YtCommentsPlugin {
    fn name(&self) -> &str {
        "YouTube Comments"
    }
    fn plugin_id(&self) -> &str {
        "yt_comments"
    }
    fn description(&self) -> &str {
        "Import video comments (one source per author) or a single video event with thumbnail"
    }
    fn readme(&self) -> &str {
        include_str!("README.md")
    }
    fn import_kind(&self) -> ImportKind {
        ImportKind::Url
    }

    fn render_url_ui(
        &self,
        ui: &mut egui::Ui,
        state: &mut HashMap<String, String>,
        _ctx: &PluginCtx,
    ) -> (Option<String>, bool) {
        let mut save = false;

        // API key (only required for Comments mode).
        ui.horizontal(|ui| {
            ui.label("API key (Comments only):");
            state.entry(API_KEY_SETTING.into()).or_default();
            let val = state.get_mut(API_KEY_SETTING).unwrap();
            let r = ui.add(
                egui::TextEdit::singleline(val)
                    .password(true)
                    .desired_width(200.0),
            );
            if r.lost_focus() {
                save = true;
            }
        });

        // Mode selector.
        state
            .entry(MODE_KEY.into())
            .or_insert_with(|| "comments".into());
        let mode = state[MODE_KEY].clone();
        ui.horizontal(|ui| {
            if ui
                .selectable_label(mode == "comments", "Comments")
                .clicked()
            {
                state.insert(MODE_KEY.into(), "comments".into());
            }
            if ui.selectable_label(mode == "video", "Video").clicked() {
                state.insert(MODE_KEY.into(), "video".into());
            }
        });

        state.entry(URL_KEY.into()).or_default();
        let url = state.get_mut(URL_KEY).unwrap();
        ui.label("Video URL:");
        ui.text_edit_singleline(url);

        let label = if mode == "video" {
            "Import video"
        } else {
            "Import comments"
        };
        let trigger = ui.button(label).clicked();

        // Encode mode into the query string so import_url can branch on it.
        let query = if mode == "video" {
            format!("video::{url}")
        } else {
            url.clone()
        };
        (trigger.then(|| query), save)
    }

    fn import_url(
        &self,
        url: &str,
        settings: &HashMap<String, String>,
    ) -> Result<Vec<ImportData>, String> {
        if let Some(video_url) = url.strip_prefix("video::") {
            return self.import_video(video_url, settings);
        }
        self.import_comments(url, settings)
    }

    fn decorate_global(&self) -> bool {
        true
    }

    fn event_thumbnail_url(
        &self,
        ev: &crate::model::EventDoc,
        all_tags: &[crate::model::TagDoc],
    ) -> Option<String> {
        let tag_map: std::collections::HashMap<_, _> = all_tags.iter().map(|t| (t.id, t)).collect();
        ev.info.tags.iter().find_map(|tid| {
            let tag = tag_map.get(tid)?;
            let full = tag.full_name_with(&tag_map);
            let video_id = full.strip_prefix("youtube::video::")?;
            if video_id.is_empty() {
                return None;
            }
            Some(format!(
                "https://img.youtube.com/vi/{video_id}/mqdefault.jpg"
            ))
        })
    }
}

impl YtCommentsPlugin {
    fn import_video(
        &self,
        url: &str,
        settings: &HashMap<String, String>,
    ) -> Result<Vec<ImportData>, String> {
        let video_id = extract_video_id(url)?;

        // Prefer API title; fall back to OG meta scrape (no key needed).
        let title = if let Some(key) = settings.get(API_KEY_SETTING).filter(|k| !k.is_empty()) {
            fetch_video_title(&video_id, key).unwrap_or_else(|_| video_id.clone())
        } else {
            fetch_video_title_no_api(&video_id).unwrap_or_else(|_| video_id.clone())
        };

        let event = EventImport {
            name: title,
            time: None,
            tags: vec![format!("youtube::video::{video_id}")],
            description: format!("https://youtube.com/watch?v={video_id}"),
        };

        Ok(vec![ImportData {
            source_name: "YouTube Videos".into(),
            source_id: "yt_video".into(),
            events: vec![event],
            connections: vec![],
        }])
    }

    fn import_comments(
        &self,
        url: &str,
        settings: &HashMap<String, String>,
    ) -> Result<Vec<ImportData>, String> {
        let api_key = settings
            .get(API_KEY_SETTING)
            .filter(|k| !k.is_empty())
            .ok_or("YouTube API key not set — enter it in plugin settings")?;

        let video_id = extract_video_id(url)?;
        let video_title =
            fetch_video_title(&video_id, api_key).unwrap_or_else(|_| video_id.clone());

        // ponytail: cap at 1000, raise if needed
        let mut comments: Vec<CommentEntry> = Vec::new();
        let mut page_token: Option<String> = None;
        loop {
            let (batch, next) = fetch_page(&video_id, api_key, page_token.as_deref())?;
            comments.extend(batch);
            if comments.len() >= 1000 {
                break;
            }
            match next {
                Some(t) => page_token = Some(t),
                None => break,
            }
        }

        let mut by_author: HashMap<String, (String, Vec<CommentEntry>)> = HashMap::new();
        for c in comments {
            by_author
                .entry(c.author_channel_id.clone())
                .or_insert_with(|| (c.author_name.clone(), Vec::new()))
                .1
                .push(c);
        }

        let mention_re = regex::Regex::new(r"@[\w-]+").unwrap();

        let result = by_author
            .into_iter()
            .map(|(channel_id, (author_name, entries))| {
                let mut events = Vec::new();
                let mut connections = Vec::new();

                for entry in &entries {
                    let ev_name = event_name(&video_title, &author_name, entry);
                    let time = chrono::DateTime::parse_from_rfc3339(&entry.published_at)
                        .ok()
                        .map(|dt| dt.with_timezone(&chrono::Utc));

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
            })
            .collect();

        Ok(result)
    }
}

// ── Data types ────────────────────────────────────────────────────────────────

struct CommentEntry {
    author_name: String,
    author_channel_id: String,
    text: String,
    published_at: String,
}

// ── Helper functions ──────────────────────────────────────────────────────────

fn event_name(video_title: &str, author: &str, c: &CommentEntry) -> String {
    let text = c.text.replace('\n', " ");
    let date = c.published_at.split('T').next().unwrap_or("");
    let truncated: String = text.chars().take(100).collect();
    let ellipsis = if text.chars().count() > 100 {
        "…"
    } else {
        ""
    };
    format!("[{video_title}] {author} ({date}): {truncated}{ellipsis}")
}

fn extract_video_id(url: &str) -> Result<String, String> {
    if let Some(pos) = url.find("v=") {
        let id: String = url[pos + 2..]
            .chars()
            .take_while(|&c| c != '&' && c != '#')
            .collect();
        if !id.is_empty() {
            return Ok(id);
        }
    }
    if let Some(pos) = url.find("youtu.be/") {
        let id: String = url[pos + 9..]
            .chars()
            .take_while(|&c| c != '?' && c != '#')
            .collect();
        if !id.is_empty() {
            return Ok(id);
        }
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
    v["items"][0]["snippet"]["title"]
        .as_str()
        .map(str::to_string)
        .ok_or_else(|| "video not found".into())
}

/// Fetch video title without API key by parsing the OG meta tag from the HTML page.
fn fetch_video_title_no_api(video_id: &str) -> Result<String, String> {
    let url = format!("https://www.youtube.com/watch?v={video_id}");
    let body = ureq::get(&url)
        .set("User-Agent", "Mozilla/5.0")
        .call()
        .map_err(|e| e.to_string())?
        .into_string()
        .map_err(|e| e.to_string())?;
    let re = regex::Regex::new(r#"<meta property="og:title" content="([^"]+)""#).unwrap();
    let raw = re
        .captures(&body)
        .and_then(|c| c.get(1))
        .map(|m| m.as_str().to_string())
        .ok_or_else(|| "og:title not found in page".to_string())?;
    Ok(decode_html_entities(&raw))
}

fn decode_html_entities(s: &str) -> String {
    s.replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
}

fn fetch_page(
    video_id: &str,
    api_key: &str,
    page_token: Option<&str>,
) -> Result<(Vec<CommentEntry>, Option<String>), String> {
    let mut url = format!(
        "https://www.googleapis.com/youtube/v3/commentThreads\
         ?part=snippet&videoId={video_id}&key={api_key}&maxResults=100&textFormat=plainText"
    );
    if let Some(t) = page_token {
        url.push_str(&format!("&pageToken={t}"));
    }

    let v = api_call(&url)?;
    let mut entries = Vec::new();
    if let Some(items) = v["items"].as_array() {
        for item in items {
            let s = &item["snippet"]["topLevelComment"]["snippet"];
            entries.push(CommentEntry {
                author_name: s["authorDisplayName"]
                    .as_str()
                    .unwrap_or("Unknown")
                    .to_string(),
                author_channel_id: s["authorChannelId"]["value"]
                    .as_str()
                    .unwrap_or("")
                    .to_string(),
                text: s["textDisplay"].as_str().unwrap_or("").to_string(),
                published_at: s["publishedAt"].as_str().unwrap_or("").to_string(),
            });
        }
    }
    Ok((entries, v["nextPageToken"].as_str().map(str::to_string)))
}

// ── Tests ─────────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decode_html_entities_basic() {
        assert_eq!(decode_html_entities("Tom &amp; Jerry"), "Tom & Jerry");
        assert_eq!(decode_html_entities("&lt;tag&gt;"), "<tag>");
        assert_eq!(decode_html_entities("it&#39;s"), "it's");
        assert_eq!(decode_html_entities("&quot;hi&quot;"), "\"hi\"");
    }

    #[test]
    fn extract_video_id_standard_url() {
        assert_eq!(
            extract_video_id("https://www.youtube.com/watch?v=dQw4w9WgXcQ").unwrap(),
            "dQw4w9WgXcQ"
        );
    }

    #[test]
    fn extract_video_id_short_url() {
        assert_eq!(
            extract_video_id("https://youtu.be/dQw4w9WgXcQ").unwrap(),
            "dQw4w9WgXcQ"
        );
    }

    #[test]
    fn extract_video_id_with_params() {
        assert_eq!(
            extract_video_id("https://www.youtube.com/watch?v=dQw4w9WgXcQ&t=42").unwrap(),
            "dQw4w9WgXcQ"
        );
    }

    #[test]
    fn video_tag_and_description_format() {
        let video_id = "dQw4w9WgXcQ";
        let tag = format!("youtube::video::{video_id}");
        let desc = format!("https://youtube.com/watch?v={video_id}");
        assert!(tag.starts_with("youtube::video::"));
        assert!(desc.starts_with("https://youtube.com/watch?v="));
        assert!(desc.ends_with(video_id));
    }

    #[test]
    fn event_thumbnail_url_returns_correct_url() {
        use crate::model::{EventDoc, InfoPart, TagDoc};
        use std::collections::HashSet;
        use uuid::Uuid;

        let plugin = YtCommentsPlugin;
        let video_id = "dQw4w9WgXcQ";

        let root_id = Uuid::new_v4();
        let mid_id = Uuid::new_v4();
        let leaf_id = Uuid::new_v4();

        let all_tags = vec![
            TagDoc {
                id: root_id,
                name: "youtube".into(),
                prefix: vec![],
                order: 0,
                bg_color: None,
                text_color: None,
            },
            TagDoc {
                id: mid_id,
                name: "video".into(),
                prefix: vec![root_id],
                order: 0,
                bg_color: None,
                text_color: None,
            },
            TagDoc {
                id: leaf_id,
                name: video_id.into(),
                prefix: vec![root_id, mid_id],
                order: 0,
                bg_color: None,
                text_color: None,
            },
        ];

        let ev = EventDoc {
            info: InfoPart {
                id: Uuid::new_v4(),
                name: "test".into(),
                tags: HashSet::from([leaf_id]),
                description: String::new(),
            },
            time: None,
            before: HashSet::new(),
            after: HashSet::new(),
            sources: HashSet::new(),
            bonsai_key: 0,
        };

        let url = plugin.event_thumbnail_url(&ev, &all_tags).unwrap();
        assert_eq!(
            url,
            format!("https://img.youtube.com/vi/{video_id}/mqdefault.jpg")
        );
    }

    #[test]
    fn event_thumbnail_url_none_for_non_video_tag() {
        use crate::model::{EventDoc, InfoPart, TagDoc};
        use std::collections::HashSet;
        use uuid::Uuid;

        let plugin = YtCommentsPlugin;
        let root_id = Uuid::new_v4();
        let leaf_id = Uuid::new_v4();

        // "youtube::dQw4w9WgXcQ" — missing "video" level
        let all_tags = vec![
            TagDoc {
                id: root_id,
                name: "youtube".into(),
                prefix: vec![],
                order: 0,
                bg_color: None,
                text_color: None,
            },
            TagDoc {
                id: leaf_id,
                name: "dQw4w9WgXcQ".into(),
                prefix: vec![root_id],
                order: 0,
                bg_color: None,
                text_color: None,
            },
        ];

        let ev = EventDoc {
            info: InfoPart {
                id: Uuid::new_v4(),
                name: "test".into(),
                tags: HashSet::from([leaf_id]),
                description: String::new(),
            },
            time: None,
            before: HashSet::new(),
            after: HashSet::new(),
            sources: HashSet::new(),
            bonsai_key: 0,
        };

        assert!(plugin.event_thumbnail_url(&ev, &all_tags).is_none());
    }

    #[test]
    #[ignore] // run manually: cargo test probe_yt_og_title -- --ignored --nocapture
    fn probe_yt_og_title() {
        let title = fetch_video_title_no_api("dQw4w9WgXcQ").unwrap();
        println!("title: {title}");
        panic!("done — check output above");
    }
}
