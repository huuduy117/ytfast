use url::Url;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum YouTubeLink {
    Video {
        video_id: String,
        playlist_id: Option<String>,
    },
    Playlist {
        playlist_id: String,
    },
}

fn is_valid_video_id(id: &str) -> bool {
    id.len() == 11
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

fn is_valid_playlist_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 128
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// Parses a YouTube / YouTube Music / youtu.be link, returning `None` for plain search queries.
pub fn parse_youtube_link(input: &str) -> Option<YouTubeLink> {
    let trimmed = input.trim();
    if trimmed.is_empty() || trimmed.contains(char::is_whitespace) {
        return None;
    }

    let url = Url::parse(trimmed)
        .or_else(|_| Url::parse(&format!("https://{trimmed}")))
        .ok()?;

    let host = url.host_str()?.to_ascii_lowercase();
    let is_short = host == "youtu.be" || host == "www.youtu.be";
    let is_youtube = host == "youtube.com"
        || host == "www.youtube.com"
        || host == "m.youtube.com"
        || host == "music.youtube.com";

    if !is_short && !is_youtube {
        return None;
    }

    let query_param = |key: &str| {
        url.query_pairs()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.into_owned())
    };

    let playlist_id = query_param("list").filter(|id| is_valid_playlist_id(id));

    if is_short {
        let seg = url.path_segments()?.next()?;
        if is_valid_video_id(seg) {
            return Some(YouTubeLink::Video {
                video_id: seg.to_owned(),
                playlist_id,
            });
        }
        return None;
    }

    let segments: Vec<&str> = url
        .path_segments()
        .map(|s| s.filter(|p| !p.is_empty()).collect())
        .unwrap_or_default();

    match segments.as_slice() {
        ["watch"] => {
            let v = query_param("v").filter(|id| is_valid_video_id(id))?;
            Some(YouTubeLink::Video {
                video_id: v,
                playlist_id,
            })
        }
        ["shorts", id] | ["embed", id] | ["live", id] if is_valid_video_id(id) => {
            Some(YouTubeLink::Video {
                video_id: (*id).to_owned(),
                playlist_id,
            })
        }
        ["playlist"] => playlist_id.map(|playlist_id| YouTubeLink::Playlist { playlist_id }),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_watch_short_music_and_playlist_urls() {
        assert_eq!(
            parse_youtube_link("https://www.youtube.com/watch?v=dQw4w9WgXcQ"),
            Some(YouTubeLink::Video {
                video_id: "dQw4w9WgXcQ".into(),
                playlist_id: None,
            })
        );
        assert_eq!(
            parse_youtube_link("https://youtu.be/dQw4w9WgXcQ?list=PL12345"),
            Some(YouTubeLink::Video {
                video_id: "dQw4w9WgXcQ".into(),
                playlist_id: Some("PL12345".into()),
            })
        );
        assert_eq!(
            parse_youtube_link("https://music.youtube.com/watch?v=dQw4w9WgXcQ&si=abc"),
            Some(YouTubeLink::Video {
                video_id: "dQw4w9WgXcQ".into(),
                playlist_id: None,
            })
        );
        assert_eq!(
            parse_youtube_link("https://www.youtube.com/playlist?list=PL_abc-123"),
            Some(YouTubeLink::Playlist {
                playlist_id: "PL_abc-123".into(),
            })
        );
        assert_eq!(parse_youtube_link("lofi hip hop radio"), None);
        assert_eq!(parse_youtube_link("https://example.com/watch?v=dQw4w9WgXcQ"), None);
    }
}
