use std::collections::{HashSet, VecDeque};

use crate::model::{RepeatMode, Track};

const MAX_HISTORY: usize = 100;

/// Manages the current track, upcoming queue, playback history, and autoplay toggle.
#[derive(Clone, Debug)]
pub struct PlayQueue {
    current: Option<Track>,
    upcoming: VecDeque<Track>,
    history: VecDeque<Track>,
    pub repeat: RepeatMode,
    pub autoplay: bool,
}

impl Default for PlayQueue {
    fn default() -> Self {
        Self {
            current: None,
            upcoming: VecDeque::new(),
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
        Some(first)
    }

    pub fn enqueue(&mut self, track: Track) {
        self.upcoming.push_back(track);
    }

    pub fn play_next(&mut self, track: Track) {
        self.upcoming.push_front(track);
    }

    pub fn remove_upcoming(&mut self, index: usize) -> Option<Track> {
        self.upcoming.remove(index)
    }

    pub fn clear_upcoming(&mut self) {
        self.upcoming.clear();
    }

    /// Replaces the upcoming queue, starts playing `seed`, and enables Autoplay Radio.
    pub fn start_radio(&mut self, seed: Track) -> Track {
        if let Some(prev) = self.current.take() {
            self.push_history(prev);
        }
        self.upcoming.clear();
        self.current = Some(seed.clone());
        self.autoplay = true;
        seed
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
            if let Some(prev) = self.current.replace(next.clone()) {
                if self.repeat == RepeatMode::All {
                    self.upcoming.push_back(prev.clone());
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
        }
        Some(prev)
    }

    pub fn jump_to_upcoming(&mut self, index: usize) -> Option<Track> {
        if index >= self.upcoming.len() {
            return None;
        }
        let target = self.upcoming.remove(index)?;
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
}
