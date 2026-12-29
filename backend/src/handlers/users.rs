use axum::{
    extract::{Path, State},
    http::StatusCode,
    Extension, Json,
};
use chrono::{Duration, Utc};
use jsonwebtoken::encode;

use std::time::Instant;

use crate::{
    auth::UserRole,
    error::{AppError, AppErrorResponse},
    models::{
        ChangePasswordPayload, Claims, CreateUserPayload, LoginResponse, UpdateUserRolePayload,
        UpdateUserStatusPayload, User, UserLoginRequest, UserResponse,
    },
    state::AppState,
};

const MIN_PASSWORD_LENGTH: usize = 8;

pub(crate) fn validate_new_password(password: &str) -> Result<(), AppError> {
    if password.chars().count() < MIN_PASSWORD_LENGTH {
        return Err(AppError::bad_request(format!(
            "Password must be at least {MIN_PASSWORD_LENGTH} characters"
        )));
    }
    Ok(())
}

pub(crate) const fn new_user_role() -> UserRole {
    UserRole::Viewer
}

pub(crate) const fn new_user_must_change_password() -> bool {
    true
}

pub(crate) const fn new_user_active() -> bool {
    true
}

fn require_admin(user: &User) -> Result<(), AppError> {
    if !user.role_enum().is_admin() {
        return Err(AppError::forbidden("Admin privileges required"));
    }
    Ok(())
}

async fn audit_user_access(
    db: &sqlx::SqlitePool,
    actor_user_id: Option<i64>,
    target_user_id: Option<i64>,
    action: &str,
    details: Option<&str>,
) -> Result<(), AppError> {
    sqlx::query(
        "INSERT INTO user_access_audit (actor_user_id, target_user_id, action, details) VALUES (?, ?, ?, ?)",
    )
    .bind(actor_user_id)
    .bind(target_user_id)
    .bind(action)
    .bind(details)
    .execute(db)
    .await
    .map_err(|e| AppError::internal(e.to_string()))?;
    Ok(())
}

