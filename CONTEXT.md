# VISTA ALPR Domain Context

## Identity and access

- **User** is a human login account with a username, password, role, active state, and password-change state.
- **Role** is a fixed bundle of permissions. The initial roles are `admin`, `operator`, and `viewer`.
- **Permission** is an allowed operation enforced by the backend; hiding a frontend menu is not authorization.
- **Admin** manages system configuration, users, security credentials, and all operational data.
- **Operator** performs day-to-day ALPR work such as monitoring, History review, verification, anomaly labeling, and allowlist maintenance.
- **Viewer** can observe Live View and History without changing system or operational data.
- **Display Key** is a separate, scoped read-only credential for kiosk/display pages. It is not a User and does not grant dashboard access.

## Account lifecycle

- A newly created User may be required to change a temporary password before normal write access.
- An inactive User cannot authenticate or use an existing token.
- Disabling an account is preferred over deleting it so the account can remain identifiable in audit records.

## Traffic counting

- **Camera function** determines whether a camera records plate reads, counts vehicle crossings, or does both: `plate`, `count`, or `both`.
- **Traffic direction** is the fixed meaning of a counting camera: `entry` adds to vehicles entering the area and `exit` adds to vehicles leaving it.
- **Count line** is one configured line in a camera view. A **vehicle crossing** occurs when a tracked vehicle moves across that line; it is counted even when no plate is readable.
- **Traffic crossing** is the operational event created by one vehicle crossing. It is separate from a `PlateRead`; a crossing may optionally reference a plate read.
- **Traffic balance** is the estimated number of vehicles in the area: opening balance plus entries minus exits plus explicit corrections.
- **Opening balance** is the known vehicle count at the moment counting begins. A **balance correction** is an auditable manual adjustment made when the observed balance needs reconciliation.
