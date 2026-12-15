#!/usr/bin/env python3
"""
Create a self-contained, local-only NotesDesk demo workspace (SQLite + files/)
with generic study courses, notes (math, code, tables, to-dos, flashcards,
diagrams), a multi-view database, calendar events, assignments, library files,
and sample (offline/fake) AI chat history.

Contains zero personal data, zero API keys, and zero web session cookies.

Usage:
    python3 scripts/seed-demo.py /tmp/notesdesk-demo
    THOUGHTDESK_DATA_DIR=/tmp/notesdesk-demo ./src-tauri/target/release/thought-desk
"""

from __future__ import annotations

import datetime as dt
import json
import os
import shutil
import sqlite3
import sys
import uuid
from pathlib import Path

try:
    from PIL import Image, ImageDraw, ImageFont
except ImportError:  # pragma: no cover - Pillow optional fallback
    Image = None


def uid(name: str) -> str:
    return str(uuid.uuid5(uuid.NAMESPACE_URL, f"notesdesk-demo:{name}"))


NOW_MS = int(dt.datetime(2026, 12, 1, 10, 0, 0, tzinfo=dt.timezone.utc).timestamp() * 1000)


def iso_day(offset: int) -> str:
    return (dt.date.today() + dt.timedelta(days=offset)).isoformat()


def generate_png_diagram(path: Path, title: str, boxes: list[tuple[str, str, tuple[int, int, int]]]) -> int:
    if Image is not None:
        w, h = 960, 320
        img = Image.new("RGB", (w, h), (248, 250, 252))
        draw = ImageDraw.Draw(img)
        font_lg = ImageFont.load_default(size=22) if hasattr(ImageFont, "load_default") else ImageFont.load_default()
        font_sm = ImageFont.load_default(size=15) if hasattr(ImageFont, "load_default") else ImageFont.load_default()

        draw.rectangle([16, 16, w - 16, h - 16], outline=(203, 213, 225), width=2)
        draw.text((36, 32), title, fill=(15, 23, 42), font=font_lg)

        margin_x = 42
        gap = 36
        box_w = (w - 2 * margin_x - gap * (len(boxes) - 1)) // max(1, len(boxes))
        box_y1, box_y2 = 96, 256

        for idx, (label, sub, rgb) in enumerate(boxes):
            x1 = margin_x + idx * (box_w + gap)
            x2 = x1 + box_w
            fill = (
                min(255, int(rgb[0] * 0.16 + 255 * 0.84)),
                min(255, int(rgb[1] * 0.16 + 255 * 0.84)),
                min(255, int(rgb[2] * 0.16 + 255 * 0.84)),
            )
            draw.rounded_rectangle([x1, box_y1, x2, box_y2], radius=14, fill=fill, outline=rgb, width=3)
            draw.text((x1 + 18, box_y1 + 26), label, fill=(15, 23, 42), font=font_lg)
            draw.text((x1 + 18, box_y1 + 78), sub, fill=(71, 85, 105), font=font_sm)
            if idx < len(boxes) - 1:
                ay = (box_y1 + box_y2) // 2
                draw.line([x2 + 4, ay, x2 + gap - 8, ay], fill=(100, 116, 139), width=3)
                draw.polygon([(x2 + gap - 4, ay), (x2 + gap - 14, ay - 7), (x2 + gap - 14, ay + 7)], fill=(100, 116, 139))

        img.save(path, format="PNG", optimize=True)
    else:
        # 1x1 transparent PNG fallback if Pillow is unavailable
        path.write_bytes(
            b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR\x00\x00\x00\x01\x00\x00\x00\x01"
            b"\x08\x06\x00\x00\x00\x1f\x15c4\x00\x00\x00\rIDATx\x9cc`\x00\x00\x00"
            b"\x02\x00\x01H\xaf\xa4q\x00\x00\x00\x00IEND\xaeB`\x82"
        )
    return path.stat().st_size


