"""Operator actions on a review (master 8.5, 11.1; 05-sync-reconciliation task 4) [OPEN-069].

* `approve`: the flagged transfer is applied to the central balances if they allow it (otherwise `Insufficient`, and nothing
  changes); the sender's `last_nonce` becomes the larger of its current value and the transaction's nonce; the transaction
  is `settled`, the holds placed for it are released.
* `reject`: the holds are released, no transfer, the transaction is `rejected`.
* `hold`: the transaction becomes `held`, its holds stay. A held review is closed (it cannot be decided again).

The re-confirmation with both users (master 11.1) happens outside the system and is represented by `operator` and `notes`.
Every decision writes an audit row `review_decision` with the operator and the time.
"""
from __future__ import annotations

from bitmesh_contracts.messages import Decision as PoolDecision
from central.records.repo import Account, Records, ReviewRow

ACTIONS = {"approve": "approved", "reject": "rejected", "hold": "held"}
ALIASES = {"approved": "approve", "rejected": "reject", "held": "hold"}


class ReviewMissing(Exception):
    pass


class ReviewClosed(Exception):
    pass


class Insufficient(Exception):
    """The balances do not allow the transfer."""


class CannotApply(Exception):
    """The transaction is missing or one of its accounts is unknown."""


def decide(conn, review_id: int, action: str, operator: str, notes: str, now_ms: int, records: Records | None = None) -> ReviewRow:
    records = records or Records()
    action = ALIASES.get(action, action)
    if action not in ACTIONS:
        raise ValueError(f"unknown review action {action!r}")
    review = records.lock_review(conn, review_id)
    if review is None:
        raise ReviewMissing(review_id)
    if review.state != "open":
        raise ReviewClosed(review_id)
    row = records.get_transaction(conn, review.tx_id)
    if action == "approve":
        if row is None:
            raise CannotApply("the transaction of this review is not stored")
        _apply(conn, records, PoolDecision.decode_bytes(row.bytes).tx.body)
        records.set_transaction_status(conn, review.tx_id, "settled")
        records.release_holds(conn, review.tx_id)
    elif action == "reject":
        if row is not None:
            records.set_transaction_status(conn, review.tx_id, "rejected")
        records.release_holds(conn, review.tx_id)
    elif row is not None:
        records.set_transaction_status(conn, review.tx_id, "held")
    records.decide_review(conn, review_id, ACTIONS[action], notes, operator, now_ms)
    records.insert_audit(conn, row.pool_id if row is not None else None, "review_decision", now_ms, None,
                         {"review": review_id, "action": action, "operator": operator, "notes": notes})
    return records.get_review(conn, review_id)


def _apply(conn, records: Records, body) -> None:
    sender, receiver, amount, nonce = bytes(body.sender), bytes(body.receiver), int(body.amount), int(body.nonce)
    accounts = {a: records.lock_account_if_any(conn, a) for a in sorted({sender, receiver})}
    s, r = accounts[sender], accounts[receiver]
    if s is None or r is None:
        raise CannotApply("the sender or the receiver has no central account")
    if sender == receiver:
        raise CannotApply("sender and receiver are the same account")
    if amount > max(s.balance - records.active_holds(conn, sender), 0):
        raise Insufficient("the sender's spendable balance does not cover the amount")
    records.upsert_account(conn, Account(sender, s.balance - amount, max(s.last_nonce, nonce), s.pool_locked_pool_id))
    records.upsert_account(conn, Account(receiver, r.balance + amount, r.last_nonce, r.pool_locked_pool_id))
