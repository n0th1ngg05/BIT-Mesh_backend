"""Client for the central server's read and admin API (master 11.6), used by the dashboard service (plan task 3).

Every call has a 2 s timeout. `CentralUnavailable` means no answer; `CentralError` carries central's own status and reason.
The client remembers the time of the last successful call and whether the last call worked, so the dashboard can show
"central unreachable, last seen ..." instead of failing.
"""
from __future__ import annotations

import threading
import time

import httpx

TIMEOUT_S = 2.0  # plan task 3


def now_ms() -> int:
    return int(time.time() * 1000)


class CentralUnavailable(Exception):
    pass


class CentralError(Exception):
    def __init__(self, status: int, detail: str):
        super().__init__(f"central answered {status}: {detail}")
        self.status, self.detail = status, detail


class CentralClient:
    def __init__(self, base_url: str, admin_token: str, clock=now_ms, timeout_s: float = TIMEOUT_S, transport: httpx.BaseTransport | None = None):
        self.timeout_s, self._clock = timeout_s, clock
        self._http = httpx.Client(base_url=base_url, timeout=timeout_s, transport=transport, headers={"Authorization": f"Bearer {admin_token}"})
        self._lock = threading.Lock()
        self._reachable: bool | None = None
        self._last_success_ms: int | None = None
        self._last_error: str | None = None

    # ---- bookkeeping ----
    def reachable(self) -> bool | None:
        """`None` until the first call; then whether the last call got an answer."""
        return self._reachable

    def _ok(self) -> None:
        with self._lock:
            self._reachable, self._last_success_ms, self._last_error = True, self._clock(), None

    def _failed(self, why: str) -> None:
        with self._lock:
            self._reachable, self._last_error = False, why

    def _request(self, method: str, path: str, **kwargs):
        try:
            response = self._http.request(method, path, **kwargs)
        except httpx.HTTPError as exc:
            self._failed(str(exc) or type(exc).__name__)
            raise CentralUnavailable(str(exc)) from exc
        self._ok()  # an HTTP error status is still an answer
        if response.status_code >= 400:
            try:
                detail = response.json().get("detail", response.text)
            except ValueError:
                detail = response.text
            raise CentralError(response.status_code, detail if isinstance(detail, str) else str(detail))
        return response.json()

    # ---- calls ----
    def status(self) -> dict:
        """Asks `/health`; never raises. `last_success_ms` is the time of the last answer from central."""
        checked = self._clock()
        try:
            body = self._request("GET", "/health")
            error, central_time, attestation = None, body.get("time_ms"), body.get("attestation")
        except (CentralUnavailable, CentralError) as exc:
            error, central_time, attestation = str(exc), None, None
        return {"reachable": self._reachable, "last_success_ms": self._last_success_ms, "checked_ms": checked, "central_time_ms": central_time, "error": error,
                "attestation": attestation}

    def audit(self, limit: int | None = None, before: int | None = None) -> list[dict]:
        return self._request("GET", "/api/audit", params=_page(limit, before))

    def reviews(self, limit: int | None = None, before: int | None = None) -> list[dict]:
        return self._request("GET", "/api/reviews", params=_page(limit, before))

    def decide_review(self, review_id: int, action: str, notes: str, operator: str) -> dict:
        return self._request("POST", f"/api/reviews/{int(review_id)}/decision", json={"action": action, "notes": notes, "operator": operator})

    def credit(self, address: str, amount: int) -> dict:
        return self._request("POST", "/admin/credit", json={"address": address, "amount": amount})


def _page(limit: int | None, before: int | None) -> dict:
    return {k: v for k, v in (("limit", limit), ("before", before)) if v is not None}
