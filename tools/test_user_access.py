#!/usr/bin/env python3
"""Acceptance checks for Admin/Operator/Viewer authorization.

Pass an admin bearer token explicitly; the script never guesses or prints passwords.
Test accounts are deactivated during cleanup because normal account removal is
intentionally not exposed as an API operation.
"""

from __future__ import annotations

import argparse
import json
import os
import sys
import urllib.error
import urllib.request
import uuid
from dataclasses import dataclass
from typing import Any


@dataclass
class ApiResult:
    status: int
    body: Any


class Api:
    def __init__(self, base_url: str):
        self.base_url = base_url.rstrip("/")

    def request(
        self,
        method: str,
        path: str,
        *,
        token: str | None = None,
        display_key: str | None = None,
        body: Any | None = None,
    ) -> ApiResult:
        headers = {"Accept": "application/json"}
        if token:
            headers["Authorization"] = f"Bearer {token}"
        if display_key:
            headers["x-display-key"] = display_key
        payload = None
        if body is not None:
            headers["Content-Type"] = "application/json"
            payload = json.dumps(body).encode("utf-8")
        request = urllib.request.Request(
            f"{self.base_url}{path}",
            data=payload,
            headers=headers,
            method=method,
        )
        try:
            with urllib.request.urlopen(request, timeout=20) as response:
                raw = response.read()
                return ApiResult(response.status, self._decode(raw))
        except urllib.error.HTTPError as error:
            return ApiResult(error.code, self._decode(error.read()))

    @staticmethod
    def _decode(raw: bytes) -> Any:
        if not raw:
            return None
        try:
            return json.loads(raw.decode("utf-8"))
        except (UnicodeDecodeError, json.JSONDecodeError):
            return raw


def expect(result: ApiResult, status: int, label: str) -> Any:
    if result.status != status:
        raise AssertionError(f"{label}: expected {status}, got {result.status}")
    return result.body


def login(api: Api, username: str, password: str) -> str:
    body = expect(
        api.request(
            "POST",
            "/api/auth/login",
            body={"username": username, "password": password},
        ),
        200,
        f"login {username}",
    )
    token = body.get("token") if isinstance(body, dict) else None
    if not isinstance(token, str) or not token:
        raise AssertionError(f"login {username}: response did not contain a token")
    return token


def create_user(api: Api, admin_token: str, username: str, password: str, role: str) -> dict[str, Any]:
    body = expect(
        api.request(
            "POST",
            "/api/users",
            token=admin_token,
            body={"username": username, "password": password, "role": role},
        ),
        200,
        f"create {role}",
    )
    if not isinstance(body, dict):
        raise AssertionError("create user: invalid response")
    return body


