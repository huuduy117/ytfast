use std::collections::{HashSet, VecDeque};

use crate::model::Track;

pub const MIN_AUTOPLAY_DURATION_SECS: u64 = 60;
pub const MAX_AUTOPLAY_DURATION_SECS: u64 = 15 * 60;
pub const MAX_CONSECUTIVE_SAME_CHANNEL: usize = 2;

#[derive(Clone, Debug, Default)]
pub struct AutoplayFilterConfig {
    pub excluded_ids: HashSet<String>,
    pub seed_duration_secs: Option<u64>,
    pub tail_channels: Vec<String>,
}

/// Normalizes a channel/artist name for diversity matching (strips YouTube's ` - Topic` suffix).
pub fn normalize_channel(channel: &str) -> String {
    let lower = channel.trim().to_lowercase();
    lower
        .strip_suffix(" - topic")
        .unwrap_or(&lower)
        .trim()
        .to_owned()
}

/// Filters Radio Mix candidates for duplicates and duration bounds, then reorders to avoid
/// more than `MAX_CONSECUTIVE_SAME_CHANNEL` consecutive tracks from the same channel.
pub fn filter_radio_candidates(
    candidates: Vec<Track>,
    config: &AutoplayFilterConfig,
) -> Vec<Track> {
    let mut seen: HashSet<String> = config.excluded_ids.clone();
    let allow_long = config
        .seed_duration_secs
        .is_some_and(|d| d > MAX_AUTOPLAY_DURATION_SECS);

    let mut pool = VecDeque::with_capacity(candidates.len());
    for track in candidates {
        if !seen.insert(track.id.clone()) {
            continue;
        }
        if let Some(dur) = track.duration_secs {
            if dur < MIN_AUTOPLAY_DURATION_SECS {
                continue;
            }
            if dur > MAX_AUTOPLAY_DURATION_SECS && !allow_long {
                continue;
            }
        }
        pool.push_back(track);
    }

    let mut recent: Vec<String> = config
        .tail_channels
        .iter()
        .map(|c| normalize_channel(c))
        .collect();
    if recent.len() > MAX_CONSECUTIVE_SAME_CHANNEL {
        let drain_count = recent.len() - MAX_CONSECUTIVE_SAME_CHANNEL;
        recent.drain(..drain_count);
    }

    let mut out = Vec::with_capacity(pool.len());
    while !pool.is_empty() {
        let next_idx = pool
            .iter()
            .position(|track| !exceeds_limit(&recent, &normalize_channel(&track.channel)));
        if let Some(idx) = next_idx {
            let track = pool.remove(idx).expect("index verified by position");
            recent.push(normalize_channel(&track.channel));
            out.push(track);
        } else {
            // Candidates are scarce; keep remaining tracks instead of dropping them.
            out.extend(pool.drain(..));
            break;
        }
    }
    out
}

