ALTER TABLE posts ADD COLUMN deleted_at TEXT;
ALTER TABLE articles ADD COLUMN deleted_at TEXT;
CREATE INDEX posts_deleted_at ON posts(deleted_at) WHERE deleted_at IS NOT NULL;
CREATE INDEX articles_deleted_at ON articles(deleted_at) WHERE deleted_at IS NOT NULL;
