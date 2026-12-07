"""Bearer tokens and roles of the dashboard service (master 9.3, 11.3, 11.4).

Three tokens: `viewer` (read), `operator` (actions; may also read) and `node` (telemetry only). `require(role)` is the FastAPI dependency.
Errors have the same body as the central server's: `{"code": <ErrorCode>, "detail": "..."}`.
"""
from __future__ import annotations

import hmac
from dataclasses import dataclass
from typing import Literal

from fastapi import Request

from bitmesh_contracts.codes import ErrorCode

Role = Literal["viewer", "operator", "node"]


class ApiError(Exception):
    def __init__(self, status: int, code: ErrorCode, detail: str, headers: dict[str, str] | None = None):
        super().__init__(detail)
        self.status, self.code, self.detail, self.headers = status, code, detail, headers or {}


@dataclass(frozen=True)
class Tokens:
    viewer: str
    operator: str
    node: str

    def __post_init__(self) -> None:
        values = (self.viewer, self.operator, self.node)
        if not all(values):
            raise ValueError("the viewer, operator and node tokens must all be set")
        if len(set(values)) != 3:
            raise ValueError("the viewer, operator and node tokens must all be different")

    def role_of(self, presented: str) -> set[str]:
        """The roles a token grants; empty when it matches none."""
        roles: set[str] = set()
        for role, token in (("viewer", self.viewer), ("operator", self.operator), ("node", self.node)):
            if hmac.compare_digest(presented.encode(), token.encode()):
                roles.add(role)
        if "operator" in roles:
            roles.add("viewer")  # an operator may read what a viewer reads [OPEN-072]
        return roles


def bearer(request: Request) -> str:
    scheme, _, token = request.headers.get("authorization", "").partition(" ")
    return token if scheme.lower() == "bearer" else ""


def require(role: Role):
    """Dependency: 401 unless the request's bearer token grants `role`."""

    def check(request: Request) -> None:
        tokens: Tokens = request.app.state.tokens
        if role not in tokens.role_of(bearer(request)):
            raise ApiError(401, ErrorCode.UNAUTHORISED, "missing or wrong bearer token", {"WWW-Authenticate": "Bearer"})

    return check
