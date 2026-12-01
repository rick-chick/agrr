-- Clear stored user names and avatar URLs as Google OAuth no longer requests profile scope.
UPDATE users
SET name = NULL,
    avatar_url = NULL,
    updated_at = datetime('now')
WHERE name IS NOT NULL OR avatar_url IS NOT NULL;