#[utoipa::path(
    post,
    path = "/api/users",
    request_body = CreateUserPayload,
    responses(
        (status = 200, description = "User created successfully", body = UserResponse),
        (status = 400, description = "Bad request (e.g. user exists)", body = AppErrorResponse),
        (status = 401, description = "Unauthorized", body = AppErrorResponse),
        (status = 403, description = "Forbidden (Admin only)", body = AppErrorResponse),
        (status = 500, description = "Server error", body = AppErrorResponse)
    ),
    security(
        ("bearer_auth" = [])
    ),
    tag = "Users"
)]
pub async fn create_user(
    State(state): State<AppState>,
    Extension(actor): Extension<User>,
    Json(payload): Json<CreateUserPayload>,
) -> Result<Json<UserResponse>, AppError> {
    require_admin(&actor)?;
    if payload.username.trim().is_empty() {
        return Err(AppError::bad_request("Username is required"));
    }
    validate_new_password(&payload.password)?;

    let role = payload
        .role
        .unwrap_or_else(|| match payload.is_admin.unwrap_or(false) {
            true => UserRole::Admin,
            false => new_user_role(),
        });
    let hash = bcrypt::hash(&payload.password, bcrypt::DEFAULT_COST)
        .map_err(|e| AppError::internal(e.to_string()))?;

    let id = sqlx::query(
        "INSERT INTO users (username, password_hash, is_admin, must_change_password, role, active, session_version) VALUES (?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(payload.username.trim())
    .bind(&hash)
    .bind(role.is_admin())
    .bind(new_user_must_change_password())
    .bind(role.as_str())
    .bind(new_user_active())
    .bind(0_i64)
    .execute(&state.db)
    .await
    .map_err(|_| AppError::bad_request("Username is already in use"))?
    .last_insert_rowid();

    audit_user_access(
        &state.db,
        actor.id,
        Some(id),
        "user_created",
        Some(role.as_str()),
    )
    .await?;

    Ok(Json(UserResponse {
        id,
        username: payload.username.trim().to_string(),
        is_admin: role.is_admin(),
        role: role.as_str().to_string(),
        active: new_user_active(),
        must_change_password: new_user_must_change_password(),
    }))
}

/// Maksimal percobaan login gagal per username dalam jendela waktu ini.
fn login_max_attempts() -> u32 {
    crate::config::u32_var("login_max_attempts()", 5).max(1)
}

fn login_window_secs() -> u64 {
    crate::config::u64_var("login_window_secs()", 300).max(1)
}

fn login_throttle(state: &AppState, username: &str, failed: bool) -> Result<(), AppError> {
    let mut attempts = state
        .login_attempts
        .lock()
        .unwrap_or_else(|e| e.into_inner());

    if !failed {
        attempts.remove(username);
        return Ok(());
    }

    let entry = attempts
        .entry(username.to_string())
        .or_insert((0, Instant::now()));
    if entry.1.elapsed().as_secs() > login_window_secs() {
        *entry = (1, Instant::now());
        return Ok(());
    }

    entry.0 += 1;
    if entry.0 >= login_max_attempts() {
        let sisa = login_window_secs().saturating_sub(entry.1.elapsed().as_secs());
        tracing::warn!("[AUTH] login terkunci sementara: {}", username);
        return Err(AppError::too_many_requests(format!(
            "Terlalu banyak percobaan login. Coba lagi dalam {} detik.",
            sisa
        )));
    }

    Ok(())
}

#[utoipa::path(
    post,
    path = "/api/auth/login",
    request_body = UserLoginRequest,
    responses(
        (status = 200, description = "User login successful", body = LoginResponse),
        (status = 401, description = "Unauthorized"),
        (status = 500, description = "Internal server error")
    ),
    tag = "Users"
)]
pub async fn login_user(
    State(state): State<AppState>,
    Json(payload): Json<UserLoginRequest>,
) -> Result<Json<LoginResponse>, AppError> {
    // Tolak lebih awal kalau username ini sedang terkunci.
    {
        let attempts = state
            .login_attempts
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if let Some((count, first)) = attempts.get(&payload.username) {
            if *count >= login_max_attempts() && first.elapsed().as_secs() <= login_window_secs() {
                let sisa = login_window_secs().saturating_sub(first.elapsed().as_secs());
                return Err(AppError::too_many_requests(format!(
                    "Terlalu banyak percobaan login. Coba lagi dalam {} detik.",
                    sisa
                )));
            }
        }
    }

    let user = sqlx::query_as::<_, User>("SELECT * FROM users WHERE username = ?")
        .bind(&payload.username)
        .fetch_optional(&state.db)
        .await
        .map_err(|_| AppError::unauthorized("Invalid credentials"))?
        .ok_or_else(|| AppError::unauthorized("Invalid credentials"))?;

    let success = bcrypt::verify(&payload.password, &user.password_hash).unwrap_or(false);

    if !success {
        login_throttle(&state, &payload.username, true)?;
        return Err(AppError::unauthorized("Invalid credentials"));
    }
    if !user.active {
        login_throttle(&state, &payload.username, false)?;
        return Err(AppError::unauthorized("Account is disabled"));
    }

    login_throttle(&state, &payload.username, false)?;

    let now = Utc::now();
    let ttl_days = crate::config::i64_var("JWT_TTL_DAYS", 7).clamp(1, 365);
    let expires_at = now + Duration::days(ttl_days);

    let claims = Claims {
        sub: user.username.clone(),
        iat: now.timestamp() as usize,
        exp: expires_at.timestamp() as usize,
        is_admin: user.role_enum().is_admin(),
        role: user.role_enum().as_str().to_string(),
        session_version: user.session_version,
    };

    let token = encode(&state.jwt.header, &claims, &state.jwt.encoding_key)
        .map_err(|_| AppError::internal("Error generating authentication token"))?;

    Ok(Json(LoginResponse {
        token,
        must_change_password: user.must_change_password,
        role: user.role_enum().as_str().to_string(),
    }))
}

