# 0007: `AttestationEvidence` container for production enrolment

- **What:** master 6.2 gains `AttestationEvidence { sign_chain: List[BL[4096], 8], enc_chain: List[BL[4096], 8] }`: the Android Key
  Attestation certificate chains (DER, leaf first) of the signing key and of the encryption key. For an `EnrolRequest` with
  `attestation` 1 or 2 the SSZ of this container is `evidence`; for attestation 0 (testbench) `evidence` stays empty. The field
  `EnrolRequest.evidence` (`BL[16384]`) is unchanged, so two chains of about 3 certificates (3 to 6 KB together) fit; a
  chain set above 16384 bytes is refused as malformed.
- **Why:** blueprint `09-attestation.md` task 1 (P-20): central must see both chains to verify both device keys.
- **Approved by:** Humza (developer), 2026-12-08 ("complete the entire code buildup ... phases 9, 10, 11").
- **Affected:** master 6.2, `contracts/schema/messages.md`, `contracts/rust/src/{messages,samples}.rs`,
  `contracts/python/bitmesh_contracts/messages.py`, `contracts/test-vectors/phase1.json` (one new container case).
