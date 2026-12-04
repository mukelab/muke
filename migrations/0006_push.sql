ALTER TABLE events ADD COLUMN source_key TEXT;
CREATE UNIQUE INDEX events_source_key ON events(source_key) WHERE source_key IS NOT NULL;
CREATE INDEX events_created_at ON events(created_at);
CREATE TABLE push_subscriptions (
 device_id TEXT PRIMARY KEY REFERENCES devices(id) ON DELETE CASCADE,
 endpoint TEXT NOT NULL,
 p256dh TEXT NOT NULL,
 auth TEXT NOT NULL,
 delivered_cursor INTEGER NOT NULL,
 attempts INTEGER NOT NULL DEFAULT 0,
 next_attempt INTEGER NOT NULL DEFAULT 0,
 last_error TEXT NOT NULL DEFAULT '',
 enabled INTEGER NOT NULL DEFAULT 1
);