#[utoipa::path(
    delete,
    path = "/api/users/{id}",
    params(
        ("id" = i64, Path, description = "Database ID of the user")
    ),
    responses(
        (status = 200, description = "User deleted successfully"),
        (status = 400, description = "Bad Request (Cannot delete the last admin)", body = AppErrorResponse),
        (status = 401, description = "Unauthorized", body = AppErrorResponse),
        (status = 403, description = "Forbidden (Admin only)", body = AppErrorResponse),
        (status = 404, description = "User not found", body = AppErrorResponse),
        (status = 500, description = "Server error", body = AppErrorResponse)
    ),
    security(
        ("bearer_auth" = [])
    ),
    tag = "Users"
)]
pub async fn delete_user(
    State(state): State<AppState>,
    Extension(_user): Extension<User>,
    Path(id): Path<i64>,
) -> Result<StatusCode, AppError> {
    let mut tx = state
        .db
        .begin()
        .await
        .map_err(|e| AppError::internal(e.to_string()))?;

    let target_user = sqlx::query!("SELECT is_admin FROM users WHERE id = ?", id)
        .fetch_optional(&mut *tx)
        .await
        .map_err(|e| AppError::internal(e.to_string()))?;

    let user_to_delete = match target_user {
        Some(user) => user,
        None => return Err(AppError::not_found("User not found")),
    };

    if user_to_delete.is_admin {
        let admin_count = sqlx::query_scalar!("SELECT COUNT(*) FROM users WHERE is_admin = 1")
            .fetch_one(&mut *tx)
            .await
            .map_err(|e| AppError::internal(e.to_string()))?;

        if admin_count <= 1 {
            return Err(AppError::bad_request("Cannot delete the last admin user"));
        }
    }

    sqlx::query!("DELETE FROM users WHERE id = ?", id)
        .execute(&mut *tx)
        .await
        .map_err(|e| AppError::internal(e.to_string()))?;

    tx.commit()
        .await
        .map_err(|e| AppError::internal(e.to_string()))?;

    Ok(StatusCode::OK)
}

#[utoipa::path(
    put,
    path = "/api/users/{id}/password",
    request_body = ChangePasswordPayload,
    params(
        ("id" = i64, Path, description = "Database ID of the user")
    ),
    responses(
        (status = 200, description = "Password updated successfully"),
        (status = 400, description = "Bad request", body = AppErrorResponse),
        (status = 401, description = "Unauthorized", body = AppErrorResponse),
        (status = 403, description = "Forbidden (Not admin and not self)", body = AppErrorResponse),
        (status = 404, description = "User not found", body = AppErrorResponse),
        (status = 500, description = "Server error", body = AppErrorResponse)
    ),
    security(
        ("bearer_auth" = [])
    ),
    tag = "Users"
)]
pub async fn change_password(
    State(state): State<AppState>,
    Extension(user): Extension<User>,
    Path(id): Path<i64>,
    Json(payload): Json<ChangePasswordPayload>,
) -> Result<StatusCode, AppError> {
    let is_admin = user.role_enum().is_admin();
    let is_self = user.id == Some(id);
    if !is_admin && !is_self {
        return Err(AppError::forbidden(
            "You can only change your own password unless you are an admin",
        ));
    }
    if payload.force_change && (!is_admin || is_self) {
        return Err(AppError::forbidden(
            "Temporary password reset is only available for another account",
        ));
    }
    validate_new_password(&payload.new_password)?;

    let hash = bcrypt::hash(&payload.new_password, bcrypt::DEFAULT_COST)
        .map_err(|e| AppError::internal(e.to_string()))?;
    let must_change = payload.force_change && is_admin && !is_self;

    let result = sqlx::query(
        "UPDATE users SET password_hash = ?, must_change_password = ?, session_version = session_version + 1 WHERE id = ?",
    )
    .bind(hash)
    .bind(must_change)
    .bind(id)
    .execute(&state.db)
    .await
    .map_err(|e| AppError::internal(e.to_string()))?;

    if result.rows_affected() == 0 {
        return Err(AppError::not_found("User not found"));
    }

    audit_user_access(
        &state.db,
        user.id,
        Some(id),
        if must_change {
            "user_password_reset"
        } else {
            "user_password_changed"
        },
        None,
    )
    .await?;

    Ok(StatusCode::OK)
}