def set_password(api: Api, admin_token: str, user_id: int, password: str, force_change: bool = False) -> None:
    expect(
        api.request(
            "PUT",
            f"/api/users/{user_id}/password",
            token=admin_token,
            body={"new_password": password, "force_change": force_change},
        ),
        200,
        "set test password",
    )


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--base-url", default=os.getenv("VISTA_BASE_URL", "http://localhost:8888"))
    parser.add_argument("--admin-token", default=os.getenv("VISTA_ADMIN_TOKEN"))
    args = parser.parse_args()
    if not args.admin_token:
        parser.error("provide --admin-token or VISTA_ADMIN_TOKEN; no admin password is guessed")

    api = Api(args.base_url)
    suffix = uuid.uuid4().hex[:10]
    viewer_name = f"access_test_viewer_{suffix}"
    operator_name = f"access_test_operator_{suffix}"
    viewer_password = f"Viewer-{uuid.uuid4().hex[:16]}"
    operator_password = f"Operator-{uuid.uuid4().hex[:16]}"
    changed_password = f"Changed-{uuid.uuid4().hex[:16]}"
    ids: list[int] = []

    try:
        admin_users = expect(api.request("GET", "/api/users", token=args.admin_token), 200, "admin user list")
        if not isinstance(admin_users, list):
            raise AssertionError("admin user list: invalid response")

        viewer = create_user(api, args.admin_token, viewer_name, viewer_password, "viewer")
        operator = create_user(api, args.admin_token, operator_name, operator_password, "operator")
        viewer_id = int(viewer["id"])
        operator_id = int(operator["id"])
        ids.extend((viewer_id, operator_id))
        assert viewer["role"] == "viewer" and viewer["active"] and viewer["must_change_password"]
        assert operator["role"] == "operator" and operator["active"] and operator["must_change_password"]

        # Clear the forced first-login state only for this acceptance run.
        set_password(api, args.admin_token, viewer_id, viewer_password)
        set_password(api, args.admin_token, operator_id, operator_password)
        viewer_token = login(api, viewer_name, viewer_password)
        operator_token = login(api, operator_name, operator_password)

        expect(api.request("GET", "/api/history?per_page=1", token=viewer_token), 200, "viewer history")
        expect(api.request("GET", "/api/allow-list", token=viewer_token), 200, "viewer allow-list")
        expect(api.request("GET", "/api/cameras", token=viewer_token), 200, "viewer cameras")
        expect(api.request("GET", "/api/character-annotations/queue", token=viewer_token), 403, "viewer annotation access")
        expect(api.request("GET", "/api/users", token=viewer_token), 403, "viewer user management")
        expect(
            api.request("POST", "/api/allow-list", token=viewer_token, body={"plate": f"ZZ{suffix[:4]}"}),
            403,
            "viewer allow-list mutation",
        )

        expect(api.request("GET", "/api/history?per_page=1", token=operator_token), 200, "operator history")
        expect(api.request("GET", "/api/character-annotations/queue", token=operator_token), 200, "operator annotations")
        expect(api.request("GET", "/api/users", token=operator_token), 403, "operator user management")
        expect(api.request("GET", "/api/diagnostics", token=operator_token), 403, "operator diagnostics")

        # Role changes invalidate the old token before the new role is usable.
        expect(
            api.request("PATCH", f"/api/users/{viewer_id}/role", token=args.admin_token, body={"role": "operator"}),
            200,
            "promote viewer",
        )
        expect(api.request("GET", "/api/history?per_page=1", token=viewer_token), 401, "stale role session")
        promoted_token = login(api, viewer_name, viewer_password)
        expect(api.request("GET", "/api/character-annotations/queue", token=promoted_token), 200, "promoted operator")

        # Disabling an account invalidates every existing session.
        expect(
            api.request("PATCH", f"/api/users/{operator_id}/status", token=args.admin_token, body={"active": False}),
            200,
            "disable operator",
        )
        expect(api.request("GET", "/api/history?per_page=1", token=operator_token), 401, "disabled operator session")
        expect(
            api.request("PATCH", f"/api/users/{operator_id}/status", token=args.admin_token, body={"active": True}),
            200,
            "re-enable operator",
        )

        # Forced password changes allow reads, reject writes, and revoke the old token.
        expect(
            api.request(
                "PUT",
                f"/api/users/{viewer_id}/password",
                token=args.admin_token,
                body={"new_password": changed_password, "force_change": True},
            ),
            200,
            "force password reset",
        )
        forced_token = login(api, viewer_name, changed_password)
        expect(api.request("GET", "/api/history?per_page=1", token=forced_token), 200, "forced user read")
        expect(
            api.request("POST", f"/api/character-annotations/{viewer_id}/reopen", token=forced_token),
            403,
            "forced user write",
        )
        expect(
            api.request(
                "PUT",
                f"/api/users/{viewer_id}/password",
                token=forced_token,
                body={"new_password": viewer_password},
            ),
            200,
            "self-service password change",
        )
        expect(api.request("GET", "/api/history?per_page=1", token=forced_token), 401, "stale password session")
        refreshed_token = login(api, viewer_name, viewer_password)
        expect(api.request("GET", "/api/character-annotations/queue", token=refreshed_token), 200, "refreshed user")

        # Display keys are read-only and never gain access to user/admin routes.
        display = expect(api.request("GET", "/api/settings/display-key", token=args.admin_token), 200, "display key read")
        display_key = display.get("display_key") if isinstance(display, dict) else None
        if display_key:
            expect(
                api.request("GET", "/api/history?per_page=1", display_key=display_key),
                200,
                "display-key history",
            )
            expect(
                api.request("GET", "/api/users", display_key=display_key),
                401,
                "display-key user management",
            )
            expect(
                api.request("POST", "/api/allow-list", display_key=display_key, body={"plate": f"ZZ{suffix[:4]}"}),
                401,
                "display-key mutation",
            )

        print("user-access acceptance: PASS")
        print("checked Admin, Operator, Viewer, stale sessions, forced passwords, and display-key isolation")
        return 0
    except (AssertionError, KeyError, TypeError, ValueError) as error:
        print(f"user-access acceptance: FAIL: {error}", file=sys.stderr)
        return 1
    finally:
        for user_id in ids:
            try:
                api.request(
                    "PATCH",
                    f"/api/users/{user_id}/status",
                    token=args.admin_token,
                    body={"active": False},
                )
            except Exception:
                pass


if __name__ == "__main__":
    raise SystemExit(main())
