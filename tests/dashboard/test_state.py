"""Phase 6, task 2: LiveState keeps nodes, pools, elections, transactions, sync, interruptions and suspicious events."""
import json
from pathlib import Path

from dashboard.monitoring.state import LiveState

SAMPLES = json.loads((Path(__file__).resolve().parents[2] / "contracts" / "test-vectors" / "telemetry-samples.json").read_text())
POOL = "0x" + "cd" * 32
OTHER_POOL = "0x" + "ef" * 32
TX1 = "0x" + "11" * 32
TX2 = "0x" + "22" * 32


def node(i: int) -> str:
    return "0x" + f"{i:02x}" * 20


def ev(n: int, event: dict, time_ms: int = 1_000, mode="POOLED", roles=("validator",), pool=POOL, **extra) -> dict:
    base = {"node": node(n), "time_ms": time_ms, "mode": mode, "roles": list(roles), "pool_id": pool, "central_reachable": False,
            "peers": 9, "battery_pct": 80, "bytes_sent": 10 * n, "bytes_received": 20 * n, "event": event}
    base.update(extra)
    return base


def hb(n, **kw):
    return ev(n, {"kind": "heartbeat"}, **kw)


def state(now=[5_000], **kw):
    return LiveState(clock=lambda: now[0], **kw), now


def test_a_pool_collects_its_members_and_roles():
    s, _ = state()
    s.apply(hb(1, time_ms=1_000, roles=("primary", "validator")))
    s.apply(hb(2, time_ms=900, roles=("backup", "validator")))
    s.apply(hb(3, time_ms=1_100, roles=("relayer",)))
    s.apply(hb(4, time_ms=1_200, roles=("ordinary",), pool=None, mode="CENTRAL"))
    (pool,) = s.pools()
    assert pool["pool_id"] == POOL
    assert sorted(pool["members"]) == [node(1), node(2), node(3)]
    assert pool["size"] == 3
    assert pool["primary"] == node(1) and pool["backups"] == [node(2)]
    assert sorted(pool["validators"]) == [node(1), node(2)] and pool["relayers"] == [node(3)]
    assert pool["formed_ms"] == 900 and pool["active"] is True
    assert s.counts() == (4, 1)
    assert s.pool(POOL)["pool_id"] == POOL and s.pool("0x" + "00" * 32) is None


def test_a_node_that_leaves_a_pool_is_no_longer_a_member_and_an_empty_pool_is_inactive():
    s, _ = state()
    s.apply(hb(1, roles=("primary",)))
    s.apply(hb(1, time_ms=2_000, pool=None, mode="CENTRAL", roles=("ordinary",)))
    (pool,) = s.pools()
    assert pool["members"] == [] and pool["active"] is False and pool["primary"] is None
    assert s.counts() == (1, 0)


def test_node_view_has_the_latest_report_and_goes_unreachable_after_ten_silent_seconds():
    s, now = state()
    now[0] = 5_000
    s.apply(hb(1, time_ms=4_900, battery_pct=55))
    (n,) = s.nodes()
    assert n["node"] == node(1) and n["battery_pct"] == 55 and n["mode"] == "POOLED" and n["peers"] == 9
    assert n["bytes_sent"] == 10 and n["bytes_received"] == 20 and n["central_reachable"] is False
    assert n["status"] == "online" and n["last_seen_ms"] == 5_000 and n["last_event_ms"] == 4_900
    now[0] = 14_999
    assert s.nodes()[0]["status"] == "online"
    now[0] = 15_000
    assert s.nodes()[0]["status"] == "unreachable"
    s.apply(hb(1, time_ms=15_100))
    assert s.nodes()[0]["status"] == "online"


def test_a_node_that_said_it_left_is_shown_as_left():
    s, _ = state()
    s.apply(ev(1, {"kind": "node_left"}))
    assert s.nodes()[0]["status"] == "left"
    s.apply(ev(1, {"kind": "node_joined"}, time_ms=2_000))
    assert s.nodes()[0]["status"] == "online"


