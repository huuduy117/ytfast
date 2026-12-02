use std::collections::HashSet;
use std::fs;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result};
use rusqlite::{Connection, params};
use serde::{Deserialize, Serialize};

use crate::model::Track;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlaylistSummary {
    pub id: i64,
    pub name: String,
    pub source_url: Option<String>,
    pub track_count: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CachedStreamRow {
    pub track: Track,
    pub url: String,
    pub content_length: Option<u64>,
    pub user_agent: Option<String>,
    pub expires_at_unix: u64,
}

#[derive(Clone, Debug, Default)]
pub struct LibrarySnapshot {
    pub liked: Vec<Track>,
    pub liked_ids: HashSet<String>,
    pub history: Vec<Track>,
    pub playlists: Vec<PlaylistSummary>,
}

pub struct LibraryDb {
    conn: Connection,
}

impl LibraryDb {
    pub fn open(path: &Path) -> Result<Self> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)
                .with_context(|| format!("create db directory {}", parent.display()))?;
        }
        let conn = Connection::open(path)
            .with_context(|| format!("open SQLite db at {}", path.display()))?;
        let db = Self { conn };
        db.init_schema()?;
        Ok(db)
    }

    pub fn open_in_memory() -> Result<Self> {
        let conn = Connection::open_in_memory()?;
        let db = Self { conn };
        db.init_schema()?;
        Ok(db)
    }

    fn init_schema(&self) -> Result<()> {
        self.conn.execute_batch(
            "PRAGMA journal_mode = WAL;
             PRAGMA synchronous = NORMAL;
             PRAGMA foreign_keys = ON;

             CREATE TABLE IF NOT EXISTS tracks (
                 video_id TEXT PRIMARY KEY,
                 title TEXT NOT NULL,
                 channel TEXT NOT NULL,
                 duration_secs INTEGER,
                 thumbnail_url TEXT
             );

             CREATE TABLE IF NOT EXISTS liked_tracks (
                 video_id TEXT PRIMARY KEY REFERENCES tracks(video_id) ON DELETE CASCADE,
                 liked_at INTEGER NOT NULL
             );

             CREATE TABLE IF NOT EXISTS playlists (
                 id INTEGER PRIMARY KEY AUTOINCREMENT,
                 name TEXT NOT NULL,
                 source_url TEXT,
                 created_at INTEGER NOT NULL
             );

             CREATE TABLE IF NOT EXISTS playlist_items (
                 playlist_id INTEGER NOT NULL REFERENCES playlists(id) ON DELETE CASCADE,
                 position INTEGER NOT NULL,
                 video_id TEXT NOT NULL REFERENCES tracks(video_id) ON DELETE CASCADE,
                 PRIMARY KEY (playlist_id, position)
             );

             CREATE TABLE IF NOT EXISTS play_history (
                 id INTEGER PRIMARY KEY AUTOINCREMENT,
                 video_id TEXT NOT NULL REFERENCES tracks(video_id) ON DELETE CASCADE,
                 played_at INTEGER NOT NULL
             );

             CREATE INDEX IF NOT EXISTS idx_history_played_at ON play_history(played_at DESC);

             CREATE TABLE IF NOT EXISTS stream_cache (
                 video_id TEXT PRIMARY KEY,
                 url TEXT NOT NULL,
                 content_length INTEGER,
                 user_agent TEXT,
                 expires_at_unix INTEGER NOT NULL,
                 title TEXT NOT NULL,
                 channel TEXT NOT NULL,
                 duration_secs INTEGER,
                 thumbnail_url TEXT,
                 cached_at INTEGER NOT NULL
             );

             CREATE INDEX IF NOT EXISTS idx_stream_cache_expires ON stream_cache(expires_at_unix);",
        )?;
        Ok(())
    }

    fn upsert_track(&self, track: &Track) -> Result<()> {
        self.conn.execute(
            "INSERT INTO tracks (video_id, title, channel, duration_secs, thumbnail_url)
             VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(video_id) DO UPDATE SET
                 title = excluded.title,
                 channel = excluded.channel,
                 duration_secs = COALESCE(excluded.duration_secs, tracks.duration_secs),
                 thumbnail_url = COALESCE(excluded.thumbnail_url, tracks.thumbnail_url)",
            params![
                track.id,
                track.title,
                track.channel,
                track.duration_secs.map(|d| d as i64),
                track.thumbnail_url,
            ],
        )?;
        Ok(())
    }

    pub fn snapshot(&self, history_limit: usize) -> Result<LibrarySnapshot> {
        let liked = self.liked_tracks()?;
        let liked_ids = liked.iter().map(|t| t.id.clone()).collect();
        let history = self.recent_history(history_limit)?;
        let playlists = self.list_playlists()?;
        Ok(LibrarySnapshot {
            liked,
            liked_ids,
            history,
            playlists,
        })
    }

    /// Toggles liked status for `track`, returning `true` if now liked.
    pub fn toggle_like(&self, track: &Track) -> Result<bool> {
        self.upsert_track(track)?;
        let deleted = self.conn.execute(
            "DELETE FROM liked_tracks WHERE video_id = ?1",
            params![track.id],
        )?;
        if deleted > 0 {
            return Ok(false);
        }
        self.conn.execute(
            "INSERT INTO liked_tracks (video_id, liked_at) VALUES (?1, ?2)",
            params![track.id, now_unix()],
        )?;
        Ok(true)
    }

    pub fn liked_tracks(&self) -> Result<Vec<Track>> {
        let mut stmt = self.conn.prepare(
            "SELECT t.video_id, t.title, t.channel, t.duration_secs, t.thumbnail_url
             FROM liked_tracks l
             JOIN tracks t ON t.video_id = l.video_id
             ORDER BY l.liked_at DESC",
        )?;
        let rows = stmt.query_map([], row_to_track)?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    pub fn record_play(&self, track: &Track) -> Result<()> {
        self.upsert_track(track)?;
        self.conn.execute(
            "INSERT INTO play_history (video_id, played_at) VALUES (?1, ?2)",
            params![track.id, now_unix()],
        )?;
        // Cap play_history at 500 entries so DB stays tiny forever.
        self.conn.execute(
            "DELETE FROM play_history WHERE id NOT IN (
                 SELECT id FROM play_history ORDER BY id DESC LIMIT 500
             )",
            [],
        )?;
        Ok(())
    }

    pub fn recent_history(&self, limit: usize) -> Result<Vec<Track>> {
        let mut stmt = self.conn.prepare(
            "SELECT t.video_id, t.title, t.channel, t.duration_secs, t.thumbnail_url
             FROM play_history h
             JOIN tracks t ON t.video_id = h.video_id
             WHERE h.id IN (
                 SELECT MAX(id) FROM play_history GROUP BY video_id
             )
             ORDER BY h.id DESC
             LIMIT ?1",
        )?;
        let rows = stmt.query_map(params![limit as i64], row_to_track)?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    pub fn create_playlist(&self, name: &str, source_url: Option<&str>) -> Result<PlaylistSummary> {
        let trimmed = name.trim();
        let final_name = if trimmed.is_empty() {
            "Untitled Playlist"
        } else {
            trimmed
        };
        self.conn.execute(
            "INSERT INTO playlists (name, source_url, created_at) VALUES (?1, ?2, ?3)",
            params![final_name, source_url, now_unix()],
        )?;
        let id = self.conn.last_insert_rowid();
        Ok(PlaylistSummary {
            id,
            name: final_name.to_owned(),
            source_url: source_url.map(str::to_owned),
            track_count: 0,
        })
    }

    pub fn create_playlist_with_tracks(
        &mut self,
        name: &str,
        source_url: Option<&str>,
        tracks: &[Track],
    ) -> Result<PlaylistSummary> {
        let mut summary = self.create_playlist(name, source_url)?;
        let tx = self.conn.transaction()?;
        for (pos, track) in tracks.iter().enumerate() {
            tx.execute(
                "INSERT INTO tracks (video_id, title, channel, duration_secs, thumbnail_url)
                 VALUES (?1, ?2, ?3, ?4, ?5)
                 ON CONFLICT(video_id) DO UPDATE SET
                     title = excluded.title,
                     channel = excluded.channel,
                     duration_secs = COALESCE(excluded.duration_secs, tracks.duration_secs),
                     thumbnail_url = COALESCE(excluded.thumbnail_url, tracks.thumbnail_url)",
                params![
                    track.id,
                    track.title,
                    track.channel,
                    track.duration_secs.map(|d| d as i64),
                    track.thumbnail_url,
                ],
            )?;
            tx.execute(
                "INSERT INTO playlist_items (playlist_id, position, video_id) VALUES (?1, ?2, ?3)",
                params![summary.id, pos as i64, track.id],
            )?;
        }
        tx.commit()?;
        summary.track_count = tracks.len();
        Ok(summary)
    }

    pub fn delete_playlist(&self, playlist_id: i64) -> Result<()> {
        self.conn
            .execute("DELETE FROM playlists WHERE id = ?1", params![playlist_id])?;
        Ok(())
    }

    pub fn list_playlists(&self) -> Result<Vec<PlaylistSummary>> {
        let mut stmt = self.conn.prepare(
            "SELECT p.id, p.name, p.source_url, COUNT(pi.video_id)
             FROM playlists p
             LEFT JOIN playlist_items pi ON pi.playlist_id = p.id
             GROUP BY p.id
             ORDER BY p.created_at DESC",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok(PlaylistSummary {
                id: row.get(0)?,
                name: row.get(1)?,
                source_url: row.get(2)?,
                track_count: row.get::<_, i64>(3)?.max(0) as usize,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    pub fn playlist_tracks(&self, playlist_id: i64) -> Result<Vec<Track>> {
        let mut stmt = self.conn.prepare(
            "SELECT t.video_id, t.title, t.channel, t.duration_secs, t.thumbnail_url
             FROM playlist_items pi
             JOIN tracks t ON t.video_id = pi.video_id
             WHERE pi.playlist_id = ?1
             ORDER BY pi.position ASC",
        )?;
        let rows = stmt.query_map(params![playlist_id], row_to_track)?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    pub fn add_track_to_playlist(&self, playlist_id: i64, track: &Track) -> Result<()> {
        self.upsert_track(track)?;
        let next_pos: i64 = self.conn.query_row(
            "SELECT COALESCE(MAX(position) + 1, 0) FROM playlist_items WHERE playlist_id = ?1",
            params![playlist_id],
            |row| row.get(0),
        )?;
        self.conn.execute(
            "INSERT INTO playlist_items (playlist_id, position, video_id) VALUES (?1, ?2, ?3)",
            params![playlist_id, next_pos, track.id],
        )?;
        Ok(())
    }

    pub fn remove_playlist_item(&mut self, playlist_id: i64, index: usize) -> Result<()> {
        let tracks = self.playlist_tracks(playlist_id)?;
        if index >= tracks.len() {
            return Ok(());
        }
        let tx = self.conn.transaction()?;
        tx.execute(
            "DELETE FROM playlist_items WHERE playlist_id = ?1",
            params![playlist_id],
        )?;
        for (new_pos, track) in tracks
            .into_iter()
            .enumerate()
            .filter(|(i, _)| *i != index)
            .map(|(_, t)| t)
            .enumerate()
        {
            tx.execute(
                "INSERT INTO playlist_items (playlist_id, position, video_id) VALUES (?1, ?2, ?3)",
                params![playlist_id, new_pos as i64, track.id],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    pub fn load_fresh_streams(
        &self,
        min_expires_at_unix: u64,
        limit: usize,
    ) -> Result<Vec<CachedStreamRow>> {
        self.conn.execute(
            "DELETE FROM stream_cache WHERE expires_at_unix <= ?1",
            params![min_expires_at_unix as i64],
        )?;
        let mut stmt = self.conn.prepare(
            "SELECT video_id, title, channel, duration_secs, thumbnail_url,
                    url, content_length, user_agent, expires_at_unix
             FROM stream_cache
             WHERE expires_at_unix > ?1
             ORDER BY cached_at DESC
             LIMIT ?2",
        )?;
        let rows = stmt.query_map(
            params![min_expires_at_unix as i64, limit as i64],
            |row| {
                let track = Track {
                    id: row.get(0)?,
                    title: row.get(1)?,
                    channel: row.get(2)?,
                    duration_secs: row.get::<_, Option<i64>>(3)?.map(|d| d.max(0) as u64),
                    thumbnail_url: row.get(4)?,
                };
                Ok(CachedStreamRow {
                    track,
                    url: row.get(5)?,
                    content_length: row.get::<_, Option<i64>>(6)?.map(|c| c.max(0) as u64),
                    user_agent: row.get(7)?,
                    expires_at_unix: row.get::<_, i64>(8)?.max(0) as u64,
                })
            },
        )?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    pub fn put_cached_stream(&self, row: &CachedStreamRow) -> Result<()> {
        self.conn.execute(
            "INSERT INTO stream_cache (
                 video_id, url, content_length, user_agent, expires_at_unix,
                 title, channel, duration_secs, thumbnail_url, cached_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)
             ON CONFLICT(video_id) DO UPDATE SET
                 url = excluded.url,
                 content_length = excluded.content_length,
                 user_agent = excluded.user_agent,
                 expires_at_unix = excluded.expires_at_unix,
                 title = excluded.title,
                 channel = excluded.channel,
                 duration_secs = excluded.duration_secs,
                 thumbnail_url = excluded.thumbnail_url,
                 cached_at = excluded.cached_at",
            params![
                row.track.id,
                row.url,
                row.content_length.map(|c| c as i64),
                row.user_agent,
                row.expires_at_unix as i64,
                row.track.title,
                row.track.channel,
                row.track.duration_secs.map(|d| d as i64),
                row.track.thumbnail_url,
                now_unix(),
            ],
        )?;
        self.conn.execute(
            "DELETE FROM stream_cache WHERE video_id NOT IN (
                 SELECT video_id FROM stream_cache ORDER BY cached_at DESC LIMIT 256
             )",
            [],
        )?;
        Ok(())
    }

    pub fn delete_cached_stream(&self, video_id: &str) -> Result<()> {
        self.conn.execute(
            "DELETE FROM stream_cache WHERE video_id = ?1",
            params![video_id],
        )?;
        Ok(())
    }
}

fn row_to_track(row: &rusqlite::Row<'_>) -> rusqlite::Result<Track> {
    Ok(Track {
        id: row.get(0)?,
        title: row.get(1)?,
        channel: row.get(2)?,
        duration_secs: row.get::<_, Option<i64>>(3)?.map(|d| d.max(0) as u64),
        thumbnail_url: row.get(4)?,
    })
}

fn now_unix() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(id: &str) -> Track {
        Track {
            id: id.into(),
            title: format!("Song {id}"),
            channel: "Artist".into(),
            duration_secs: Some(195),
            thumbnail_url: None,
        }
    }

    #[test]
    fn likes_history_and_playlists_crud() {
        let mut db = LibraryDb::open_in_memory().unwrap();
        let a = sample("aaaaaaaaaaa");
        let b = sample("bbbbbbbbbbb");

        assert!(db.toggle_like(&a).unwrap());
        assert_eq!(db.liked_tracks().unwrap().len(), 1);
        assert!(!db.toggle_like(&a).unwrap());
        assert!(db.liked_tracks().unwrap().is_empty());

        db.record_play(&a).unwrap();
        db.record_play(&b).unwrap();
        db.record_play(&a).unwrap();
        let hist = db.recent_history(10).unwrap();
        assert_eq!(hist.len(), 2);
        assert_eq!(hist[0].id, a.id);

        let pl = db
            .create_playlist_with_tracks("Gaming Mix", None, &[a.clone(), b.clone()])
            .unwrap();
        assert_eq!(pl.track_count, 2);
        db.remove_playlist_item(pl.id, 0).unwrap();
        let remaining = db.playlist_tracks(pl.id).unwrap();
        assert_eq!(remaining.len(), 1);
        assert_eq!(remaining[0].id, b.id);
    }

    #[test]
    fn stream_cache_persists_prunes_and_deletes() {
        let db = LibraryDb::open_in_memory().unwrap();
        let fresh = CachedStreamRow {
            track: sample("fresh111111"),
            url: "https://example.com/fresh.m4a".into(),
            content_length: Some(123_456),
            user_agent: Some("TestUA/1.0".into()),
            expires_at_unix: 2_000_000_000,
        };
        let stale = CachedStreamRow {
            track: sample("stale222222"),
            url: "https://example.com/stale.m4a".into(),
            content_length: None,
            user_agent: None,
            expires_at_unix: 1_000,
        };

        db.put_cached_stream(&fresh).unwrap();
        db.put_cached_stream(&stale).unwrap();

        let loaded = db.load_fresh_streams(10_000, 256).unwrap();
        assert_eq!(loaded.len(), 1);
        assert_eq!(loaded[0], fresh);

        db.delete_cached_stream(&fresh.track.id).unwrap();
        assert!(db.load_fresh_streams(10_000, 256).unwrap().is_empty());
    }
}
