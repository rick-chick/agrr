use crate::auth::session_lookup::SessionLookupSqliteGateway;
use crate::organization::PersonalOrganizationSqliteGateway;
use crate::pool::SqlitePool;
use agrr_domain::organization::gateways::PersonalOrganizationGateway;
use rusqlite::params;

#[derive(Debug, Clone)]
pub struct GoogleOAuthUserInfo {
    pub google_id: String,
    pub email: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OmniauthCallbackStatus {
    Success,
    UserNotPersisted,
    RecordInvalid,
    InfrastructureError,
}

#[derive(Debug, Clone)]
pub struct OmniauthCallbackResult {
    pub status: OmniauthCallbackStatus,
    pub user_id: Option<i64>,
    pub session_id: Option<String>,
    pub expires_at_rfc3339: Option<String>,
}

pub struct AuthOmniauthSessionSqliteGateway {
    pool: SqlitePool,
}

impl AuthOmniauthSessionSqliteGateway {
    pub fn new(pool: SqlitePool) -> Self {
        Self { pool }
    }

    /// Ruby: `AuthOmniauthSessionActiveRecordGateway#process_google_callback`
    pub fn process_google_callback(
        &self,
        info: &GoogleOAuthUserInfo,
    ) -> OmniauthCallbackResult {
        if info.google_id.is_empty() || info.email.is_empty() {
            return OmniauthCallbackResult {
                status: OmniauthCallbackStatus::RecordInvalid,
                user_id: None,
                session_id: None,
                expires_at_rfc3339: None,
            };
        }

        let user_id = match self.upsert_user(info) {
            Ok(id) => id,
            Err(_) => {
                return OmniauthCallbackResult {
                    status: OmniauthCallbackStatus::InfrastructureError,
                    user_id: None,
                    session_id: None,
                    expires_at_rfc3339: None,
                };
            }
        };

        let personal_org = PersonalOrganizationSqliteGateway::new(self.pool.clone());
        if personal_org
            .ensure_personal_organization(user_id, &info.email, "")
            .is_err()
        {
            tracing::warn!(user_id, "failed to ensure personal organization after OAuth");
        }

        let sessions = SessionLookupSqliteGateway::new(self.pool.clone());
        match sessions.create_for_user(user_id) {
            Ok(record) => {
                OmniauthCallbackResult {
                    status: OmniauthCallbackStatus::Success,
                    user_id: Some(user_id),
                    session_id: Some(record.session_id),
                    expires_at_rfc3339: Some(record.expires_at),
                }
            }
            Err(_) => OmniauthCallbackResult {
                status: OmniauthCallbackStatus::UserNotPersisted,
                user_id: Some(user_id),
                session_id: None,
                expires_at_rfc3339: None,
            },
        }
    }

