//! Local-only SQLite persistence for per-note AI conversations.
//!
//! Security & privacy guarantees:
//! - Never mirrored into `sync_outbox`, `pages_fts`, or workspace exports.
//! - Cascade-deleted automatically when a page is permanently deleted.

use crate::db::{new_id, now, Db, Error, Result};
use rusqlite::{params, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

pub const SCHEMA_V12: &str = "
CREATE TABLE ai_chats (
  id         TEXT PRIMARY KEY,
  page_id    TEXT NOT NULL REFERENCES pages(id) ON DELETE CASCADE,
  created_at INTEGER NOT NULL,
  updated_at INTEGER NOT NULL
);
CREATE INDEX idx_ai_chats_page ON ai_chats(page_id, updated_at DESC);

CREATE TABLE ai_messages (
  id            TEXT PRIMARY KEY,
  chat_id       TEXT NOT NULL REFERENCES ai_chats(id) ON DELETE CASCADE,
  role          TEXT NOT NULL,
  provider      TEXT NOT NULL DEFAULT '',
  model         TEXT NOT NULL DEFAULT '',
  content       TEXT NOT NULL DEFAULT '',
  added_to_note INTEGER NOT NULL DEFAULT 0,
  error         TEXT,
  created_at    INTEGER NOT NULL
);
CREATE INDEX idx_ai_messages_chat ON ai_messages(chat_id, created_at ASC);

CREATE TABLE ai_message_images (
  id         TEXT PRIMARY KEY,
  message_id TEXT NOT NULL REFERENCES ai_messages(id) ON DELETE CASCADE,
  mime       TEXT NOT NULL DEFAULT 'image/png',
  alt        TEXT NOT NULL DEFAULT '',
  file_id    TEXT REFERENCES files(id) ON DELETE SET NULL,
  data_url   TEXT NOT NULL DEFAULT '',
  source     TEXT NOT NULL DEFAULT 'generated',
  created_at INTEGER NOT NULL
);
CREATE INDEX idx_ai_msg_images_msg ON ai_message_images(message_id);
";

pub const SCHEMA_V13: &str = "
ALTER TABLE ai_chats ADD COLUMN provider TEXT NOT NULL DEFAULT '';
ALTER TABLE ai_chats ADD COLUMN model TEXT NOT NULL DEFAULT '';
ALTER TABLE ai_chats ADD COLUMN effort TEXT NOT NULL DEFAULT 'auto';
ALTER TABLE ai_chats ADD COLUMN show_reasoning INTEGER NOT NULL DEFAULT 0;

ALTER TABLE ai_messages ADD COLUMN effort TEXT NOT NULL DEFAULT '';
ALTER TABLE ai_messages ADD COLUMN reasoning TEXT NOT NULL DEFAULT '';
";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct AiImageRecord {
    pub id: String,
    pub message_id: String,
    pub mime: String,
    pub alt: String,
    pub file_id: Option<String>,
    pub stored: Option<String>,
    pub data_url: String,
    pub source: String,
    pub created_at: i64,
}