#[utoipa::path(
    get,
    path = "/api/auth/me",
    responses(
        (status = 200, description = "Current authenticated user", body = UserResponse),
        (status = 401, description = "Unauthorized", body = AppErrorResponse)
    ),
    security(
        ("bearer_auth" = [])
    ),
    tag = "Users"
)]
pub async fn current_user(Extension(user): Extension<User>) -> Result<Json<UserResponse>, AppError> {
    Ok(Json(user_response(&user)?))
}

#[utoipa::path(
    patch,
    path = "/api/users/{id}/role",
    request_body = UpdateUserRolePayload,
    params(
        ("id" = i64, Path, description = "Database ID of the user")
    ),
    responses(
        (status = 200, description = "User role updated", body = UserResponse),
        (status = 400, description = "Invalid role change", body = AppErrorResponse),
        (status = 401, description = "Unauthorized", body = AppErrorResponse),
        (status = 403, description = "Forbidden (Admin only)", body = AppErrorResponse),
        (status = 404, description = "User not found", body = AppErrorResponse)
    ),
    security(
        ("bearer_auth" = [])
    ),
    tag = "Users"
)]
pub async fn update_user_role(
    State(state): State<AppState>,
    Extension(actor): Extension<User>,
    Path(id): Path<i64>,
    Json(payload): Json<UpdateUserRolePayload>,
) -> Result<Json<UserResponse>, AppError> {
    require_admin(&actor)?;
    let target = sqlx::query_as::<_, User>("SELECT * FROM users WHERE id = ?")
        .bind(id)
        .fetch_optional(&state.db)
        .await
        .map_err(|e| AppError::internal(e.to_string()))?
        .ok_or_else(|| AppError::not_found("User not found"))?;

    if actor.id == Some(id) && !payload.role.is_admin() {
        return Err(AppError::bad_request("The current admin cannot remove their own admin role"));
    }
    if target.active && target.role_enum().is_admin() && !payload.role.is_admin() {
        let active_admins: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM users WHERE role = 'admin' AND active = 1",
        )
        .fetch_one(&state.db)
        .await
        .map_err(|e| AppError::internal(e.to_string()))?;
        if active_admins <= 1 {
            return Err(AppError::bad_request("Cannot demote the last active admin"));
        }
    }

    if target.role_enum() != payload.role {
        sqlx::query(
            "UPDATE users SET role = ?, is_admin = ?, session_version = session_version + 1 WHERE id = ?",
        )
        .bind(payload.role.as_str())
        .bind(payload.role.is_admin())
        .bind(id)
        .execute(&state.db)
        .await
        .map_err(|e| AppError::internal(e.to_string()))?;
        audit_user_access(
            &state.db,
            actor.id,
            Some(id),
            "user_role_changed",
            Some(payload.role.as_str()),
        )
        .await?;
    }

    let updated = sqlx::query_as::<_, User>("SELECT * FROM users WHERE id = ?")
        .bind(id)
        .fetch_one(&state.db)
        .await
        .map_err(|e| AppError::internal(e.to_string()))?;
    Ok(Json(user_response(&updated)?))
}