SCHEMA_SQL = """
PRAGMA auto_vacuum = INCREMENTAL;
PRAGMA journal_mode = WAL;
PRAGMA synchronous = NORMAL;
PRAGMA foreign_keys = ON;

CREATE TABLE pages (
  rid        INTEGER PRIMARY KEY,
  id         TEXT NOT NULL UNIQUE,
  parent_id  TEXT REFERENCES pages(id) ON DELETE CASCADE,
  title      TEXT NOT NULL DEFAULT '',
  icon       TEXT NOT NULL DEFAULT '',
  position   INTEGER NOT NULL DEFAULT 0,
  favorite   INTEGER NOT NULL DEFAULT 0,
  full_width INTEGER NOT NULL DEFAULT 0,
  created_at INTEGER NOT NULL,
  updated_at INTEGER NOT NULL,
  deleted_at INTEGER,
  tags       TEXT NOT NULL DEFAULT '[]',
  kind       TEXT NOT NULL DEFAULT '',
  shared_room TEXT
);
CREATE INDEX pages_parent ON pages(parent_id, position);
CREATE INDEX pages_trashed ON pages(deleted_at) WHERE deleted_at IS NOT NULL;
CREATE VIRTUAL TABLE pages_fts USING fts5(title, body, tokenize = 'unicode61 remove_diacritics 2');
CREATE TRIGGER pages_fts_delete AFTER DELETE ON pages BEGIN
  DELETE FROM pages_fts WHERE rowid = old.rid;
END;

CREATE TABLE courses (
  id           TEXT PRIMARY KEY,
  name         TEXT NOT NULL DEFAULT '',
  color        TEXT NOT NULL DEFAULT 'blue',
  position     INTEGER NOT NULL DEFAULT 0,
  created_at   INTEGER NOT NULL,
  teacher      TEXT NOT NULL DEFAULT '',
  email        TEXT NOT NULL DEFAULT '',
  office_hours TEXT NOT NULL DEFAULT '',
  room         TEXT NOT NULL DEFAULT '',
  page_id      TEXT REFERENCES pages(id) ON DELETE SET NULL,
  weights      TEXT NOT NULL DEFAULT '{}'
);
CREATE INDEX courses_page ON courses(page_id);

CREATE TABLE assignments (
  id           TEXT PRIMARY KEY,
  title        TEXT NOT NULL DEFAULT '',
  course_id    TEXT REFERENCES courses(id) ON DELETE SET NULL,
  due_date     TEXT,
  due_time     TEXT,
  status       TEXT NOT NULL DEFAULT 'todo',
  priority     INTEGER NOT NULL DEFAULT 0,
  notes        TEXT NOT NULL DEFAULT '',
  page_id      TEXT REFERENCES pages(id) ON DELETE SET NULL,
  created_at   INTEGER NOT NULL,
  updated_at   INTEGER NOT NULL,
  completed_at INTEGER,
  deleted_at   INTEGER,
  tags         TEXT NOT NULL DEFAULT '[]',
  source_uid   TEXT,
  score        REAL,
  max_score    REAL,
  category     TEXT NOT NULL DEFAULT ''
);
CREATE INDEX assignments_due ON assignments(due_date);
CREATE INDEX assignments_page ON assignments(page_id);

CREATE TABLE events (
  id           TEXT PRIMARY KEY,
  title        TEXT NOT NULL DEFAULT '',
  start_date   TEXT NOT NULL,
  start_time   TEXT,
  end_date     TEXT NOT NULL,
  end_time     TEXT,
  color        TEXT NOT NULL DEFAULT '',
  course_id    TEXT REFERENCES courses(id) ON DELETE SET NULL,
  location     TEXT NOT NULL DEFAULT '',
  notes        TEXT NOT NULL DEFAULT '',
  repeat       TEXT NOT NULL DEFAULT 'none',
  repeat_until TEXT,
  page_id      TEXT REFERENCES pages(id) ON DELETE SET NULL,
  created_at   INTEGER NOT NULL,
  updated_at   INTEGER NOT NULL,
  deleted_at   INTEGER,
  tags         TEXT NOT NULL DEFAULT '[]',
  exdates      TEXT NOT NULL DEFAULT '[]',
  source_uid   TEXT
);
CREATE INDEX events_start ON events(start_date);
CREATE INDEX events_page ON events(page_id);

CREATE TABLE files (
  id         TEXT PRIMARY KEY,
  name       TEXT NOT NULL DEFAULT '',
  stored     TEXT NOT NULL UNIQUE,
  mime       TEXT NOT NULL DEFAULT '',
  size       INTEGER NOT NULL DEFAULT 0,
  created_at INTEGER NOT NULL,
  updated_at INTEGER NOT NULL,
  deleted_at INTEGER,
  tags       TEXT NOT NULL DEFAULT '[]'
);

CREATE TABLE attachments (
  assignment_id TEXT NOT NULL REFERENCES assignments(id) ON DELETE CASCADE,
  file_id       TEXT NOT NULL REFERENCES files(id) ON DELETE CASCADE,
  position      INTEGER NOT NULL DEFAULT 0,
  PRIMARY KEY (assignment_id, file_id)
);
CREATE INDEX attachments_file ON attachments(file_id);

CREATE TABLE tags (
  name       TEXT PRIMARY KEY,
  color      TEXT NOT NULL DEFAULT '',
  created_at INTEGER NOT NULL
);

CREATE TABLE occurrence_pages (
  event_id TEXT NOT NULL REFERENCES events(id) ON DELETE CASCADE,
  date     TEXT NOT NULL,
  page_id  TEXT NOT NULL REFERENCES pages(id) ON DELETE CASCADE,
  PRIMARY KEY (event_id, date)
);
CREATE INDEX occurrence_pages_page ON occurrence_pages(page_id);

CREATE TABLE card_reviews (
  page_id     TEXT NOT NULL REFERENCES pages(id) ON DELETE CASCADE,
  card_id     TEXT NOT NULL,
  due         TEXT NOT NULL,
  interval    INTEGER NOT NULL,
  ease        REAL NOT NULL,
  reps        INTEGER NOT NULL,
  lapses      INTEGER NOT NULL,
  reviewed_at INTEGER NOT NULL,
  PRIMARY KEY (page_id, card_id)
);

CREATE TABLE page_content (
  rid     INTEGER PRIMARY KEY,
  content TEXT NOT NULL DEFAULT ''
);

CREATE TABLE page_links (
  target   TEXT NOT NULL,
  page_rid INTEGER NOT NULL,
  PRIMARY KEY (target, page_rid)
) WITHOUT ROWID;
CREATE INDEX page_links_page ON page_links(page_rid);

CREATE TABLE page_derived (
  rid      INTEGER PRIMARY KEY,
  todos    TEXT NOT NULL DEFAULT '[]',
  cards    TEXT NOT NULL DEFAULT '[]',
  card_ids TEXT NOT NULL DEFAULT '[]'
);

CREATE TRIGGER pages_side_delete AFTER DELETE ON pages BEGIN
  DELETE FROM page_content WHERE rid = old.rid;
  DELETE FROM page_links WHERE page_rid = old.rid;
  DELETE FROM page_derived WHERE rid = old.rid;
END;

CREATE TABLE databases (
  page_id     TEXT PRIMARY KEY REFERENCES pages(id) ON DELETE CASCADE,
  description TEXT NOT NULL DEFAULT '',
  next_number INTEGER NOT NULL DEFAULT 1,
  clock       TEXT NOT NULL DEFAULT ''
);

CREATE TABLE db_properties (
  db_id    TEXT NOT NULL REFERENCES pages(id) ON DELETE CASCADE,
  id       TEXT NOT NULL,
  name     TEXT NOT NULL DEFAULT '',
  type     TEXT NOT NULL,
  config   TEXT NOT NULL DEFAULT '{}',
  sort_key TEXT NOT NULL,
  deleted  INTEGER NOT NULL DEFAULT 0,
  clock    TEXT NOT NULL DEFAULT '',
  PRIMARY KEY (db_id, id)
) WITHOUT ROWID;

CREATE TABLE db_views (
  db_id    TEXT NOT NULL REFERENCES pages(id) ON DELETE CASCADE,
  id       TEXT NOT NULL,
  name     TEXT NOT NULL DEFAULT '',
  type     TEXT NOT NULL,
  config   TEXT NOT NULL DEFAULT '{}',
  sort_key TEXT NOT NULL,
  deleted  INTEGER NOT NULL DEFAULT 0,
  clock    TEXT NOT NULL DEFAULT '',
  PRIMARY KEY (db_id, id)
) WITHOUT ROWID;

CREATE TABLE db_rows (
  page_id  TEXT PRIMARY KEY REFERENCES pages(id) ON DELETE CASCADE,
  sort_key TEXT NOT NULL,
  number   INTEGER NOT NULL DEFAULT 0,
  cells    TEXT NOT NULL DEFAULT '{}',
  clocks   TEXT NOT NULL DEFAULT '{}',
  template INTEGER NOT NULL DEFAULT 0,
  cover    TEXT
);

CREATE TABLE sync_meta (
  key   TEXT PRIMARY KEY,
  value TEXT NOT NULL
) WITHOUT ROWID;

CREATE TABLE sync_outbox (
  entity TEXT NOT NULL,
  id     TEXT NOT NULL,
  clock  TEXT NOT NULL,
  PRIMARY KEY (entity, id)
) WITHOUT ROWID;

CREATE TABLE db_automations (
  db_id    TEXT NOT NULL REFERENCES pages(id) ON DELETE CASCADE,
  id       TEXT NOT NULL,
  name     TEXT NOT NULL DEFAULT '',
  type     TEXT NOT NULL,
  config   TEXT NOT NULL DEFAULT '{}',
  sort_key TEXT NOT NULL,
  deleted  INTEGER NOT NULL DEFAULT 0,
  clock    TEXT NOT NULL DEFAULT '',
  PRIMARY KEY (db_id, id)
) WITHOUT ROWID;

CREATE TABLE page_yjs (
  rid   INTEGER PRIMARY KEY,
  state BLOB NOT NULL
);
CREATE TRIGGER pages_yjs_delete AFTER DELETE ON pages BEGIN
  DELETE FROM page_yjs WHERE rid = old.rid;
END;

CREATE TABLE ai_chats (
  id             TEXT PRIMARY KEY,
  page_id        TEXT NOT NULL REFERENCES pages(id) ON DELETE CASCADE,
  created_at     INTEGER NOT NULL,
  updated_at     INTEGER NOT NULL,
  provider       TEXT NOT NULL DEFAULT '',
  model          TEXT NOT NULL DEFAULT '',
  effort         TEXT NOT NULL DEFAULT 'auto',
  show_reasoning INTEGER NOT NULL DEFAULT 0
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
  created_at    INTEGER NOT NULL,
  effort        TEXT NOT NULL DEFAULT '',
  reasoning     TEXT NOT NULL DEFAULT ''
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

PRAGMA user_version = 13;
"""


