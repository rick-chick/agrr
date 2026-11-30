//! agrr-server runtime environment (decoupled from Rails `RAILS_ENV` naming).

/// Effective environment name (`development` | `test` | `production`).
/// Prefer `AGRR_ENV`; `RAILS_ENV` is accepted for legacy compose/scripts.
pub fn runtime_env() -> String {
    std::env::var("AGRR_ENV")
        .or_else(|_| std::env::var("RAILS_ENV"))
        .unwrap_or_else(|_| "development".into())
}

pub fn is_production() -> bool {
    runtime_env() == "production"
}

/// Whether `POST /api/v1/backdoor/db/clear` is allowed in the current environment.
/// Production requires explicit break-glass `AGRR_BACKDOOR_ALLOW_DB_CLEAR=1`.
pub fn backdoor_db_clear_allowed() -> bool {
    if !is_production() {
        return true;
    }
    std::env::var("AGRR_BACKDOOR_ALLOW_DB_CLEAR").as_deref() == Ok("1")
}

/// Whether backdoor admin grant/revoke (`admin` on create/update user) is allowed.
/// Production requires explicit break-glass `AGRR_BACKDOOR_ALLOW_ADMIN_CHANGES=1`.
pub fn backdoor_admin_changes_allowed() -> bool {
    if !is_production() {
        return true;
    }
    std::env::var("AGRR_BACKDOOR_ALLOW_ADMIN_CHANGES").as_deref() == Ok("1")
}

/// Mock login (`/auth/test/*`) and insecure session cookies in non-production.
pub fn dev_environment_allowed() -> bool {
    if is_production() {
        return false;
    }
    if std::env::var("ENABLE_MOCK_AUTH").as_deref() == Ok("1") {
        return true;
    }
    matches!(runtime_env().as_str(), "development" | "test")
}

/// Fail-fast when production is combined with mock-auth override (misconfiguration).
pub fn validate_runtime_env_for_startup() {
    if is_production() && std::env::var("ENABLE_MOCK_AUTH").as_deref() == Ok("1") {
        panic!(
            "agrr-server: ENABLE_MOCK_AUTH=1 is forbidden when AGRR_ENV=production"
        );
    }
}

