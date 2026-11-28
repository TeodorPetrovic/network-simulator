//! Delegated administrators may not hand themselves, or take over, access that
//! they do not hold. Super administrators are unrestricted.

use super::*;

/// Privileges that let their holder change who may do what.
const MANAGEMENT: [&str; 4] = ["User.", "Group.", "Role.", "ACE."];

/// An access control path and a privilege granted or denied on it.
type Grant = (String, String);

async fn require_all(
    pool: &SqlitePool,
    principal: &Principal,
    grants: Vec<Grant>,
) -> Result<(), AuthError> {
    for (path, privilege) in grants {
        if !has_privilege(pool, principal, &path, &privilege).await {
            return Err(AuthError::forbidden(
                "You can only change access made of privileges you hold yourself.",
            ));
        }
    }
    Ok(())
}

/// Access that someone else may only be handed (or lose) by a caller who holds
/// all of it. Ordinary access, without any management privilege, is what user and
/// group managers are there to hand out. A grant set with a management privilege
/// is protected as a whole, so that a second account cannot be used to gain it.
fn protected(grants: Vec<Grant>) -> Vec<Grant> {
    let administrative = grants
        .iter()
        .any(|(_, privilege)| MANAGEMENT.iter().any(|prefix| privilege.starts_with(prefix)));
    if administrative { grants } else { Vec::new() }
}

async fn group_grants(pool: &SqlitePool, group_id: &str) -> Result<Vec<Grant>, AuthError> {
    sqlx::query_as::<_, Grant>("SELECT a.path, p.name FROM auth_acl a JOIN auth_role_privileges rp ON rp.role_id = a.role_id JOIN auth_privileges p ON p.privilege_id = rp.privilege_id WHERE a.group_id = ?")
        .bind(group_id)
        .fetch_all(pool)
        .await
        .map_err(db_error)
}

/// Changing another account's password or removing it takes over its
/// administrative rights, so the caller must already hold them.
pub(super) async fn ensure_may_manage_user(
    pool: &SqlitePool,
    principal: &Principal,
    user_id: &str,
) -> Result<(), AuthError> {
    if principal.is_superadmin || principal.user_id == user_id {
        return Ok(());
    }
    let grants = sqlx::query_as::<_, Grant>("SELECT a.path, p.name FROM auth_acl a JOIN auth_role_privileges rp ON rp.role_id = a.role_id JOIN auth_privileges p ON p.privilege_id = rp.privilege_id WHERE a.user_id = ? OR a.group_id IN (SELECT user_group_id FROM auth_user_groups WHERE user_id = ?)")
        .bind(user_id)
        .bind(user_id)
        .fetch_all(pool)
        .await
        .map_err(db_error)?;
    require_all(pool, principal, protected(grants)).await
}

/// Joining or leaving a group changes the member's access: any change to the
/// caller's own, and administrative rights for anyone else.
pub(super) async fn ensure_may_change_membership(
    pool: &SqlitePool,
    principal: &Principal,
    group_id: &str,
    member_id: &str,
) -> Result<(), AuthError> {
    if principal.is_superadmin {
        return Ok(());
    }
    let mut grants = group_grants(pool, group_id).await?;
    if principal.user_id != member_id {
        grants = protected(grants);
    }
    require_all(pool, principal, grants).await
}

pub(super) async fn ensure_may_delete_group(
    pool: &SqlitePool,
    principal: &Principal,
    group_id: &str,
) -> Result<(), AuthError> {
    if principal.is_superadmin {
        return Ok(());
    }
    let is_member: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM auth_user_groups WHERE user_id = ? AND user_group_id = ?)",
    )
    .bind(&principal.user_id)
    .bind(group_id)
    .fetch_one(pool)
    .await
    .map_err(db_error)?;
    let mut grants = group_grants(pool, group_id).await?;
    if !is_member {
        grants = protected(grants);
    }
    require_all(pool, principal, grants).await
}

/// Creating, changing or deleting an entry needs every privilege of its role on
/// its path. This covers deny entries too: removing one grants access.
pub(super) async fn ensure_grantable_role(
    pool: &SqlitePool,
    principal: &Principal,
    role_id: &str,
    path: &str,
) -> Result<(), AuthError> {
    if principal.is_superadmin {
        return Ok(());
    }
    let privileges = sqlx::query_scalar::<_, String>("SELECT p.name FROM auth_privileges p JOIN auth_role_privileges rp ON rp.privilege_id = p.privilege_id WHERE rp.role_id = ?")
        .bind(role_id)
        .fetch_all(pool)
        .await
        .map_err(db_error)?;
    let grants = privileges
        .into_iter()
        .map(|privilege| (path.to_owned(), privilege))
        .collect();
    require_all(pool, principal, grants).await
}

/// A role can be assigned on any path, so changing one of its privileges needs
/// that privilege at the root.
pub(super) async fn ensure_holds_privilege(
    pool: &SqlitePool,
    principal: &Principal,
    privilege_id: &str,
) -> Result<(), AuthError> {
    if principal.is_superadmin {
        return Ok(());
    }
    let name = sqlx::query_scalar::<_, String>(
        "SELECT name FROM auth_privileges WHERE privilege_id = ?",
    )
    .bind(privilege_id)
    .fetch_optional(pool)
    .await
    .map_err(db_error)?
    .ok_or_else(|| AuthError::not_found("Privilege not found"))?;
    require_all(pool, principal, vec![("/".to_owned(), name)]).await
}
