//! Phase 2, task 6: pool ledger with reservations (master 8.3 steps 4 and 7).
use bitmesh_contracts::samples::{addr, balance_cert, h32, sig};
use bitmesh_contracts::{tx_id, Address, BalanceCertificate, Decision, Reason, SignedTx, TxBody};
use bitmesh_ledger::{AccountState, ApplyOutcome, Ledger, LedgerError, LedgerParams};
use ssz_types::VariableList;

const CAP: u64 = 500_000;

fn cert(who: u8, balance: u64, last_nonce: u64, issued_ms: u64) -> (Address, BalanceCertificate) {
    let mut c = balance_cert(who);
    c.address = addr(who);
    c.balance = balance;
    c.last_nonce = last_nonce;
    c.issued_ms = issued_ms;
    (addr(who), c)
}

fn ledger() -> Ledger {
    let mut l = Ledger::new(LedgerParams { offline_cap: CAP });
    l.seed(&[cert(1, 1_000_000, 4, 100), cert(2, 50, 0, 100)]);
    l
}

fn tx(sender: u8, receiver: u8, nonce: u64, amount: u64) -> SignedTx {
    SignedTx {
        body: TxBody { nonce, timestamp_ms: 1_700_000_000_000, sender: addr(sender), receiver: addr(receiver), amount },
        h2: h32(1),
        h3: sig(1),
    }
}

fn decision(seq: u64, t: &SignedTx, approved: bool) -> Decision {
    Decision { seq, pool_id: h32(9), tx: t.clone(), approved, votes: VariableList::new(vec![]).unwrap() }
}

#[test]
fn seeding_picks_the_newest_certificate() {
    let mut l = Ledger::new(LedgerParams { offline_cap: CAP });
    l.seed(&[cert(1, 100, 1, 10), cert(1, 900, 7, 30), cert(1, 500, 3, 20)]);
    let a = l.account(&addr(1)).unwrap();
    assert_eq!((a.balance, a.last_nonce), (900, 7));
    // an older certificate offered later does not replace it
    l.seed(&[cert(1, 5, 0, 1)]);
    assert_eq!(l.account(&addr(1)).unwrap().balance, 900);
    assert!(l.account(&addr(3)).is_none());
    assert_eq!(l.next_seq(), 1);
}

#[test]
fn a_good_transaction_passes_the_vote_check() {
    assert_eq!(ledger().check_vote(&tx(1, 2, 5, 1000)), Ok(()));
}

#[test]
fn unknown_sender_or_receiver_is_reason_9() {
    let l = ledger();
    assert_eq!(l.check_vote(&tx(7, 2, 1, 10)), Err(Reason::UnknownAccount));
    assert_eq!(l.check_vote(&tx(1, 7, 5, 10)), Err(Reason::UnknownAccount));
}

#[test]
fn nonce_must_be_exactly_last_plus_one() {
    let l = ledger();
    assert_eq!(l.check_vote(&tx(1, 2, 6, 10)), Err(Reason::BadNonce), "skipped nonce");
    assert_eq!(l.check_vote(&tx(1, 2, 4, 10)), Err(Reason::BadNonce), "repeated nonce");
    assert_eq!(l.check_vote(&tx(1, 2, 0, 10)), Err(Reason::BadNonce));
}

#[test]
fn second_transaction_while_one_is_pending_is_refused() {
    let mut l = ledger();
    let first = tx(1, 2, 5, 10);
    assert_eq!(l.check_vote(&first), Ok(()));
    l.reserve(&first);
    assert_eq!(l.account(&addr(1)).unwrap().pending, Some(tx_id(&first.body)));
    // a competing transaction carries the same next nonce, because the first one has not been applied yet
    assert_eq!(l.check_vote(&tx(1, 2, 5, 11)), Err(Reason::PendingExists));
    // another sender is unaffected
    assert_eq!(l.check_vote(&tx(2, 1, 1, 10)), Ok(()));
}

#[test]
fn nonce_is_checked_before_pending() {
    let mut l = ledger();
    let first = tx(1, 2, 5, 10);
    l.reserve(&first);
    assert_eq!(l.check_vote(&tx(1, 2, 9, 10)), Err(Reason::BadNonce));
}

#[test]
fn balance_must_cover_the_amount() {
    let l = ledger();
    assert_eq!(l.check_vote(&tx(2, 1, 1, 51)), Err(Reason::InsufficientBalance));
    assert_eq!(l.check_vote(&tx(2, 1, 1, 50)), Ok(()));
}

#[test]
fn balance_is_checked_before_the_cap() {
    let mut l = Ledger::new(LedgerParams { offline_cap: 10 });
    l.seed(&[cert(1, 5, 0, 1), cert(2, 0, 0, 1)]);
    assert_eq!(l.check_vote(&tx(1, 2, 1, 20)), Err(Reason::InsufficientBalance));
}

