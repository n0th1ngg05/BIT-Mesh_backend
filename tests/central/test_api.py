"""Phase 3, task 6: central read and admin API (master 11.6)."""
from pathlib import Path

from starlette.testclient import TestClient

from bitmesh_contracts.config import Mode, load_config
from central.app import create_app
from central.records import schema
from central.records.keys import KeyManager
from central.records.repo import Account, Records

CONFIG_DIR = Path(__file__).resolve().parents[2] / "config"
NOW = 1_800_000_000_000
TOKEN = "secret-token"
AUTH = {"Authorization": f"Bearer {TOKEN}"}
ADDR = b"\x11" * 20
OTHER = b"\x22" * 20


def make(tmp_path, db, mode=Mode.TESTBENCH):
    config = load_config(CONFIG_DIR, mode, None)
    if mode is Mode.PRODUCTION:
        from cryptography.hazmat.primitives import serialization
        from cryptography.hazmat.primitives.asymmetric import ec
        (tmp_path / "keys").mkdir(parents=True, exist_ok=True)
        (tmp_path / "keys" / "root.pem").write_bytes(ec.generate_private_key(ec.SECP256R1()).private_bytes(
            serialization.Encoding.PEM, serialization.PrivateFormat.PKCS8, serialization.NoEncryption()))
    rec = Records()
    keys = KeyManager(tmp_path, rec, mode, config, db)
    with db.begin() as conn:
        rec.upsert_account(conn, Account(ADDR, 50, 3, None))
    return TestClient(create_app(config, mode, rec, keys, db, admin_token=TOKEN, clock=lambda: NOW)), rec


READ_ROUTES = ["/api/accounts/0x" + ADDR.hex(), "/api/transactions", "/api/pools", "/api/reviews", "/api/audit"]


def test_every_api_route_requires_the_bearer_token(tmp_path, db):
    client, _ = make(tmp_path, db)
    for path in READ_ROUTES:
        assert client.get(path).status_code == 401
        assert client.get(path, headers={"Authorization": "Bearer wrong"}).status_code == 401
        assert client.get(path, headers={"Authorization": TOKEN}).status_code == 401
    assert client.post("/api/reviews/1/decision", json={"action": "approved", "notes": "", "operator": "o"}).status_code == 401
    assert client.post("/admin/credit", json={"address": "0x" + ADDR.hex(), "amount": 1}).status_code == 401


def test_account_read(tmp_path, db):
    client, _ = make(tmp_path, db)
    body = client.get("/api/accounts/0x" + ADDR.hex(), headers=AUTH).json()
    assert body == {"address": "0x" + ADDR.hex(), "balance": 50, "last_nonce": 3, "pool_locked_pool_id": None}
    assert client.get("/api/accounts/0x" + OTHER.hex(), headers=AUTH).status_code == 404
    assert client.get("/api/accounts/not-hex", headers=AUTH).status_code == 422


def test_lists_are_empty_then_page_newest_first(tmp_path, db):
    client, rec = make(tmp_path, db)
    for path in ("/api/transactions", "/api/pools", "/api/reviews", "/api/audit"):
        assert client.get(path, headers=AUTH).json() == []
    with db.begin() as conn:
        for i in range(3):
            rec.insert_transaction(conn, bytes([i]) * 32, "central", None, None, None, "settled", b"\x01", 1000 + i)
            rec.insert_audit(conn, None, "k", 2000 + i, ADDR, {"n": i})
    txs = client.get("/api/transactions?limit=2", headers=AUTH).json()
    assert [t["created_ms"] for t in txs] == [1002, 1001]
    assert txs[0]["tx_id"] == "0x" + (bytes([2]) * 32).hex() and txs[0]["status"] == "settled" and txs[0]["source"] == "central"
    older = client.get("/api/transactions?limit=2&before=1001", headers=AUTH).json()
    assert [t["created_ms"] for t in older] == [1000]
    audit = client.get("/api/audit", headers=AUTH).json()
    assert [a["detail"] for a in audit] == [{"n": 2}, {"n": 1}, {"n": 0}] and audit[0]["subject"] == "0x" + ADDR.hex()
    assert client.get("/api/audit?limit=0", headers=AUTH).status_code == 422


def test_pools_and_reviews_listing_and_decision(tmp_path, db):
    client, rec = make(tmp_path, db)
    with db.begin() as conn:
        conn.execute(schema.pools.insert().values(pool_id=b"\x05" * 32, formed_ms=10, members=["0x" + ADDR.hex()], last_height=2))
        conn.execute(schema.reviews.insert().values(tx_id=b"\x06" * 32, reason="over_balance", state="open", notes="", created_ms=20))
    pool = client.get("/api/pools", headers=AUTH).json()[0]
    assert pool["pool_id"] == "0x" + (b"\x05" * 32).hex() and pool["members"] == ["0x" + ADDR.hex()] and pool["last_height"] == 2
    review = client.get("/api/reviews", headers=AUTH).json()[0]
    assert review["state"] == "open" and review["reason"] == "over_balance"
    r = client.post(f"/api/reviews/{review['id']}/decision", headers=AUTH, json={"action": "held", "notes": "check", "operator": "ops"})
    assert r.status_code == 200 and r.json()["state"] == "held" and r.json()["decided_by"] == "ops" and r.json()["decided_ms"] == NOW
    again = client.post(f"/api/reviews/{review['id']}/decision", headers=AUTH, json={"action": "approved", "notes": "", "operator": "ops"})
    assert again.status_code == 409
    assert client.post("/api/reviews/999/decision", headers=AUTH, json={"action": "approved", "notes": "", "operator": "o"}).status_code == 404
    assert client.post(f"/api/reviews/{review['id']}/decision", headers=AUTH, json={"action": "bogus", "notes": "", "operator": "o"}).status_code == 422
    with db.begin() as conn:
        assert any(a.kind == "review_decision" for a in rec.list_audit(conn))


def test_credit_then_read_in_testbench(tmp_path, db):
    client, rec = make(tmp_path, db)
    r = client.post("/admin/credit", headers=AUTH, json={"address": "0x" + ADDR.hex(), "amount": 25})
    assert r.status_code == 200 and r.json()["balance"] == 75
    assert client.get("/api/accounts/0x" + ADDR.hex(), headers=AUTH).json()["balance"] == 75
    with db.begin() as conn:
        assert any(a.kind == "credit" for a in rec.list_audit(conn))
    assert client.post("/admin/credit", headers=AUTH, json={"address": "0x" + OTHER.hex(), "amount": 5}).status_code == 404
    for bad in (0, -1, 2**64):
        assert client.post("/admin/credit", headers=AUTH, json={"address": "0x" + ADDR.hex(), "amount": bad}).status_code == 422


def test_credit_is_forbidden_in_production(tmp_path, db):
    client, _ = make(tmp_path, db, Mode.PRODUCTION)
    r = client.post("/admin/credit", headers=AUTH, json={"address": "0x" + ADDR.hex(), "amount": 5})
    assert r.status_code == 403 and r.json()["code"] == 5
    assert client.get("/api/accounts/0x" + ADDR.hex(), headers=AUTH).json()["balance"] == 50
    assert client.post("/admin/credit", json={"address": "0x" + ADDR.hex(), "amount": 5}).status_code == 401