/// Set default `AGRR_ENV` when neither `AGRR_ENV` nor `RAILS_ENV` is set (pre-runtime only).
pub fn ensure_default_runtime_env() {
    if std::env::var("AGRR_ENV").is_err() && std::env::var("RAILS_ENV").is_err() {
        // SAFETY: no other threads exist yet (pre-runtime).
        unsafe { std::env::set_var("AGRR_ENV", "development") };
        eprintln!("agrr-server: AGRR_ENV unset; defaulting to development");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dev_environment_allowed_respects_enable_mock_auth_outside_production() {
        let prev_mock = std::env::var("ENABLE_MOCK_AUTH").ok();
        let prev_env = std::env::var("AGRR_ENV").ok();
        let prev_rails = std::env::var("RAILS_ENV").ok();

        std::env::set_var("ENABLE_MOCK_AUTH", "1");
        std::env::set_var("AGRR_ENV", "development");
        std::env::remove_var("RAILS_ENV");
        assert!(dev_environment_allowed());

        std::env::remove_var("ENABLE_MOCK_AUTH");
        std::env::set_var("AGRR_ENV", "test");
        assert!(dev_environment_allowed());

        restore_env("ENABLE_MOCK_AUTH", prev_mock);
        restore_env("AGRR_ENV", prev_env);
        restore_env("RAILS_ENV", prev_rails);
    }

    #[test]
    fn dev_environment_allowed_is_false_in_production_even_with_enable_mock_auth() {
        let prev_mock = std::env::var("ENABLE_MOCK_AUTH").ok();
        let prev_env = std::env::var("AGRR_ENV").ok();
        let prev_rails = std::env::var("RAILS_ENV").ok();

        std::env::set_var("ENABLE_MOCK_AUTH", "1");
        std::env::set_var("AGRR_ENV", "production");
        std::env::remove_var("RAILS_ENV");
        assert!(!dev_environment_allowed());

        std::env::remove_var("ENABLE_MOCK_AUTH");
        assert!(!dev_environment_allowed());

        restore_env("ENABLE_MOCK_AUTH", prev_mock);
        restore_env("AGRR_ENV", prev_env);
        restore_env("RAILS_ENV", prev_rails);
    }

    #[test]
    fn validate_runtime_env_for_startup_rejects_production_with_enable_mock_auth() {
        let prev_mock = std::env::var("ENABLE_MOCK_AUTH").ok();
        let prev_env = std::env::var("AGRR_ENV").ok();
        let prev_rails = std::env::var("RAILS_ENV").ok();

        std::env::set_var("ENABLE_MOCK_AUTH", "1");
        std::env::set_var("AGRR_ENV", "production");
        std::env::remove_var("RAILS_ENV");

        let err = std::panic::catch_unwind(|| validate_runtime_env_for_startup())
            .err()
            .expect("production + ENABLE_MOCK_AUTH must panic at startup");

        let message = err
            .downcast_ref::<String>()
            .map(|s| s.as_str())
            .or_else(|| err.downcast_ref::<&str>().copied())
            .unwrap_or_default();
        assert!(
            message.contains("ENABLE_MOCK_AUTH"),
            "panic message should mention ENABLE_MOCK_AUTH: {message}"
        );

        restore_env("ENABLE_MOCK_AUTH", prev_mock);
        restore_env("AGRR_ENV", prev_env);
        restore_env("RAILS_ENV", prev_rails);
    }

    #[test]
    fn backdoor_db_clear_allowed_in_non_production_without_break_glass() {
        let prev_env = std::env::var("AGRR_ENV").ok();
        let prev_rails = std::env::var("RAILS_ENV").ok();
        let prev_break_glass = std::env::var("AGRR_BACKDOOR_ALLOW_DB_CLEAR").ok();

        std::env::set_var("AGRR_ENV", "development");
        std::env::remove_var("RAILS_ENV");
        std::env::remove_var("AGRR_BACKDOOR_ALLOW_DB_CLEAR");
        assert!(backdoor_db_clear_allowed());

        restore_env("AGRR_ENV", prev_env);
        restore_env("RAILS_ENV", prev_rails);
        restore_env("AGRR_BACKDOOR_ALLOW_DB_CLEAR", prev_break_glass);
    }

    #[test]
    fn backdoor_db_clear_blocked_in_production_without_break_glass() {
        let prev_env = std::env::var("AGRR_ENV").ok();
        let prev_rails = std::env::var("RAILS_ENV").ok();
        let prev_break_glass = std::env::var("AGRR_BACKDOOR_ALLOW_DB_CLEAR").ok();

        std::env::set_var("AGRR_ENV", "production");
        std::env::remove_var("RAILS_ENV");
        std::env::remove_var("AGRR_BACKDOOR_ALLOW_DB_CLEAR");
        assert!(!backdoor_db_clear_allowed());

        restore_env("AGRR_ENV", prev_env);
        restore_env("RAILS_ENV", prev_rails);
        restore_env("AGRR_BACKDOOR_ALLOW_DB_CLEAR", prev_break_glass);
    }

    #[test]
    fn backdoor_db_clear_allowed_in_production_with_break_glass() {
        let prev_env = std::env::var("AGRR_ENV").ok();
        let prev_rails = std::env::var("RAILS_ENV").ok();
        let prev_break_glass = std::env::var("AGRR_BACKDOOR_ALLOW_DB_CLEAR").ok();

        std::env::set_var("AGRR_ENV", "production");
        std::env::remove_var("RAILS_ENV");
        std::env::set_var("AGRR_BACKDOOR_ALLOW_DB_CLEAR", "1");
        assert!(backdoor_db_clear_allowed());

        restore_env("AGRR_ENV", prev_env);
        restore_env("RAILS_ENV", prev_rails);
        restore_env("AGRR_BACKDOOR_ALLOW_DB_CLEAR", prev_break_glass);
    }

    #[test]
    fn backdoor_admin_changes_allowed_in_non_production_without_break_glass() {
        let prev_env = std::env::var("AGRR_ENV").ok();
        let prev_rails = std::env::var("RAILS_ENV").ok();
        let prev_break_glass = std::env::var("AGRR_BACKDOOR_ALLOW_ADMIN_CHANGES").ok();

        std::env::set_var("AGRR_ENV", "development");
        std::env::remove_var("RAILS_ENV");
        std::env::remove_var("AGRR_BACKDOOR_ALLOW_ADMIN_CHANGES");
        assert!(backdoor_admin_changes_allowed());

        restore_env("AGRR_ENV", prev_env);
        restore_env("RAILS_ENV", prev_rails);
        restore_env("AGRR_BACKDOOR_ALLOW_ADMIN_CHANGES", prev_break_glass);
    }

    #[test]
    fn backdoor_admin_changes_blocked_in_production_without_break_glass() {
        let prev_env = std::env::var("AGRR_ENV").ok();
        let prev_rails = std::env::var("RAILS_ENV").ok();
        let prev_break_glass = std::env::var("AGRR_BACKDOOR_ALLOW_ADMIN_CHANGES").ok();

        std::env::set_var("AGRR_ENV", "production");
        std::env::remove_var("RAILS_ENV");
        std::env::remove_var("AGRR_BACKDOOR_ALLOW_ADMIN_CHANGES");
        assert!(!backdoor_admin_changes_allowed());

        restore_env("AGRR_ENV", prev_env);
        restore_env("RAILS_ENV", prev_rails);
        restore_env("AGRR_BACKDOOR_ALLOW_ADMIN_CHANGES", prev_break_glass);
    }

    #[test]
    fn backdoor_admin_changes_allowed_in_production_with_break_glass() {
        let prev_env = std::env::var("AGRR_ENV").ok();
        let prev_rails = std::env::var("RAILS_ENV").ok();
        let prev_break_glass = std::env::var("AGRR_BACKDOOR_ALLOW_ADMIN_CHANGES").ok();

        std::env::set_var("AGRR_ENV", "production");
        std::env::remove_var("RAILS_ENV");
        std::env::set_var("AGRR_BACKDOOR_ALLOW_ADMIN_CHANGES", "1");
        assert!(backdoor_admin_changes_allowed());

        restore_env("AGRR_ENV", prev_env);
        restore_env("RAILS_ENV", prev_rails);
        restore_env("AGRR_BACKDOOR_ALLOW_ADMIN_CHANGES", prev_break_glass);
    }

    #[test]
    fn runtime_env_prefers_agrr_env_over_rails_env() {
        let prev_agrr = std::env::var("AGRR_ENV").ok();
        let prev_rails = std::env::var("RAILS_ENV").ok();

        std::env::set_var("AGRR_ENV", "production");
        std::env::set_var("RAILS_ENV", "development");
        assert_eq!(runtime_env(), "production");
        assert!(is_production());

        restore_env("AGRR_ENV", prev_agrr);
        restore_env("RAILS_ENV", prev_rails);
    }

    #[test]
    fn runtime_env_falls_back_to_rails_env_then_development() {
        let prev_agrr = std::env::var("AGRR_ENV").ok();
        let prev_rails = std::env::var("RAILS_ENV").ok();

        std::env::remove_var("AGRR_ENV");
        std::env::set_var("RAILS_ENV", "test");
        assert_eq!(runtime_env(), "test");
        assert!(!is_production());

        std::env::remove_var("RAILS_ENV");
        assert_eq!(runtime_env(), "development");

        restore_env("AGRR_ENV", prev_agrr);
        restore_env("RAILS_ENV", prev_rails);
    }

    fn restore_env(key: &str, value: Option<String>) {
        match value {
            Some(v) => std::env::set_var(key, v),
            None => std::env::remove_var(key),
        }
    }
}
