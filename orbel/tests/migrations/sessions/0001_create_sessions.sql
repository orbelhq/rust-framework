CREATE TABLE sessions (id VARCHAR(32) PRIMARY KEY, content TEXT NOT NULL, expires_at BIGINT NOT NULL);
CREATE INDEX sessions_expires_at ON sessions (expires_at);
