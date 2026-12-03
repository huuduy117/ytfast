use std::collections::{HashSet, VecDeque};

use crate::model::{RepeatMode, Track};

const MAX_HISTORY: usize = 100;

/// Manages the current track, upcoming queue, playback history, and autoplay toggle.
#[derive(Clone, Debug)]
pub struct PlayQueue {
    current: Option<Track>,
    upcoming: VecDeque<Track>,
    /// Number of leading tracks in `upcoming` added explicitly (playlist or manual Add/Next);
    /// indices `manual_upcoming_len..` are auto-generated Radio Mix tracks.
    manual_upcoming_len: usize,
    history: VecDeque<Track>,
    pub repeat: RepeatMode,
    pub autoplay: bool,
}

impl Default for PlayQueue {
    fn default() -> Self {
        Self {
            current: None,
            upcoming: VecDeque::new(),
            manual_upcoming_len: 0,
            history: VecDeque::new(),
            repeat: RepeatMode::Off,
            autoplay: true,
        }
    }
}

impl PlayQueue {
    pub fn current(&self) -> Option<&Track> {
        self.current.as_ref()
    }

    pub fn upcoming(&self) -> &VecDeque<Track> {
        &self.upcoming
    }

    pub fn manual_upcoming_len(&self) -> usize {
        self.manual_upcoming_len
    }

    pub fn peek_next(&self) -> Option<&Track> {
        if self.repeat == RepeatMode::One {
            return self.current.as_ref();
        }
        self.upcoming.front()
    }

    pub fn peek_upcoming(&self, count: usize) -> Vec<&Track> {
        if count == 0 {
            return Vec::new();
        }
        if self.repeat == RepeatMode::One {
            return self.current.iter().collect();
        }
        let mut out: Vec<&Track> = Vec::with_capacity(count);
        for track in &self.upcoming {
            if out.len() >= count {
                break;
            }
            if !out.iter().any(|t| t.id == track.id) {
                out.push(track);
            }
        }
        if self.repeat == RepeatMode::All
            && out.len() < count
            && let Some(curr) = &self.current
            && !out.iter().any(|t| t.id == curr.id)
        {
            out.push(curr);
        }
        out
    }

    pub fn play_now(&mut self, track: Track) -> Track {
        if let Some(prev) = self.current.replace(track.clone()) {
            self.push_history(prev);
        }
        track
    }

    pub fn replace_with_list(&mut self, tracks: Vec<Track>, start_index: usize) -> Option<Track> {
        if tracks.is_empty() || start_index >= tracks.len() {
            return None;
        }
        if let Some(prev) = self.current.take() {
            self.push_history(prev);
        }
        self.upcoming.clear();
        let mut iter = tracks.into_iter().skip(start_index);
        let first = iter.next()?;
        self.current = Some(first.clone());
        self.upcoming.extend(iter);
        self.manual_upcoming_len = self.upcoming.len();
        Some(first)
    }

    /// Clears `upcoming` and plays `track` as a single seed without altering `autoplay`.
    pub fn play_single(&mut self, track: Track) -> Track {
        if let Some(prev) = self.current.take() {
            self.push_history(prev);
        }
        self.upcoming.clear();
        self.manual_upcoming_len = 0;
        self.current = Some(track.clone());
        track
    }

    pub fn enqueue(&mut self, track: Track) {
        let idx = self.manual_upcoming_len.min(self.upcoming.len());
        self.upcoming.insert(idx, track);
        self.manual_upcoming_len = idx + 1;
    }

    pub fn play_next(&mut self, track: Track) {
        self.upcoming.push_front(track);
        self.manual_upcoming_len = (self.manual_upcoming_len + 1).min(self.upcoming.len());
    }

    pub fn remove_upcoming(&mut self, index: usize) -> Option<Track> {
        let removed = self.upcoming.remove(index)?;
        if index < self.manual_upcoming_len {
            self.manual_upcoming_len -= 1;
        }
        Some(removed)
    }

