//! RBAC repository: dashboard roles, permissions, and user↔role assignments.
//!
//! Two scopes exist:
//! - **global** (`dashboard_role.guild_id IS NULL`): granted to bot owners
//!   and trusted dashboard admins, applies to every guild.
//! - **per-guild**: server-admin role assignments, scoped to one guild.

use sqlx::SqlitePool;

use shared::error::Result;

/// All permission keys known to the system (seeded into `dashboard_permission`).
pub const PERMISSIONS: &[&str] = &[
    "server.view",
    "server.manage",
    "moderation.view",
    "moderation.manage",
    "tickets.view",
    "tickets.manage",
    "community.view",
    "community.manage",
    "security.view",
    "security.manage",
    "users.manage",
    "system.manage",
];

/// A dashboard role with its permission keys.
#[derive(Debug, Clone)]
pub struct Role {
    /// Role id.
    pub id: i64,
    /// Guild scope (`None` = global).
    pub guild_id: Option<i64>,
    /// Display name.
    pub name: String,
    /// Permission keys.
    pub permissions: Vec<String>,
}

/// Seeds the permission catalogue and default global roles (idempotent).
pub async fn seed(pool: &SqlitePool) -> Result<()> {
    for key in PERMISSIONS {
        sqlx::query(
            "INSERT OR IGNORE INTO dashboard_permission (key, description) VALUES (?1, ?1)",
        )
        .bind(key)
        .execute(pool)
        .await?;
    }
    // Global admin role with every permission.
    sqlx::query(
        "INSERT OR IGNORE INTO dashboard_role (id, guild_id, name, description)
         VALUES (1, NULL, 'Global Admin', 'Seeded global administrator role')",
    )
    .execute(pool)
    .await?;
    for key in PERMISSIONS {
        sqlx::query(
            "INSERT OR IGNORE INTO dashboard_role_permission (role_id, permission_key) VALUES (1, ?1)",
        )
        .bind(key)
        .execute(pool)
        .await?;
    }
    // Global viewer role.
    sqlx::query(
        "INSERT OR IGNORE INTO dashboard_role (id, guild_id, name, description)
         VALUES (2, NULL, 'Viewer', 'Seeded read-only role')",
    )
    .execute(pool)
    .await?;
    for key in [
        "server.view",
        "moderation.view",
        "tickets.view",
        "community.view",
        "security.view",
    ] {
        sqlx::query(
            "INSERT OR IGNORE INTO dashboard_role_permission (role_id, permission_key) VALUES (2, ?1)",
        )
        .bind(key)
        .execute(pool)
        .await?;
    }
    Ok(())
}

/// Creates a role (guild-scoped when `guild_id` is `Some`).
pub async fn create_role(
    pool: &SqlitePool,
    guild_id: Option<i64>,
    name: &str,
    description: Option<&str>,
) -> Result<i64> {
    let res =
        sqlx::query("INSERT INTO dashboard_role (guild_id, name, description) VALUES (?1, ?2, ?3)")
            .bind(guild_id)
            .bind(name)
            .bind(description)
            .execute(pool)
            .await?;
    Ok(res.last_insert_rowid())
}

/// Deletes a role.
pub async fn delete_role(pool: &SqlitePool, role_id: i64) -> Result<()> {
    sqlx::query("DELETE FROM dashboard_role WHERE id = ?1")
        .bind(role_id)
        .execute(pool)
        .await?;
    Ok(())
}