#[utoipa::path(
    patch,
    path = "/api/users/{id}/status",
    request_body = UpdateUserStatusPayload,
    params(
        ("id" = i64, Path, description = "Database ID of the user")
    ),
    responses(
        (status = 200, description = "User status updated", body = UserResponse),
        (status = 400, description = "Invalid status change", body = AppErrorResponse),
        (status = 401, description = "Unauthorized", body = AppErrorResponse),
        (status = 403, description = "Forbidden (Admin only)", body = AppErrorResponse),
        (status = 404, description = "User not found", body = AppErrorResponse)
    ),
    security(
        ("bearer_auth" = [])
    ),
    tag = "Users"
)]
pub async fn update_user_status(
    State(state): State<AppState>,
    Extension(actor): Extension<User>,
    Path(id): Path<i64>,
    Json(payload): Json<UpdateUserStatusPayload>,
) -> Result<Json<UserResponse>, AppError> {
    require_admin(&actor)?;
    if actor.id == Some(id) && !payload.active {
        return Err(AppError::bad_request("An admin cannot deactivate their own account"));
    }

    let target = sqlx::query_as::<_, User>("SELECT * FROM users WHERE id = ?")
        .bind(id)
        .fetch_optional(&state.db)
        .await
        .map_err(|e| AppError::internal(e.to_string()))?
        .ok_or_else(|| AppError::not_found("User not found"))?;

    if !payload.active && target.active && target.role_enum().is_admin() {
        let active_admins: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM users WHERE role = 'admin' AND active = 1",
        )
        .fetch_one(&state.db)
        .await
        .map_err(|e| AppError::internal(e.to_string()))?;
        if active_admins <= 1 {
            return Err(AppError::bad_request("Cannot deactivate the last active admin"));
        }
    }

    if target.active != payload.active {
        sqlx::query(
            "UPDATE users SET active = ?, session_version = session_version + 1 WHERE id = ?",
        )
        .bind(payload.active)
        .bind(id)
        .execute(&state.db)
        .await
        .map_err(|e| AppError::internal(e.to_string()))?;
        audit_user_access(
            &state.db,
            actor.id,
            Some(id),
            if payload.active {
                "user_activated"
            } else {
                "user_deactivated"
            },
            None,
        )
        .await?;
    }

    let updated = sqlx::query_as::<_, User>("SELECT * FROM users WHERE id = ?")
        .bind(id)
        .fetch_one(&state.db)
        .await
        .map_err(|e| AppError::internal(e.to_string()))?;
    Ok(Json(user_response(&updated)?))
}

fn user_response(user: &User) -> Result<UserResponse, AppError> {
    Ok(UserResponse {
        id: user.id.ok_or_else(|| AppError::internal("User has no id"))?,
        username: user.username.clone(),
        is_admin: user.role_enum().is_admin(),
        role: user.role_enum().as_str().to_string(),
        active: user.active,
        must_change_password: user.must_change_password,
    })
}

#[utoipa::path(
    get,
    path = "/api/users",
    responses(
        (status = 200, description = "List of all users retrieved successfully", body = [UserResponse]),
        (status = 401, description = "Unauthorized"),
        (status = 403, description = "Forbidden (Admin only)", body = AppErrorResponse),
        (status = 500, description = "Server error", body = String)
    ),
    security(
        ("bearer_auth" = [])
    ),
    tag = "Users"
)]
pub async fn get_users(
    State(state): State<AppState>,
    Extension(_user): Extension<User>,
) -> Result<Json<Vec<UserResponse>>, AppError> {
    let users = sqlx::query_as::<_, User>("SELECT * FROM users ORDER BY id")
        .fetch_all(&state.db)
        .await
        .map_err(|e| AppError::internal(e.to_string()))?
        .iter()
        .map(user_response)
        .collect::<Result<Vec<_>, _>>()?;

    Ok(Json(users))
}

#[cfg(test)]
mod tests {
    use super::{new_user_active, new_user_must_change_password, new_user_role, validate_new_password};
    use crate::auth::UserRole;

    #[test]
    fn rejects_short_new_passwords() {
        assert!(validate_new_password("short7").is_err());
        assert!(validate_new_password("long-enough").is_ok());
    }

    #[test]
    fn new_user_defaults_to_viewer_and_must_change_password() {
        assert_eq!(new_user_role(), UserRole::Viewer);
        assert!(new_user_must_change_password());
        assert!(new_user_active());
    }
}