    pub fn clear_upcoming(&mut self) {
        self.upcoming.clear();
        self.manual_upcoming_len = 0;
    }

    /// Replaces the upcoming queue, starts playing `seed`, and enables Autoplay Radio.
    pub fn start_radio(&mut self, seed: Track) -> Track {
        let track = self.play_single(seed);
        self.autoplay = true;
        track
    }

    /// Returns the track best representing the end of the current queue (last upcoming, or current).
    pub fn seed_track(&self) -> Option<&Track> {
        self.upcoming.back().or(self.current.as_ref())
    }

    /// Returns all video IDs currently playing or queued in upcoming.
    pub fn all_queued_ids(&self) -> HashSet<String> {
        let mut ids = HashSet::with_capacity(self.upcoming.len() + usize::from(self.current.is_some()));
        if let Some(curr) = &self.current {
            ids.insert(curr.id.clone());
        }
        for track in &self.upcoming {
            ids.insert(track.id.clone());
        }
        ids
    }

    /// Returns up to `count` trailing channel names from the queue in chronological order.
    pub fn tail_channels(&self, count: usize) -> Vec<String> {
        if count == 0 {
            return Vec::new();
        }
        let mut rev: Vec<String> = Vec::with_capacity(count);
        for track in self.upcoming.iter().rev() {
            if rev.len() >= count {
                break;
            }
            rev.push(track.channel.clone());
        }
        if rev.len() < count
            && let Some(curr) = &self.current
        {
            rev.push(curr.channel.clone());
        }
        rev.reverse();
        rev
    }

    /// Appends pre-filtered tracks to the end of `upcoming`, returning the count added.
    pub fn extend_upcoming(&mut self, tracks: impl IntoIterator<Item = Track>) -> usize {
        let before = self.upcoming.len();
        self.upcoming.extend(tracks);
        self.upcoming.len() - before
    }

    /// Advances to the next track. When `manual` is true, `RepeatMode::One` is bypassed.
    pub fn advance(&mut self, manual: bool) -> Option<Track> {
        if !manual && self.repeat == RepeatMode::One {
            return self.current.clone();
        }
        if let Some(next) = self.upcoming.pop_front() {
            let was_manual = self.manual_upcoming_len > 0;
            self.manual_upcoming_len = self.manual_upcoming_len.saturating_sub(1);
            if let Some(prev) = self.current.replace(next.clone()) {
                if self.repeat == RepeatMode::All {
                    self.upcoming.push_back(prev.clone());
                    if was_manual && self.manual_upcoming_len == self.upcoming.len() - 1 {
                        self.manual_upcoming_len += 1;
                    }
                }
                self.push_history(prev);
            }
            return Some(next);
        }
        if self.repeat == RepeatMode::All {
            return self.current.clone();
        }
        None
    }

    pub fn previous(&mut self) -> Option<Track> {
        let prev = self.history.pop_back()?;
        if let Some(curr) = self.current.replace(prev.clone()) {
            self.upcoming.push_front(curr);
            self.manual_upcoming_len = (self.manual_upcoming_len + 1).min(self.upcoming.len());
        }
        Some(prev)
    }

    pub fn jump_to_upcoming(&mut self, index: usize) -> Option<Track> {
        if index >= self.upcoming.len() {
            return None;
        }
        let target = self.upcoming.remove(index)?;
        if index < self.manual_upcoming_len {
            self.manual_upcoming_len -= 1;
        }
        if let Some(prev) = self.current.replace(target.clone()) {
            self.push_history(prev);
        }
        Some(target)
    }

    /// Appends autoplay recommendations, avoiding duplicates already in history/current/upcoming.
    pub fn append_autoplay_tracks(&mut self, candidates: Vec<Track>) -> usize {
        let mut added = 0;
        for track in candidates {
            let already_seen = self.current.as_ref().is_some_and(|c| c.id == track.id)
                || self.upcoming.iter().any(|t| t.id == track.id)
                || self.history.iter().rev().take(20).any(|t| t.id == track.id);
            if !already_seen {
                self.upcoming.push_back(track);
                added += 1;
            }
        }
        added
    }

