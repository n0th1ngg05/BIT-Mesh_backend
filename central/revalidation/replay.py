"""Replay and settlement of an uploaded pool (master 8.5, N-02, P-15), run at `SyncComplete` inside the caller's database
transaction.

Every `pending` decision of the pool is taken in block order (height, seq):

* a decision the pool rejected becomes `rejected` and moves nothing;
* an approved decision is applied to the *central* balances when, in this order, both accounts are known, the sender is not
  the receiver, the amount is above zero, the nonce is the account's central `last_nonce` + 1, the sender's spendable balance
  (balance minus amounts on hold) covers the amount and the sender's spending in this pool session stays within
  `ledger.offline_cap`; it becomes `settled`;
* any other approved decision becomes `flagged` and opens a review. The later decisions that depended on it (the same
  sender's next nonces, spending of money that never arrived) fail the same checks and are flagged in turn. If the receiver
  spent in the pool after this decision, the disputed amount is placed on hold at the receiver once the replay is over
  [OPEN-068]; holds reduce what an account may spend in central transactions and in later replays.

Balances never go negative (every transfer is checked first and the database refuses a negative balance). At the end the pool
members are unlocked and the pool is marked completed. Running it again for a completed pool changes nothing.
"""
from __future__ import annotations

from dataclasses import dataclass, field

from bitmesh_contracts.config import Config
from bitmesh_contracts.messages import Decision
from central.records.repo import Account, Records
from central.review.queue import open_review


@dataclass
class ReplayReport:
    pool_id: bytes
    settled: int = 0
    flagged: int = 0
    rejected: int = 0
    holds: int = 0
    unlocked: int = 0
    flagged_tx: list[bytes] = field(default_factory=list)


def replay_pool(conn, pool_id: bytes, now_ms: int, config: Config, records: Records | None = None) -> ReplayReport:
    records = records or Records()
    report = ReplayReport(bytes(pool_id))
    pool = records.get_pool(conn, pool_id, for_update=True)
    if pool is None or pool.completed_ms is not None:
        return report
    cap = int(config.get("ledger.offline_cap"))
    pending = records.list_pool_transactions(conn, pool_id, "pending")
    decisions = [(row, Decision.decode_bytes(row.bytes)) for row in pending]
    session_spent: dict[bytes, int] = {}
    new_holds: list[tuple[bytes, int, bytes]] = []  # placed after the replay, so they do not change its own outcome [OPEN-068]

    def spent_later_in_pool(receiver: bytes, seq: int) -> bool:
        return any(bool(d.approved) and bytes(d.tx.body.sender) == receiver and int(d.seq) > seq for _, d in decisions)

    for row, d in decisions:
        if not bool(d.approved):
            records.set_transaction_status(conn, row.tx_id, "rejected")
            report.rejected += 1
            continue
        body = d.tx.body
        sender, receiver, amount, nonce = bytes(body.sender), bytes(body.receiver), int(body.amount), int(body.nonce)
        why = None
        accounts = {a: records.lock_account_if_any(conn, a) for a in sorted({sender, receiver})}
        s, r = accounts[sender], accounts[receiver]
        if s is None or r is None:
            why = "unknown account: the sender or the receiver has no central account"
        elif sender == receiver:
            why = "sender and receiver are the same account"
        elif amount == 0:
            why = "amount is zero"
        elif nonce != s.last_nonce + 1:
            why = f"nonce {nonce} does not follow the central nonce {s.last_nonce} (used elsewhere or an earlier transaction failed)"
        elif amount > max(s.balance - records.active_holds(conn, sender), 0):
            why = "insufficient balance at central for this amount"
        elif session_spent.get(sender, 0) + amount > cap:
            why = "the sender's spending in this pool session is over the offline cap"
        if why is None:
            records.upsert_account(conn, Account(sender, s.balance - amount, nonce, s.pool_locked_pool_id))
            records.upsert_account(conn, Account(receiver, r.balance + amount, r.last_nonce, r.pool_locked_pool_id))
            session_spent[sender] = session_spent.get(sender, 0) + amount
            records.set_transaction_status(conn, row.tx_id, "settled")
            report.settled += 1
            continue
        records.set_transaction_status(conn, row.tx_id, "flagged")
        open_review(conn, row.tx_id, why, now_ms, records)
        records.insert_audit(conn, pool_id, "sync_event", now_ms, sender, {"kind": "tx_flagged", "text": why, "tx_id": "0x" + row.tx_id.hex()})
        report.flagged += 1
        report.flagged_tx.append(row.tx_id)
        if r is not None and spent_later_in_pool(receiver, int(d.seq)):
            new_holds.append((receiver, amount, row.tx_id))

    for address, amount, tx in new_holds:
        records.insert_hold(conn, address, amount, tx)
    report.holds = len(new_holds)
    report.unlocked = records.unlock_members(conn, pool_id)
    records.complete_pool(conn, pool_id, now_ms)
    records.insert_audit(conn, pool_id, "sync_event", now_ms, None, {
        "kind": "replay_complete", "text": f"settled {report.settled}, flagged {report.flagged}, rejected {report.rejected}, holds {report.holds}"})
    return report