fn exceeds_limit(recent: &[String], norm_chan: &str) -> bool {
    if norm_chan.is_empty() || recent.len() < MAX_CONSECUTIVE_SAME_CHANNEL {
        return false;
    }
    recent[recent.len() - MAX_CONSECUTIVE_SAME_CHANNEL..]
        .iter()
        .all(|c| c == norm_chan)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn track(id: &str, channel: &str, duration_secs: Option<u64>) -> Track {
        Track {
            id: id.into(),
            title: format!("Title {id}"),
            channel: channel.into(),
            duration_secs,
            thumbnail_url: None,
        }
    }

    #[test]
    fn deduplicates_excluded_and_in_batch_ids() {
        let mut excluded = HashSet::new();
        excluded.insert("played1".into());
        excluded.insert("history1".into());
        let config = AutoplayFilterConfig {
            excluded_ids: excluded,
            seed_duration_secs: Some(200),
            tail_channels: Vec::new(),
        };

        let candidates = vec![
            track("played1", "Artist A", Some(180)),
            track("history1", "Artist B", Some(190)),
            track("fresh1", "Artist C", Some(200)),
            track("fresh1", "Artist C", Some(200)),
            track("fresh2", "Artist D", Some(210)),
        ];

        let out = filter_radio_candidates(candidates, &config);
        let ids: Vec<&str> = out.iter().map(|t| t.id.as_str()).collect();
        assert_eq!(ids, vec!["fresh1", "fresh2"]);
    }

    #[test]
    fn duration_guard_filters_shorts_and_long_tracks_for_normal_seed() {
        let config = AutoplayFilterConfig {
            excluded_ids: HashSet::new(),
            seed_duration_secs: Some(210),
            tail_channels: Vec::new(),
        };

        let candidates = vec![
            track("short59", "A", Some(59)),
            track("min60", "B", Some(60)),
            track("max900", "C", Some(900)),
            track("long901", "D", Some(901)),
            track("unknown", "E", None),
        ];

        let out = filter_radio_candidates(candidates, &config);
        let ids: Vec<&str> = out.iter().map(|t| t.id.as_str()).collect();
        assert_eq!(ids, vec!["min60", "max900", "unknown"]);
    }

    #[test]
    fn duration_guard_allows_long_tracks_for_long_seed_but_still_rejects_shorts() {
        let config = AutoplayFilterConfig {
            excluded_ids: HashSet::new(),
            seed_duration_secs: Some(1800),
            tail_channels: Vec::new(),
        };

        let candidates = vec![
            track("short45", "A", Some(45)),
            track("normal240", "B", Some(240)),
            track("long2400", "C", Some(2400)),
        ];

        let out = filter_radio_candidates(candidates, &config);
        let ids: Vec<&str> = out.iter().map(|t| t.id.as_str()).collect();
        assert_eq!(ids, vec!["normal240", "long2400"]);
    }

    #[test]
    fn diversity_defers_excess_same_artist_and_normalizes_topic_suffix() {
        let config = AutoplayFilterConfig {
            excluded_ids: HashSet::new(),
            seed_duration_secs: Some(200),
            tail_channels: Vec::new(),
        };

        let candidates = vec![
            track("a1", "Artist A", Some(180)),
            track("a2", "Artist A - Topic", Some(180)),
            track("a3", "artist a", Some(180)),
            track("a4", "Artist A", Some(180)),
            track("b1", "Artist B", Some(180)),
            track("c1", "Artist C", Some(180)),
        ];

        let out = filter_radio_candidates(candidates, &config);
        let ids: Vec<&str> = out.iter().map(|t| t.id.as_str()).collect();
        assert_eq!(ids, vec!["a1", "a2", "b1", "a3", "a4", "c1"]);
    }

    #[test]
    fn diversity_respects_queue_tail_channels_across_boundary() {
        let config = AutoplayFilterConfig {
            excluded_ids: HashSet::new(),
            seed_duration_secs: Some(200),
            tail_channels: vec!["Artist A".into(), "Artist A - Topic".into()],
        };

        let candidates = vec![
            track("a3", "Artist A", Some(180)),
            track("b1", "Artist B", Some(180)),
        ];

        let out = filter_radio_candidates(candidates, &config);
        let ids: Vec<&str> = out.iter().map(|t| t.id.as_str()).collect();
        assert_eq!(ids, vec!["b1", "a3"]);
    }

    #[test]
    fn diversity_does_not_drop_candidates_when_scarce() {
        let config = AutoplayFilterConfig {
            excluded_ids: HashSet::new(),
            seed_duration_secs: Some(200),
            tail_channels: vec!["Artist A".into(), "Artist A".into()],
        };

        let candidates = vec![
            track("a3", "Artist A", Some(180)),
            track("a4", "Artist A", Some(180)),
        ];

        let out = filter_radio_candidates(candidates, &config);
        let ids: Vec<&str> = out.iter().map(|t| t.id.as_str()).collect();
        assert_eq!(ids, vec!["a3", "a4"]);
    }
}
