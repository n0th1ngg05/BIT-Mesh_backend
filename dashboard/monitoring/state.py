"""Live view of the system, built from node telemetry (master 11.3, plan task 2).

`LiveState.apply(event)` takes one telemetry event that already passed the JSON schema and updates: nodes (latest report), pools (members and
roles taken from the nodes' latest reports), elections, transactions (the last `keep_transactions`), sync progress, interruptions and
suspicious events. A node silent for `stale_after_ms` is shown "unreachable". The two numbers are the plan's values, kept as constructor
arguments until they become configuration keys [OPEN-073]. Nothing here writes to any other system.
"""
from __future__ import annotations

import threading
import time
from collections import OrderedDict
from typing import Callable

KEEP_TRANSACTIONS = 5_000  # plan task 2 [OPEN-073]
STALE_AFTER_MS = 10_000  # plan task 2 [OPEN-073]
KEEP_NOTES = 1_000  # interruptions and suspicious events kept [OPEN-073]


def now_ms() -> int:
    return int(time.time() * 1000)


class LiveState:
    def __init__(self, clock: Callable[[], int] = now_ms, stale_after_ms: int = STALE_AFTER_MS, keep_transactions: int = KEEP_TRANSACTIONS):
        self._clock, self._stale, self._keep = clock, stale_after_ms, keep_transactions
        self._lock = threading.RLock()
        self._nodes: dict[str, dict] = {}
        self._pools: dict[str, dict] = {}
        self._elections: dict[tuple, dict] = {}
        self._txs: "OrderedDict[str, dict]" = OrderedDict()
        self._interruptions: list[dict] = []
        self._suspicious: list[dict] = []
        self._listeners: list[Callable[[dict], None]] = []
        self.version = 0  # grows with every applied event; the live push compares it

    # ---- input ----
    def subscribe(self, listener: Callable[[dict], None]) -> None:
        """`listener(event)` runs after each applied event (run recording, live push)."""
        self._listeners.append(listener)

    def apply(self, event: dict) -> None:
        with self._lock:
            self._apply(event)
            self.version += 1
        for listener in list(self._listeners):
            listener(event)

    def _apply(self, e: dict) -> None:
        body, node, t = e["event"], e["node"], e["time_ms"]
        kind = body["kind"]
        self._nodes[node] = {
            "node": node, "mode": e["mode"], "roles": list(e["roles"]), "pool_id": e["pool_id"], "central_reachable": e["central_reachable"],
            "peers": e["peers"], "battery_pct": e["battery_pct"], "bytes_sent": e["bytes_sent"], "bytes_received": e["bytes_received"],
            "last_event_ms": t, "last_seen_ms": self._clock(), "left": kind == "node_left",
        }
        pool = self._pool_record(e["pool_id"], t) if e["pool_id"] else None
        if kind == "election_result":
            key = (e["pool_id"], body["validators"], body["relayers"])
            row = self._elections.setdefault(key, {"pool_id": e["pool_id"], "time_ms": t, "validators": body["validators"], "relayers": body["relayers"], "reporters": set()})
            row["time_ms"] = min(row["time_ms"], t)
            row["reporters"].add(node)
        elif kind == "vote_cast":
            self._vote(e, body)
        elif kind == "tx_decided":
            self._decided(e, body)
        elif kind == "block_created" and pool is not None:
            pool["last_height"] = max(pool["last_height"] or 0, body["height"])
            pool["last_block_decisions"] = body["decisions"]
        elif kind == "sync_progress" and pool is not None:
            pool["acked"][node] = {"node": node, "acked_height": body["acked_height"], "time_ms": t}
        elif kind in ("network_interruption", "network_restored"):
            self._note(self._interruptions, {"node": node, "kind": kind, "time_ms": t})
        elif kind == "suspicious":
            self._note(self._suspicious, {"node": node, "detail": body["detail"], "time_ms": t, "pool_id": e["pool_id"]})

    def _pool_record(self, pool_id: str, t: int) -> dict:
        pool = self._pools.setdefault(pool_id, {"formed_ms": t, "last_height": None, "last_block_decisions": None, "acked": {}})
        pool["formed_ms"] = min(pool["formed_ms"], t)
        return pool

    def _tx(self, tx_id: str, pool_id: str | None) -> dict:
        tx = self._txs.get(tx_id)
        if tx is None:
            tx = {"tx_id": tx_id, "approved": None, "reason": None, "latency_ms": None, "yes": None, "no": None, "decided_ms": None,
                  "pool_id": pool_id, "decided_by": [], "votes": []}
            self._txs[tx_id] = tx
            while len(self._txs) > self._keep:
                self._txs.popitem(last=False)
        if tx["pool_id"] is None:
            tx["pool_id"] = pool_id
        return tx

    def _vote(self, e: dict, body: dict) -> None:
        tx = self._tx(body["tx_id"], e["pool_id"])
        vote = {"node": e["node"], "approve": body["approve"], "time_ms": e["time_ms"]}
        tx["votes"] = [v for v in tx["votes"] if v["node"] != e["node"]] + [vote]

    def _decided(self, e: dict, body: dict) -> None:
        tx = self._tx(body["tx_id"], e["pool_id"])
        if tx["decided_ms"] is None:
            tx.update(approved=body["approved"], reason=body["reason"], latency_ms=body["latency_ms"], yes=body["yes"], no=body["no"], decided_ms=e["time_ms"])
        if e["node"] not in tx["decided_by"]:
            tx["decided_by"].append(e["node"])

    def _note(self, rows: list[dict], row: dict) -> None:
        rows.append(row)
        del rows[: max(0, len(rows) - KEEP_NOTES)]

    # ---- views ----
    def counts(self) -> tuple[int, int]:
        with self._lock:
            return len(self._nodes), sum(1 for p in self._pools if self._members(p))

    def _members(self, pool_id: str) -> list[str]:
        return sorted(n for n, v in self._nodes.items() if v["pool_id"] == pool_id)

    def nodes(self) -> list[dict]:
        with self._lock:
            now = self._clock()
            out = []
            for n in sorted(self._nodes):
                v = dict(self._nodes[n])
                left = v.pop("left")
                v["status"] = "left" if left else ("unreachable" if now - v["last_seen_ms"] >= self._stale else "online")
                out.append(v)
            return out

    def _pool_view(self, pool_id: str) -> dict:
        record, members = self._pools[pool_id], self._members(pool_id)
        roles = {m: self._nodes[m]["roles"] for m in members}
        having = lambda role: [m for m in members if role in roles[m]]
        primary = having("primary")
        return {"pool_id": pool_id, "formed_ms": record["formed_ms"], "active": bool(members), "size": len(members), "members": members,
                "primary": primary[0] if primary else None, "backups": having("backup"), "validators": having("validator"), "relayers": having("relayer"),
                "last_height": record["last_height"]}

    def pools(self) -> list[dict]:
        with self._lock:
            return sorted((self._pool_view(p) for p in self._pools), key=lambda p: (-p["formed_ms"], p["pool_id"]))

    def pool(self, pool_id: str) -> dict | None:
        with self._lock:
            return self._pool_view(pool_id) if pool_id in self._pools else None

    def elections(self) -> list[dict]:
        with self._lock:
            rows = [{"pool_id": r["pool_id"], "time_ms": r["time_ms"], "validators": r["validators"], "relayers": r["relayers"], "reported_by": len(r["reporters"])}
                    for r in self._elections.values()]
            return sorted(rows, key=lambda r: (-r["time_ms"], str(r["pool_id"])))

    def transactions(self, limit: int = 100) -> list[dict]:
        with self._lock:
            rows = [dict(tx, decided_by=list(tx["decided_by"]), votes=list(tx["votes"])) for tx in reversed(self._txs.values())]
            return rows[: max(0, limit)]

    def sync(self) -> dict:
        with self._lock:
            pools = []
            for pool_id, record in sorted(self._pools.items()):
                if record["last_height"] is None and not record["acked"]:
                    continue
                acked = sorted(record["acked"].values(), key=lambda a: a["node"])
                pools.append({"pool_id": pool_id, "last_height": record["last_height"], "last_block_decisions": record["last_block_decisions"],
                              "acked_height": max((a["acked_height"] for a in acked), default=None), "nodes": [dict(a) for a in acked]})
            return {"pools": pools, "interruptions": sorted(self._interruptions, key=lambda i: -i["time_ms"])}

    def suspicious(self) -> list[dict]:
        with self._lock:
            return sorted(self._suspicious, key=lambda s: -s["time_ms"])