def t(text: str, marks: list[dict] | None = None) -> dict:
    node: dict = {"type": "text", "text": text}
    if marks:
        node["marks"] = marks
    return node


def p(*parts) -> dict:
    content = [t(x) if isinstance(x, str) else x for x in parts if x != ""]
    return {"type": "paragraph", "content": content} if content else {"type": "paragraph"}


def h(level: int, text: str) -> dict:
    return {"type": "heading", "attrs": {"level": level}, "content": [t(text)]}


def inline_math(latex: str) -> dict:
    return {"type": "inlineMath", "attrs": {"latex": latex}}


def block_math(latex: str) -> dict:
    return {"type": "mathBlock", "attrs": {"latex": latex}}


def code_block(lang: str, code: str) -> dict:
    return {"type": "codeBlock", "attrs": {"language": lang}, "content": [t(code)]}


def callout(icon: str, *paragraphs: dict) -> dict:
    return {"type": "callout", "attrs": {"icon": icon}, "content": list(paragraphs)}


def task_list(*items: tuple[str, bool]) -> dict:
    return {
        "type": "taskList",
        "content": [
            {"type": "taskItem", "attrs": {"checked": done}, "content": [p(txt)]}
            for txt, done in items
        ],
    }


def flashcard(card_id: str, front_parts: list, back_parts: list) -> dict:
    def norm(parts):
        return [t(x) if isinstance(x, str) else x for x in parts]

    return {
        "type": "flashcard",
        "attrs": {"id": card_id},
        "content": [
            {"type": "flashcardFront", "content": norm(front_parts)},
            {"type": "flashcardBack", "content": norm(back_parts)},
        ],
    }


