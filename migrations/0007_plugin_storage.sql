CREATE TABLE plugin_storage (
 plugin TEXT NOT NULL,
 key TEXT NOT NULL,
 value TEXT NOT NULL,
 updated_at TEXT NOT NULL,
 PRIMARY KEY (plugin, key)
);