#[derive(Debug, Clone)]
pub struct NewAiImage {
    pub mime: String,
    pub alt: String,
    pub file_id: Option<String>,
    pub data_url: String,
    pub source: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AiMessageRecord {
    pub id: String,
    pub chat_id: String,
    pub role: String,
    pub provider: String,
    pub model: String,
    #[serde(default)]
    pub effort: String,
    pub content: String,
    #[serde(default)]
    pub reasoning: String,
    pub added_to_note: bool,
    pub error: Option<String>,
    pub created_at: i64,
    pub images: Vec<AiImageRecord>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AiChatHistory {
    pub chat_id: String,
    pub page_id: String,
    #[serde(default)]
    pub provider: String,
    #[serde(default)]
    pub model: String,
    #[serde(default)]
    pub effort: String,
    #[serde(default)]
    pub show_reasoning: bool,
    pub created_at: i64,
    pub updated_at: i64,
    pub messages: Vec<AiMessageRecord>,
}

impl Db {
    fn assert_page_exists(&self, page_id: &str) -> Result<()> {
        let exists: Option<String> = self
            .reader()
            .query_row("SELECT id FROM pages WHERE id = ?1", [page_id], |r| r.get(0))
            .optional()?;
        if exists.is_none() {
            return Err(Error("Note page not found".into()));
        }
        Ok(())
    }

    pub fn ai_ensure_chat(&self, page_id: &str) -> Result<String> {
        self.assert_page_exists(page_id)?;
        let conn = self.conn();
        let existing: Option<String> = conn
            .query_row(
                "SELECT id FROM ai_chats WHERE page_id = ?1 ORDER BY updated_at DESC, rowid DESC LIMIT 1",
                [page_id],
                |r| r.get(0),
            )
            .optional()?;
        if let Some(id) = existing {
            return Ok(id);
        }
        let id = new_id();
        let ts = now();
        conn.execute(
            "INSERT INTO ai_chats (id, page_id, created_at, updated_at) VALUES (?1, ?2, ?3, ?3)",
            params![id, page_id, ts],
        )?;
        Ok(id)
    }

    pub fn ai_new_chat_with_options(
        &self,
        page_id: &str,
        provider: &str,
        model: &str,
        effort: &str,
        show_reasoning: bool,
    ) -> Result<AiChatHistory> {
        self.assert_page_exists(page_id)?;
        let clean_effort = if effort.trim().is_empty() { "auto" } else { effort.trim() };
        let show_int: i64 = if show_reasoning { 1 } else { 0 };
        let mut conn = self.conn();
        let tx = conn.transaction()?;
        // Prune previously created empty threads for this page so "New chat" twice never leaves dead rows.
        tx.execute(
            "DELETE FROM ai_chats WHERE page_id = ?1 AND NOT EXISTS (SELECT 1 FROM ai_messages m WHERE m.chat_id = ai_chats.id)",
            [page_id],
        )?;
        let id = new_id();
        let ts = now();
        tx.execute(
            "INSERT INTO ai_chats (id, page_id, provider, model, effort, show_reasoning, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?7)",
            params![id, page_id, provider.trim(), model.trim(), clean_effort, show_int, ts],
        )?;
        tx.commit()?;
        Ok(AiChatHistory {
            chat_id: id,
            page_id: page_id.to_string(),
            provider: provider.trim().to_string(),
            model: model.trim().to_string(),
            effort: clean_effort.to_string(),
            show_reasoning,
            created_at: ts,
            updated_at: ts,
            messages: Vec::new(),
        })
    }

    pub fn ai_set_chat_options(
        &self,
        page_id: &str,
        chat_id: Option<&str>,
        provider: &str,
        model: &str,
        effort: &str,
        show_reasoning: bool,
    ) -> Result<AiChatHistory> {
        let cid = match chat_id.map(str::trim).filter(|s| !s.is_empty()) {
            Some(c) => c.to_string(),
            None => self.ai_ensure_chat(page_id)?,
        };
        let clean_effort = if effort.trim().is_empty() { "auto" } else { effort.trim() };
        let show_int: i64 = if show_reasoning { 1 } else { 0 };
        let updated = self.conn().execute(
            "UPDATE ai_chats
             SET provider = ?2, model = ?3, effort = ?4, show_reasoning = ?5
             WHERE id = ?1 AND page_id = ?6",
            params![cid, provider.trim(), model.trim(), clean_effort, show_int, page_id],
        )?;
        if updated == 0 {
            let fresh_cid = self.ai_ensure_chat(page_id)?;
            self.conn().execute(
                "UPDATE ai_chats
                 SET provider = ?2, model = ?3, effort = ?4, show_reasoning = ?5
                 WHERE id = ?1",
                params![fresh_cid, provider.trim(), model.trim(), clean_effort, show_int],
            )?;
        }
        self.ai_history_load(page_id)?
            .ok_or_else(|| Error("Failed to load chat after updating options".into()))
    }

    pub fn ai_history_load(&self, page_id: &str) -> Result<Option<AiChatHistory>> {
        let conn = self.reader();
        let chat: Option<(String, String, String, String, i64, i64, i64)> = conn
            .query_row(
                "SELECT id, provider, model, effort, show_reasoning, created_at, updated_at
                 FROM ai_chats
                 WHERE page_id = ?1
                 ORDER BY updated_at DESC, rowid DESC
                 LIMIT 1",
                [page_id],
                |r| {
                    Ok((
                        r.get(0)?,
                        r.get(1)?,
                        r.get(2)?,
                        r.get(3)?,
                        r.get(4)?,
                        r.get(5)?,
                        r.get(6)?,
                    ))
                },
            )
            .optional()?;
        let Some((chat_id, provider, model, effort, show_int, created_at, updated_at)) = chat else {
            return Ok(None);
        };
        let messages = Self::read_chat_messages(&conn, &chat_id)?;
        Ok(Some(AiChatHistory {
            chat_id,
            page_id: page_id.to_string(),
            provider,
            model,
            effort: if effort.trim().is_empty() { "auto".into() } else { effort },
            show_reasoning: show_int != 0,
            created_at,
            updated_at,
            messages,
        }))
    }

    pub fn ai_load_chat_messages(&self, chat_id: &str) -> Result<Vec<AiMessageRecord>> {
        let conn = self.reader();
        Self::read_chat_messages(&conn, chat_id)
    }

    fn read_chat_messages(conn: &rusqlite::Connection, chat_id: &str) -> Result<Vec<AiMessageRecord>> {
        let mut img_stmt = conn.prepare(
            "SELECT i.id, i.message_id, i.mime, i.alt, i.file_id,
                    CASE WHEN f.deleted_at IS NULL THEN f.stored ELSE NULL END AS stored,
                    i.data_url, i.source, i.created_at
             FROM ai_message_images i
             JOIN ai_messages m ON m.id = i.message_id
             LEFT JOIN files f ON f.id = i.file_id
             WHERE m.chat_id = ?1
             ORDER BY i.created_at ASC, i.rowid ASC",
        )?;
        let img_rows = img_stmt.query_map([chat_id], |r| {
            Ok(AiImageRecord {
                id: r.get(0)?,
                message_id: r.get(1)?,
                mime: r.get(2)?,
                alt: r.get(3)?,
                file_id: r.get(4)?,
                stored: r.get(5)?,
                data_url: r.get(6)?,
                source: r.get(7)?,
                created_at: r.get(8)?,
            })
        })?;
        let mut by_msg: HashMap<String, Vec<AiImageRecord>> = HashMap::new();
        for img in img_rows {
            let rec = img?;
            by_msg.entry(rec.message_id.clone()).or_default().push(rec);
        }

        let mut msg_stmt = conn.prepare(
            "SELECT id, chat_id, role, provider, model, effort, content, reasoning, added_to_note, error, created_at
             FROM ai_messages
             WHERE chat_id = ?1
             ORDER BY created_at ASC, rowid ASC",
        )?;
        let msg_rows = msg_stmt.query_map([chat_id], |r| {
            let id: String = r.get(0)?;
            Ok(AiMessageRecord {
                id,
                chat_id: r.get(1)?,
                role: r.get(2)?,
                provider: r.get(3)?,
                model: r.get(4)?,
                effort: r.get(5)?,
                content: r.get(6)?,
                reasoning: r.get(7)?,
                added_to_note: r.get::<_, i64>(8)? != 0,
                error: r.get(9)?,
                created_at: r.get(10)?,
                images: Vec::new(),
            })
        })?;
        let mut out = Vec::new();
        for row in msg_rows {
            let mut m = row?;
            if let Some(imgs) = by_msg.remove(&m.id) {
                m.images = imgs;
            }
            out.push(m);
        }
        Ok(out)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn ai_insert_message(
        &self,
        chat_id: &str,
        role: &str,
        provider: &str,
        model: &str,
        content: &str,
        error: Option<&str>,
        images: &[NewAiImage],
    ) -> Result<AiMessageRecord> {
        self.ai_insert_message_with_effort(chat_id, role, provider, model, "", content, error, images)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn ai_insert_message_with_effort(
        &self,
        chat_id: &str,
        role: &str,
        provider: &str,
        model: &str,
        effort: &str,
        content: &str,
        error: Option<&str>,
        images: &[NewAiImage],
    ) -> Result<AiMessageRecord> {
        let mut conn = self.conn();
        let tx = conn.transaction()?;
        let msg_id = new_id();
        let ts = now();
        tx.execute(
            "INSERT INTO ai_messages (id, chat_id, role, provider, model, effort, content, reasoning, added_to_note, error, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, '', 0, ?8, ?9)",
            params![msg_id, chat_id, role, provider, model, effort, content, error, ts],
        )?;
        let mut saved_imgs = Vec::with_capacity(images.len());
        for img in images {
            let img_id = new_id();
            tx.execute(
                "INSERT INTO ai_message_images (id, message_id, mime, alt, file_id, data_url, source, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                params![
                    img_id,
                    msg_id,
                    img.mime,
                    img.alt,
                    img.file_id,
                    img.data_url,
                    img.source,
                    ts
                ],
            )?;
            saved_imgs.push(AiImageRecord {
                id: img_id,
                message_id: msg_id.clone(),
                mime: img.mime.clone(),
                alt: img.alt.clone(),
                file_id: img.file_id.clone(),
                stored: None,
                data_url: img.data_url.clone(),
                source: img.source.clone(),
                created_at: ts,
            });
        }
        tx.execute(
            "UPDATE ai_chats SET updated_at = ?2 WHERE id = ?1",
            params![chat_id, ts],
        )?;
        tx.commit()?;
        Ok(AiMessageRecord {
            id: msg_id,
            chat_id: chat_id.to_string(),
            role: role.to_string(),
            provider: provider.to_string(),
            model: model.to_string(),
            effort: effort.to_string(),
            content: content.to_string(),
            reasoning: String::new(),
            added_to_note: false,
            error: error.map(str::to_string),
            created_at: ts,
            images: saved_imgs,
        })
    }

    pub fn ai_update_message_with_reasoning(
        &self,
        message_id: &str,
        content: &str,
        reasoning: &str,
        error: Option<&str>,
    ) -> Result<()> {
        let ts = now();
        let mut conn = self.conn();
        let tx = conn.transaction()?;
        tx.execute(
            "UPDATE ai_messages SET content = ?2, reasoning = ?3, error = ?4 WHERE id = ?1",
            params![message_id, content, reasoning, error],
        )?;
        tx.execute(
            "UPDATE ai_chats SET updated_at = ?2 WHERE id = (SELECT chat_id FROM ai_messages WHERE id = ?1)",
            params![message_id, ts],
        )?;
        tx.commit()?;
        Ok(())
    }

    pub fn ai_append_message_image(
        &self,
        message_id: &str,
        img: &NewAiImage,
    ) -> Result<AiImageRecord> {
        let img_id = new_id();
        let ts = now();
        self.conn().execute(
            "INSERT INTO ai_message_images (id, message_id, mime, alt, file_id, data_url, source, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                img_id,
                message_id,
                img.mime,
                img.alt,
                img.file_id,
                img.data_url,
                img.source,
                ts
            ],
        )?;
        Ok(AiImageRecord {
            id: img_id,
            message_id: message_id.to_string(),
            mime: img.mime.clone(),
            alt: img.alt.clone(),
            file_id: img.file_id.clone(),
            stored: None,
            data_url: img.data_url.clone(),
            source: img.source.clone(),
            created_at: ts,
        })
    }

    pub fn ai_mark_message_added(&self, message_id: &str, added: bool) -> Result<()> {
        let val: i64 = if added { 1 } else { 0 };
        self.conn().execute(
            "UPDATE ai_messages SET added_to_note = ?2 WHERE id = ?1",
            params![message_id, val],
        )?;
        Ok(())
    }

    pub fn ai_link_message_image_file(&self, image_id: &str, file_id: &str) -> Result<()> {
        self.conn().execute(
            "UPDATE ai_message_images SET file_id = ?2 WHERE id = ?1",
            params![image_id, file_id],
        )?;
        Ok(())
    }

    pub fn ai_truncate_from(&self, chat_id: &str, message_id: &str) -> Result<()> {
        let mut conn = self.conn();
        let tx = conn.transaction()?;
        let rowid: Option<i64> = tx
            .query_row(
                "SELECT rowid FROM ai_messages WHERE id = ?1 AND chat_id = ?2",
                params![message_id, chat_id],
                |r| r.get(0),
            )
            .optional()?;
        if let Some(rid) = rowid {
            tx.execute(
                "DELETE FROM ai_messages WHERE chat_id = ?1 AND rowid >= ?2",
                params![chat_id, rid],
            )?;
            tx.execute(
                "UPDATE ai_chats SET updated_at = ?2 WHERE id = ?1",
                params![chat_id, now()],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    pub fn ai_history_clear_page(&self, page_id: &str) -> Result<()> {
        self.conn()
            .execute("DELETE FROM ai_chats WHERE page_id = ?1", [page_id])?;
        Ok(())
    }

    pub fn ai_history_delete_all(&self) -> Result<()> {
        self.conn().execute("DELETE FROM ai_chats", [])?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_db() -> Db {
        let dir = std::env::temp_dir().join(format!("td-ai-hist-{}", uuid::Uuid::new_v4().simple()));
        Db::open(&dir).expect("open db")
    }

    #[test]
    fn chat_messages_and_images_roundtrip() {
        let db = temp_db();
        let page = db.create_page(None, None, "Kernel notes", "").unwrap();
        let chat_id = db.ai_ensure_chat(&page.id).unwrap();

        let att = NewAiImage {
            mime: "image/png".into(),
            alt: "diagram".into(),
            file_id: None,
            data_url: "data:image/png;base64,iVBORw0KGgo=".into(),
            source: "attachment".into(),
        };
        let u = db
            .ai_insert_message(&chat_id, "user", "openai", "gpt-4o", "Explain?", None, &[att])
            .unwrap();
        assert_eq!(u.images.len(), 1);
        assert_eq!(u.images[0].source, "attachment");

        let a = db
            .ai_insert_message(&chat_id, "assistant", "openai", "gpt-4o", "", None, &[])
            .unwrap();
        db.ai_update_message_with_reasoning(&a.id, "Answer with $E=mc^2$.", "", None)
            .unwrap();
        db.ai_mark_message_added(&a.id, true).unwrap();

        let file = db.import_file(b"pngbytes", "chart.png", "image/png").unwrap();
        db.ai_link_message_image_file(&u.images[0].id, &file.id)
            .unwrap();

        let loaded = db.ai_history_load(&page.id).unwrap().expect("history");
        assert_eq!(loaded.chat_id, chat_id);
        assert_eq!(loaded.messages.len(), 2);
        assert_eq!(loaded.messages[0].images[0].stored.as_deref(), Some(file.stored.as_str()));
        assert_eq!(loaded.messages[1].content, "Answer with $E=mc^2$.");
        assert!(loaded.messages[1].added_to_note);
    }

    #[test]
    fn new_chat_truncate_and_clear() {
        let db = temp_db();
        let page = db.create_page(None, None, "DSA", "").unwrap();
        let c1 = db.ai_ensure_chat(&page.id).unwrap();
        let m1 = db
            .ai_insert_message(&c1, "user", "anthropic", "claude-3-7", "Q1", None, &[])
            .unwrap();
        let m2 = db
            .ai_insert_message(&c1, "assistant", "anthropic", "claude-3-7", "A1", None, &[])
            .unwrap();
        let _m3 = db
            .ai_insert_message(&c1, "user", "anthropic", "claude-3-7", "Q2", None, &[])
            .unwrap();
        db.ai_truncate_from(&c1, &m2.id).unwrap();
        let loaded = db.ai_history_load(&page.id).unwrap().unwrap();
        assert_eq!(loaded.messages.len(), 1);
        assert_eq!(loaded.messages[0].id, m1.id);

        let c2 = db
            .ai_new_chat_with_options(&page.id, "openai", "gpt-5", "high", true)
            .unwrap();
        assert_ne!(c2.chat_id, c1);
        assert!(c2.messages.is_empty());
        let c2_loaded = db.ai_history_load(&page.id).unwrap().unwrap();
        assert_eq!(c2_loaded.chat_id, c2.chat_id);
        assert_eq!(c2_loaded.provider, "openai");
        assert_eq!(c2_loaded.model, "gpt-5");
        assert_eq!(c2_loaded.effort, "high");
        assert!(c2_loaded.show_reasoning);

        db.ai_history_clear_page(&page.id).unwrap();
        assert!(db.ai_history_load(&page.id).unwrap().is_none());
    }

    #[test]
    fn deleting_page_cascades_ai_history_and_skips_outbox() {
        let db = temp_db();
        let parent = db.create_page(None, None, "Course", "").unwrap();
        let child = db.create_page(Some(&parent.id), None, "Week 1", "").unwrap();

        for p in [&parent.id, &child.id] {
            let cid = db.ai_ensure_chat(p).unwrap();
            let img = NewAiImage {
                mime: "image/png".into(),
                alt: "".into(),
                file_id: None,
                data_url: "data:image/png;base64,AA==".into(),
                source: "generated".into(),
            };
            db.ai_insert_message(&cid, "assistant", "gemini", "gemini-2.5-flash", "Hi", None, &[img])
                .unwrap();
        }
        let pending_before: i64 = db
            .conn()
            .query_row("SELECT count(*) FROM sync_outbox", [], |r| r.get(0))
            .unwrap();
        let cid = db.ai_ensure_chat(&child.id).unwrap();
        db.ai_insert_message(&cid, "user", "openai", "gpt-4o", "Test", None, &[])
            .unwrap();
        let pending_after: i64 = db
            .conn()
            .query_row("SELECT count(*) FROM sync_outbox", [], |r| r.get(0))
            .unwrap();
        assert_eq!(pending_before, pending_after, "AI messages must never enter sync_outbox");

        db.delete_page(&parent.id).unwrap();
        let conn = db.conn();
        let chats: i64 = conn
            .query_row("SELECT COUNT(*) FROM ai_chats", [], |r| r.get(0))
            .unwrap();
        let msgs: i64 = conn
            .query_row("SELECT COUNT(*) FROM ai_messages", [], |r| r.get(0))
            .unwrap();
        let imgs: i64 = conn
            .query_row("SELECT COUNT(*) FROM ai_message_images", [], |r| r.get(0))
            .unwrap();
        assert_eq!((chats, msgs, imgs), (0, 0, 0));
    }

    #[test]
    fn empty_trash_and_delete_all_remove_ai_history() {
        let db = temp_db();
        let p1 = db.create_page(None, None, "Note 1", "").unwrap();
        let p2 = db.create_page(None, None, "Note 2", "").unwrap();
        for p in [&p1.id, &p2.id] {
            let cid = db.ai_ensure_chat(p).unwrap();
            db.ai_insert_message(&cid, "user", "custom", "llama3", "Hi", None, &[])
                .unwrap();
        }
        db.trash_page(&p1.id).unwrap();
        db.empty_trash().unwrap();
        assert!(db.ai_history_load(&p1.id).unwrap().is_none());
        assert!(db.ai_history_load(&p2.id).unwrap().is_some());

        db.ai_history_delete_all().unwrap();
        assert!(db.ai_history_load(&p2.id).unwrap().is_none());
    }

    #[test]
    fn migrates_v12_database_with_existing_chats_to_v13() {
        let dir = std::env::temp_dir().join(format!("td-ai-v13-{}", uuid::Uuid::new_v4().simple()));
        // Create initial DB at current schema, roll back user_version + recreate V12 AI tables cleanly to simulate V12 upgrade.
        {
            let db = Db::open(&dir).unwrap();
            let p = db.create_page(None, None, "Systems", "").unwrap();
            let conn = db.conn();
            conn.execute_batch(
                "DROP TABLE ai_message_images;
                 DROP TABLE ai_messages;
                 DROP TABLE ai_chats;",
            )
            .unwrap();
            conn.execute_batch(SCHEMA_V12).unwrap();
            conn.execute_batch("PRAGMA user_version = 12;").unwrap();
            conn.execute(
                "INSERT INTO ai_chats (id, page_id, created_at, updated_at) VALUES ('c-old', ?1, 100, 100)",
                [&p.id],
            )
            .unwrap();
            conn.execute(
                "INSERT INTO ai_messages (id, chat_id, role, provider, model, content, added_to_note, created_at)
                 VALUES ('m-old', 'c-old', 'assistant', 'anthropic', 'claude-sonnet-4-5', 'Legacy reply', 0, 101)",
                [],
            )
            .unwrap();
        }

        let upgraded = Db::open(&dir).unwrap();
        let page_id: String = upgraded
            .conn()
            .query_row("SELECT page_id FROM ai_chats WHERE id = 'c-old'", [], |r| r.get(0))
            .unwrap();
        let hist = upgraded.ai_history_load(&page_id).unwrap().unwrap();
        assert_eq!(hist.chat_id, "c-old");
        assert_eq!(hist.provider, "");
        assert_eq!(hist.model, "");
        assert_eq!(hist.effort, "auto");
        assert!(!hist.show_reasoning);
        assert_eq!(hist.messages.len(), 1);
        assert_eq!(hist.messages[0].effort, "");
        assert_eq!(hist.messages[0].reasoning, "");

        let updated = upgraded
            .ai_set_chat_options(&page_id, Some("c-old"), "openai", "gpt-5", "high", true)
            .unwrap();
        assert_eq!(updated.provider, "openai");
        assert_eq!(updated.model, "gpt-5");
        assert_eq!(updated.effort, "high");
        assert!(updated.show_reasoning);
    }
}
