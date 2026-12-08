# Pinned attestation roots

Put the Google hardware attestation root certificates here as PEM files (`*.pem`). Central trusts an Android Key
Attestation chain only if it ends in one of them. **No root is shipped with this repository**: the folder is empty until the
operator adds them, so production enrolment is refused until then (message `no pinned attestation roots`).

Where to get them: Google publishes the roots in the Android Key Attestation documentation and at
`https://android.googleapis.com/attestation/root` (a JSON list of PEM certificates). Check the fingerprints against the
documentation before pinning. Google has announced a move to a new ECDSA P-384 root: keep the old RSA root and add the new one
while both are in use. Restart central after changing this folder.

The revocation list (`https://android.googleapis.com/attestation/status`) is a separate JSON file the operator downloads on a
schedule; its path is `BITMESH_ATTESTATION_STATUS`. Central's `/health` shows its age (`attestation_revocation_age_s`).

Testbench mode may point `BITMESH_ATTESTATION_ROOTS` at another folder (for emulator test roots). Production ignores
that variable and refuses to start if it is set.