def test_elections_are_listed_once_per_pool_result_with_the_number_of_reporters():
    s, _ = state()
    for n in (1, 2):
        s.apply(ev(n, {"kind": "election_result", "validators": 4, "relayers": 2}, time_ms=2_000 + n))
    s.apply(ev(3, {"kind": "election_result", "validators": 3, "relayers": 1}, time_ms=3_000, pool=OTHER_POOL))
    rows = s.elections()
    assert [(r["pool_id"], r["validators"], r["relayers"], r["reported_by"]) for r in rows] == [(OTHER_POOL, 3, 1, 1), (POOL, 4, 2, 2)]
    assert rows[1]["time_ms"] == 2_001


def test_transactions_collect_votes_and_the_decision_and_are_deduplicated():
    s, _ = state()
    s.apply(ev(1, {"kind": "vote_cast", "tx_id": TX1, "approve": True}, time_ms=1_100))
    s.apply(ev(2, {"kind": "vote_cast", "tx_id": TX1, "approve": False}, time_ms=1_150))
    assert s.transactions()[0]["approved"] is None and s.transactions()[0]["decided_ms"] is None  # votes seen, no decision yet
    decided = {"kind": "tx_decided", "tx_id": TX1, "approved": True, "reason": 0, "latency_ms": 142.5, "yes": 3, "no": 1}
    s.apply(ev(1, decided, time_ms=1_200))
    s.apply(ev(3, decided, time_ms=1_210))  # a second node reports the same decision
    (tx,) = s.transactions()
    assert tx["tx_id"] == TX1 and tx["approved"] is True and tx["reason"] == 0 and tx["latency_ms"] == 142.5
    assert (tx["yes"], tx["no"]) == (3, 1) and tx["decided_ms"] == 1_200 and tx["pool_id"] == POOL
    assert sorted(tx["decided_by"]) == [node(1), node(3)]
    assert [(v["node"], v["approve"]) for v in tx["votes"]] == [(node(1), True), (node(2), False)]


def test_transactions_are_newest_first_limited_and_capped():
    s, _ = state(keep_transactions=3)
    for i in range(5):
        tx = "0x" + f"{i + 1:02x}" * 32
        s.apply(ev(1, {"kind": "tx_decided", "tx_id": tx, "approved": i % 2 == 0, "reason": 0, "latency_ms": 1.0, "yes": 1, "no": 0}, time_ms=1_000 + i))
    ids = [t["tx_id"] for t in s.transactions()]
    assert ids == ["0x" + f"{i:02x}" * 32 for i in (5, 4, 3)]  # the two oldest are gone
    assert [t["tx_id"] for t in s.transactions(limit=2)] == ids[:2]


def test_sync_progress_blocks_and_interruptions():
    s, _ = state()
    s.apply(ev(1, {"kind": "block_created", "height": 3, "decisions": 12}, time_ms=1_000))
    s.apply(ev(1, {"kind": "sync_progress", "acked_height": 1}, time_ms=2_000, mode="REINTEGRATING"))
    s.apply(ev(1, {"kind": "sync_progress", "acked_height": 3}, time_ms=3_000, mode="REINTEGRATING"))
    s.apply(ev(2, {"kind": "network_interruption"}, time_ms=500))
    s.apply(ev(2, {"kind": "network_restored"}, time_ms=2_500))
    sync = s.sync()
    (pool,) = sync["pools"]
    assert pool["pool_id"] == POOL and pool["last_height"] == 3 and pool["acked_height"] == 3
    assert pool["nodes"] == [{"node": node(1), "acked_height": 3, "time_ms": 3_000}]
    assert [(i["node"], i["kind"], i["time_ms"]) for i in sync["interruptions"]] == [(node(2), "network_restored", 2_500), (node(2), "network_interruption", 500)]


def test_suspicious_events_are_kept_newest_first():
    s, _ = state()
    s.apply(ev(1, {"kind": "suspicious", "detail": "vote mismatch"}, time_ms=1_000))
    s.apply(ev(2, {"kind": "suspicious", "detail": "replay"}, time_ms=2_000))
    assert [(x["node"], x["detail"], x["time_ms"]) for x in s.suspicious()] == [(node(2), "replay", 2_000), (node(1), "vote mismatch", 1_000)]


def test_every_sample_event_can_be_applied():
    s, _ = state()
    for sample in SAMPLES["valid"]:
        s.apply(sample["event"])
    assert s.counts() == (1, 1)


def test_listeners_see_each_applied_event():
    s, _ = state()
    seen = []
    s.subscribe(seen.append)
    e = hb(1)
    s.apply(e)
    assert seen == [e]
