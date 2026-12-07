"""Normal-mode transactions at the central server (master 8.5, 11.2).

`CentralTxSubmit` settles one transfer between two central accounts inside the caller's database transaction. Both
account rows are locked `FOR UPDATE` in address order, so two submissions that touch the same account run one after the
other and opposite transfers cannot deadlock. Rejected submissions change nothing and are not stored (OPEN-050).
"""
from __future__ import annotations

from bitmesh_contracts import crypto
from bitmesh_contracts.codes import ErrorCode
from bitmesh_contracts.ids import tx_id
from bitmesh_contracts.messages import BalanceCertRequest, BalanceCertResponse, CentralTxReceipt, CentralTxSubmit
from bitmesh_contracts.types import Hash32
from remerkleable.basic import boolean, uint8

from central.processing.certificates import issue_balance_cert
from central.processing.errors import Malformed, Unauthorised
from central.records.repo import Account

# Receipt reasons (master 6.4)
OK, BAD_SIGNATURE, BAD_NONCE, INSUFFICIENT_BALANCE = 0, 1, 4, 6
UNKNOWN_ACCOUNT, POOL_LOCKED, SAME_SENDER_RECEIVER, ZERO_AMOUNT = 9, 10, 11, 12


class TransactionService:
    def __init__(self, keys, records, config):
        self.keys = keys
        self.records = records
        self.config = config

    def _receipt(self, conn, tx_hash: bytes, address: bytes, approved: bool, reason: int, now_ms: int) -> CentralTxReceipt:
        cert, _issuer = issue_balance_cert(self.keys, self.records, conn, address, now_ms)
        return CentralTxReceipt(tx_id=Hash32(tx_hash), approved=boolean(approved), reason=uint8(reason), balance_cert=cert)

    def handle_central_tx(self, conn, submit: CentralTxSubmit, now_ms: int) -> CentralTxReceipt:
        """Check order: h3 with the sender's device certificate, pool lock, receiver known, nonce, balance, amount > 0,
        sender != receiver. The first failure is the receipt reason."""
        body = submit.tx.body
        sender, receiver = bytes(body.sender), bytes(body.receiver)
        amount, nonce = int(body.amount), int(body.nonce)
        tx_hash = bytes(tx_id(body))

        device = self.records.get_device(conn, sender)
        if device is None or device.revoked or now_ms > device.expires_ms:
            raise Unauthorised("unknown, revoked or expired sender device")
        if self.records.get_account(conn, sender) is None:
            raise Unauthorised("unknown sender account")
        if not crypto.check_h3(device.signing_key, body, bytes(submit.tx.h3)):
            return self._receipt(conn, tx_hash, sender, False, BAD_SIGNATURE, now_ms)
        if self.records.get_account(conn, receiver) is None:
            return self._receipt(conn, tx_hash, sender, False, UNKNOWN_ACCOUNT, now_ms)

        # Lock both rows in address order (the receiver may equal the sender; lock once then).
        locked = {a: self.records.lock_account(conn, a) for a in sorted({sender, receiver})}
        s, r = locked[sender], locked[receiver]

        def reject(reason: int) -> CentralTxReceipt:
            return self._receipt(conn, tx_hash, sender, False, reason, now_ms)

        if s.pool_locked_pool_id is not None:
            return reject(POOL_LOCKED)
        if nonce != s.last_nonce + 1:
            return reject(BAD_NONCE)
        if self.records.spendable(conn, sender) < amount:  # balance minus amounts on hold (phase 5)
            return reject(INSUFFICIENT_BALANCE)
        if amount == 0:
            return reject(ZERO_AMOUNT)
        if sender == receiver:
            return reject(SAME_SENDER_RECEIVER)

        self.records.upsert_account(conn, Account(sender, s.balance - amount, nonce, s.pool_locked_pool_id))
        self.records.upsert_account(conn, Account(receiver, r.balance + amount, r.last_nonce, r.pool_locked_pool_id))
        self.records.insert_transaction(conn, tx_hash, "central", None, None, None, "settled", submit.tx.encode_bytes(), now_ms)
        self.records.insert_audit(conn, None, "central_tx", now_ms, sender, f"{amount} to {receiver.hex()}")
        return self._receipt(conn, tx_hash, sender, True, OK, now_ms)

    def handle_balance_request(self, conn, requester: bytes, request: BalanceCertRequest, now_ms: int) -> BalanceCertResponse:
        """A device may ask only for its own certificate (OPEN-050)."""
        address = bytes(request.address)
        if address != bytes(requester):
            raise Unauthorised("a balance certificate can only be requested for the sender's own address")
        if self.records.get_account(conn, address) is None:
            raise Malformed("unknown_account")
        cert, issuer = issue_balance_cert(self.keys, self.records, conn, address, now_ms)
        return BalanceCertResponse(balance_cert=cert, issuer_cert=issuer)
