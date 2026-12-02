mod support;

use agrr_migrate::schema;
use support::TestDb;

#[derive(Debug)]
struct UserProfileRow {
    email: String,
    name: Option<String>,
    avatar_url: Option<String>,
    google_id: Option<String>,
    is_anonymous: bool,
    admin: bool,
    updated_at: String,
}

fn insert_user_fixture(
    conn: &rusqlite::Connection,
    email: &str,
    name: Option<&str>,
    avatar_url: Option<&str>,
    google_id: Option<&str>,
    is_anonymous: bool,
    admin: bool,
) {
    conn.execute(
        "INSERT INTO users (email, name, google_id, avatar_url, is_anonymous, admin,
         created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, datetime('now'), datetime('now'))",
        rusqlite::params![email, name, google_id, avatar_url, is_anonymous, admin],
    )
    .unwrap();
}

fn user_profile_for_email(conn: &rusqlite::Connection, email: &str) -> UserProfileRow {
    conn.query_row(
        "SELECT email, name, avatar_url, google_id, is_anonymous, admin, updated_at
         FROM users WHERE email = ?1",
        [email],
        |row| {
            Ok(UserProfileRow {
                email: row.get(0)?,
                name: row.get(1)?,
                avatar_url: row.get(2)?,
                google_id: row.get(3)?,
                is_anonymous: row.get::<_, i64>(4)? != 0,
                admin: row.get::<_, i64>(5)? != 0,
                updated_at: row.get(6)?,
            })
        },
    )
    .unwrap()
}

fn reapply_v28_migration(db: &TestDb) {
    let conn = db.conn();
    let deleted = conn
        .execute("DELETE FROM refinery_schema_history WHERE version = 28", [])
        .unwrap();
    assert_eq!(1, deleted, "V28 must be recorded in refinery_schema_history before reapply");
    conn.close().unwrap();
    schema::run_primary(&db.paths.primary).expect("reapply V28");
}

#[test]
fn schema_run_v28_clears_name_and_avatar_url_from_oauth_profile_columns() {
    let db = TestDb::new();
    let conn = db.conn();

    insert_user_fixture(
        &conn,
        "v28-full@fixture.dev",
        Some("Full Name"),
        Some("https://example.com/avatar.png"),
        Some("google-full"),
        false,
        false,
    );
    insert_user_fixture(
        &conn,
        "v28-name-only@fixture.dev",
        Some("Anonymous Seed"),
        None,
        None,
        true,
        false,
    );
    insert_user_fixture(
        &conn,
        "v28-already-null@fixture.dev",
        None,
        None,
        Some("google-null"),
        false,
        true,
    );

    let null_row_before = user_profile_for_email(&conn, "v28-already-null@fixture.dev");
    conn.close().unwrap();

    reapply_v28_migration(&db);
    let conn = db.conn();

    for email in [
        "v28-full@fixture.dev",
        "v28-name-only@fixture.dev",
        "v28-already-null@fixture.dev",
    ] {
        let row = user_profile_for_email(&conn, email);
        assert!(row.name.is_none(), "name must be NULL for {}", email);
        assert!(
            row.avatar_url.is_none(),
            "avatar_url must be NULL for {}",
            email
        );
    }

    let full = user_profile_for_email(&conn, "v28-full@fixture.dev");
    assert_eq!(Some("google-full".to_string()), full.google_id);
    assert!(!full.is_anonymous);
    assert!(!full.admin);

    let name_only = user_profile_for_email(&conn, "v28-name-only@fixture.dev");
    assert!(name_only.is_anonymous);
    assert!(!name_only.admin);

    let null_row_after = user_profile_for_email(&conn, "v28-already-null@fixture.dev");
    assert_eq!(Some("google-null".to_string()), null_row_after.google_id);
    assert!(!null_row_after.is_anonymous);
    assert!(null_row_after.admin);
    assert_eq!(
        null_row_before.updated_at, null_row_after.updated_at,
        "V28 must not update updated_at when name and avatar_url were already NULL"
    );
}

#[test]
fn schema_run_v28_is_idempotent() {
    let db = TestDb::new();
    let conn = db.conn();
    insert_user_fixture(
        &conn,
        "v28-idem@fixture.dev",
        Some("Idem User"),
        Some("https://example.com/id.png"),
        Some("google-idem"),
        false,
        false,
    );
    conn.close().unwrap();

    reapply_v28_migration(&db);
    let after_first = user_profile_for_email(&db.conn(), "v28-idem@fixture.dev");

    reapply_v28_migration(&db);
    let after_second = user_profile_for_email(&db.conn(), "v28-idem@fixture.dev");

    assert!(after_first.name.is_none());
    assert!(after_first.avatar_url.is_none());
    assert_eq!(after_first.name, after_second.name);
    assert_eq!(after_first.avatar_url, after_second.avatar_url);
    assert_eq!(after_first.updated_at, after_second.updated_at);
}