/// Replaces the permission set of a role.
pub async fn set_role_permissions(pool: &SqlitePool, role_id: i64, keys: &[String]) -> Result<()> {
    let mut tx = pool.begin().await?;
    sqlx::query("DELETE FROM dashboard_role_permission WHERE role_id = ?1")
        .bind(role_id)
        .execute(&mut *tx)
        .await?;
    for key in keys {
        sqlx::query(
            "INSERT OR IGNORE INTO dashboard_role_permission (role_id, permission_key) VALUES (?1, ?2)",
        )
        .bind(role_id)
        .bind(key)
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await?;
    Ok(())
}

/// Assigns a role to a user within a guild scope.
pub async fn assign_role(
    pool: &SqlitePool,
    user_id: i64,
    role_id: i64,
    guild_id: i64,
) -> Result<()> {
    sqlx::query(
        "INSERT OR IGNORE INTO dashboard_user_role (user_id, role_id, guild_id) VALUES (?1, ?2, ?3)",
    )
    .bind(user_id)
    .bind(role_id)
    .bind(guild_id)
    .execute(pool)
    .await?;
    Ok(())
}

/// Removes a role assignment.
pub async fn unassign_role(
    pool: &SqlitePool,
    user_id: i64,
    role_id: i64,
    guild_id: i64,
) -> Result<()> {
    sqlx::query(
        "DELETE FROM dashboard_user_role WHERE user_id = ?1 AND role_id = ?2 AND guild_id = ?3",
    )
    .bind(user_id)
    .bind(role_id)
    .bind(guild_id)
    .execute(pool)
    .await?;
    Ok(())
}

/// Returns all effective permission keys for a user in a guild.
///
/// Global roles always apply; per-guild roles apply for `guild_id`.
pub async fn permissions_for(
    pool: &SqlitePool,
    user_id: i64,
    guild_id: i64,
) -> Result<Vec<String>> {
    let rows: Vec<(String,)> = sqlx::query_as(
        "SELECT DISTINCT rp.permission_key
           FROM dashboard_role_permission rp
           JOIN dashboard_user_role ur ON ur.role_id = rp.role_id
           JOIN dashboard_role r ON r.id = ur.role_id
          WHERE ur.user_id = ?1
            AND (r.guild_id IS NULL OR r.guild_id = ?2)",
    )
    .bind(user_id)
    .bind(guild_id)
    .fetch_all(pool)
    .await?;
    let mut keys: Vec<String> = rows.into_iter().map(|(k,)| k).collect();
    keys.sort();
    keys.dedup();
    Ok(keys)
}

/// Lists roles visible for a guild (global + that guild's).
pub async fn list_roles(pool: &SqlitePool, guild_id: Option<i64>) -> Result<Vec<Role>> {
    let rows: Vec<(i64, Option<i64>, String)> = sqlx::query_as(
        "SELECT id, guild_id, name FROM dashboard_role
          WHERE guild_id IS NULL OR guild_id = ?1
          ORDER BY guild_id IS NOT NULL, name",
    )
    .bind(guild_id)
    .fetch_all(pool)
    .await?;
    let mut roles = Vec::with_capacity(rows.len());
    for (id, gid, name) in rows {
        let perms: Vec<(String,)> = sqlx::query_as(
            "SELECT permission_key FROM dashboard_role_permission WHERE role_id = ?1 ORDER BY permission_key",
        )
        .bind(id)
        .fetch_all(pool)
        .await?;
        roles.push(Role {
            id,
            guild_id: gid,
            name,
            permissions: perms.into_iter().map(|(k,)| k).collect(),
        });
    }
    Ok(roles)
}

/// Lists users with their roles for a guild (dashboard user management).
pub async fn list_user_roles(
    pool: &SqlitePool,
    guild_id: i64,
) -> Result<Vec<(i64, i64, String, String)>> {
    let rows: Vec<(i64, i64, String, String)> = sqlx::query_as(
        "SELECT ur.user_id, ur.role_id, u.username, r.name
           FROM dashboard_user_role ur
           JOIN dashboard_user u ON u.id = ur.user_id
           JOIN dashboard_role r ON r.id = ur.role_id
          WHERE ur.guild_id = ?1
          ORDER BY u.username",
    )
    .bind(guild_id)
    .fetch_all(pool)
    .await?;
    Ok(rows)
}