    fn upsert_user(&self, info: &GoogleOAuthUserInfo) -> rusqlite::Result<i64> {
        self.pool.with_write(|conn| {
            let existing: Option<i64> = conn
                .query_row(
                    "SELECT id FROM users WHERE google_id = ?1 AND (is_anonymous = 0 OR is_anonymous IS NULL)",
                    params![info.google_id],
                    |row| row.get(0),
                )
                .ok();
            if let Some(id) = existing {
                conn.execute(
                    "UPDATE users SET email = ?1, name = NULL, avatar_url = NULL, updated_at = datetime('now') WHERE id = ?2",
                    params![info.email.to_lowercase(), id],
                )?;
                return Ok(id);
            }
            conn.execute(
                "INSERT INTO users (email, name, google_id, avatar_url, is_anonymous, admin, created_at, updated_at) \
                 VALUES (?1, NULL, ?2, NULL, 0, 0, datetime('now'), datetime('now'))",
                params![info.email.to_lowercase(), info.google_id],
            )?;
            Ok(conn.last_insert_rowid())
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::auth::session_lookup::SessionLookupSqliteGateway;
    use crate::pool::SqlitePool;

    fn temp_pool() -> SqlitePool {
        let dir = std::env::temp_dir().join(format!(
            "agrr_auth_test_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("auth.sqlite3");
        let pool = SqlitePool::new(path.to_str().unwrap());
        pool.with_write(|conn| {
            conn.execute_batch(
                "                CREATE TABLE users (
                  id INTEGER PRIMARY KEY AUTOINCREMENT,
                  email TEXT, name TEXT, google_id TEXT,
                  avatar_url TEXT, is_anonymous INTEGER DEFAULT 0,
                  admin INTEGER DEFAULT 0,
                  created_at TEXT, updated_at TEXT
                );
                CREATE UNIQUE INDEX index_users_on_email ON users (email)
                  WHERE is_anonymous = 0;
                CREATE TABLE sessions (
                  id INTEGER PRIMARY KEY AUTOINCREMENT,
                  session_id TEXT NOT NULL UNIQUE,
                  user_id INTEGER NOT NULL,
                  expires_at TEXT NOT NULL,
                  created_at TEXT, updated_at TEXT
                );
                CREATE TABLE organizations (
                  id INTEGER PRIMARY KEY AUTOINCREMENT,
                  name TEXT NOT NULL,
                  slug TEXT NOT NULL UNIQUE,
                  is_personal INTEGER NOT NULL DEFAULT 0,
                  created_at TEXT NOT NULL,
                  updated_at TEXT NOT NULL
                );
                CREATE TABLE organization_memberships (
                  id INTEGER PRIMARY KEY AUTOINCREMENT,
                  organization_id INTEGER NOT NULL,
                  user_id INTEGER NOT NULL,
                  role TEXT NOT NULL,
                  created_at TEXT NOT NULL,
                  updated_at TEXT NOT NULL,
                  UNIQUE(organization_id, user_id)
                );
                CREATE TABLE farms (id INTEGER PRIMARY KEY, user_id INTEGER, organization_id INTEGER);
                CREATE TABLE crops (id INTEGER PRIMARY KEY, user_id INTEGER, organization_id INTEGER);
                CREATE TABLE fields (id INTEGER PRIMARY KEY, user_id INTEGER, organization_id INTEGER);
                CREATE TABLE cultivation_plans (id INTEGER PRIMARY KEY, user_id INTEGER, organization_id INTEGER);
                CREATE TABLE agricultural_tasks (id INTEGER PRIMARY KEY, user_id INTEGER, organization_id INTEGER);
                CREATE TABLE fertilizes (id INTEGER PRIMARY KEY, user_id INTEGER, organization_id INTEGER);
                CREATE TABLE interaction_rules (id INTEGER PRIMARY KEY, user_id INTEGER, organization_id INTEGER);
                CREATE TABLE pests (id INTEGER PRIMARY KEY, user_id INTEGER, organization_id INTEGER);
                CREATE TABLE pesticides (id INTEGER PRIMARY KEY, user_id INTEGER, organization_id INTEGER);",
            )?;
            Ok(())
        })
        .unwrap();
        pool
    }

    fn user_name_and_avatar(pool: &SqlitePool, user_id: i64) -> (Option<String>, Option<String>) {
        pool.with_write(|conn| {
            conn.query_row(
                "SELECT name, avatar_url FROM users WHERE id = ?1",
                params![user_id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
        })
        .unwrap()
    }

    fn personal_org_count(pool: &SqlitePool, user_id: i64) -> i64 {
        pool.with_write(|conn| {
            conn.query_row(
                "SELECT COUNT(*) FROM organization_memberships m \
                 INNER JOIN organizations o ON o.id = m.organization_id \
                 WHERE m.user_id = ?1 AND o.is_personal = 1",
                params![user_id],
                |row| row.get(0),
            )
        })
        .unwrap()
    }

    #[test]
    fn process_google_callback_creates_session() {
        let pool = temp_pool();
        let gateway = AuthOmniauthSessionSqliteGateway::new(pool.clone());
        let result = gateway.process_google_callback(&GoogleOAuthUserInfo {
            google_id: "gid".into(),
            email: "a@example.com".into(),
        });
        assert_eq!(result.status, OmniauthCallbackStatus::Success);
        let sid = result.session_id.expect("session_id");
        let lookup = SessionLookupSqliteGateway::new(pool);
        assert!(lookup.find_active_by_session_id(&sid).unwrap().is_some());
    }

    #[test]
    fn process_google_callback_new_user_null_name_and_avatar_creates_personal_org() {
        let pool = temp_pool();
        let gateway = AuthOmniauthSessionSqliteGateway::new(pool.clone());
        let result = gateway.process_google_callback(&GoogleOAuthUserInfo {
            google_id: "gid-new".into(),
            email: "new@example.com".into(),
        });
        assert_eq!(result.status, OmniauthCallbackStatus::Success);
        let user_id = result.user_id.expect("user_id");
        let (name, avatar) = user_name_and_avatar(&pool, user_id);
        assert!(name.is_none(), "name must be NULL");
        assert!(avatar.is_none(), "avatar_url must be NULL");
        assert_eq!(personal_org_count(&pool, user_id), 1);
        let sid = result.session_id.expect("session_id");
        let lookup = SessionLookupSqliteGateway::new(pool);
        assert!(lookup.find_active_by_session_id(&sid).unwrap().is_some());
    }

    #[test]
    fn process_google_callback_relogin_clears_stale_name_and_avatar() {
        let pool = temp_pool();
        pool.with_write(|conn| {
            conn.execute(
                "INSERT INTO users (email, name, google_id, avatar_url, is_anonymous, admin, created_at, updated_at) \
                 VALUES (?1, ?2, ?3, ?4, 0, 0, datetime('now'), datetime('now'))",
                params![
                    "old@example.com",
                    "Old Name",
                    "gid-existing",
                    "/assets/old-avatar.png"
                ],
            )
        })
        .unwrap();

        let gateway = AuthOmniauthSessionSqliteGateway::new(pool.clone());
        let result = gateway.process_google_callback(&GoogleOAuthUserInfo {
            google_id: "gid-existing".into(),
            email: "updated@example.com".into(),
        });
        assert_eq!(result.status, OmniauthCallbackStatus::Success);
        let user_id = result.user_id.expect("user_id");
        let email: String = pool
            .with_write(|conn| {
                conn.query_row(
                    "SELECT email FROM users WHERE id = ?1",
                    params![user_id],
                    |row| row.get(0),
                )
            })
            .unwrap();
        assert_eq!(email, "updated@example.com");
        let (name, avatar) = user_name_and_avatar(&pool, user_id);
        assert!(name.is_none(), "name must be cleared to NULL");
        assert!(avatar.is_none(), "avatar_url must be cleared to NULL");
    }

    #[test]
    fn process_google_callback_persists_email_as_lowercase() {
        let pool = temp_pool();
        let gateway = AuthOmniauthSessionSqliteGateway::new(pool.clone());
        let result = gateway.process_google_callback(&GoogleOAuthUserInfo {
            google_id: "gid-lowercase-email".into(),
            email: "MixedCase@Example.COM".into(),
        });
        assert_eq!(result.status, OmniauthCallbackStatus::Success);
        let user_id = result.user_id.expect("user_id");
        let email: String = pool
            .with_write(|conn| {
                conn.query_row(
                    "SELECT email FROM users WHERE id = ?1",
                    params![user_id],
                    |row| row.get(0),
                )
            })
            .unwrap();
        assert_eq!(email, "mixedcase@example.com");
    }

    #[test]
    fn process_google_callback_creates_registered_user_when_only_anonymous_shares_google_id() {
        let pool = temp_pool();
        pool.with_write(|conn| {
            conn.execute(
                "INSERT INTO users (email, name, google_id, avatar_url, is_anonymous, admin, created_at, updated_at) \
                 VALUES (?1, ?2, ?3, NULL, 1, 0, datetime('now'), datetime('now'))",
                params!["anon@example.com", "Guest", "gid-shared"],
            )
        })
        .unwrap();

        let gateway = AuthOmniauthSessionSqliteGateway::new(pool.clone());
        let result = gateway.process_google_callback(&GoogleOAuthUserInfo {
            google_id: "gid-shared".into(),
            email: "Registered@Example.COM".into(),
        });
        assert_eq!(result.status, OmniauthCallbackStatus::Success);
        let registered_id = result.user_id.expect("registered user id");

        let anon_id: i64 = pool
            .with_write(|conn| {
                conn.query_row(
                    "SELECT id FROM users WHERE google_id = ?1 AND is_anonymous = 1",
                    params!["gid-shared"],
                    |row| row.get(0),
                )
            })
            .unwrap();
        assert_ne!(anon_id, registered_id);

        let registered_email: String = pool
            .with_write(|conn| {
                conn.query_row(
                    "SELECT email FROM users WHERE id = ?1",
                    params![registered_id],
                    |row| row.get(0),
                )
            })
            .unwrap();
        assert_eq!(registered_email, "registered@example.com");
        let (name, avatar) = user_name_and_avatar(&pool, registered_id);
        assert!(name.is_none());
        assert!(avatar.is_none());
    }

    #[test]
    fn process_google_callback_returns_infrastructure_error_when_email_belongs_to_other_google_id(
    ) {
        let pool = temp_pool();
        pool.with_write(|conn| {
            conn.execute(
                "INSERT INTO users (email, name, google_id, avatar_url, is_anonymous, admin, created_at, updated_at) \
                 VALUES (?1, NULL, ?2, NULL, 0, 0, datetime('now'), datetime('now'))",
                params!["taken@example.com", "gid-existing"],
            )
        })
        .unwrap();

        let gateway = AuthOmniauthSessionSqliteGateway::new(pool);
        let result = gateway.process_google_callback(&GoogleOAuthUserInfo {
            google_id: "gid-other".into(),
            email: "taken@example.com".into(),
        });
        assert_eq!(result.status, OmniauthCallbackStatus::InfrastructureError);
        assert!(result.user_id.is_none());
        assert!(result.session_id.is_none());
    }

    #[test]
    fn process_google_callback_record_invalid_when_google_id_or_email_empty() {
        let pool = temp_pool();
        let gateway = AuthOmniauthSessionSqliteGateway::new(pool);

        for (google_id, email) in [("", "a@example.com"), ("gid", ""), ("", "")] {
            let result = gateway.process_google_callback(&GoogleOAuthUserInfo {
                google_id: google_id.into(),
                email: email.into(),
            });
            assert_eq!(
                result.status,
                OmniauthCallbackStatus::RecordInvalid,
                "google_id={google_id:?} email={email:?}"
            );
        }
    }
}
