#!/usr/bin/env python3
"""Acceptance checks for traffic reads and Admin-only balance writes.

The script never guesses an admin password. Pass an existing Admin bearer token.
The optional mutation check writes a zero-value correction and should only be used
against a disposable database because traffic adjustments are intentionally append-only.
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

    def request(self, method: str, path: str, *, token: str | None = None, body: Any | None = None) -> ApiResult:
        headers = {"Accept": "application/json"}
        if token:
            headers["Authorization"] = f"Bearer {token}"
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
                return ApiResult(response.status, self._decode(response.read()))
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
        api.request("POST", "/api/auth/login", body={"username": username, "password": password}),
        200,
        f"login {username}",
    )
    token = body.get("token") if isinstance(body, dict) else None
    if not isinstance(token, str) or not token:
        raise AssertionError("login response did not contain a token")
    return token


def create_user(api: Api, admin_token: str, username: str, password: str, role: str) -> int:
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
    return int(body["id"])


def set_password(api: Api, admin_token: str, user_id: int, password: str) -> None:
    expect(
        api.request(
            "PUT",
            f"/api/users/{user_id}/password",
            token=admin_token,
            body={"new_password": password, "force_change": False},
        ),
        200,
        "set test password",
    )


def assert_no_secret_keys(value: Any) -> None:
    forbidden = {"password", "password_hash", "rtsp_url", "rtsp_auth_enc"}
    if isinstance(value, dict):
        for key, child in value.items():
            if key.lower() in forbidden:
                raise AssertionError(f"traffic response exposed forbidden field: {key}")
            assert_no_secret_keys(child)
    elif isinstance(value, list):
        for child in value:
            assert_no_secret_keys(child)


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--base-url", default=os.getenv("VISTA_BASE_URL", "http://localhost:8888"))
    parser.add_argument("--admin-token", default=os.getenv("VISTA_ADMIN_TOKEN"))
    parser.add_argument(
        "--allow-mutation",
        action="store_true",
        help="write a zero-value correction; use only with a disposable database",
    )
    args = parser.parse_args()
    if not args.admin_token:
        parser.error("provide --admin-token or VISTA_ADMIN_TOKEN; no admin password is guessed")

    api = Api(args.base_url)
    suffix = uuid.uuid4().hex[:10]
    viewer_name = f"traffic_test_viewer_{suffix}"
    operator_name = f"traffic_test_operator_{suffix}"
    viewer_password = f"Viewer-{uuid.uuid4().hex[:16]}"
    operator_password = f"Operator-{uuid.uuid4().hex[:16]}"
    user_ids: list[int] = []

    try:
        viewer_id = create_user(api, args.admin_token, viewer_name, viewer_password, "viewer")
        user_ids.append(viewer_id)
        operator_id = create_user(api, args.admin_token, operator_name, operator_password, "operator")
        user_ids.append(operator_id)
        set_password(api, args.admin_token, viewer_id, viewer_password)
        set_password(api, args.admin_token, operator_id, operator_password)
        viewer_token = login(api, viewer_name, viewer_password)
        operator_token = login(api, operator_name, operator_password)

        for label, token in (("viewer", viewer_token), ("operator", operator_token), ("admin", args.admin_token)):
            summary = expect(api.request("GET", "/api/traffic/summary", token=token), 200, f"{label} traffic summary")
            crossings = expect(api.request("GET", "/api/traffic/crossings?limit=1", token=token), 200, f"{label} traffic crossings")
            assert_no_secret_keys(summary)
            assert_no_secret_keys(crossings)

        expect(
            api.request("GET", "/api/traffic/summary?from=2026-12-31&to=2026-12-30", token=viewer_token),
            400,
            "invalid traffic date range",
        )
        expect(
            api.request(
                "POST",
                "/api/traffic/adjustments",
                token=viewer_token,
                body={"amount": 0, "kind": "correction", "reason": "test", "effective_at": "2026-12-30"},
            ),
            403,
            "viewer traffic adjustment",
        )
        expect(
            api.request(
                "POST",
                "/api/traffic/adjustments",
                token=operator_token,
                body={"amount": 0, "kind": "correction", "reason": "test", "effective_at": "2026-12-30"},
            ),
            403,
            "operator traffic adjustment",
        )
        expect(
            api.request(
                "POST",
                "/api/cameras",
                token=viewer_token,
                body={"name": "traffic-test", "rtsp_url": "rtsp://invalid", "traffic_mode": "count"},
            ),
            403,
            "viewer traffic camera mutation",
        )
        expect(
            api.request(
                "POST",
                "/api/cameras",
                token=operator_token,
                body={"name": "traffic-test", "rtsp_url": "rtsp://invalid", "traffic_mode": "count"},
            ),
            403,
            "operator traffic camera mutation",
        )

        if args.allow_mutation:
            created = expect(
                api.request(
                    "POST",
                    "/api/traffic/adjustments",
                    token=args.admin_token,
                    body={
                        "amount": 0,
                        "kind": "correction",
                        "reason": f"traffic acceptance {suffix}",
                        "effective_at": "2026-12-30",
                    },
                ),
                201,
                "admin traffic adjustment",
            )
            assert created.get("kind") == "correction"
            assert created.get("actor_user_id") is not None
            assert_no_secret_keys(created)

        print("traffic-counting acceptance: PASS")
        print("checked Viewer/Operator/Admin reads, invalid filters, and Admin-only mutations")
        return 0
    except (AssertionError, KeyError, TypeError, ValueError) as error:
        print(f"traffic-counting acceptance: FAIL: {error}", file=sys.stderr)
        return 1
    finally:
        for user_id in user_ids:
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
