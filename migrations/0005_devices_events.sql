CREATE TABLE devices (
 id TEXT PRIMARY KEY,
 user_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
 name TEXT NOT NULL,
 access_hash TEXT NOT NULL UNIQUE,
 refresh_hash TEXT NOT NULL UNIQUE,
 access_expires INTEGER NOT NULL,
 refresh_expires INTEGER NOT NULL,
 created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ','now'))
);
CREATE TABLE events (
 id INTEGER PRIMARY KEY AUTOINCREMENT,
 resource TEXT NOT NULL,
 resource_id TEXT NOT NULL,
 operation TEXT NOT NULL,
 created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ','now'))
);
CREATE TRIGGER events_posts_insert AFTER INSERT ON posts BEGIN
 INSERT INTO events(resource,resource_id,operation) VALUES('posts',CAST(NEW.id AS TEXT),'insert');
END;
CREATE TRIGGER events_posts_update AFTER UPDATE ON posts BEGIN
 INSERT INTO events(resource,resource_id,operation) VALUES('posts',CAST(NEW.id AS TEXT),'update');
END;
CREATE TRIGGER events_posts_delete AFTER DELETE ON posts BEGIN
 INSERT INTO events(resource,resource_id,operation) VALUES('posts',CAST(OLD.id AS TEXT),'delete');
END;
CREATE TRIGGER events_articles_insert AFTER INSERT ON articles BEGIN
 INSERT INTO events(resource,resource_id,operation) VALUES('articles',CAST(NEW.id AS TEXT),'insert');
END;
CREATE TRIGGER events_articles_update AFTER UPDATE ON articles BEGIN
 INSERT INTO events(resource,resource_id,operation) VALUES('articles',CAST(NEW.id AS TEXT),'update');
END;
CREATE TRIGGER events_articles_delete AFTER DELETE ON articles BEGIN
 INSERT INTO events(resource,resource_id,operation) VALUES('articles',CAST(OLD.id AS TEXT),'delete');
END;
CREATE TRIGGER events_comments_insert AFTER INSERT ON comments BEGIN
 INSERT INTO events(resource,resource_id,operation) VALUES('comments',CAST(NEW.id AS TEXT),'insert');
END;
CREATE TRIGGER events_comments_update AFTER UPDATE ON comments BEGIN
 INSERT INTO events(resource,resource_id,operation) VALUES('comments',CAST(NEW.id AS TEXT),'update');
END;
CREATE TRIGGER events_comments_delete AFTER DELETE ON comments BEGIN
 INSERT INTO events(resource,resource_id,operation) VALUES('comments',CAST(OLD.id AS TEXT),'delete');
END;
