"""Phase 10: the relay firmware and the Android app must name the same Bluetooth LE service and characteristics (OPEN-109)."""
import re
from pathlib import Path

import pytest

ROOT = Path(__file__).resolve().parents[2]
C_FILE = ROOT / "relay/firmware/main/ble_link.c"
KOTLIN = ROOT.parent / "android/bitmesh-node/src/main/java/org/bitmesh/node/RelayBleLogic.kt"


def firmware_uuids() -> dict[str, str]:
    text = C_FILE.read_text()
    found = {}
    for name in ("SVC", "RX", "TX"):
        m = re.search(rf"{name}_UUID = BLE_UUID128_INIT\(([^)]*)\)", text)
        assert m, f"{name}_UUID not found in ble_link.c"
        raw = bytes(int(b, 16) for b in re.findall(r"0x([0-9a-fA-F]{2})", m.group(1)))
        assert len(raw) == 16
        h = raw[::-1].hex()  # NimBLE wants little-endian bytes
        found[name] = f"{h[:8]}-{h[8:12]}-{h[12:16]}-{h[16:20]}-{h[20:]}"
    return found


def test_the_three_uuids_are_distinct_and_valid():
    u = firmware_uuids()
    assert len(set(u.values())) == 3
    assert u["SVC"] == "6f0b0001-b7e5-4c0f-9a3e-2d5c1f7a0001"


@pytest.mark.skipif(not KOTLIN.exists(), reason="the Android library is not next to the backend here")
def test_android_names_the_same_uuids_as_the_firmware():
    u = firmware_uuids()
    text = KOTLIN.read_text()
    for kotlin_name, c_name in (("SERVICE", "SVC"), ("RX", "RX"), ("TX", "TX")):
        m = re.search(rf'const val {kotlin_name} = "([0-9a-f-]+)"', text)
        assert m, kotlin_name
        assert m.group(1) == u[c_name], kotlin_name