def table(headers: list[str], rows: list[list[str]]) -> dict:
    return {
        "type": "table",
        "content": [
            {
                "type": "tableRow",
                "content": [{"type": "tableHeader", "content": [p(hdr)]} for hdr in headers],
            },
            *[
                {
                    "type": "tableRow",
                    "content": [{"type": "tableCell", "content": [p(cell)]} for cell in row],
                }
                for row in rows
            ],
        ],
    }


def extract_plain_and_derived(doc: dict) -> tuple[str, list, list, list, set[str]]:
    texts: list[str] = []
    todos: list = []
    cards: list = []
    card_ids: list = []
    links: set[str] = set()
    todo_idx = 0

    def inline_str(node: dict) -> str:
        nt = node.get("type")
        if nt == "text":
            return node.get("text", "")
        if nt == "inlineMath":
            return node.get("attrs", {}).get("latex", "")
        if nt == "mention":
            mid = node.get("attrs", {}).get("id", "")
            if mid:
                links.add(mid)
            return mid
        return "".join(inline_str(c) for c in node.get("content", []))

    def walk(node: dict):
        nonlocal todo_idx
        nt = node.get("type")
        if nt == "taskItem":
            checked = bool(node.get("attrs", {}).get("checked", False))
            if not checked:
                first_p = (node.get("content") or [None])[0]
                todos.append([todo_idx, first_p])
            todo_idx += 1
        elif nt == "flashcard":
            cid = node.get("attrs", {}).get("id")
            children = node.get("content", [])
            front = children[0] if len(children) > 0 else None
            back = children[1] if len(children) > 1 else None
            if cid:
                cards.append([cid, front, back])
                if front and inline_str(front).strip():
                    card_ids.append(cid)
            return
        elif nt == "mention":
            mid = node.get("attrs", {}).get("id", "")
            if mid:
                links.add(mid)
        elif nt == "image":
            src = node.get("attrs", {}).get("src", "")
            for prefix in ("tdfile://localhost/", "tdfile.localhost/"):
                if prefix in src:
                    links.add(src.split(prefix, 1)[1].split("?")[0])
                    break
        elif nt in ("paragraph", "heading", "blockquote"):
            s = inline_str(node).strip()
            if s:
                texts.append(s)
        elif nt == "codeBlock":
            s = inline_str(node).strip()
            if s:
                texts.append(s)
        elif nt == "mathBlock":
            s = node.get("attrs", {}).get("latex", "")
            if s:
                texts.append(s)

        for c in node.get("content", []):
            if isinstance(c, dict):
                walk(c)

    walk(doc)
    return "\n".join(texts), todos, cards, card_ids, links