    fn push_history(&mut self, track: Track) {
        if self.history.len() >= MAX_HISTORY {
            self.history.pop_front();
        }
        self.history.push_back(track);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn track(id: &str) -> Track {
        Track {
            id: id.into(),
            title: format!("Title {id}"),
            channel: "Channel".into(),
            duration_secs: Some(180),
            thumbnail_url: None,
        }
    }

    #[test]
    fn play_advance_previous_and_repeat_one() {
        let mut q = PlayQueue::default();
        q.play_now(track("a"));
        q.enqueue(track("b"));
        q.play_next(track("c"));

        assert_eq!(q.peek_next().map(|t| t.id.as_str()), Some("c"));
        assert_eq!(q.advance(false).map(|t| t.id), Some("c".into()));
        assert_eq!(q.previous().map(|t| t.id), Some("a".into()));

        q.repeat = RepeatMode::One;
        assert_eq!(q.advance(false).map(|t| t.id), Some("a".into()));
        assert_eq!(q.advance(true).map(|t| t.id), Some("c".into()));
    }

    #[test]
    fn autoplay_deduplicates_recent_tracks() {
        let mut q = PlayQueue::default();
        q.play_now(track("a"));
        q.enqueue(track("b"));
        let added = q.append_autoplay_tracks(vec![track("a"), track("b"), track("c")]);
        assert_eq!(added, 1);
        assert_eq!(q.upcoming().len(), 2);
    }

    #[test]
    fn peek_upcoming_handles_dedup_and_repeat_modes() {
        let mut q = PlayQueue::default();
        assert!(q.peek_upcoming(2).is_empty());
        assert!(q.peek_upcoming(0).is_empty());

        q.play_now(track("a"));
        q.enqueue(track("b"));
        q.enqueue(track("b"));
        q.enqueue(track("c"));

        let ids: Vec<&str> = q
            .peek_upcoming(2)
            .into_iter()
            .map(|t| t.id.as_str())
            .collect();
        assert_eq!(ids, vec!["b", "c"]);

        q.repeat = RepeatMode::One;
        let ids_one: Vec<&str> = q
            .peek_upcoming(2)
            .into_iter()
            .map(|t| t.id.as_str())
            .collect();
        assert_eq!(ids_one, vec!["a"]);

        let mut q_all = PlayQueue {
            repeat: RepeatMode::All,
            ..Default::default()
        };
        q_all.play_now(track("a"));
        q_all.enqueue(track("b"));
        let ids_all: Vec<&str> = q_all
            .peek_upcoming(2)
            .into_iter()
            .map(|t| t.id.as_str())
            .collect();
        assert_eq!(ids_all, vec!["b", "a"]);
    }

    #[test]
    fn start_radio_and_tail_helpers() {
        let mut q = PlayQueue {
            autoplay: false,
            ..Default::default()
        };
        q.play_now(track("old"));
        q.enqueue(track("old_up"));

        let mut seed = track("seed");
        seed.channel = "Seed Artist".into();
        q.start_radio(seed);
        assert!(q.autoplay);
        assert!(q.upcoming().is_empty());
        assert_eq!(q.current().map(|t| t.id.as_str()), Some("seed"));
        assert_eq!(q.seed_track().map(|t| t.id.as_str()), Some("seed"));
        assert_eq!(q.tail_channels(2), vec!["Seed Artist".to_owned()]);

        let mut next = track("next1");
        next.channel = "Next Artist".into();
        let added = q.extend_upcoming([next]);
        assert_eq!(added, 1);
        assert_eq!(q.seed_track().map(|t| t.id.as_str()), Some("next1"));
        assert_eq!(
            q.tail_channels(2),
            vec!["Seed Artist".to_owned(), "Next Artist".to_owned()]
        );
        let ids = q.all_queued_ids();
        assert!(ids.contains("seed"));
        assert!(ids.contains("next1"));
        assert!(!ids.contains("old"));
    }

    #[test]
    fn play_single_seeds_only_clicked_track_and_radio_mix_populates_upcoming() {
        let mut q = PlayQueue::default();
        // Simulate prior playlist tracks in upcoming
        q.replace_with_list(vec![track("old1"), track("old2"), track("old3")], 0);
        assert_eq!(q.upcoming().len(), 2);

        // Clicking a search result calls play_single -> must NOT enqueue other search results
        let clicked = track("search_hit");
        q.play_single(clicked);
        assert_eq!(q.current().map(|t| t.id.as_str()), Some("search_hit"));
        assert!(q.upcoming().is_empty());
        assert_eq!(q.manual_upcoming_len(), 0);
        assert_eq!(q.seed_track().map(|t| t.id.as_str()), Some("search_hit"));

        // Radio Mix arrives and populates Up Next
        q.extend_upcoming([track("radio1"), track("radio2")]);
        let upcoming_ids: Vec<&str> = q.upcoming().iter().map(|t| t.id.as_str()).collect();
        assert_eq!(upcoming_ids, vec!["radio1", "radio2"]);
        assert_eq!(q.manual_upcoming_len(), 0);
        assert_eq!(q.advance(true).map(|t| t.id), Some("radio1".into()));
    }

    #[test]
    fn replace_with_list_preserves_full_playlist_order_and_appends_radio_at_end() {
        let mut q = PlayQueue::default();
        let playlist = vec![track("p1"), track("p2"), track("p3"), track("p4")];
        let first = q.replace_with_list(playlist, 1).unwrap();
        assert_eq!(first.id, "p2");
        assert_eq!(q.manual_upcoming_len(), 2);

        // Radio continuation at <= 3 tracks appends after p3, p4
        q.extend_upcoming([track("radio1"), track("radio2")]);
        let ids: Vec<&str> = q.upcoming().iter().map(|t| t.id.as_str()).collect();
        assert_eq!(ids, vec!["p3", "p4", "radio1", "radio2"]);
        assert_eq!(q.manual_upcoming_len(), 2);
    }

    #[test]
    fn manual_queue_actions_play_before_radio_mix_tracks() {
        let mut q = PlayQueue::default();
        q.play_single(track("seed"));
        q.extend_upcoming([track("radio1"), track("radio2")]);

        // Add to Queue inserts before Radio Mix tracks (in FIFO order among manual tracks)
        q.enqueue(track("manual1"));
        q.enqueue(track("manual2"));
        // Play Next inserts at the very front
        q.play_next(track("next_up"));

        let ids: Vec<&str> = q.upcoming().iter().map(|t| t.id.as_str()).collect();
        assert_eq!(ids, vec!["next_up", "manual1", "manual2", "radio1", "radio2"]);
        assert_eq!(q.manual_upcoming_len(), 3);

        // Removing a manual item updates manual_upcoming_len; next Add to Queue still precedes Radio
        assert_eq!(q.remove_upcoming(1).map(|t| t.id), Some("manual1".into()));
        assert_eq!(q.manual_upcoming_len(), 2);
        q.enqueue(track("manual3"));
        let ids2: Vec<&str> = q.upcoming().iter().map(|t| t.id.as_str()).collect();
        assert_eq!(ids2, vec!["next_up", "manual2", "manual3", "radio1", "radio2"]);

        // Advancing plays all manual tracks before Radio Mix tracks
        assert_eq!(q.advance(true).map(|t| t.id), Some("next_up".into()));
        assert_eq!(q.jump_to_upcoming(0).map(|t| t.id), Some("manual2".into()));
        assert_eq!(q.manual_upcoming_len(), 1);
        assert_eq!(q.advance(true).map(|t| t.id), Some("manual3".into()));
        assert_eq!(q.manual_upcoming_len(), 0);
        assert_eq!(q.advance(true).map(|t| t.id), Some("radio1".into()));
    }
}
