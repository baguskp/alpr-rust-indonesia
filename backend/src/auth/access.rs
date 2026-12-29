#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum UserRole {
    Admin,
    Operator,
    Viewer,
}

impl UserRole {
    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "admin" => Some(Self::Admin),
            "operator" => Some(Self::Operator),
            "viewer" => Some(Self::Viewer),
            _ => None,
        }
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Admin => "admin",
            Self::Operator => "operator",
            Self::Viewer => "viewer",
        }
    }

    pub const fn is_admin(self) -> bool {
        matches!(self, Self::Admin)
    }

    pub const fn allows(self, permission: AccessPermission) -> bool {
        match self {
            Self::Admin => true,
            Self::Operator => matches!(
                permission,
                AccessPermission::ViewHistory
                    | AccessPermission::ViewStream
                    | AccessPermission::ViewAllowList
                    | AccessPermission::ViewCameras
                    | AccessPermission::ViewReports
                    | AccessPermission::VerifyHistory
                    | AccessPermission::ManageAllowList
                    | AccessPermission::ManageAnnotations
                    | AccessPermission::ExportOperationalData
            ),
            Self::Viewer => matches!(
                permission,
                AccessPermission::ViewHistory
                    | AccessPermission::ViewStream
                    | AccessPermission::ViewAllowList
                    | AccessPermission::ViewCameras
                    | AccessPermission::ViewReports
            ),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AccessPermission {
    ViewHistory,
    ViewStream,
    ViewAllowList,
    ViewCameras,
    ViewReports,
    VerifyHistory,
    ManageAllowList,
    ManageAnnotations,
    ExportOperationalData,
    ManageUsers,
    ManageCameras,
    ManageSettings,
    ManageModels,
    ManageBackups,
    ManageDisplayKeys,
    ManageActions,
}

#[cfg(test)]
mod tests {
    use super::{AccessPermission, UserRole};
    use crate::models::User;

    #[test]
    fn role_is_authoritative_and_unknown_roles_are_safe() {
        let base = User {
            id: Some(1),
            username: "test".to_string(),
            password_hash: String::new(),
            is_admin: true,
            must_change_password: false,
            role: "viewer".to_string(),
            active: true,
            session_version: 0,
        };
        assert_eq!(base.role_enum(), UserRole::Viewer);
        assert_eq!(
            User {
                role: "future-role".to_string(),
                ..base.clone()
            }
            .role_enum(),
            UserRole::Viewer
        );
        assert_eq!(
            User {
                role: String::new(),
                ..base.clone()
            }
            .role_enum(),
            UserRole::Admin
        );
        assert_eq!(
            User {
                is_admin: false,
                role: String::new(),
                ..base
            }
            .role_enum(),
            UserRole::Operator
        );
    }

    #[test]
    fn parses_only_canonical_roles() {
        assert_eq!(UserRole::parse("admin"), Some(UserRole::Admin));
        assert_eq!(UserRole::parse("Operator"), Some(UserRole::Operator));
        assert_eq!(UserRole::parse("viewer"), Some(UserRole::Viewer));
        assert_eq!(UserRole::parse("user"), None);
    }

    #[test]
    fn operator_can_review_but_not_configure() {
        assert!(UserRole::Operator.allows(AccessPermission::VerifyHistory));
        assert!(UserRole::Operator.allows(AccessPermission::ManageAllowList));
        assert!(!UserRole::Operator.allows(AccessPermission::ManageUsers));
        assert!(!UserRole::Operator.allows(AccessPermission::ManageSettings));
    }

    #[test]
    fn viewer_is_read_only() {
        assert!(UserRole::Viewer.allows(AccessPermission::ViewHistory));
        assert!(UserRole::Viewer.allows(AccessPermission::ViewStream));
        assert!(!UserRole::Viewer.allows(AccessPermission::VerifyHistory));
        assert!(!UserRole::Viewer.allows(AccessPermission::ManageAllowList));
    }

    #[test]
    fn role_matrix_matches_the_spec() {
        for permission in [AccessPermission::ViewHistory, AccessPermission::ViewStream] {
            assert!(UserRole::Viewer.allows(permission));
            assert!(UserRole::Operator.allows(permission));
            assert!(UserRole::Admin.allows(permission));
        }
        for permission in [
            AccessPermission::VerifyHistory,
            AccessPermission::ManageAllowList,
            AccessPermission::ExportOperationalData,
        ] {
            assert!(!UserRole::Viewer.allows(permission));
            assert!(UserRole::Operator.allows(permission));
            assert!(UserRole::Admin.allows(permission));
        }
        for permission in [
            AccessPermission::ManageUsers,
            AccessPermission::ManageCameras,
            AccessPermission::ManageSettings,
            AccessPermission::ManageModels,
            AccessPermission::ManageBackups,
        ] {
            assert!(!UserRole::Viewer.allows(permission));
            assert!(!UserRole::Operator.allows(permission));
            assert!(UserRole::Admin.allows(permission));
        }
    }
}
