# YouTube Comments Plugin

Imports comments from a YouTube video — one **source** per unique author, one **event** per comment. `@mentions` in comment text become **connections**.

## Setup

You need a [YouTube Data API v3](https://console.developers.google.com/) key:

1. Go to Google Cloud Console → APIs & Services → Enable **YouTube Data API v3**
2. Create an API key under **Credentials**
3. Paste the key into the **YouTube Data API v3 key** field in the plugin settings

## Usage

1. Open the **Sources** tab
2. Enter your API key in the field above the import button
3. Paste any YouTube video URL into the **YouTube URL** field:
   - `https://www.youtube.com/watch?v=VIDEO_ID`
   - `https://youtu.be/VIDEO_ID`
4. Click **Import**

## What gets created

| Data | Maps to |
|------|---------|
| Each unique commenter | A **source** (`yt_author::<channelId>`) |
| Each top-level comment | An **event** |
| `@handle` in a comment | A **connection** linking the comment event |

All sources automatically receive the tag `plugin::yt_comments`.  
All events receive the tag `youtube::<videoId>`.

### Event name format

```
[Video Title] Author Name (YYYY-MM-DD): comment text…
```

Text is truncated at 100 characters.

## Limits

- Fetches up to **1,000 top-level comments** per import (reply threads not included)
- The YouTube Data API free tier allows ~10,000 units/day; one full import costs ~10–100 units depending on comment count
- Videos with disabled comments will return an API error

## Re-importing

Re-running import on the same video adds new comments as new events — existing ones are **not** deduplicated. Run once per video or clear the source data manually first.
