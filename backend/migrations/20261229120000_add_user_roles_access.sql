ALTER TABLE users ADD COLUMN role TEXT NOT NULL DEFAULT 'operator';
ALTER TABLE users ADD COLUMN active BOOLEAN NOT NULL DEFAULT 1;
ALTER TABLE users ADD COLUMN session_version INTEGER NOT NULL DEFAULT 0;

UPDATE users
SET role = CASE WHEN is_admin = 1 THEN 'admin' ELSE 'operator' END;

CREATE TABLE user_access_audit (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    actor_user_id INTEGER,
    target_user_id INTEGER,
    action TEXT NOT NULL,
    details TEXT,
    created_at DATETIME NOT NULL DEFAULT CURRENT_TIMESTAMP,
    FOREIGN KEY(actor_user_id) REFERENCES users(id) ON DELETE SET NULL,
    FOREIGN KEY(target_user_id) REFERENCES users(id) ON DELETE SET NULL
);

CREATE INDEX idx_user_access_audit_created_at
    ON user_access_audit(created_at DESC);
CREATE INDEX idx_user_access_audit_target
    ON user_access_audit(target_user_id, created_at DESC);
