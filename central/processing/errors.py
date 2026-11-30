"""Errors raised by the central handlers. `code` is a master 6.4 error code; HTTP and WebSocket layers map it."""
from __future__ import annotations

from bitmesh_contracts.codes import ErrorCode


class CentralError(Exception):
    def __init__(self, code: ErrorCode, detail: str = ""):
        super().__init__(f"{code.name}: {detail}" if detail else code.name)
        self.code = code
        self.detail = detail


class Malformed(CentralError):
    def __init__(self, detail: str = ""):
        super().__init__(ErrorCode.MALFORMED, detail)


class Unauthorised(CentralError):
    def __init__(self, detail: str = ""):
        super().__init__(ErrorCode.UNAUTHORISED, detail)


class NotBuilt(CentralError):
    """The feature is planned but not implemented yet (for example hardware attestation until phase 9)."""

    def __init__(self, what: str):
        super().__init__(ErrorCode.NOT_BUILT, what)


class NotTestbench(CentralError):
    def __init__(self, detail: str = ""):
        super().__init__(ErrorCode.NOT_TESTBENCH, detail)