def seed(data_dir: Path) -> None:
    if data_dir.exists():
        shutil.rmtree(data_dir)
    files_dir = data_dir / "files"
    files_dir.mkdir(parents=True, exist_ok=True)

    # 1. Generate synthetic diagrams and a sample study file in files/
    # Note: src-tauri/src/files.rs requires alphanumeric + '.' only in stored names.
    pwm_stored = "timerdiagram.png"
    pwm_size = generate_png_diagram(
        files_dir / pwm_stored,
        "ARM Cortex-M General-Purpose Timer Pipeline",
        [
            ("CLK + PSC", "Prescaler (PSC + 1)", (37, 99, 235)),
            ("CNT == ARR", "Auto-Reload Counter", (13, 148, 136)),
            ("CCR1 -> PWM", "Compare & Duty Output", (124, 58, 237)),
        ],
    )
    rb_stored = "rbtreeproperties.png"
    rb_size = generate_png_diagram(
        files_dir / rb_stored,
        "Red-Black Tree Rebalancing Operations",
        [
            ("BST Insert", "New node colored RED", (220, 38, 38)),
            ("Case Check", "Uncle red -> recolor", (217, 119, 6)),
            ("Rotate L/R", "Restore bh(x) invariant", (15, 23, 42)),
        ],
    )
    sheet_stored = "formulacheatsheet.md"
    sheet_path = files_dir / sheet_stored
    sheet_path.write_text(
        "# Exam Formula Summary\n\n"
        "- PWM Frequency: `f_PWM = f_CLK / ((PSC + 1) * (ARR + 1))`\n"
        "- Virtual Address: `VPN + Page Offset`\n"
        "- Spectral Theorem: `A = Q Lambda Q^T`\n",
        encoding="utf-8",
    )
    sheet_size = sheet_path.stat().st_size

    db_path = data_dir / "thoughtdesk.db"
    conn = sqlite3.connect(db_path)
    conn.executescript(SCHEMA_SQL)

    # 2. Course IDs & root folder pages
    courses = [
        ("c-emb", "Embedded Systems", "blue", "Dr. Maya Patel", "room-e204@example.edu", "Tue/Thu 14:00–15:30", "Eng 204", {"Labs": 35, "Midterm": 25, "Final": 40}, "icon:cpu:blue"),
        ("c-dsa", "Data Structures", "purple", "Prof. Kenji Sato", "cs201@example.edu", "Mon/Wed 11:00–12:30", "CS 112", {"Homework": 30, "Projects": 30, "Exams": 40}, "icon:binary:purple"),
        ("c-os", "Operating Systems", "teal", "Dr. Elena Alvarez", "cs320@example.edu", "Wed 15:00–17:00", "CS 308", {"Labs": 40, "Quizzes": 20, "Final": 40}, "icon:layers:teal"),
        ("c-lin", "Linear Algebra", "orange", "Prof. Omar Hassan", "math215@example.edu", "Mon/Fri 13:00–14:30", "Math 105", {"Problem Sets": 25, "Midterm": 35, "Final": 40}, "icon:sigma:orange"),
    ]

    tags_seed = [
        ("exam", "red"),
        ("lab", "blue"),
        ("review", "teal"),
        ("proof", "purple"),
    ]
    for name, color in tags_seed:
        conn.execute("INSERT INTO tags (name, color, created_at) VALUES (?, ?, ?)", (name, color, NOW_MS))

    file_pwm_id = uid("file-pwm")
    file_rb_id = uid("file-rb")
    file_md_id = uid("file-md")
    for fid, fname, stored, mime, size, ftags in [
        (file_pwm_id, "cortex-m-timer-diagram.png", pwm_stored, "image/png", pwm_size, ["lab"]),
        (file_rb_id, "rbtree-properties.png", rb_stored, "image/png", rb_size, ["review"]),
        (file_md_id, "formula-cheatsheet.md", sheet_stored, "text/markdown", sheet_size, ["exam"]),
    ]:
        conn.execute(
            "INSERT INTO files (id, name, stored, mime, size, created_at, updated_at, tags) VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
            (fid, fname, stored, mime, size, NOW_MS - 86400000, NOW_MS, json.dumps(ftags)),
        )

    rid_counter = 1

    def add_page(
        key: str,
        title: str,
        icon: str = "",
        parent_id: str | None = None,
        pos: int = 0,
        favorite: int = 0,
        full_width: int = 0,
        deleted_at: int | None = None,
        tags: list[str] | None = None,
        kind: str = "",
        doc: dict | None = None,
    ) -> str:
        nonlocal rid_counter
        pid = uid(key)
        rid = rid_counter
        rid_counter += 1
        doc_obj = doc or {"type": "doc", "content": [p()]}
        content_json = json.dumps(doc_obj)
        plain_text, todos, cards, card_ids, links = extract_plain_and_derived(doc_obj)

        conn.execute(
            "INSERT INTO pages (rid, id, parent_id, title, icon, position, favorite, full_width, created_at, updated_at, deleted_at, tags, kind) "
            "VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
            (rid, pid, parent_id, title, icon, pos, favorite, full_width, NOW_MS - 3600000, NOW_MS, deleted_at, json.dumps(tags or []), kind),
        )
        conn.execute("INSERT INTO page_content (rid, content) VALUES (?, ?)", (rid, content_json))
        conn.execute("INSERT INTO pages_fts (rowid, title, body) VALUES (?, ?, ?)", (rid, title, plain_text))
        conn.execute(
            "INSERT INTO page_derived (rid, todos, cards, card_ids) VALUES (?, ?, ?, ?)",
            (rid, json.dumps(todos), json.dumps(cards), json.dumps(card_ids)),
        )
        for target in links:
            conn.execute("INSERT OR IGNORE INTO page_links (target, page_rid) VALUES (?, ?)", (target, rid))
        return pid

    # Root folder pages for the 4 courses
    course_page_ids: dict[str, str] = {}
    for pos, (ckey, cname, ccolor, teacher, email, hours, room, weights, cicon) in enumerate(courses):
        cid = uid(ckey)
        cpage_id = add_page(
            f"{ckey}-folder",
            cname,
            icon=cicon,
            pos=pos,
            doc={
                "type": "doc",
                "content": [
                    h(2, f"{cname} — Course Overview"),
                    p("Notes, lab references, and exam prep sheets for ", t(cname, [{"type": "bold"}]), "."),
                    callout("icon:calendar:blue", p(f"Office hours: {hours} · Room: {room}")),
                ],
            },
        )
        course_page_ids[ckey] = cpage_id
        conn.execute(
            "INSERT INTO courses (id, name, color, position, created_at, teacher, email, office_hours, room, page_id, weights) "
            "VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
            (cid, cname, ccolor, pos, NOW_MS - 604800000, teacher, email, hours, room, cpage_id, json.dumps(weights)),
        )

    # Rich primary note: ARM Cortex-M Interrupts & Timers
    timers_id = add_page(
        "page-timers",
        "ARM Cortex-M Interrupts & Timers",
        icon="icon:cpu:blue",
        parent_id=course_page_ids["c-emb"],
        pos=0,
        favorite=NOW_MS,
        tags=["exam", "lab"],
        doc={
            "type": "doc",
            "content": [
                h(1, "Timer Architecture & PWM Generation"),
                p(
                    "General-purpose timers divide the peripheral clock ",
                    inline_math("f_{\\text{CLK}}"),
                    " using a 16-bit prescaler (",
                    t("PSC", [{"type": "code"}]),
                    ") before counting up to the auto-reload register (",
                    t("ARR", [{"type": "code"}]),
                    ").",
                ),
                block_math("f_{\\text{PWM}} = \\frac{f_{\\text{CLK}}}{(\\text{PSC} + 1)(\\text{ARR} + 1)}"),
                {"type": "image", "attrs": {"src": f"tdfile://localhost/{pwm_stored}", "alt": "ARM Cortex-M Timer Pipeline"}},
                h(2, "Interrupt Vector & NVIC Latency"),
                callout(
                    "icon:lightbulb:yellow",
                    p("Tail-chaining cuts ISR entry overhead from 12 cycles down to 6 cycles when another pending interrupt has equal or lower priority than the active handler."),
                ),
                code_block(
                    "c",
                    "void TIM2_IRQHandler(void) {\n"
                    "  if (TIM2->SR & TIM_SR_UIF) {\n"
                    "    TIM2->SR &= ~TIM_SR_UIF; // clear update flag first\n"
                    "    toggle_status_led();\n"
                    "  }\n"
                    "}",
                ),
                h(2, "Timer Register Reference"),
                table(
                    ["Register", "Width", "Role"],
                    [
                        ["TIMx_PSC", "16-bit", "Divides counter clock by (PSC + 1)"],
                        ["TIMx_ARR", "16/32-bit", "Sets overflow period / PWM frequency"],
                        ["TIMx_CCR1", "16/32-bit", "Capture/compare threshold for duty cycle"],
                    ],
                ),
                h(2, "Lab Checklist"),
                task_list(
                    ("Configure APB1 timer clock prescaler for 1 MHz tick", True),
                    ("Verify PWM duty cycle jitter with logic analyzer", False),
                    ("Add DMA burst transfer timing notes before Lab 4", False),
                ),
                h(2, "Quick Review Flashcards"),
                flashcard(
                    "card-nvic-1",
                    ["What happens on ", inline_math("TIM2->SR"), " if the update flag is not cleared in the ISR?"],
                    ["The NVIC immediately re-enters the ISR in an infinite interrupt loop."],
                ),
                flashcard(
                    "card-pwm-2",
                    ["Write the duty cycle formula for edge-aligned PWM mode 1."],
                    [inline_math("D = \\frac{\\text{CCR1}}{\\text{ARR} + 1}")],
                ),
                p(),
            ],
        },
    )

    # SPI Note
    spi_id = add_page(
        "page-spi",
        "SPI Bus Modes (CPOL & CPHA)",
        icon="icon:zap:blue",
        parent_id=course_page_ids["c-emb"],
        pos=1,
        tags=["lab"],
        doc={
            "type": "doc",
            "content": [
                h(2, "Clock Polarity and Phase"),
                p(
                    "SPI transfers are full-duplex over MOSI, MISO, SCK, and CS. Check ",
                    {"type": "mention", "attrs": {"id": timers_id, "label": "ARM Cortex-M Interrupts & Timers"}},
                    " for DMA timer triggering.",
                ),
                table(
                    ["Mode", "CPOL", "CPHA", "Sampling Edge"],
                    [
                        ["0", "0", "0", "Rising edge (idle low)"],
                        ["1", "0", "1", "Falling edge (idle low)"],
                        ["2", "1", "0", "Falling edge (idle high)"],
                        ["3", "1", "1", "Rising edge (idle high)"],
                    ],
                ),
            ],
        },
    )

    # Data Structures note
    rb_id = add_page(
        "page-rbtree",
        "Red-Black Trees & Amortized Analysis",
        icon="icon:binary:purple",
        parent_id=course_page_ids["c-dsa"],
        pos=0,
        favorite=NOW_MS - 1000,
        tags=["proof", "review"],
        doc={
            "type": "doc",
            "content": [
                h(1, "Black-Height Invariant"),
                p("Every simple path from a node ", inline_math("x"), " to a descendant ", t("NIL", [{"type": "code"}]), " leaf contains the same number of black nodes, denoted ", inline_math("\\text{bh}(x)"), "."),
                block_math("h(T) \\le 2 \\log_2(n + 1)"),
                {"type": "image", "attrs": {"src": f"tdfile://localhost/{rb_stored}", "alt": "Red-Black Tree Rebalancing"}},
                code_block(
                    "rust",
                    "fn left_rotate<T>(tree: &mut RbTree<T>, x: NodeId) {\n"
                    "    let y = tree[x].right;\n"
                    "    tree[x].right = tree[y].left;\n"
                    "    tree[y].left = Some(x);\n"
                    "}",
                ),
                task_list(("Prove O(1) amortized rotations for bottom-up insertion", False)),
                flashcard("card-rb-1", ["Maximum height of a Red-Black tree with n internal nodes?"], [inline_math("2 \\log_2(n + 1)")]),
                p(),
            ],
        },
    )

    # Operating Systems note
    os_id = add_page(
        "page-vm",
        "Virtual Memory & Multi-Level Page Tables",
        icon="icon:layers:teal",
        parent_id=course_page_ids["c-os"],
        pos=0,
        tags=["exam"],
        doc={
            "type": "doc",
            "content": [
                h(1, "Sv39 Three-Level Page Walk"),
                p("A 39-bit virtual address splits into three 9-bit VPN indices plus a 12-bit byte offset (4 KiB pages)."),
                block_math("\\text{EAT} = h \\cdot T_{\\text{TLB}} + (1 - h)(T_{\\text{TLB}} + d \\cdot T_{\\text{mem}})"),
                callout("icon:cpu:teal", p("Keep TLB shootdowns batched on multicore systems when unmapping large regions.")),
                task_list(("Implement copy-on-write fork() page fault handler", False)),
                flashcard("card-vm-1", ["How many entries fit in a 4 KiB page table if each PTE is 8 bytes?"], ["512 entries (", inline_math("2^9"), ")."]),
                p(),
            ],
        },
    )

    # Linear Algebra note
    lin_id = add_page(
        "page-eigen",
        "Eigenvalues & Spectral Theorem",
        icon="icon:sigma:orange",
        parent_id=course_page_ids["c-lin"],
        pos=0,
        tags=["proof", "exam"],
        doc={
            "type": "doc",
            "content": [
                h(1, "Orthogonal Diagonalization"),
                p("Any real symmetric matrix ", inline_math("A = A^\\top \\in \\mathbb{R}^{n \\times n}"), " admits an orthonormal basis of eigenvectors:"),
                block_math("A = Q \\Lambda Q^\\top = \\sum_{i=1}^{n} \\lambda_i q_i q_i^\\top"),
                flashcard("card-lin-1", ["What is true about eigenvectors from distinct eigenvalues of a symmetric matrix?"], ["They are mutually orthogonal."]),
                p(),
            ],
        },
    )

    # Empty page at root for Start With template showcase
    add_page("page-scratch", "Lecture Scratchpad", icon="icon:notebook-pen:green", pos=4, doc={"type": "doc", "content": [p()]})

    # Trashed page
    add_page("page-trash", "Lab 0 Rough Draft", icon="", pos=5, deleted_at=NOW_MS - 7200000, doc={"type": "doc", "content": [p("Old scratch notes moved to Trash.")]})

    # 3. Database with Table, Board, Gallery views and rows
    db_id = add_page(
        "db-tracker",
        "Coursework & Exam Tracker",
        icon="icon:database:blue",
        pos=6,
        full_width=1,
        kind="database",
        doc={"type": "doc", "content": [p()]},
    )
    conn.execute("INSERT INTO databases (page_id, description, next_number, clock) VALUES (?, ?, ?, ?)", (db_id, "Track upcoming problem sets, labs, and exams across every course.", 7, "c0"))

    status_opts = [
        {"id": "todo", "name": "Not started", "color": "gray"},
        {"id": "doing", "name": "In progress", "color": "blue"},
        {"id": "done", "name": "Complete", "color": "green"},
    ]
    prio_opts = [
        {"id": "low", "name": "Low", "color": "gray"},
        {"id": "medium", "name": "Medium", "color": "yellow"},
        {"id": "high", "name": "High", "color": "red"},
    ]
    props = [
        ("title", "Item", "title", {}, "a0"),
        ("status", "Status", "status", {"options": status_opts}, "a1"),
        ("due", "Due", "date", {"onCalendar": True}, "a2"),
        ("priority", "Priority", "select", {"options": prio_opts}, "a3"),
        ("course", "Course", "course", {}, "a4"),
        ("hours", "Est. Hours", "number", {"format": "number"}, "a5"),
    ]
    for prop_id, pname, ptype, cfg, skey in props:
        conn.execute(
            "INSERT INTO db_properties (db_id, id, name, type, config, sort_key, deleted, clock) VALUES (?, ?, ?, ?, ?, ?, 0, 'c0')",
            (db_id, prop_id, pname, ptype, json.dumps(cfg), skey),
        )

    views = [
        ("v-table", "All Coursework", "table", {"sorts": [{"prop": "due", "dir": "asc"}]}, "a0"),
        ("v-board", "By Status", "board", {"group": "status"}, "a1"),
        ("v-gallery", "Gallery", "gallery", {}, "a2"),
    ]
    for vid, vname, vtype, cfg, skey in views:
        conn.execute(
            "INSERT INTO db_views (db_id, id, name, type, config, sort_key, deleted, clock) VALUES (?, ?, ?, ?, ?, ?, 0, 'c0')",
            (db_id, vid, vname, vtype, json.dumps(cfg), skey),
        )

    db_rows = [
        ("Lab 4: Timer DMA & PWM", "doing", iso_day(2), "high", uid("c-emb"), 4),
        ("RB-Tree Deletion Proof", "todo", iso_day(4), "medium", uid("c-dsa"), 3),
        ("Sv39 Page Walk Simulator", "doing", iso_day(5), "high", uid("c-os"), 6),
        ("Spectral Decomposition Set", "done", iso_day(-1), "medium", uid("c-lin"), 2),
        ("Interrupt Latency Quiz Prep", "todo", iso_day(7), "high", uid("c-emb"), 3),
        ("TLB Shootdown Paper Notes", "done", iso_day(-3), "low", uid("c-os"), 1),
    ]
    for idx, (rtitle, rstat, rdue, rprio, rcourse, rhrs) in enumerate(db_rows, 1):
        rpage_id = add_page(
            f"db-row-{idx}",
            rtitle,
            icon="icon:file-text:gray",
            parent_id=db_id,
            pos=idx,
            doc={"type": "doc", "content": [p(f"Working notes for {rtitle}.")]},
        )
        cells = {"status": rstat, "due": rdue, "priority": rprio, "course": rcourse, "hours": rhrs}
        conn.execute(
            "INSERT INTO db_rows (page_id, sort_key, number, cells, clocks, template) VALUES (?, ?, ?, ?, '{}', 0)",
            (rpage_id, f"a{idx}", idx, json.dumps(cells)),
        )

    # 4. Assignments (Planner)
    assignments = [
        ("a-1", "Lab 4: PWM Motor Controller", uid("c-emb"), iso_day(2), "23:59", "doing", 2, "Measure rise time & dead-time insertion", timers_id, None, None, "Labs", ["lab"]),
        ("a-2", "Problem Set 5: Balanced Trees", uid("c-dsa"), iso_day(4), "17:00", "todo", 1, "Complete amortized potential proofs", rb_id, None, None, "Homework", ["proof"]),
        ("a-3", "Lab 3: Copy-on-Write Fork", uid("c-os"), iso_day(6), "23:59", "todo", 2, "Pass all usertrap & cowtest cases", os_id, None, None, "Labs", ["exam"]),
        ("a-4", "Problem Set 4: Diagonalization", uid("c-lin"), iso_day(-2), "17:00", "done", 1, "Submitted & graded", lin_id, 47.0, 50.0, "Problem Sets", ["proof"]),
        ("a-5", "Lab 3: SPI Flash Driver", uid("c-emb"), iso_day(-6), "23:59", "done", 1, "Verified Mode 0 & Mode 3 transfers", spi_id, 96.0, 100.0, "Labs", ["lab"]),
    ]
    for akey, atitle, cid, due_d, due_t, stat, prio, notes, pid, score, max_s, cat, atags in assignments:
        comp = NOW_MS - 86400000 if stat == "done" else None
        conn.execute(
            "INSERT INTO assignments (id, title, course_id, due_date, due_time, status, priority, notes, page_id, created_at, updated_at, completed_at, tags, score, max_score, category) "
            "VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
            (uid(akey), atitle, cid, due_d, due_t, stat, prio, notes, pid, NOW_MS - 432000000, NOW_MS, comp, json.dumps(atags), score, max_s, cat),
        )
    conn.execute("INSERT INTO attachments (assignment_id, file_id, position) VALUES (?, ?, 0)", (uid("a-1"), file_pwm_id))

    # 5. Calendar Events (today + this week)
    events = [
        ("ev-1", "Embedded Systems Lecture", iso_day(0), "09:30", iso_day(0), "10:45", "", uid("c-emb"), "Eng 204", "Timers, DMA, and PWM capture", "weekly", iso_day(60), timers_id),
        ("ev-2", "Operating Systems Lab", iso_day(0), "14:00", iso_day(0), "16:00", "", uid("c-os"), "CS 308", "Sv39 page table walk lab", "weekly", iso_day(60), os_id),
        ("ev-3", "Data Structures Lecture", iso_day(1), "11:00", iso_day(1), "12:15", "", uid("c-dsa"), "CS 112", "Red-Black trees & B-trees", "weekly", iso_day(60), rb_id),
        ("ev-4", "Linear Algebra Seminar", iso_day(2), "13:00", iso_day(2), "14:15", "", uid("c-lin"), "Math 105", "SVD and symmetric matrices", "weekly", iso_day(60), lin_id),
        ("ev-5", "Embedded Exam Study Block", iso_day(3), "16:00", iso_day(3), "18:00", "purple", uid("c-emb"), "Library 3F", "Review timers & NVIC", "none", None, timers_id),
    ]
    for ekey, etitle, sd, st, ed, et, col, cid, loc, notes, rep, rep_until, pid in events:
        conn.execute(
            "INSERT INTO events (id, title, start_date, start_time, end_date, end_time, color, course_id, location, notes, repeat, repeat_until, page_id, created_at, updated_at, tags) "
            "VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, '[]')",
            (uid(ekey), etitle, sd, st, ed, et, col, cid, loc, notes, rep, rep_until, pid, NOW_MS - 86400000, NOW_MS),
        )

    # 6. Flashcard spaced-repetition state (1 due/reviewed, remaining fresh)
    conn.execute(
        "INSERT INTO card_reviews (page_id, card_id, due, interval, ease, reps, lapses, reviewed_at) VALUES (?, ?, ?, 3, 2.5, 2, 0, ?)",
        (rb_id, "card-rb-1", iso_day(0), NOW_MS - 259200000),
    )

    # 7. Sample (offline/fake) AI chat history on the Embedded Systems note
    chat_id = uid("chat-timers")
    conn.execute(
        "INSERT INTO ai_chats (id, page_id, created_at, updated_at, provider, model, effort, show_reasoning) VALUES (?, ?, ?, ?, ?, ?, ?, 1)",
        (chat_id, timers_id, NOW_MS - 600000, NOW_MS - 300000, "anthropic", "claude-sonnet-4-20250514", "high"),
    )
    conn.execute(
        "INSERT INTO ai_messages (id, chat_id, role, provider, model, content, added_to_note, created_at, effort, reasoning) VALUES (?, ?, 'user', 'anthropic', 'claude-sonnet-4-20250514', ?, 0, ?, 'high', '')",
        (uid("msg-u1"), chat_id, "How do I pick PSC and ARR for a 20 kHz PWM signal from an 84 MHz timer clock with at least 10-bit duty resolution?", NOW_MS - 500000),
    )
    assistant_reply = (
        "Target $\\text{ARR} + 1 \\ge 1024$ so you keep at least 10-bit duty resolution:\n\n"
        "$$f_{\\text{PWM}} = \\frac{f_{\\text{CLK}}}{(\\text{PSC} + 1)(\\text{ARR} + 1)}$$\n\n"
        "1. With $f_{\\text{CLK}} = 84\\text{ MHz}$ and $f_{\\text{PWM}} = 20\\text{ kHz}$, the total divisor is $84{,}000{,}000 / 20{,}000 = 4{,}200$.\n"
        "2. Set **$\\text{PSC} = 1$** (divides by 2 $\\to 42\\text{ MHz}$ tick) and **$\\text{ARR} = 2099$** (2,100 steps, slightly better than 11-bit resolution).\n"
        "3. Or set **$\\text{PSC} = 0$** and **$\\text{ARR} = 4199$** for exact 12-bit granularity ($\\approx 0.024\\%$ per step)."
    )
    reasoning_summary = (
        "Checked constraint: 10-bit resolution requires ARR + 1 >= 1024.\n"
        "84e6 / 20e3 = 4200 total counts. Factoring 4200 as (PSC+1)*(ARR+1): "
        "PSC=0 gives ARR=4199 (4200 steps); PSC=1 gives ARR=2099 (2100 steps)."
    )
    conn.execute(
        "INSERT INTO ai_messages (id, chat_id, role, provider, model, content, added_to_note, created_at, effort, reasoning) VALUES (?, ?, 'assistant', 'anthropic', 'claude-sonnet-4-20250514', ?, 1, ?, 'high', ?)",
        (uid("msg-a1"), chat_id, assistant_reply, NOW_MS - 300000, reasoning_summary),
    )

    conn.commit()
    conn.close()
    print(f"Seeded demo workspace at {data_dir} ({db_path.stat().st_size} bytes)")


if __name__ == "__main__":
    target = Path(sys.argv[1]) if len(sys.argv) > 1 else Path("/tmp/notesdesk-demo")
    seed(target)