#[test]
fn offline_cap_applies_across_approved_transactions() {
    let mut l = ledger();
    let t1 = tx(1, 2, 5, 300_000);
    assert_eq!(l.check_vote(&t1), Ok(()));
    l.reserve(&t1);
    assert_eq!(l.apply(&decision(1, &t1, true)), Ok(ApplyOutcome::Applied));
    assert_eq!(l.account(&addr(1)).unwrap().session_spent, 300_000);
    // 300_000 + 200_001 > 500_000
    assert_eq!(l.check_vote(&tx(1, 2, 6, 200_001)), Err(Reason::OverOfflineCap));
    // exactly the cap is allowed
    assert_eq!(l.check_vote(&tx(1, 2, 6, 200_000)), Ok(()));
}

#[test]
fn cap_check_does_not_overflow() {
    let mut l = Ledger::new(LedgerParams { offline_cap: u64::MAX });
    l.seed(&[cert(1, u64::MAX, 0, 1), cert(2, 0, 0, 1)]);
    let t = tx(1, 2, 1, u64::MAX);
    assert_eq!(l.check_vote(&t), Ok(()));
    l.reserve(&t);
    assert_eq!(l.apply(&decision(1, &t, true)), Ok(ApplyOutcome::Applied));
    assert_eq!(l.check_vote(&tx(1, 2, 2, 1)), Err(Reason::InsufficientBalance));
}

#[test]
fn approved_decision_moves_money_and_clears_pending() {
    let mut l = ledger();
    let t = tx(1, 2, 5, 1000);
    l.reserve(&t);
    assert_eq!(l.apply(&decision(1, &t, true)), Ok(ApplyOutcome::Applied));
    let (s, r) = (l.account(&addr(1)).unwrap(), l.account(&addr(2)).unwrap());
    assert_eq!((s.balance, s.last_nonce, s.session_spent, s.pending), (999_000, 5, 1000, None));
    assert_eq!((r.balance, r.last_nonce, r.session_spent), (1050, 0, 0));
    assert_eq!(l.next_seq(), 2);
}

#[test]
fn rejected_decision_only_clears_pending() {
    let mut l = ledger();
    let before: AccountState = l.account(&addr(1)).unwrap();
    let t = tx(1, 2, 5, 1000);
    l.reserve(&t);
    assert_eq!(l.apply(&decision(1, &t, false)), Ok(ApplyOutcome::Released));
    let after = l.account(&addr(1)).unwrap();
    assert_eq!(after, before, "nothing but the pending mark changes");
    assert_eq!(l.account(&addr(2)).unwrap().balance, 50);
    assert_eq!(l.next_seq(), 2);
    // the same nonce can be tried again
    assert_eq!(l.check_vote(&tx(1, 2, 5, 10)), Ok(()));
}

#[test]
fn a_gap_in_seq_is_reported_and_nothing_is_applied() {
    let mut l = ledger();
    let t = tx(1, 2, 5, 1000);
    l.reserve(&t);
    for seq in 1..=5u64 {
        let t = tx(2, 1, seq, 1);
        // nonce 1..5 for sender 2, seeded balance 50 covers five single-unit payments
        assert_eq!(l.apply(&decision(seq, &t, true)), Ok(ApplyOutcome::Applied), "seq {seq}");
    }
    assert_eq!(l.next_seq(), 6);
    let snapshot = (l.account(&addr(1)), l.account(&addr(2)));
    assert_eq!(l.apply(&decision(7, &t, true)), Ok(ApplyOutcome::Gap { missing_from: 6 }));
    assert_eq!((l.account(&addr(1)), l.account(&addr(2))), snapshot);
    assert_eq!(l.next_seq(), 6);
}

#[test]
fn the_same_decision_twice_is_a_duplicate_and_changes_nothing() {
    let mut l = ledger();
    let t = tx(1, 2, 5, 1000);
    l.reserve(&t);
    let d = decision(1, &t, true);
    assert_eq!(l.apply(&d), Ok(ApplyOutcome::Applied));
    let snapshot = (l.account(&addr(1)), l.account(&addr(2)), l.next_seq());
    assert_eq!(l.apply(&d), Ok(ApplyOutcome::Duplicate));
    assert_eq!((l.account(&addr(1)), l.account(&addr(2)), l.next_seq()), snapshot);
}

#[test]
fn an_approved_decision_that_cannot_apply_is_an_error_and_changes_nothing() {
    let mut l = ledger();
    let snapshot = (l.account(&addr(1)), l.account(&addr(2)));
    // wrong nonce
    assert_eq!(l.apply(&decision(1, &tx(1, 2, 9, 10), true)), Err(LedgerError::BadNonce));
    // more than the balance
    assert_eq!(l.apply(&decision(1, &tx(2, 1, 1, 51), true)), Err(LedgerError::InsufficientBalance));
    // unknown receiver
    assert_eq!(l.apply(&decision(1, &tx(1, 7, 5, 10), true)), Err(LedgerError::UnknownAccount(addr(7))));
    assert_eq!((l.account(&addr(1)), l.account(&addr(2))), snapshot);
    assert_eq!(l.next_seq(), 1);
}

#[test]
fn credit_overflow_is_an_error() {
    let mut l = Ledger::new(LedgerParams { offline_cap: u64::MAX });
    l.seed(&[cert(1, 10, 0, 1), cert(2, u64::MAX, 0, 1)]);
    assert_eq!(l.apply(&decision(1, &tx(1, 2, 1, 1), true)), Err(LedgerError::Overflow));
    assert_eq!(l.account(&addr(1)).unwrap().balance, 10);
}
